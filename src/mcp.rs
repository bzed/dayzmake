//! `dayzmake mcp`: a Model Context Protocol server on stdin/stdout.
//!
//! Newline-delimited JSON-RPC 2.0, one request per line, tools only. The tools wrap the library
//! functions behind the CLI commands. Tool calls run one after the other; warnings a call raises
//! are returned in its result, and nothing but JSON-RPC frames is ever written to stdout.
//!
//! The tools take file paths as given (relative to the server's working directory) and act with
//! the permissions of the user running the server.

use std::fs::File;
use std::io::{self, BufRead, Error, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};

use crate::api::query::Query;
use crate::api::steam::Branch;
use crate::api::{self, ApiContext};
use crate::cli_io::AtomicTarget;
use crate::commands::navmesh::{self, GenerateArgs, NoProgress};
use crate::commands::{
    binarize, config, extract, model, model_check, model_diff, model_edit, model_json, model_plan,
    p3d, paa, pbo, sign,
};
use dayzmake_core::error;
use dayzmake_core::error::{ErrorExt, printable};
use dayzmake_core::extract::ExtractOptions;
use dayzmake_core::p3d::model_magic;
use dayzmake_core::pbo::UnpackOptions;
use dayzmake_core::preprocess::IncludeFolders;
use dayzmake_core::sign::BISignVersion;
use dayzmake_core::warning::{WarningKind, WarningSink, Warnings};

/// Longest request line accepted; a longer one is answered with an error and skipped.
const MAX_LINE: usize = 16 * 1024 * 1024;
/// Longest tool output returned, in bytes.
const MAX_OUTPUT: usize = 200_000;
/// Default for the `max` argument of the api tools.
const DEFAULT_MAX: usize = 120;
/// Protocol versions the server echoes back; anything else gets the first one.
const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

type Args = Map<String, Value>;

/// What a tool gives back: text, and for a picture the bytes of the PNG. `is_error` marks a result
/// that failed although the tool has an answer.
struct ToolOutput {
    text: String,
    image: Option<Vec<u8>>,
    is_error: bool,
}

impl From<String> for ToolOutput {
    fn from(text: String) -> Self {
        Self {
            text,
            image: None,
            is_error: false,
        }
    }
}

/// One line read from the request stream.
enum Line {
    Eof,
    Text(Vec<u8>),
    TooLong,
}

/// Reads one line of at most `cap` bytes. A longer line is consumed to its end without being kept.
fn read_line<R: BufRead>(input: &mut R, cap: usize) -> io::Result<Line> {
    let mut buf = Vec::new();
    let mut too_long = false;
    loop {
        let chunk = match input.fill_buf() {
            Ok(chunk) => chunk,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if chunk.is_empty() {
            return Ok(if too_long {
                Line::TooLong
            } else if buf.is_empty() {
                Line::Eof
            } else {
                Line::Text(buf)
            });
        }
        let newline = chunk.iter().position(|&b| b == b'\n');
        let take = newline.unwrap_or(chunk.len());
        if !too_long {
            if buf.len().saturating_add(take) > cap {
                too_long = true;
                buf = Vec::new();
            } else {
                buf.extend_from_slice(chunk.get(..take).unwrap_or_default());
            }
        }
        input.consume(take + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(if too_long {
                Line::TooLong
            } else {
                Line::Text(buf)
            });
        }
    }
}

/// Serves requests from `input` until it ends, writing one reply line per request to `output`.
///
/// # Errors
///
/// Returns an error when reading the input or writing the output fails.
pub fn serve<R: BufRead, W: Write>(input: R, output: W, verbose: bool) -> Result<(), Error> {
    serve_with_limit(input, output, MAX_LINE, verbose)
}

fn serve_with_limit<R: BufRead, W: Write>(
    mut input: R,
    mut output: W,
    cap: usize,
    verbose: bool,
) -> Result<(), Error> {
    loop {
        let reply = match read_line(&mut input, cap)? {
            Line::Eof => return Ok(()),
            Line::TooLong => Some(error_reply(
                &Value::Null,
                INVALID_REQUEST,
                "request line too long",
            )),
            Line::Text(line) => handle_line(&line, verbose),
        };
        if let Some(reply) = reply {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
}

fn error_reply(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// Handles one request line; `None` for notifications and blank lines.
fn handle_line(line: &[u8], verbose: bool) -> Option<Value> {
    if line.iter().all(u8::is_ascii_whitespace) {
        return None;
    }
    let Ok(value) = serde_json::from_slice::<Value>(line) else {
        return Some(error_reply(&Value::Null, PARSE_ERROR, "parse error"));
    };
    let Value::Object(request) = value else {
        return Some(error_reply(
            &Value::Null,
            INVALID_REQUEST,
            "a request must be a JSON object",
        ));
    };
    let id = request.get("id");
    if id.is_some_and(|id| !id.is_string() && !id.is_number()) {
        return Some(error_reply(&Value::Null, INVALID_REQUEST, "invalid id"));
    }
    let Some(method) = request.get("method").and_then(Value::as_str) else {
        if request.contains_key("result") || request.contains_key("error") {
            return None; // a response to a request we never send
        }
        return Some(error_reply(
            id.unwrap_or(&Value::Null),
            INVALID_REQUEST,
            "missing method",
        ));
    };
    // notifications never get a reply
    let id = id?;
    Some(match dispatch(method, request.get("params"), verbose) {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err((code, message)) => error_reply(id, code, &message),
    })
}

fn dispatch(method: &str, params: Option<&Value>, verbose: bool) -> Result<Value, (i64, String)> {
    match method {
        "initialize" => {
            let asked = params
                .and_then(|p| p.get("protocolVersion"))
                .and_then(Value::as_str);
            let version = VERSIONS
                .iter()
                .find(|v| Some(**v) == asked)
                .unwrap_or(&VERSIONS[0]);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "dayzmake", "version": env!("CARGO_PKG_VERSION")},
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => {
            let params = params
                .and_then(Value::as_object)
                .ok_or_else(|| (INVALID_PARAMS, "params must be an object".to_string()))?;
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| (INVALID_PARAMS, "params.name must be a string".to_string()))?;
            let empty = Map::new();
            let args = match params.get("arguments") {
                None | Some(Value::Null) => &empty,
                Some(Value::Object(m)) => m,
                Some(_) => {
                    return Err((
                        INVALID_PARAMS,
                        "params.arguments must be an object".to_string(),
                    ));
                }
            };
            if !tools().as_array().is_some_and(|t| {
                t.iter()
                    .any(|t| t.get("name").and_then(Value::as_str) == Some(name))
            }) {
                return Err((INVALID_PARAMS, format!("unknown tool \"{name}\"")));
            }
            Ok(run_tool(name, args, verbose))
        }
        _ => Err((METHOD_NOT_FOUND, format!("method not found: {method}"))),
    }
}

/// Runs a tool and wraps its output (or its failure) as an MCP tool result.
fn run_tool(name: &str, args: &Args, verbose: bool) -> Value {
    let (offset, length) = match window_args(name, args) {
        Ok(w) => w,
        Err(e) => {
            return json!({"content": [{"type": "text", "text": e.to_string()}], "isError": true});
        }
    };
    // A panic in a tool must not kill the server. The closure only borrows plain data and it
    // holds no global state (a Binarizer is dropped while unwinding). Every call has its own
    // warnings, with their own quotas.
    let mut sink = Warnings::new();
    if verbose {
        sink.unlimited();
    }
    let outcome = catch_unwind(AssertUnwindSafe(|| call_tool(name, args, &mut sink)));
    // notes (Proton progress, binarize.exe output) go to the server's stderr as they always did;
    // stdout carries only JSON-RPC frames
    let mut warnings: Vec<String> = Vec::new();
    for w in sink.warnings() {
        if w.kind == WarningKind::Note {
            // a failed write to stderr (the reader is gone) cannot be reported anywhere, and must not
            // stop the server: `eprintln!` would panic on it
            let _ = writeln!(std::io::stderr(), "{w}");
        } else {
            warnings.push(w.to_string());
        }
    }
    let mut image = None;
    let (text, is_error) = match outcome {
        Ok(Ok(out)) => {
            image = out.image;
            (
                with_warnings(&window(&out.text, offset, length), &warnings),
                out.is_error,
            )
        }
        Ok(Err(e)) => (
            with_warnings(&window(&e.to_string(), 0, MAX_OUTPUT), &warnings),
            true,
        ),
        Err(_) => (
            format!("internal error: the tool \"{name}\" panicked"),
            true,
        ),
    };
    let mut content = vec![json!({"type": "text", "text": text})];
    if let Some(png) = image {
        content.push(json!({
            "type": "image",
            "mimeType": "image/png",
            "data": STANDARD.encode(png),
        }));
    }
    json!({"content": content, "isError": is_error})
}

/// The captured warnings come first, so cutting the output never drops them.
fn with_warnings(text: &str, warnings: &[String]) -> String {
    if warnings.is_empty() {
        return text.to_string();
    }
    format!("warnings:\n{}\n\n{text}", warnings.join("\n"))
}

/// The byte window (`offset`, `length`) the call asks for. Only the tools with long results (`api_source`
/// with `cat`, `pbo_cat`, `model_check` and `model_diff`) take `offset` and `length`; the others start
/// at 0.
fn window_args(name: &str, args: &Args) -> Result<(usize, usize), Error> {
    if !matches!(
        name,
        "api_source" | "pbo_cat" | "model_check" | "model_diff"
    ) {
        return Ok((0, MAX_OUTPUT));
    }
    let number = |key: &str, default: usize| -> Result<usize, Error> {
        match args.get(key) {
            None | Some(Value::Null) => Ok(default),
            Some(v) => v
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| error!("argument \"{key}\" must be a non-negative integer")),
        }
    };
    Ok((
        number("offset", 0)?,
        number("length", MAX_OUTPUT)?.min(MAX_OUTPUT),
    ))
}

/// At most `length` bytes of `text` from byte `offset` on, cut on character boundaries (the start moves
/// forward, the end back). Says what was left out and which `offset` fetches the rest.
fn window(text: &str, offset: usize, length: usize) -> String {
    let total = text.len();
    if offset == 0 && total <= length {
        return text.to_string();
    }
    if offset >= total {
        return format!("[offset {offset} is past the end of the {total} bytes]");
    }
    let mut start = offset;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let mut end = start.saturating_add(length).min(total);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let body = text.get(start..end).unwrap_or_default();
    if end < total {
        format!(
            "{body}\n[truncated: showing bytes {start}-{end} of {total}; call again with offset={end}]"
        )
    } else {
        format!("{body}\n[showing bytes {start}-{end} of {total}]")
    }
}

// ---- tool definitions ----

/// Builds one tool entry. Property kinds: `s` string, `b` boolean, `i` integer, `a` array of strings.
fn tool(name: &str, description: &str, props: &[(&str, char, &str)], required: &[&str]) -> Value {
    let mut properties = Map::new();
    for (key, kind, doc) in props {
        let mut schema = match kind {
            'b' => json!({"type": "boolean"}),
            'i' => json!({"type": "integer", "minimum": 0}),
            'a' => json!({"type": "array", "items": {"type": "string"}}),
            'n' => json!({"type": ["number", "string"]}),
            _ => json!({"type": "string"}),
        };
        if let Some(o) = schema.as_object_mut() {
            o.insert("description".to_string(), json!(doc));
        }
        properties.insert((*key).to_string(), schema);
    }
    json!({
        "name": name,
        "description": description,
        "inputSchema": {"type": "object", "properties": properties, "required": required},
    })
}

const API_COMMON: [(&str, char, &str); 4] = [
    (
        "mods",
        's',
        "Also query these mods, comma separated: cf, cot, dabs, expansion, aliases (those four, if installed), all (every installed mod with scripts; the first run builds the caches and can take a while, later runs are quick; api_update with mods=all warms the script indexes only, not the config and model caches), a workshop id, a mod name or @dir name (see api_mods) or a mod directory. Without it only vanilla is queried.",
    ),
    (
        "experimental",
        'b',
        "Use the experimental branch instead of stable.",
    ),
    (
        "dayz",
        's',
        "DayZ client/server directory (uses <dir>/dta/scripts.pbo) instead of the Steam install.",
    ),
    ("refresh", 'b', "Rebuild the cached index first."),
];
const JSON_ARG: (&str, char, &str) = ("json", 'b', "Return JSON instead of text.");
const MAX_ARG: (&str, char, &str) = (
    "max",
    'i',
    "At most this many lines or items (default 120).",
);
const FORCE_ARG: (&str, char, &str) = ("force", 'b', "Overwrite existing target files.");
/// `extract` only replaces an empty folder or an earlier result, not any existing target.
const EXTRACT_FORCE_ARG: (&str, char, &str) = (
    "force",
    'b',
    "Replace an earlier extract result or an empty folder.",
);
const OFFSET_ARG: (&str, char, &str) = (
    "offset",
    'i',
    "Start at this byte of the output (default 0). A cut-off reply names the offset that fetches the rest.",
);
const LENGTH_ARG: (&str, char, &str) = (
    "length",
    'i',
    "Return at most this many bytes (default and maximum 200000).",
);

/// `api_grep`: the common api arguments except `refresh` (grep reads the PBOs and builds no index).
fn grep_tool() -> Value {
    let mut props: Vec<(&str, char, &str)> = vec![
        (
            "regex",
            's',
            "Regular expression, matched against each line.",
        ),
        ("ignore_case", 'b', "Match case-insensitively."),
    ];
    props.extend(API_COMMON.iter().filter(|p| p.0 != "refresh"));
    props.push(JSON_ARG);
    props.push(MAX_ARG);
    tool(
        "api_grep",
        "Full-text search over the script bodies (every .c file of vanilla and the selected mods, read from the PBOs). Matches raw lines, comments included.",
        &props,
        &["regex"],
    )
}

fn api_tool(
    name: &str,
    description: &str,
    own: &[(&str, char, &str)],
    required: &[&str],
    json_and_max: (bool, bool),
) -> Value {
    let mut props: Vec<(&str, char, &str)> = own.to_vec();
    props.extend(API_COMMON);
    if json_and_max.0 {
        props.push(JSON_ARG);
    }
    if json_and_max.1 {
        props.push(MAX_ARG);
    }
    tool(name, description, &props, required)
}

#[expect(
    clippy::too_many_lines,
    reason = "one static table entry per tool keeps the schemas in one place"
)]
fn tools() -> Value {
    let key_arg = (
        "key",
        's',
        "Private key (.biprivatekey): sign the PBO after packing.",
    );
    let pack_props = [
        ("source", 's', "Folder to pack."),
        ("target", 's', "PBO file to write."),
        ("exclude", 'a', "Glob patterns to leave out."),
        ("headerext", 'a', "Header extensions as key=value."),
        key_arg,
        FORCE_ARG,
    ];
    let mut build_props = pack_props.to_vec();
    build_props.push((
        "include",
        'a',
        "Folders to search for includes (the current directory is only checked directly, not searched).",
    ));
    build_props.push((
        "proton_binarize",
        'b',
        "Linux: binarize models with DayZ Tools' binarize.exe under Proton.",
    ));
    build_props.push((
        "check_models",
        'b',
        "Warn about the faults of the MLOD models, as model_check finds them.",
    ));
    json!([
        api_tool(
            "api_class",
            "Members of a DayZ script class from the installed scripts.pbo (vanilla; mods only when selected with mods).",
            &[
                ("name", 's', "Class name."),
                ("inherited", 'b', "Also show the base classes."),
                (
                    "mods_only",
                    'b',
                    "Show only what the selected mods declare."
                ),
            ],
            &["name"],
            (true, true)
        ),
        api_tool(
            "api_find",
            "Case-insensitive regex over member names, signatures, docs, class names and enum items (so ^OnRPC finds the OnRPC methods).",
            &[
                ("regex", 's', "The regular expression."),
                (
                    "class",
                    's',
                    "Search only the members of this class or enum."
                ),
            ],
            &["regex"],
            (true, true)
        ),
        api_tool(
            "api_subclasses",
            "Subclasses of a class.",
            &[
                ("name", 's', "Class name."),
                ("all", 'b', "Include indirect subclasses."),
            ],
            &["name"],
            (true, true)
        ),
        api_tool(
            "api_enum",
            "Items of an enum.",
            &[("name", 's', "Enum name.")],
            &["name"],
            (true, true)
        ),
        api_tool(
            "api_chain",
            "Base class chain of a class.",
            &[("name", 's', "Class name.")],
            &["name"],
            (true, false)
        ),
        api_tool(
            "api_source",
            "Files and lines that declare a class or enum; with cat the full source files, with context or lines part of them.",
            &[
                ("name", 's', "Class or enum name."),
                (
                    "cat",
                    'b',
                    "Return the full source files (with json: the files as JSON)."
                ),
                (
                    "context",
                    'i',
                    "Return n lines around each declaration, with line numbers (excludes cat and lines)."
                ),
                (
                    "lines",
                    's',
                    "Return lines a to b of each file as \"a-b\", with line numbers (excludes cat and context)."
                ),
                OFFSET_ARG,
                LENGTH_ARG,
                (
                    "target",
                    's',
                    "With cat: write the files to this file instead of returning them (cannot be combined with context or lines)."
                ),
                FORCE_ARG,
            ],
            &["name"],
            (true, true)
        ),
        grep_tool(),
        api_tool(
            "api_config",
            "Look up a config class (config.bin and config.cpp of the game and the selected mods, merged in load order the way the engine does): its inheritance chain, its own and inherited properties each tagged with the class they come from, its direct subclasses and the PBOs that define it; a redefinition that changes or drops the base class (as the engine does) is reported as a base change. The path is a /-separated class path such as CfgVehicles/Hatchback_02, matched ignoring case.",
            &[(
                "path",
                's',
                "The class path, for example CfgVehicles/Hatchback_02 or CfgWeapons/M4A1."
            )],
            &["path"],
            (true, true)
        ),
        api_tool(
            "model_info",
            "Size, ground, doors and placement of one object of DayZ: give a class name (Land_Wall_Gate_Wood1, CfgWeapons/M4A1), a model path (dz/structures/walls/wall_gate_wood1.p3d) or a .p3d file. Gives width, height and length in metres of the visible mesh (size) and of the whole object with its fixed parts (whole_size, the size that model_find shows), the collision box, where the ground is, the y to write above the ground for each way of placing it, the doors and the openings of a building, the place and the directions of each proxy, the properties, memory points and animations, and for a model path the classes that use it. Use it when the object is known; use model_find to search for one.",
            &[
                (
                    "name",
                    's',
                    "Class name, Root/Class, model path, or a .p3d file on disk."
                ),
                (
                    "at",
                    's',
                    "The position of the object in the world, as x,y,z in metres. The answer then also gives the place of the memory points and of the doors in the world."
                ),
                (
                    "yaw",
                    'n',
                    "The turn of the object around the vertical axis, in degrees clockwise seen from above; 0 without it. It needs at, and the game's turn of a class (reversed) counts too."
                ),
                (
                    "only",
                    's',
                    "Show only these sections, comma separated: memory-points, animations, doors, proxies, slots, seats, proxy-placements, ground, placement, parts, roadway-heights, classes or properties. The header (class, model, size, origin) is always there."
                ),
            ],
            &["name"],
            (true, true)
        ),
        api_tool(
            "model_render",
            "A picture of one object of DayZ, so you can see it: give a class name, a model path or a .p3d file, as for model_info. The picture (PNG) shows four views (front along z, side along x, top, angled) with a metre grid and the ground line at the zero of the author; view gives one of them. These show the sides towards -z and -x; turn 180 shows the other two. A class is drawn with its textures and start state, and with the axes of the game. The light is not that of the game. The answer is the picture and the path of its file.",
            &[
                (
                    "name",
                    's',
                    "Class name, Root/Class, model path, or a .p3d file on disk."
                ),
                (
                    "target",
                    's',
                    "Write the picture to this file too. Without it, the answer names the file in the cache."
                ),
                (
                    "view",
                    's',
                    "One view: front, side, top or angled. Without it all four."
                ),
                (
                    "turn",
                    'n',
                    "Turn the camera around the vertical axis, in degrees clockwise seen from above: front shows the side towards -z at 0, -x at 90, +z at 180 and +x at 270. The grid keeps the axes of the model. A multiple of 90; the angled view takes any angle."
                ),
                (
                    "background",
                    's',
                    "light or dark; light without it. dark is a black page with white labels: use it when the object is white or has white parts that you cannot see on the light page. Black parts are hard to see on it."
                ),
                (
                    "size",
                    'i',
                    "Width and height in pixels, 64 to 4096; 1024 without it. Large pictures make large answers."
                ),
                FORCE_ARG,
            ],
            &["name"],
            (false, false)
        ),
        api_tool(
            "model_plan",
            "The floor plan of one model of DayZ, so you can see where its doors are: give a class name, a model path or a .p3d file (also MLOD, before binarize). The plan is the view from above, x to the right and z up, in the axes of the model file, with the floors, the walls cut 1.2 m over the floor of the storey, the zero of the author (a cross) and the smallest rectangle around the body (dashed). An outside door is a solid bar with a filled arrow outwards, an opening without a door a broken bar with a hollow arrow, both with the height of the sill in metres; an inner door is a bar with a tick at each end. A model that is no building has no doors and no rectangle, and the text says so. A model with several storeys has one plan for each of them with `cut: \"all\"`, and the text names the cut of each storey. For some models of the game, dayzmake has corrected doors; a `Corrected:` line says so. The answer is the PNG picture of the lowest storey; a target writes it to a file, as SVG when the target ends in .svg. With an SVG target, the returned picture is 1024 px and light.",
            &[
                (
                    "name",
                    's',
                    "Class name, Root/Class, model path, or a .p3d file on disk."
                ),
                (
                    "target",
                    's',
                    "Write the plan to this file too. It must end in .svg or .png."
                ),
                (
                    "cut",
                    'n',
                    "Height over the zero of the model at which the walls are cut, in metres, -1000 to 1000; 1.2 m over the lowest floor without it. Use it to see a window, or the walls and inner doors of one storey. `all` gives one plan for each storey: a target then writes <stem>-storey-<n>.<extension> for each of them."
                ),
                (
                    "background",
                    's',
                    "light or dark; light without it. Not with an SVG target."
                ),
                (
                    "size",
                    'i',
                    "Width and height of the picture in pixels, 64 to 4096; 1024 without it. Not with an SVG target."
                ),
                FORCE_ARG,
            ],
            &["name"],
            (false, false)
        ),
        tool(
            "model_check",
            "Find the faults of MLOD models (editable .p3d files) that DayZ does not report: broken collision components, wrong normals, missing memory points and more. Give files or folders; a folder is searched for .p3d files. The answer has a line for each error and warning, then a summary. Each line ends with the name of the rule. A missing LOD is only a note, unless require_lods names it. Binarized (ODOL) models cannot be checked. Needs no DayZ install.",
            &[
                ("paths", 'a', "Model files or folders on disk."),
                JSON_ARG,
                (
                    "notes",
                    'b',
                    "Also show the notes. The summary and the JSON always have them."
                ),
                (
                    "require_lods",
                    'a',
                    "The LODs that each model must have; a missing one is an error: visual, view-gunner, view-pilot, view-cargo, shadow-volume, geometry, memory, land-contact, roadway, paths, hit-points, view-geometry or fire-geometry."
                ),
                (
                    "profile",
                    's',
                    "The kind of model, to also use the rules for that kind. A missing name of a vehicle is a note; an axle of a wheel with fewer than two points is a warning. Use \"vehicle\" for a model that a player can drive or sit in."
                ),
                (
                    "config",
                    's',
                    "The config.cpp of the vehicle, to test the selections of its wheel slots against the Fire Geometry LODs. Needs profile \"vehicle\"."
                ),
                OFFSET_ARG,
                LENGTH_ARG,
            ],
            &["paths"],
        ),
        tool(
            "model_diff",
            "List what is different between two MLOD models (editable .p3d files): LODs, points, faces, textures, properties, selections, mass and so on, with one line for each difference and then their number. Model a is at the left of != in a line. Binarized (ODOL) models cannot be compared. Needs no DayZ install.",
            &[
                ("a", 's', "The first model file on disk."),
                ("b", 's', "The second model file on disk."),
                (
                    "tolerance",
                    'n',
                    "The largest difference of points, normals, UVs, masses and animation points that are equal; 0 compares exactly (default 0.00001). The resolution, the frame time and the unused corner always compare exactly."
                ),
                JSON_ARG,
                OFFSET_ARG,
                LENGTH_ARG,
            ],
            &["a", "b"],
        ),
        tool(
            "model_edit",
            "Change an MLOD model (editable .p3d file): convert the axes of Blender, add, remove, move and turn proxies, scale, turn and move the model or some of its LODs and selections, make the faces double-sided, split quads, remove and set named properties, add boxes as collision components, copy collision LODs, set the mass and set memory points. The edits run in this order: from_blender, remove_proxies, scale and rotate and move, double_sided, triangulate, remove_properties, properties, add_boxes, copy_lods, mass, memory_points, move_proxies, turn_proxies, add_proxies. The answer has one line for each edit. A failed call writes nothing. Binarized (ODOL) models cannot be edited. Needs no DayZ install.",
            &[
                ("source", 's', "The model file on disk."),
                (
                    "target",
                    's',
                    "The file to write. It can be the source, with force."
                ),
                FORCE_ARG,
                (
                    "from_blender",
                    'b',
                    "Convert the axes of Blender to the axes of DayZ."
                ),
                (
                    "remove_proxies",
                    'a',
                    "Selection names of the proxies to remove from all LODs, for example proxy:\\dz\\x\\a.001."
                ),
                (
                    "scale",
                    'n',
                    "The factor of the scale of the model around its zero; above 0."
                ),
                (
                    "rotate",
                    'a',
                    "Turns of the model around its zero, each as an axis and degrees, for example y=90, which takes +z to +x. The axes are x, y and z. They run in the order in which you give them, after scale and before move."
                ),
                (
                    "move",
                    's',
                    "The offset of the model in metres, as x,y,z. It runs after scale and rotate."
                ),
                (
                    "only_lods",
                    'a',
                    "The LODs of scale, rotate and move, by index, name or kind; all LODs without it."
                ),
                (
                    "only_selection",
                    's',
                    "The selection of scale, rotate and move: only its points move."
                ),
                (
                    "weighted",
                    'b',
                    "A point of the selection goes the share of its weight of the way, and not all of it. It needs only_selection."
                ),
                (
                    "double_sided",
                    'b',
                    "Give each face of the visual LODs a twin. A second call on its result adds twins again."
                ),
                ("triangulate", 'b', "Split the quads of all LODs."),
                (
                    "remove_properties",
                    'a',
                    "Property names to remove from the LODs of property_lod, or else from the Geometry LOD."
                ),
                (
                    "properties",
                    'a',
                    "Properties to set, each as name=value, in the LODs of property_lod, or else in the Geometry LOD. A name and a value have at most 62 bytes."
                ),
                (
                    "property_lod",
                    's',
                    "The LODs of properties and remove_properties, by index, name or kind; the Geometry LOD without it."
                ),
                (
                    "add_boxes",
                    'a',
                    "Boxes as new collision components, each as lod=x,y,z;x,y,z or lod=visual. <lod> is geometry, view_geometry or fire_geometry; visual uses the box of the first visual LOD. A side must be above 1 mm."
                ),
                (
                    "box_material",
                    's',
                    "The material of the faces of the new boxes, for example dz\\data\\data\\penetration\\wood.rvmat. Without it the faces have no material."
                ),
                (
                    "copy_lods",
                    'a',
                    "Collision LODs to copy, each as the source kind, = and the target kind, for example geometry=fire-geometry. The source and the target are geometry, view_geometry or fire_geometry, and they differ. The copy has the points, faces, normals and tags of the source, without its mass and its class property. A target LOD that has faces is an error."
                ),
                (
                    "material",
                    's',
                    "The material of the faces of the copied LODs that have none, for example dz\\data\\data\\penetration\\wood.rvmat. It never goes on a proxy triangle."
                ),
                (
                    "mass",
                    'n',
                    "The mass of the Geometry LOD in kg. The other LODs lose their masses."
                ),
                (
                    "memory_points",
                    'a',
                    "Memory points, each as name=x,y,z or name=x,y,z;x,y,z for a selection with two points, such as a direction. Makes the Memory LOD if necessary."
                ),
                (
                    "move_proxies",
                    'a',
                    "Proxies to move, each as the name of the selection, = and the new position x,y,z, for example proxy:\\dz\\x\\lamp.001=0,1,0. Each LOD that has the proxy keeps its axes and its size."
                ),
                (
                    "turn_proxies",
                    'a',
                    "Proxies to turn, each as the name of the selection, = and two directions fx,fy,fz;ux,uy,uz. The z axis of the proxy points along the forward direction, and its y axis is as near to the up direction as possible. Each LOD that has the proxy keeps its position and its size. It needs an angle of 0.1 to 179.9 degrees between the two directions."
                ),
                (
                    "add_proxies",
                    'a',
                    "Proxies for all visual LODs, each as model=x,y,z, or as model=x,y,z;fx,fy,fz;ux,uy,uz for the directions of the attached model. The model has no .p3d ending."
                ),
            ],
            &["source", "target"],
        ),
        tool(
            "model_export",
            "Convert an MLOD model (editable .p3d file) to JSON, for scripts that read or change models. Without a target, the JSON is the answer; more than 200000 bytes are an error, then give a target or select LODs with lods. lods and no_proxies write some of the model, which is a partial export that model_import refuses. A target with the ending .glb gets a GLB file of one LOD, for a 3D editor or a viewer, instead of the JSON; a GLB file has one LOD, so lods can name one LOD only. model_import makes the same model again, with the same bytes if the source has no bytes after its last LOD. Binarized (ODOL) models cannot be exported. Needs no DayZ install.",
            &[
                ("source", 's', "The model file on disk."),
                ("target", 's', "The JSON file to write, or a GLB file."),
                (
                    "lods",
                    'a',
                    "The LODs to write, by index, name or kind; all LODs without it, or the first visual LOD of a GLB file."
                ),
                (
                    "no_proxies",
                    'b',
                    "Leave out the proxies; a JSON export is then partial."
                ),
                FORCE_ARG,
            ],
            &["source"],
        ),
        tool(
            "model_import",
            "Make an MLOD model (editable .p3d file) from the JSON of model_export. An error names the place in the JSON. A failed call writes nothing. Needs no DayZ install.",
            &[
                ("source", 's', "The JSON file on disk."),
                ("target", 's', "The model file to write."),
                FORCE_ARG,
            ],
            &["source", "target"],
        ),
        api_tool(
            "model_find",
            "Search all objects of DayZ and the selected mods by words (class name, file and folder names, in-game name, description) and by size in metres, for example the fences up to 1.5 m high. Each result has the class, name, width x height x length of the whole object (the mesh with its fixed parts), how far it reaches below the zero of its author, model path and source. Use it when you do not know the object; use model_info for its placement.",
            &[
                (
                    "words",
                    's',
                    "Words separated by spaces; each must match somewhere."
                ),
                (
                    "regex",
                    's',
                    "Regular expression on the names, folders, descriptions and tags."
                ),
                (
                    "min_size",
                    's',
                    "Smallest WxHxL in metres; an empty part is no limit, for example x2x."
                ),
                (
                    "max_size",
                    's',
                    "Largest WxHxL in metres, for example 3x1.5x."
                ),
                (
                    "source",
                    's',
                    "Only vanilla or one mod (the name as the results show it)."
                ),
                (
                    "all",
                    'b',
                    "Also the classes that cannot be placed (scope 0 or missing)."
                ),
            ],
            &[],
            (true, true)
        ),
        api_tool(
            "api_defines",
            "Compile-time defines of the selected indexes, optionally filtered by a regex.",
            &[("regex", 's', "Filter regular expression.")],
            &[],
            (true, true)
        ),
        api_tool(
            "api_update",
            "Rebuild the cached indexes now. With mods=all this indexes every installed mod, which warms the script indexes for later queries. It does not build the config and model caches.",
            &[],
            &[],
            (false, false)
        ),
        tool(
            "api_mods",
            "List the installed mods (workshop id, name, directory, whether they have scripts); the names and ids can be used in the mods argument of the other api tools. Reading them is quick; querying all of them with mods=all builds the caches on the first run and can take a while; api_update with mods=all warms the script indexes only, not the config and model caches.",
            &[
                (
                    "experimental",
                    'b',
                    "Use the experimental branch instead of stable."
                ),
                (
                    "dayz",
                    's',
                    "DayZ client/server directory instead of the Steam install.",
                ),
                JSON_ARG,
            ],
            &[]
        ),
        tool(
            "pbo_inspect",
            "List the entries of a PBO, or describe a model (P3D, MLOD or ODOL v53 to v56: format, LODs, textures, selections, mass, proxies; MLOD also memory points).",
            &[
                ("path", 's', "PBO or P3D file."),
                (
                    "json",
                    'b',
                    "PBOs only: return the header as JSON with the raw bytes of names as hex."
                ),
            ],
            &["path"],
        ),
        tool(
            "pbo_cat",
            "Read one entry of a PBO: returned as text if it is UTF-8, otherwise write it to target.",
            &[
                ("pbo", 's', "PBO file."),
                ("file", 's', "Entry name."),
                (
                    "target",
                    's',
                    "Write the entry to this file instead of returning it (required for binary data)."
                ),
                FORCE_ARG,
                OFFSET_ARG,
                LENGTH_ARG,
            ],
            &["pbo", "file"],
        ),
        tool(
            "pbo_unpack",
            "Unpack a PBO into a folder, all of it or the entries selected by only/exclude. Unsafe entry names are skipped with a warning.",
            &[
                ("pbo", 's', "PBO file."),
                ("target", 's', "Folder to extract into."),
                FORCE_ARG,
                ("use_prefix", 'b', "Extract into <target>/<prefix>/."),
                (
                    "exclude",
                    'a',
                    "Glob patterns of entries to leave out (case-insensitive, / separators)."
                ),
                (
                    "only",
                    'a',
                    "Glob patterns: write only the entries that match one (exclude wins)."
                ),
            ],
            &["pbo", "target"],
        ),
        tool(
            "extract",
            "Unpack every PBO of a DayZ install, a mod folder or a single PBO into one tree <target>/<prefix>/<entry>, optionally derapified, and write the prefix -> PBO map pbo-map.tsv. The tree replaces an existing target atomically with force.",
            &[
                (
                    "source",
                    's',
                    "DayZ client or server folder (dta/, addons/ and the addons/ folders of the maps are searched), mod folder (addons/) or one PBO."
                ),
                ("target", 's', "Folder to write the tree to."),
                EXTRACT_FORCE_ARG,
                (
                    "derapify",
                    'b',
                    "Write every rapified .bin as a .cpp of the same name."
                ),
                (
                    "exclude",
                    'a',
                    "Glob patterns of entries to leave out (case-insensitive, / separators)."
                ),
                (
                    "only",
                    'a',
                    "Glob patterns: write only the entries that match one (exclude wins)."
                ),
            ],
            &["source", "target"],
        ),
        tool(
            "pbo_pack",
            "Pack a folder into a PBO without binarizing or rapifying.",
            &pack_props,
            &["source", "target"]
        ),
        tool(
            "pbo_build",
            "Build a PBO from a folder, rapifying configs and binarizing models.",
            &build_props,
            &["source", "target"]
        ),
        tool(
            "config_rapify",
            "Preprocess and rapify a config file.",
            &[
                ("source", 's', "Config source file."),
                ("target", 's', "File to write."),
                ("include", 'a', "Folders to search for includes."),
                FORCE_ARG,
            ],
            &["source", "target"],
        ),
        tool(
            "config_derapify",
            "Convert a rapified config back to text.",
            &[
                ("source", 's', "Rapified config."),
                ("target", 's', "Write the text here; absent: return it."),
                (
                    "indent",
                    's',
                    "Indentation per level: spaces and tabs only, at most 64 characters, default four spaces.",
                ),
                FORCE_ARG,
            ],
            &["source"],
        ),
        tool(
            "config_preprocess",
            "Preprocess a file (macros, includes).",
            &[
                ("source", 's', "File to preprocess."),
                ("target", 's', "Write the result here; absent: return it."),
                ("include", 'a', "Folders to search for includes."),
                FORCE_ARG,
            ],
            &["source"],
        ),
        tool(
            "paa_to_image",
            "Convert a PAA texture to an image (the format follows the target extension, e.g. png).",
            &[
                ("source", 's', "PAA file."),
                ("target", 's', "Image file to write."),
                FORCE_ARG
            ],
            &["source", "target"],
        ),
        tool(
            "image_to_paa",
            "Convert an image to a PAA texture.",
            &[
                ("source", 's', "Image file."),
                ("target", 's', "PAA file to write."),
                ("type", 's', "PAA type, e.g. dxt1, dxt5 (default dxt5)."),
                (
                    "compress",
                    'b',
                    "LZO-compress DXT mipmaps wider than 128 px (always done; kept for compatibility)."
                ),
                FORCE_ARG,
            ],
            &["source", "target"],
        ),
        tool(
            "key_generate",
            "Generate a key pair (<name>.biprivatekey and <name>.bikey).",
            &[
                ("name", 's', "Path of the key without extension."),
                FORCE_ARG
            ],
            &["name"],
        ),
        tool(
            "pbo_sign",
            "Sign a PBO with a private key.",
            &[
                ("private_key", 's', "Private key file."),
                ("pbo", 's', "PBO file."),
                (
                    "signature",
                    's',
                    "Signature file (default <pbo>.<key>.bisign)."
                ),
                ("v2", 'b', "Write an older v2 signature."),
                FORCE_ARG,
            ],
            &["private_key", "pbo"],
        ),
        tool(
            "pbo_verify",
            "Verify the signature of a PBO with a public key.",
            &[
                ("public_key", 's', "Public key file (.bikey)."),
                ("pbo", 's', "PBO file."),
                (
                    "signature",
                    's',
                    "Signature file (default <pbo>.<key>.bisign)."
                ),
            ],
            &["public_key", "pbo"],
        ),
        tool(
            "binarize",
            "Binarize a model with BI's binarize.exe (Windows; on Linux through Proton).",
            &[
                ("source", 's', "Model file."),
                ("target", 's', "File to write."),
                FORCE_ARG
            ],
            &["source", "target"],
        ),
        tool(
            "navmesh_probe",
            "Ask the navmesh data server of DayZDiag_x64.exe (started with -startNavmeshDataServer) for the world parameters and, with tile, one tile.",
            &[
                (
                    "server",
                    's',
                    "Data server, host or host:port (port 36533 by default, host 127.0.0.1)."
                ),
                (
                    "tile",
                    's',
                    "Also fetch this tile and summarise it, as \"x,z\"."
                ),
                JSON_ARG,
            ],
            &[],
        ),
        tool(
            "navmesh_generate",
            "Build the navmesh (.nm) of a terrain mod from a navmesh data server or a capture and save it to target. A whole map can take many minutes (the call returns when the run is over); use range for a part. The mesh is saved even when some tiles failed, and the call then reports an error that says so.",
            &[
                ("target", 's', "The .nm file to write."),
                (
                    "server",
                    'a',
                    "Data servers, each host or host:port (default 127.0.0.1); several share the work. Not with capture."
                ),
                (
                    "capture",
                    's',
                    "Read the tiles from this .dzgeo capture instead of a server."
                ),
                (
                    "record",
                    's',
                    "Write the fetched tiles to this .dzgeo capture."
                ),
                (
                    "range",
                    's',
                    "Tile range to build as \"x0,z0,x1,z1\" (inclusive, clamped to the world)."
                ),
                ("base", 's', "Patch the new tiles into this existing .nm."),
                (
                    "skip_existing",
                    'b',
                    "Leave out the tiles that base already has (needs base)."
                ),
                (
                    "checkpoint",
                    'i',
                    "Save the target after every n finished tiles (0: off)."
                ),
                (
                    "threads",
                    'i',
                    "Builder threads, 1 to 256; 0 or absent: cores - 1, at least 1."
                ),
                (
                    "connections",
                    'i',
                    "Connections to the data servers, 1 to 256; 0 or absent: one per server."
                ),
                (
                    "sea_level",
                    'n',
                    "Sea level in metres instead of the server's deep sea height."
                ),
                (
                    "doors",
                    's',
                    "Door state baked into the mesh: closed (default), open or enabled."
                ),
                (
                    "seed",
                    's',
                    "Island filter seed as \"x,y,z\" instead of the world's seed position."
                ),
                ("no_links", 'b', "No jump, climb or ladder links."),
                (
                    "no_island_filter",
                    'b',
                    "Do not flag polygons that the seed cannot reach."
                ),
                ("force", 'b', "Overwrite existing target and record files."),
            ],
            &["target"],
        ),
        tool(
            "navmesh_info",
            "Summarise a .nm navmesh: the grid and the totals, with tiles one line per tile.",
            &[
                ("source", 's', "The .nm file."),
                ("tiles", 'b', "One line (or JSON object) per tile."),
                JSON_ARG,
            ],
            &["source"],
        ),
    ])
}

// ---- arguments ----

fn opt_str(args: &Args, key: &str) -> Result<Option<String>, Error> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(error!("argument \"{key}\" must be a string")),
    }
}

/// A number given as a JSON number or as a string (the text is parsed later, with the CLI's messages).
fn num_or_str_arg(args: &Args, key: &str) -> Result<Option<String>, Error> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(Value::Number(n)) => Ok(Some(n.to_string())),
        Some(_) => Err(error!("argument \"{key}\" must be a number or a string")),
    }
}

fn str_arg(args: &Args, key: &str) -> Result<String, Error> {
    opt_str(args, key)?.ok_or_else(|| error!("missing required argument \"{key}\""))
}

fn path_arg(args: &Args, key: &str) -> Result<PathBuf, Error> {
    str_arg(args, key).map(PathBuf::from)
}

fn opt_path(args: &Args, key: &str) -> Result<Option<PathBuf>, Error> {
    Ok(opt_str(args, key)?.map(PathBuf::from))
}

fn bool_arg(args: &Args, key: &str) -> Result<bool, Error> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(error!("argument \"{key}\" must be a boolean")),
    }
}

fn strs_arg(args: &Args, key: &str) -> Result<Vec<String>, Error> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|i| {
                i.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| error!("argument \"{key}\" must be an array of strings"))
            })
            .collect(),
        Some(_) => Err(error!("argument \"{key}\" must be an array of strings")),
    }
}

fn max_arg(args: &Args) -> Result<usize, Error> {
    match args.get("max") {
        None | Some(Value::Null) => Ok(DEFAULT_MAX),
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| error!("argument \"max\" must be a non-negative integer")),
    }
}

/// The include folders of a call: the given ones, then the current directory like the CLI (only checked directly).
fn include_folders(args: &Args) -> Result<IncludeFolders, Error> {
    let folders: Vec<PathBuf> = strs_arg(args, "include")?
        .into_iter()
        .map(PathBuf::from)
        .collect();
    Ok(IncludeFolders::new(folders).with_direct(vec![PathBuf::from(".")]))
}

// ---- tools ----

/// Runs the named tool and returns its output.
fn call_tool(name: &str, args: &Args, warnings: &mut dyn WarningSink) -> Result<ToolOutput, Error> {
    if name == "model_render" {
        return model_render_call(args, warnings);
    }
    if name == "model_plan" {
        return model_plan_call(args, warnings);
    }
    if name == "model_check" {
        return model_check_call(args, warnings);
    }
    text_tool_call(name, args, warnings).map(ToolOutput::from)
}

/// Runs a tool that gives text only.
fn text_tool_call(
    name: &str,
    args: &Args,
    warnings: &mut dyn WarningSink,
) -> Result<String, Error> {
    match name {
        n if n.starts_with("api_") => api_tool_call(n, args, warnings),
        n if n.starts_with("model_") => model_tool_call(n, args, warnings),
        "pbo_inspect" => pbo_inspect(&path_arg(args, "path")?, bool_arg(args, "json")?),
        "pbo_cat" => pbo_cat(args),
        "pbo_unpack" => {
            let (pbo_path, target) = (path_arg(args, "pbo")?, path_arg(args, "target")?);
            let mut options = UnpackOptions::default();
            options.force = bool_arg(args, "force")?;
            options.use_prefix = bool_arg(args, "use_prefix")?;
            options.exclude = strs_arg(args, "exclude")?;
            options.only = strs_arg(args, "only")?;
            pbo::cmd_unpack(&mut open(&pbo_path)?, &target, &options, warnings)?;
            Ok(format!(
                "unpacked {} to {}",
                pbo_path.display(),
                target.display()
            ))
        }
        "extract" => {
            let (source, target) = (path_arg(args, "source")?, path_arg(args, "target")?);
            let mut options = ExtractOptions::default();
            options.force = bool_arg(args, "force")?;
            options.derapify = bool_arg(args, "derapify")?;
            options.exclude = strs_arg(args, "exclude")?;
            options.only = strs_arg(args, "only")?;
            let summary = extract::cmd_extract(&source, &target, &options, warnings)?;
            Ok(format!(
                "extracted {} files from {} PBOs to {}",
                summary.files(),
                summary.pbos(),
                target.display()
            ))
        }
        "pbo_pack" | "pbo_build" => pack(name == "pbo_build", args, warnings),
        "navmesh_probe" => {
            if matches!(args.get("server"), Some(Value::Array(_))) {
                return Err(error!("probe takes one server"));
            }
            let mut out = Vec::new();
            navmesh::cmd_navmesh_probe(
                opt_str(args, "server")?.as_deref(),
                opt_str(args, "tile")?.as_deref(),
                bool_arg(args, "json")?,
                &mut out,
            )
            .map_err(|e| error!("{}", navmesh::mcp_wording(&e.to_string())))?;
            Ok(String::from_utf8_lossy(&out).into_owned())
        }
        "navmesh_info" => {
            let mut out = Vec::new();
            navmesh::cmd_navmesh_info(
                &path_arg(args, "source")?,
                bool_arg(args, "tiles")?,
                bool_arg(args, "json")?,
                &mut out,
            )?;
            Ok(String::from_utf8_lossy(&out).into_owned())
        }
        "navmesh_generate" => navmesh_generate(args, warnings),
        _ => file_tool(name, args, warnings),
    }
}

/// The tools for configs, textures, keys, signatures and models.
fn file_tool(name: &str, args: &Args, warnings: &mut dyn WarningSink) -> Result<String, Error> {
    match name {
        "config_rapify" => {
            let source = path_arg(args, "source")?;
            let mut out = Vec::new();
            config::cmd_rapify(
                &mut open(&source)?,
                &mut out,
                Some(source),
                &include_folders(args)?,
                warnings,
            )?;
            write_target(&path_arg(args, "target")?, &out, bool_arg(args, "force")?)
        }
        "config_derapify" => {
            let mut out = Vec::new();
            let indent = opt_str(args, "indent")?;
            config::cmd_derapify(
                &mut open(&path_arg(args, "source")?)?,
                &mut out,
                indent.as_deref(),
            )?;
            text_or_target(args, &out)
        }
        "config_preprocess" => {
            let source = path_arg(args, "source")?;
            let mut out = Vec::new();
            config::cmd_preprocess(
                &mut open(&source)?,
                &mut out,
                Some(source),
                &include_folders(args)?,
                warnings,
            )?;
            text_or_target(args, &out)
        }
        "paa_to_image" => {
            let target = path_arg(args, "target")?;
            paa::cmd_paa2img(
                &path_arg(args, "source")?,
                &target,
                bool_arg(args, "force")?,
            )?;
            Ok(format!("wrote {}", target.display()))
        }
        "image_to_paa" => {
            let target = path_arg(args, "target")?;
            paa::cmd_img2paa(
                &path_arg(args, "source")?,
                &target,
                &opt_str(args, "type")?.unwrap_or_else(|| "dxt5".to_string()),
                bool_arg(args, "compress")?,
                bool_arg(args, "force")?,
            )?;
            Ok(format!("wrote {}", target.display()))
        }
        "key_generate" => {
            let key = path_arg(args, "name")?;
            sign::cmd_keygen(key.clone(), bool_arg(args, "force")?)?;
            Ok(format!(
                "generated {0}.biprivatekey and {0}.bikey",
                key.display()
            ))
        }
        "pbo_sign" => {
            let version = if bool_arg(args, "v2")? {
                BISignVersion::V2
            } else {
                BISignVersion::V3
            };
            sign::cmd_sign(
                path_arg(args, "private_key")?,
                path_arg(args, "pbo")?,
                opt_path(args, "signature")?,
                version,
                bool_arg(args, "force")?,
            )?;
            Ok("signed".to_string())
        }
        "pbo_verify" => {
            sign::cmd_verify(
                path_arg(args, "public_key")?,
                path_arg(args, "pbo")?,
                opt_path(args, "signature")?,
            )?;
            Ok("signature is valid".to_string())
        }
        "binarize" => {
            let target = path_arg(args, "target")?;
            binarize::cmd_binarize(
                path_arg(args, "source")?,
                &target,
                bool_arg(args, "force")?,
                warnings,
            )?;
            Ok(format!("wrote {}", target.display()))
        }
        _ => Err(error!("unknown tool \"{name}\"")),
    }
}

fn open(path: &Path) -> Result<File, Error> {
    File::open(path).map_err(|e| error!("Failed to open \"{}\": {e}", path.display()))
}

/// Writes `data` to `path` (not over an existing file unless `force`) and says so.
fn write_target(path: &Path, data: &[u8], force: bool) -> Result<String, Error> {
    let mut target = AtomicTarget::create(path, force)?;
    target
        .write_all(data)
        .prepend_error("Failed to write output:")?;
    target.commit()?;
    Ok(format!("wrote {} ({} bytes)", path.display(), data.len()))
}

/// With a `target` argument writes the data there, otherwise returns it as text.
fn text_or_target(args: &Args, data: &[u8]) -> Result<String, Error> {
    match opt_path(args, "target")? {
        Some(target) => write_target(&target, data, bool_arg(args, "force")?),
        None => Ok(String::from_utf8_lossy(data).into_owned()),
    }
}

fn api_context(args: &Args, refresh: bool) -> Result<ApiContext, Error> {
    Ok(ApiContext {
        branch: if bool_arg(args, "experimental")? {
            Branch::Experimental
        } else {
            Branch::Stable
        },
        dayz: opt_path(args, "dayz")?,
        mods: opt_str(args, "mods")?.unwrap_or_default(),
        refresh: refresh || bool_arg(args, "refresh")?,
    })
}

fn model_tool_call(
    name: &str,
    args: &Args,
    warnings: &mut dyn WarningSink,
) -> Result<String, Error> {
    // a diff, an edit and the JSON need no DayZ install
    if name == "model_diff" {
        return model_diff_call(args);
    }
    if name == "model_edit" {
        return model_edit_call(args);
    }
    if name == "model_export" {
        return model_export_call(args);
    }
    if name == "model_import" {
        return model_import_call(args);
    }
    let ctx = api_context(args, false)?;
    let output = model::Output {
        max: max_arg(args)?,
        json: bool_arg(args, "json")?,
        verbose: false,
        mcp: true,
    };
    let lines = if name == "model_info" {
        let (at, yaw, only) = (
            opt_str(args, "at")?,
            num_or_str_arg(args, "yaw")?,
            opt_str(args, "only")?,
        );
        let info_args = model::InfoArgs {
            at: at.as_deref(),
            yaw: yaw.as_deref(),
            only: only.as_deref(),
        };
        model::info(&ctx, &str_arg(args, "name")?, &info_args, output, warnings)?
    } else {
        let words = opt_str(args, "words")?.unwrap_or_default();
        let query = model::FindArgs {
            words: words.split_whitespace().map(str::to_string).collect(),
            regex: opt_str(args, "regex")?,
            min_size: opt_str(args, "min_size")?,
            max_size: opt_str(args, "max_size")?,
            source: opt_str(args, "source")?,
            all: bool_arg(args, "all")?,
        };
        model::search(&ctx, &query, output, warnings)?
    };
    Ok(lines.join("\n"))
}

/// `model_check`: the faults are the answer of the tool, so they are not a tool error. The call fails
/// only when its answer is incomplete: no model was checked, or a path that the caller named was not
/// checked.
fn model_check_call(args: &Args, warnings: &mut dyn WarningSink) -> Result<ToolOutput, Error> {
    if matches!(args.get("paths"), None | Some(Value::Null)) {
        return Err(error!("missing required argument \"paths\""));
    }
    let paths: Vec<PathBuf> = strs_arg(args, "paths")?
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let json = bool_arg(args, "json")?;
    let options = model_check::CheckArgs {
        json,
        notes: bool_arg(args, "notes")?,
        require_lods: strs_arg(args, "require_lods")?,
        profile: opt_str(args, "profile")?,
        config: opt_str(args, "config")?.map(PathBuf::from),
    };
    // the check names the argument of the command, so a wrong name is a usage error of the tool here
    model_check::parse_lods(&options.require_lods, "require_lods")?;
    let profile = model_check::parse_profile(options.profile.as_deref(), "profile")?;
    // the config gives the slots of the wheels of a vehicle, so it needs the profile of a vehicle
    if options.config.is_some() && profile.is_none() {
        return Err(error!("config needs profile vehicle"));
    }
    let report = model_check::cmd_check(&paths, &options, warnings)?;
    let mut text = report.text;
    if let Some(why) = report.failed.filter(|_| !json) {
        text.push('\n');
        text.push_str(&why);
    }
    Ok(ToolOutput {
        text,
        image: None,
        is_error: report.incomplete,
    })
}

/// `model_diff`: the differences are the answer of the tool, so they are not a tool error.
fn model_diff_call(args: &Args) -> Result<String, Error> {
    let a = path_arg(args, "a")?;
    let b = path_arg(args, "b")?;
    let value = num_or_str_arg(args, "tolerance")?;
    let tolerance = model_diff::parse_tolerance(value.as_deref(), "tolerance")?;
    Ok(model_diff::cmd_diff(&a, &b, tolerance, bool_arg(args, "json")?)?.text)
}

fn model_edit_call(args: &Args) -> Result<String, Error> {
    let source = path_arg(args, "source")?;
    let target = path_arg(args, "target")?;
    let edits = model_edit::Edits {
        from_blender: bool_arg(args, "from_blender")?,
        remove_proxies: strs_arg(args, "remove_proxies")?,
        scale: num_or_str_arg(args, "scale")?,
        rotations: strs_arg(args, "rotate")?,
        moved: opt_str(args, "move")?,
        only_lods: strs_arg(args, "only_lods")?,
        only_selection: opt_str(args, "only_selection")?,
        weighted: bool_arg(args, "weighted")?,
        double_sided: bool_arg(args, "double_sided")?,
        triangulate: bool_arg(args, "triangulate")?,
        properties: strs_arg(args, "properties")?,
        remove_properties: strs_arg(args, "remove_properties")?,
        property_lod: opt_str(args, "property_lod")?,
        add_boxes: strs_arg(args, "add_boxes")?,
        box_material: opt_str(args, "box_material")?,
        copy_lods: strs_arg(args, "copy_lods")?,
        material: opt_str(args, "material")?,
        mass: num_or_str_arg(args, "mass")?,
        memory_points: strs_arg(args, "memory_points")?,
        move_proxies: strs_arg(args, "move_proxies")?,
        turn_proxies: strs_arg(args, "turn_proxies")?,
        add_proxies: strs_arg(args, "add_proxies")?,
    };
    let lines = model_edit::cmd_edit(&source, &target, bool_arg(args, "force")?, &edits)?;
    Ok(lines.join("\n"))
}

fn model_export_call(args: &Args) -> Result<String, Error> {
    let source = path_arg(args, "source")?;
    let target = opt_path(args, "target")?;
    let force = bool_arg(args, "force")?;
    let export = model_json::ExportArgs {
        lods: strs_arg(args, "lods")?,
        no_proxies: bool_arg(args, "no_proxies")?,
    };
    let shown = printable(&source.display().to_string());
    let Some(text) = model_json::cmd_export(&source, target.as_deref(), force, &export)? else {
        let target = target.unwrap_or_default();
        return Ok(format!(
            "exported {shown} to {}",
            printable(&target.display().to_string())
        ));
    };
    // a cut JSON text is of no use
    if text.len() > MAX_OUTPUT {
        return Err(error!(
            "the JSON of {shown} has more than {MAX_OUTPUT} bytes; give a target, or select LODs \
             with lods"
        ));
    }
    Ok(text)
}

fn model_import_call(args: &Args) -> Result<String, Error> {
    let source = path_arg(args, "source")?;
    let target = path_arg(args, "target")?;
    model_json::cmd_import(&source, &target, bool_arg(args, "force")?)?;
    Ok(format!(
        "imported {} to {}",
        printable(&source.display().to_string()),
        printable(&target.display().to_string())
    ))
}

fn model_render_call(args: &Args, warnings: &mut dyn WarningSink) -> Result<ToolOutput, Error> {
    let ctx = api_context(args, false)?;
    let name = str_arg(args, "name")?;
    let number = |name: &str| match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => Ok(Some(number.to_string())),
        Some(_) => opt_str(args, name),
    };
    let (turn, size) = (number("turn")?, number("size")?);
    let path = opt_path(args, "target")?;
    // the target is checked first, and a failure leaves the old file whole
    let target = match &path {
        Some(path) => Some(AtomicTarget::create(path, bool_arg(args, "force")?)?),
        None => None,
    };
    let picture = model::render(
        &ctx,
        &name,
        model::PictureArgs {
            view: opt_str(args, "view")?.as_deref(),
            turn: turn.as_deref(),
            background: opt_str(args, "background")?.as_deref(),
            size: size.as_deref(),
        },
        false,
        warnings,
    )?;
    let pixels = picture.side;
    let shown = |path: &Path| printable(&path.display().to_string());
    let what = match (target, path) {
        (Some(mut target), Some(path)) => {
            target
                .write_all(&picture.png)
                .prepend_error("Failed to write output:")?;
            target.commit()?;
            format!("wrote {}", shown(&path))
        }
        _ => picture.cached.as_deref().map_or_else(
            || "the picture is not stored".to_string(),
            |cached| format!("picture {}", shown(cached)),
        ),
    };
    let mut text = format!("{what} ({pixels} x {pixels} px)");
    for line in picture.notes() {
        text.push('\n');
        text.push_str(&line);
    }
    Ok(ToolOutput {
        text,
        image: Some(picture.png),
        is_error: false,
    })
}

fn model_plan_call(args: &Args, warnings: &mut dyn WarningSink) -> Result<ToolOutput, Error> {
    let ctx = api_context(args, false)?;
    let name = str_arg(args, "name")?;
    let path = opt_path(args, "target")?;
    let (cut, size) = (num_or_str_arg(args, "cut")?, num_or_str_arg(args, "size")?);
    let background = opt_str(args, "background")?;
    let request = model_plan::Request::new(
        path.as_deref(),
        model_plan::PlanArgs {
            cut: cut.as_deref(),
            size: size.as_deref(),
            background: background.as_deref(),
        },
    )?;
    let drawn = model_plan::plan(&ctx, &name, &request, false, warnings)?;
    let pixels = format!("({side} x {side} px)", side = drawn.side());
    // one file for each storey with `cut: "all"`, and the target itself for one plan
    let paths: Vec<PathBuf> = match (&path, drawn.storeys()) {
        (Some(path), storeys) => (0..storeys).map(|at| drawn.path(path, at)).collect(),
        (None, _) => Vec::new(),
    };
    // the targets are checked before any of them is written, so that a failure leaves the old files whole
    let mut files = Vec::with_capacity(paths.len());
    if !paths.is_empty() {
        for (at, path) in paths.iter().enumerate() {
            let mut file = AtomicTarget::create(path, bool_arg(args, "force")?)?;
            file.write_all(&drawn.file(at)?)
                .prepend_error("Failed to write output:")?;
            files.push((file, path, at));
        }
    }
    let wrote = |paths: &[PathBuf]| -> String {
        paths
            .iter()
            .enumerate()
            .map(|(at, path)| {
                let storey = match drawn.cut(at) {
                    Some(cut) if paths.len() > 1 => {
                        format!(" (storey {}, cut {cut:.2} m)", at.saturating_add(1))
                    }
                    _ => String::new(),
                };
                format!("wrote {}{storey}", printable(&path.display().to_string()))
            })
            .collect::<Vec<String>>()
            .join("\n")
    };
    let (mut text, image) = if drawn.is_svg() {
        // the SVG does not need the picture, so it is written first
        for (file, _, _) in files {
            file.commit()?;
        }
        let wrote = if paths.is_empty() {
            String::new()
        } else {
            wrote(&paths)
        };
        match drawn.png(0) {
            Ok(picture) => (wrote, Some(picture)),
            Err(why) => (format!("{wrote}\nNo picture: {why}"), None),
        }
    } else {
        let picture = drawn.png(0)?;
        for (file, _, _) in files {
            file.commit()?;
        }
        let text = if paths.is_empty() {
            format!("plan of {} {pixels}", printable(&drawn.model))
        } else {
            format!("{} {pixels}", wrote(&paths))
        };
        (text, Some(picture))
    };
    for line in drawn.notes() {
        text.push('\n');
        text.push_str(&line);
    }
    Ok(ToolOutput {
        text,
        image,
        is_error: false,
    })
}

fn api_tool_call(name: &str, args: &Args, warnings: &mut dyn WarningSink) -> Result<String, Error> {
    if name == "api_mods" {
        return api::mods_text(
            &api_context(args, false)?,
            bool_arg(args, "json")?,
            warnings,
        );
    }
    if name == "api_update" {
        return Ok(api::update_lines(&api_context(args, true)?, warnings)?.join("\n"));
    }
    let ctx = api_context(args, false)?;
    let json = bool_arg(args, "json")?;
    if name == "api_grep" {
        return Ok(api::grep_lines(
            &ctx,
            &str_arg(args, "regex")?,
            bool_arg(args, "ignore_case")?,
            max_arg(args)?,
            json,
            warnings,
        )?
        .join("\n"));
    }
    let query = match name {
        "api_class" => Query::Class {
            name: str_arg(args, "name")?,
            inherited: bool_arg(args, "inherited")?,
            mods_only: bool_arg(args, "mods_only")?,
        },
        "api_find" => Query::Find {
            regex: str_arg(args, "regex")?,
            class: opt_str(args, "class")?,
        },
        "api_subclasses" => Query::Sub {
            name: str_arg(args, "name")?,
            all: bool_arg(args, "all")?,
        },
        "api_enum" => Query::Enum {
            name: str_arg(args, "name")?,
        },
        "api_chain" => Query::Chain {
            name: str_arg(args, "name")?,
        },
        "api_source" => {
            let name = str_arg(args, "name")?;
            let context = match args.get("context") {
                None | Some(Value::Null) => None,
                Some(v) => Some(
                    v.as_u64()
                        .ok_or_else(|| {
                            error!("argument \"context\" must be a non-negative integer")
                        })?
                        .to_string(),
                ),
            };
            let cat = bool_arg(args, "cat")?;
            let lines = opt_str(args, "lines")?;
            let target = opt_path(args, "target")?;
            if target.is_some() && (context.is_some() || lines.is_some()) {
                // the CLI's `api src` has no target at all; here it only belongs to cat
                return Err(error!("target cannot be combined with context or lines"));
            }
            if target.is_some() && !cat {
                return Err(error!("target is only used with cat"));
            }
            if let Some(range) = api::SrcRange::parse(cat, context.as_deref(), lines.as_deref())? {
                return api::src_range(&ctx, &name, range, json, warnings);
            }
            if cat {
                let text = api::src_cat(&ctx, &name, json, warnings)?;
                return match target {
                    Some(target) => {
                        write_target(&target, text.as_bytes(), bool_arg(args, "force")?)
                    }
                    None => Ok(text),
                };
            }
            Query::Src { name }
        }
        "api_defines" => Query::Defines {
            regex: opt_str(args, "regex")?,
        },
        "api_config" => {
            return Ok(api::config_answer(
                &ctx,
                &str_arg(args, "path")?,
                max_arg(args)?,
                json,
                false,
                warnings,
            )?
            .join("\n"));
        }
        _ => return Err(error!("unknown tool \"{name}\"")),
    };
    Ok(api::answer(&ctx, &query, max_arg(args)?, json, false, warnings)?.join("\n"))
}

fn pbo_inspect(path: &Path, json: bool) -> Result<String, Error> {
    let mut file = open(path)?;
    let mut out = Vec::new();
    if model_magic(&mut file)?.is_some() {
        if json {
            return Err(error!("--json is only supported for PBOs."));
        }
        p3d::cmd_inspect(&mut file, &mut out)?;
    } else if json {
        pbo::cmd_inspect_json(&mut file, &mut out)?;
    } else {
        pbo::cmd_inspect(&mut file, &mut out)?;
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn pbo_cat(args: &Args) -> Result<String, Error> {
    let mut out = Vec::new();
    pbo::cmd_cat(
        &mut open(&path_arg(args, "pbo")?)?,
        &mut out,
        &str_arg(args, "file")?,
    )?;
    if let Some(target) = opt_path(args, "target")? {
        return write_target(&target, &out, bool_arg(args, "force")?);
    }
    String::from_utf8(out).map_err(|e| {
        error!(
            "the entry is not UTF-8 text ({} bytes); pass target to write it to a file",
            e.as_bytes().len()
        )
    })
}

/// A count argument: a non-negative integer, or its decimal text; handed on as the text the CLI option takes.
fn count_arg(args: &Args, key: &str) -> Result<Option<String>, Error> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(Value::Number(n)) if n.is_u64() => Ok(Some(n.to_string())),
        Some(_) => Err(error!("argument \"{key}\" must be a non-negative integer")),
    }
}

/// `navmesh_generate`: like the CLI command, without progress output (stdout is the protocol channel). A partial
/// run is an error that carries the summary, the saved path and the command that continues it.
fn navmesh_generate(args: &Args, warnings: &mut dyn WarningSink) -> Result<String, Error> {
    let target = path_arg(args, "target")?;
    let force = bool_arg(args, "force")?;
    if !force && target.exists() {
        return Err(error!(
            "Target file \"{}\" already exists. Pass force to overwrite.",
            target.display()
        ));
    }
    let generate_args = GenerateArgs {
        force,
        servers: strs_arg(args, "server")?,
        capture: opt_str(args, "capture")?,
        record: opt_str(args, "record")?,
        range: opt_str(args, "range")?,
        base: opt_str(args, "base")?,
        skip_existing: bool_arg(args, "skip_existing")?,
        checkpoint: count_arg(args, "checkpoint")?,
        threads: count_arg(args, "threads")?,
        connections: count_arg(args, "connections")?,
        sea_level: num_or_str_arg(args, "sea_level")?,
        doors: opt_str(args, "doors")?,
        no_links: bool_arg(args, "no_links")?,
        no_island_filter: bool_arg(args, "no_island_filter")?,
        seed: opt_str(args, "seed")?,
    };
    let mut out = Vec::new();
    let result =
        navmesh::run_generate(&generate_args, &target, &mut out, warnings, &mut NoProgress);
    let summary = String::from_utf8_lossy(&out).into_owned();
    match result {
        Ok(()) => Ok(summary),
        Err(e) if summary.is_empty() => Err(error!("{}", navmesh::mcp_wording(&e.to_string()))),
        Err(e) => {
            let text = mcp_continue_line(&summary, &generate_args, &target);
            Err(error!(
                "{text}failed: {}",
                navmesh::mcp_wording(&e.to_string())
            ))
        }
    }
}

/// A partial run's summary with the CLI's `to continue: dayzmake ...` line replaced by the arguments of the
/// `navmesh_generate` call that continues it.
fn mcp_continue_line(summary: &str, args: &GenerateArgs, target: &Path) -> String {
    // the line is the last one of the summary, and a path in it can have line breaks
    let Some((head, _)) = summary.split_once("\nto continue: ") else {
        return summary.to_string();
    };
    // the run can have saved the mesh next to the target
    let saved = head
        .split_once("\nwrote ")
        .map(|(_, path)| path)
        .or_else(|| head.strip_prefix("wrote "))
        .filter(|path| *path != target.display().to_string())
        .map_or(target, Path::new);
    format!("{head}\n{}\n", navmesh::resume_args(args, saved))
}

/// `pbo_pack` and `pbo_build`: like the CLI commands, including signing with `key`.
fn pack(build: bool, args: &Args, warnings: &mut dyn WarningSink) -> Result<String, Error> {
    let source = path_arg(args, "source")?;
    let target = path_arg(args, "target")?;
    let force = bool_arg(args, "force")?;
    let headerext = strs_arg(args, "headerext")?;
    let exclude = strs_arg(args, "exclude")?;
    let key = opt_path(args, "key")?;
    if build {
        // Only the build can binarize; the binarizer (and its sandbox) lives for this call only.
        let mut binarizer = crate::run::platform_binarizer(bool_arg(args, "proton_binarize")?)?;
        let mut file = AtomicTarget::create(&target, force)?;
        let own = file.own_paths();
        let result = pbo::cmd_build(
            &source,
            &mut file,
            &headerext,
            &exclude,
            &include_folders(args)?,
            &own,
            false, // MCP never writes a PBO to stdout
            bool_arg(args, "check_models")?,
            binarizer.as_mut(),
            warnings,
        );
        // the build error wins over a cleanup error
        let closed = binarizer.map_or(Ok(()), |b| b.close(warnings));
        result?;
        closed?;
        file.commit()?;
    } else {
        let mut file = AtomicTarget::create(&target, force)?;
        let own = file.own_paths();
        pbo::cmd_pack(
            &source, &mut file, &headerext, &exclude, &own, false, warnings,
        )?;
        file.commit()?;
    }
    if let Some(key) = key {
        sign::cmd_sign(key, target.clone(), None, BISignVersion::V3, force)?;
        return Ok(format!("wrote and signed {}", target.display()));
    }
    Ok(format!("wrote {}", target.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn long_lines_are_skipped_up_to_their_newline() {
        let mut input = Cursor::new(b"0123456789\nabc\nlast".to_vec());
        assert!(matches!(read_line(&mut input, 5), Ok(Line::TooLong)));
        assert!(matches!(read_line(&mut input, 5), Ok(Line::Text(t)) if t == b"abc"));
        assert!(matches!(read_line(&mut input, 5), Ok(Line::Text(t)) if t == b"last"));
        assert!(matches!(read_line(&mut input, 5), Ok(Line::Eof)));
    }

    #[test]
    fn a_line_of_exactly_the_cap_is_accepted() {
        let mut input = Cursor::new(b"12345\n".to_vec());
        assert!(matches!(read_line(&mut input, 5), Ok(Line::Text(t)) if t == b"12345"));
    }

    #[test]
    fn truncation_keeps_characters_whole() {
        let text = "é".repeat(MAX_OUTPUT);
        let cut = window(&text, 0, MAX_OUTPUT);
        assert!(
            cut.contains(
                "[truncated: showing bytes 0-200000 of 400000; call again with offset=200000]"
            ),
            "{}",
            &cut[cut.len() - 90..]
        );
        // an odd length cuts back to a boundary and the next offset follows from it
        let cut = window(&text, 0, 5);
        assert!(
            cut.starts_with("éé\n") && cut.contains("offset=4]"),
            "{cut}"
        );
    }

    #[test]
    fn chunks_reassemble_the_text() {
        let text = "aé\n".repeat(1000);
        let mut out = String::new();
        let mut offset = 0;
        while offset < text.len() {
            let w = window(&text, offset, 777);
            let (body, note) = w.rsplit_once('\n').expect("a note line");
            out.push_str(body);
            offset = note
                .split("offset=")
                .nth(1)
                .and_then(|n| n.trim_end_matches(']').parse().ok())
                .unwrap_or(text.len());
        }
        assert_eq!(out, text);
    }

    #[test]
    fn the_cli_continue_line_becomes_mcp_arguments() {
        let args = GenerateArgs {
            capture: Some("w.dzgeo".into()),
            ..GenerateArgs::default()
        };
        let text = mcp_continue_line(
            "stopped: built 1 tiles\nwrote o.nm\nto continue: dayzmake navmesh generate -f o.nm\n",
            &args,
            Path::new("o.nm"),
        );
        assert_eq!(
            text,
            "stopped: built 1 tiles\nwrote o.nm\nto continue with navmesh_generate: target=o.nm, base=o.nm, skip_existing=true, force=true, capture=w.dzgeo\n"
        );
    }

    #[test]
    fn warnings_come_before_the_cut() {
        let warnings = vec!["w1 [x]".to_string()];
        let out = with_warnings(&window(&"a".repeat(500), 0, 10), &warnings);
        assert!(out.starts_with("warnings:\nw1 [x]\n\n"), "{out}");
        assert!(out.contains("[truncated:"), "{out}");
    }

    #[test]
    fn the_continue_call_names_the_file_that_has_the_mesh() {
        // the target was taken during the run, so the run saved the mesh next to it (#194)
        let text = mcp_continue_line(
            "wrote o.kept.nm\nto continue: dayzmake navmesh generate o.kept.nm\n",
            &GenerateArgs::default(),
            Path::new("o.nm"),
        );
        assert!(
            text.contains("target=o.kept.nm, base=o.kept.nm, "),
            "{text}"
        );
        // a path can have line breaks
        let text = mcp_continue_line(
            "stopped: x\nwrote a\nb.kept.nm\nto continue: dayzmake navmesh generate 'a\nb.kept.nm'\n",
            &GenerateArgs::default(),
            Path::new("a\nb.nm"),
        );
        assert_eq!(
            text,
            format!(
                "stopped: x\nwrote a\nb.kept.nm\n{}\n",
                navmesh::resume_args(&GenerateArgs::default(), Path::new("a\nb.kept.nm"))
            )
        );
    }
}
