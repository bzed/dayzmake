//! The stdio MCP server: spawns `dayzmake mcp` and talks JSON-RPC over its pipes.
#![expect(clippy::expect_used, reason = "a failing expect is a failing test")]
#![expect(clippy::indexing_slicing, reason = "a failing index is a failing test")]
#[path = "../crates/dayzmake-core/tests/support/collision_lods.rs"]
mod collision_lods;
#[cfg(test)]
#[path = "../crates/dayzmake-core/tests/support/house.rs"]
mod house;
#[path = "../crates/dayzmake-core/tests/support/house_mlod.rs"]
mod house_mlod;
#[path = "../crates/dayzmake-core/tests/support/odol_builder.rs"]
mod odol_builder;
#[path = "../crates/dayzmake-core/tests/support/mod.rs"]
mod support;

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use dayzmake_core::p3d::{Face, LOD, LodKind, P3D, Point, Tagg, Vertex};
use dayzmake_core::pbo::{PBO, PackOptions};
use dayzmake_core::warning::Warnings;
use serde_json::{Value, json};

struct Run {
    stdout: String,
    stderr: String,
    replies: Vec<Value>,
}

/// Runs the server, feeds it `input`, closes stdin and collects everything it printed.
fn run_raw(input: Vec<u8>, env: &[(&str, &Path)], cwd: &Path) -> Run {
    run_with(&[], input, env, cwd)
}

/// Like `run_raw`, with extra arguments after `mcp`.
fn run_with(extra: &[&str], input: Vec<u8>, env: &[(&str, &Path)], cwd: &Path) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dayzmake"));
    cmd.arg("mcp")
        .args(extra)
        .current_dir(cwd)
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("spawn");
    let mut stdin = child.stdin.take().expect("stdin");
    let writer = std::thread::spawn(move || {
        // the server may exit early; a broken pipe is fine
        let _ = stdin.write_all(&input);
    });
    let mut stdout = String::new();
    child
        .stdout
        .take()
        .expect("stdout")
        .read_to_string(&mut stdout)
        .expect("read");
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .expect("stderr")
        .read_to_string(&mut stderr)
        .expect("read");
    writer.join().expect("writer");
    assert!(child.wait().expect("wait").success(), "{stderr}");
    let replies = stdout
        .lines()
        .map(|l| serde_json::from_str(l).expect("a JSON line"))
        .collect();
    Run {
        stdout,
        stderr,
        replies,
    }
}

fn lines(reqs: &[Value]) -> Vec<u8> {
    let mut out = Vec::new();
    for r in reqs {
        out.extend_from_slice(r.to_string().as_bytes());
        out.push(b'\n');
    }
    out
}

fn run(reqs: &[Value], cwd: &Path) -> Run {
    run_raw(lines(reqs), &[], cwd)
}

fn call(id: u32, name: &str, args: &Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}})
}

fn text(reply: &Value) -> &str {
    reply["result"]["content"][0]["text"]
        .as_str()
        .expect("text content")
}

fn is_error(reply: &Value) -> bool {
    reply["result"]["isError"].as_bool().expect("isError")
}

/// A PBO with the given entries (name, bytes), built through the library.
fn make_pbo(entries: &[(&str, &[u8])]) -> Vec<u8> {
    support::raw_pbo(entries, &[])
}

fn s(p: &Path) -> &str {
    p.to_str().expect("utf-8 path")
}

#[test]
fn mcp_initialize_and_list_tools() {
    let tmp = tempfile::tempdir().expect("tmp");
    let r = run(
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}),
            json!({"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}),
        ],
        tmp.path(),
    );
    assert_eq!(r.replies[0]["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(r.replies[0]["result"]["serverInfo"]["name"], "dayzmake");
    assert_eq!(r.replies[0]["result"]["capabilities"], json!({"tools":{}}));
    assert_eq!(r.replies[1]["result"]["protocolVersion"], "2025-06-18");
    let tools = r.replies[2]["result"]["tools"].as_array().expect("tools");
    let names: Vec<&str> = tools
        .iter()
        .map(|t| t["name"].as_str().expect("name"))
        .collect();
    for want in [
        "api_class",
        "api_find",
        "api_subclasses",
        "api_enum",
        "api_chain",
        "api_config",
        "api_source",
        "api_defines",
        "api_update",
        "api_mods",
        "pbo_inspect",
        "pbo_cat",
        "pbo_unpack",
        "pbo_pack",
        "pbo_build",
        "config_rapify",
        "config_derapify",
        "config_preprocess",
        "paa_to_image",
        "image_to_paa",
        "key_generate",
        "pbo_sign",
        "pbo_verify",
        "binarize",
        "extract",
        "navmesh_probe",
        "navmesh_generate",
        "navmesh_info",
        "model_info",
        "model_find",
        "model_render",
        "model_plan",
        "model_check",
        "model_diff",
        "model_edit",
        "model_export",
        "model_import",
    ] {
        assert!(names.contains(&want), "{want} missing from {names:?}");
    }
    assert_eq!(names.len(), 38);
    for t in tools {
        assert_eq!(t["inputSchema"]["type"], "object", "{t}");
        assert!(t["description"].is_string());
    }
    let class = tools
        .iter()
        .find(|t| t["name"] == "api_class")
        .expect("api_class");
    assert_eq!(class["inputSchema"]["required"], json!(["name"]));
}

#[test]
fn mcp_stdout_is_pure_jsonrpc() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("a.pbo"), make_pbo(&[("x.txt", b"hi")])).expect("write");
    fs::write(
        tmp.path().join("bad.pbo"),
        make_pbo(&[("..\\evil.txt", b"x"), ("ok.txt", b"y")]),
    )
    .expect("write");
    let r = run(
        &[
            call(1, "pbo_inspect", &json!({"path":"a.pbo"})),
            call(2, "pbo_unpack", &json!({"pbo":"bad.pbo","target":"out"})),
        ],
        tmp.path(),
    );
    assert_eq!(r.stdout.lines().count(), 2, "{}", r.stdout);
    for reply in &r.replies {
        assert_eq!(reply["jsonrpc"], "2.0");
    }
    assert!(!is_error(&r.replies[0]));
    assert!(text(&r.replies[0]).contains("x.txt"));
    assert!(!is_error(&r.replies[1]), "{}", text(&r.replies[1]));
    assert!(
        text(&r.replies[1]).contains("warnings:"),
        "{}",
        text(&r.replies[1])
    );
    assert!(
        text(&r.replies[1]).contains("unsafe-path"),
        "{}",
        text(&r.replies[1])
    );
    assert!(
        !r.stderr.contains("unsafe-path"),
        "warning leaked: {}",
        r.stderr
    );
}

#[test]
fn mcp_pbo_inspect_lists_an_odol_v56_model() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(
        tmp.path().join("m.p3d"),
        odol_builder::build(odol_builder::Knobs::default()),
    )
    .expect("write");
    let r = run(
        &[call(1, "pbo_inspect", &json!({"path":"m.p3d"}))],
        tmp.path(),
    );
    assert!(!is_error(&r.replies[0]), "{}", text(&r.replies[0]));
    let t = text(&r.replies[0]);
    assert!(
        t.contains("Version: 56") && t.contains("\\dz\\tex_a_co.paa"),
        "{t}"
    );
    assert!(t.contains("- LOD 0: class = house"), "{t}");
}

#[test]
fn mcp_unknown_method_is_32601() {
    let tmp = tempfile::tempdir().expect("tmp");
    let r = run(
        &[json!({"jsonrpc":"2.0","id":"a","method":"nope/nothing"})],
        tmp.path(),
    );
    assert_eq!(r.replies[0]["error"]["code"], -32601);
    assert_eq!(r.replies[0]["id"], "a");
}

/// Blank and whitespace-only lines are skipped: no reply, no parse error.
#[test]
fn mcp_blank_lines_get_no_reply() {
    let tmp = tempfile::tempdir().expect("tmp");
    let mut input = b"\n   \t\n".to_vec();
    input.extend(lines(&[json!({"jsonrpc":"2.0","id":7,"method":"ping"})]));
    let r = run_raw(input, &[], tmp.path());
    assert_eq!(r.replies.len(), 1, "{}", r.stdout);
    assert_eq!(r.replies[0]["id"], 7);
}

/// `arguments` may be missing or `null`: the tool then reports its own missing argument.
#[test]
fn mcp_missing_or_null_arguments_are_a_tool_error() {
    let tmp = tempfile::tempdir().expect("tmp");
    let missing =
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"pbo_inspect"}});
    let r = run(&[missing, call(2, "pbo_inspect", &Value::Null)], tmp.path());
    assert_eq!(r.replies.len(), 2);
    for reply in &r.replies {
        assert!(reply["error"].is_null(), "{reply}");
        assert!(is_error(reply), "{reply}");
        assert!(
            text(reply).contains("missing required argument \"path\""),
            "{reply}"
        );
    }
}

#[test]
fn mcp_parse_error_is_32700() {
    let tmp = tempfile::tempdir().expect("tmp");
    let mut input = b"{not json\n".to_vec();
    input.extend(lines(&[json!({"jsonrpc":"2.0","id":5,"method":"ping"})]));
    let r = run_raw(input, &[], tmp.path());
    assert_eq!(r.replies[0]["error"]["code"], -32700);
    assert!(r.replies[0]["id"].is_null());
    assert_eq!(r.replies[1]["id"], 5);
    assert_eq!(r.replies[1]["result"], json!({}));
}

#[test]
fn mcp_invalid_request_is_32600() {
    let tmp = tempfile::tempdir().expect("tmp");
    let mut input = b"[1,2]\n42\n{\"jsonrpc\":\"2.0\",\"id\":1}\n".to_vec();
    input.extend(lines(&[json!({"jsonrpc":"2.0","id":5,"method":"ping"})]));
    let r = run_raw(input, &[], tmp.path());
    assert_eq!(r.replies.len(), 4, "{}", r.stdout);
    for reply in &r.replies[..3] {
        assert_eq!(reply["error"]["code"], -32600, "{reply}");
    }
    assert_eq!(r.replies[3]["id"], 5);
}

#[test]
fn mcp_overlong_line_is_rejected_and_skipped() {
    let tmp = tempfile::tempdir().expect("tmp");
    let mut input = vec![b'x'; 16 * 1024 * 1024 + 10];
    input.push(b'\n');
    input.extend(lines(&[json!({"jsonrpc":"2.0","id":9,"method":"ping"})]));
    let r = run_raw(input, &[], tmp.path());
    assert_eq!(r.replies.len(), 2, "{}", r.stdout.len());
    let code = r.replies[0]["error"]["code"].as_i64().expect("code");
    assert!(code == -32700 || code == -32600, "{code}");
    assert!(r.replies[0]["id"].is_null());
    assert_eq!(r.replies[1]["id"], 9);
}

#[test]
fn mcp_notification_gets_no_reply() {
    let tmp = tempfile::tempdir().expect("tmp");
    let r = run(
        &[
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","method":"nope"}),
            json!({"jsonrpc":"2.0","id":7,"method":"ping"}),
        ],
        tmp.path(),
    );
    assert_eq!(r.replies.len(), 1, "{}", r.stdout);
    assert_eq!(r.replies[0]["id"], 7);
}

#[test]
fn mcp_tool_error_is_result() {
    let tmp = tempfile::tempdir().expect("tmp");
    let r = run(
        &[
            call(1, "pbo_inspect", &json!({"path":"missing.pbo"})),
            call(2, "pbo_inspect", &json!({})),
            call(3, "pbo_inspect", &json!({"path": 5})),
            call(4, "no_such_tool", &json!({})),
            json!({"jsonrpc":"2.0","id":5,"method":"ping"}),
        ],
        tmp.path(),
    );
    assert!(is_error(&r.replies[0]));
    assert!(
        text(&r.replies[0]).contains("missing.pbo"),
        "{}",
        text(&r.replies[0])
    );
    assert!(is_error(&r.replies[1]));
    assert!(text(&r.replies[1]).contains("path"));
    assert!(is_error(&r.replies[2]));
    assert_eq!(r.replies[3]["error"]["code"], -32602);
    assert_eq!(r.replies[4]["result"], json!({}));
}

struct FakeSteam {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    cache: PathBuf,
    home: PathBuf,
}

fn fake_steam() -> FakeSteam {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = tmp.path().join("steam");
    let cache = tmp.path().join("cache");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("home");
    fs::create_dir_all(root.join("steamapps/common/DayZ/dta")).expect("dirs");
    fs::write(
        root.join("steamapps/appmanifest_221100.acf"),
        "\"AppState\"\n{\n\t\"installdir\"\t\t\"DayZ\"\n\t\"buildid\"\t\t\"111\"\n}\n",
    )
    .expect("manifest");
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/api/vanilla/scripts");
    let pbo = PBO::from_directory(&scripts, &PackOptions::pack(), None, &mut Warnings::new())
        .expect("pbo");
    pbo.write(
        &mut fs::File::create(root.join("steamapps/common/DayZ/dta/scripts.pbo")).expect("create"),
    )
    .expect("write");
    FakeSteam {
        _tmp: tmp,
        root,
        cache,
        home,
    }
}

#[test]
fn mcp_api_source_context_and_lines() {
    let w = fake_steam();
    let r = run_raw(
        lines(&[
            call(1, "api_source", &json!({"name":"Base","context":1})),
            call(2, "api_source", &json!({"name":"Base","lines":"3-4"})),
            call(
                3,
                "api_source",
                &json!({"name":"Base","lines":"3-4","json":true}),
            ),
            call(
                4,
                "api_source",
                &json!({"name":"Base","context":1,"lines":"3-4"}),
            ),
        ]),
        &[
            ("STEAM_ROOT", &w.root),
            ("DAYZMAKE_CACHE", &w.cache),
            ("HOME", &w.home),
        ],
        &w.home,
    );
    assert!(!is_error(&r.replies[0]), "{}", text(&r.replies[0]));
    assert!(
        text(&r.replies[0]).contains("\n3| class Base\n"),
        "{}",
        text(&r.replies[0])
    );
    assert!(text(&r.replies[1]).contains("\n3| class Base\n4| {\n"));
    let j: Value = serde_json::from_str(text(&r.replies[2])).expect("json text");
    assert_eq!(j["files"][0]["lines"][1]["text"], "{", "{j}");
    assert!(is_error(&r.replies[3]));
}

#[test]
fn mcp_api_source_target_without_cat_is_an_error() {
    let w = fake_steam();
    let t = w.home.join("out.txt");
    let r = run_raw(
        lines(&[call(1, "api_source", &json!({"name":"Base","target":t}))]),
        &[
            ("STEAM_ROOT", &w.root),
            ("DAYZMAKE_CACHE", &w.cache),
            ("HOME", &w.home),
        ],
        &w.home,
    );
    assert!(is_error(&r.replies[0]), "{}", text(&r.replies[0]));
    assert!(
        text(&r.replies[0]).contains("target is only used with cat"),
        "{}",
        text(&r.replies[0])
    );
    assert!(!t.exists());
}

#[test]
fn mcp_api_source_target_with_a_range_is_an_error() {
    let w = fake_steam();
    let t = w.home.join("out.txt");
    let r = run_raw(
        lines(&[
            call(
                1,
                "api_source",
                &json!({"name":"Base","context":1,"target":t}),
            ),
            call(
                2,
                "api_source",
                &json!({"name":"Base","lines":"3-4","target":t}),
            ),
        ]),
        &[
            ("STEAM_ROOT", &w.root),
            ("DAYZMAKE_CACHE", &w.cache),
            ("HOME", &w.home),
        ],
        &w.home,
    );
    for reply in &r.replies {
        assert!(is_error(reply), "{}", text(reply));
        assert!(
            text(reply).contains("target cannot be combined with context or lines"),
            "{}",
            text(reply)
        );
    }
    assert!(!t.exists());
}

#[test]
fn mcp_api_grep() {
    let w = fake_steam();
    let r = run_raw(
        lines(&[
            call(
                1,
                "api_grep",
                &json!({"regex":"class base","ignore_case":true}),
            ),
            call(2, "api_grep", &json!({"regex":"class base"})),
            call(
                3,
                "api_grep",
                &json!({"regex":"modded","json":true,"max":1}),
            ),
            call(4, "api_grep", &json!({"regex":"(bad"})),
        ]),
        &[
            ("STEAM_ROOT", &w.root),
            ("DAYZMAKE_CACHE", &w.cache),
            ("HOME", &w.home),
        ],
        &w.home,
    );
    assert!(!is_error(&r.replies[0]), "{}", text(&r.replies[0]));
    assert!(
        text(&r.replies[0]).starts_with("scripts\\3_Game\\Base.c:3: class Base"),
        "{}",
        text(&r.replies[0])
    );
    assert!(text(&r.replies[1]).starts_with("no match"));
    let j: Value = serde_json::from_str(text(&r.replies[2])).expect("json text");
    assert_eq!(j.as_array().map(Vec::len), Some(1), "{j}");
    assert_eq!(j[0]["source"], "vanilla");
    assert!(is_error(&r.replies[3]));
}

#[test]
fn mcp_api_class_with_fake_steam() {
    let w = fake_steam();
    let r = run_raw(
        lines(&[
            call(1, "api_class", &json!({"name":"Base","max":5})),
            call(2, "api_class", &json!({"name":"Base","json":true})),
            call(
                3,
                "api_source",
                &json!({"name":"Base","cat":true,"json":true}),
            ),
            call(4, "api_source", &json!({"name":"Base","cat":true})),
            call(5, "api_update", &json!({})),
            call(6, "api_class", &json!({"name":"Base","experimental":true})),
            call(
                7,
                "api_class",
                &json!({"name":"Base","mods":"@nonexistent-mod"}),
            ),
        ]),
        &[
            ("STEAM_ROOT", &w.root),
            ("DAYZMAKE_CACHE", &w.cache),
            ("HOME", &w.home),
        ],
        &w.home,
    );
    assert!(!is_error(&r.replies[0]), "{}", text(&r.replies[0]));
    assert!(
        text(&r.replies[0]).contains("class Base"),
        "{}",
        text(&r.replies[0])
    );
    assert!(text(&r.replies[0]).lines().count() <= 6);
    let j: Value = serde_json::from_str(text(&r.replies[1])).expect("json text");
    assert!(j.is_object() || j.is_array());
    let files: Value = serde_json::from_str(text(&r.replies[2])).expect("json text");
    assert!(files["files"][0]["text"].is_string(), "{files}");
    assert!(text(&r.replies[3]).contains("class Base"));
    assert!(
        text(&r.replies[4]).contains("vanilla-stable:"),
        "{}",
        text(&r.replies[4])
    );
    assert!(is_error(&r.replies[5]));
    assert!(is_error(&r.replies[6]));
}

#[test]
fn mcp_pbo_cat_binary_requires_target() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(
        tmp.path().join("a.pbo"),
        make_pbo(&[("bin.dat", &[0xff, 0xfe, 0x00, 0x80]), ("t.txt", b"hello")]),
    )
    .expect("write");
    let r = run(
        &[
            call(1, "pbo_cat", &json!({"pbo":"a.pbo","file":"t.txt"})),
            call(2, "pbo_cat", &json!({"pbo":"a.pbo","file":"bin.dat"})),
            call(
                3,
                "pbo_cat",
                &json!({"pbo":"a.pbo","file":"bin.dat","target":"b.dat"}),
            ),
            call(
                4,
                "pbo_cat",
                &json!({"pbo":"a.pbo","file":"bin.dat","target":"b.dat"}),
            ),
            call(
                5,
                "pbo_cat",
                &json!({"pbo":"a.pbo","file":"bin.dat","target":"b.dat","force":true}),
            ),
            call(6, "pbo_cat", &json!({"pbo":"a.pbo","file":"nope.txt"})),
        ],
        tmp.path(),
    );
    assert_eq!(text(&r.replies[0]), "hello");
    assert!(is_error(&r.replies[1]));
    assert!(
        text(&r.replies[1]).contains("target"),
        "{}",
        text(&r.replies[1])
    );
    assert!(!is_error(&r.replies[2]), "{}", text(&r.replies[2]));
    assert_eq!(
        fs::read(tmp.path().join("b.dat")).expect("read"),
        vec![0xff, 0xfe, 0x00, 0x80]
    );
    assert!(is_error(&r.replies[3]), "no overwrite without force");
    assert!(!is_error(&r.replies[4]));
    assert!(is_error(&r.replies[5]));
}

#[test]
fn mcp_unpack_dotdot_entry_stays_inside() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(
        tmp.path().join("evil.pbo"),
        make_pbo(&[
            ("..\\..\\escape.txt", b"x"),
            ("a\\..\\b.txt", b"x"),
            ("good\\ok.txt", b"y"),
        ]),
    )
    .expect("write");
    let r = run(
        &[call(
            1,
            "pbo_unpack",
            &json!({"pbo":"evil.pbo","target":"work/out"}),
        )],
        tmp.path(),
    );
    assert!(!is_error(&r.replies[0]), "{}", text(&r.replies[0]));
    assert!(tmp.path().join("work/out/good/ok.txt").is_file());
    assert!(!tmp.path().join("escape.txt").exists());
    assert!(!tmp.path().join("work/escape.txt").exists());
    assert!(!tmp.path().join("work/out/escape.txt").exists());
}

#[test]
fn mcp_file_tools_roundtrip() {
    let tmp = tempfile::tempdir().expect("tmp");
    let p = tmp.path();
    fs::create_dir_all(p.join("src")).expect("mkdir");
    fs::write(
        p.join("src/config.cpp"),
        "class CfgPatches { class X { units[] = {}; }; };\n",
    )
    .expect("write");
    fs::write(p.join("src/a.txt"), "hi").expect("write");
    let key = p.join("k");
    let r = run(
        &[
            call(1, "key_generate", &json!({"name": s(&key)})),
            call(
                2,
                "config_rapify",
                &json!({"source":"src/config.cpp","target":"config.bin"}),
            ),
            call(3, "config_derapify", &json!({"source":"config.bin"})),
            call(4, "config_preprocess", &json!({"source":"src/config.cpp"})),
            call(
                5,
                "pbo_pack",
                &json!({"source":"src","target":"a.pbo","key":s(&p.join("k.biprivatekey")),"headerext":["prefix=x"]}),
            ),
            call(6, "pbo_pack", &json!({"source":"src","target":"c.pbo"})),
            call(
                7,
                "pbo_verify",
                &json!({"public_key":s(&p.join("k.bikey")),"pbo":"a.pbo","signature":"a.pbo.k.bisign"}),
            ),
            call(
                8,
                "pbo_build",
                &json!({"source":"src","target":"b.pbo","exclude":["*.txt"],"include":["."]}),
            ),
            call(9, "pbo_inspect", &json!({"path":"b.pbo"})),
            call(
                10,
                "pbo_sign",
                &json!({"private_key":s(&p.join("k.biprivatekey")),"pbo":"b.pbo"}),
            ),
            call(
                11,
                "binarize",
                &json!({"source":"missing.p3d","target":"o.p3d"}),
            ),
            call(
                12,
                "paa_to_image",
                &json!({"source":"missing.paa","target":"o.png"}),
            ),
            call(
                13,
                "image_to_paa",
                &json!({"source":"missing.png","target":"o.paa"}),
            ),
        ],
        p,
    );
    for (i, reply) in r.replies.iter().enumerate().take(10) {
        assert!(!is_error(reply), "call {}: {}", i + 1, text(reply));
    }
    assert!(
        text(&r.replies[2]).contains("CfgPatches"),
        "{}",
        text(&r.replies[2])
    );
    assert!(text(&r.replies[3]).contains("CfgPatches"));
    assert!(p.join("config.bin").is_file());
    assert!(p.join("a.pbo.k.bisign").is_file());
    assert!(text(&r.replies[8]).contains("config.bin") && !text(&r.replies[8]).contains("a.txt"));
    assert!(p.join("b.pbo.k.bisign").is_file());
    for reply in &r.replies[10..13] {
        assert!(is_error(reply));
    }
}

#[test]
fn mcp_truncates_huge_output() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("big.txt"), "a\n".repeat(150_000)).expect("write");
    let r = run(
        &[call(1, "config_preprocess", &json!({"source":"big.txt"}))],
        tmp.path(),
    );
    let t = text(&r.replies[0]);
    assert!(t.len() < 200_100, "{}", t.len());
    assert!(
        t.ends_with("call again with offset=200000]")
            && t.contains("[truncated: showing bytes 0-200000 of 3000"),
        "{}",
        &t[t.len() - 60..]
    );
}

#[test]
fn mcp_api_mods_tool() {
    let w = fake_steam();
    let dir = w.root.join("steamapps/workshop/content/221100/100");
    fs::create_dir_all(dir.join("addons")).expect("mkdir");
    fs::write(
        dir.join("addons/x.pbo"),
        make_pbo(&[("X.c", b"class McpMod\n{\n}\n")]),
    )
    .expect("pbo");
    fs::write(dir.join("meta.cpp"), "name = \"Mcp Mod\";\n").expect("meta");
    let r = run_raw(
        lines(&[
            call(1, "api_mods", &json!({})),
            call(2, "api_mods", &json!({"json":true})),
            call(3, "api_class", &json!({"name":"McpMod","mods":"all"})),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/list"}),
        ]),
        &[
            ("STEAM_ROOT", &w.root),
            ("DAYZMAKE_CACHE", &w.cache),
            ("HOME", &w.home),
        ],
        &w.home,
    );
    assert!(!is_error(&r.replies[0]), "{}", text(&r.replies[0]));
    assert!(
        text(&r.replies[0]).contains("Mcp Mod"),
        "{}",
        text(&r.replies[0])
    );
    let j: Value = serde_json::from_str(text(&r.replies[1])).expect("json text");
    assert_eq!(j["mods"][0]["id"], 100);
    assert!(
        text(&r.replies[2]).contains("class McpMod"),
        "{}",
        text(&r.replies[2])
    );
    let tools = r.replies[3]["result"]["tools"].as_array().expect("tools");
    for t in tools
        .iter()
        .filter(|t| t["name"] == "api_mods" || t["name"] == "api_class")
    {
        let desc = t["description"].as_str().unwrap_or_default().to_string()
            + t["inputSchema"]["properties"]["mods"]["description"]
                .as_str()
                .unwrap_or_default();
        assert!(desc.contains("while"), "{t}");
    }
}

/// Fetches `file` of `a.pbo` in chunks, following the `offset=` hint of each truncation note.
fn fetch_in_chunks(tool: &str, base: &Value, tmp: &Path) -> String {
    let mut out = String::new();
    let mut offset = 0u64;
    for round in 0..10 {
        let mut args = base.clone();
        args["offset"] = json!(offset);
        let r = run(&[call(1, tool, &args)], tmp);
        assert!(!is_error(&r.replies[0]), "{}", text(&r.replies[0]));
        let t = text(&r.replies[0]);
        let Some((body, note)) = t.rsplit_once("\n[truncated: ") else {
            let body = t.rsplit_once("\n[showing bytes ").map_or(t, |(b, _)| b);
            out.push_str(body);
            return out;
        };
        out.push_str(body);
        assert!(note.contains("call again with offset="), "{note}");
        offset = note
            .split("offset=")
            .nth(1)
            .and_then(|n| n.trim_end_matches(']').parse().ok())
            .expect("an offset");
        assert!(round < 9, "too many chunks");
    }
    out
}

#[test]
fn mcp_pbo_cat_chunks_reassemble_the_file() {
    let tmp = tempfile::tempdir().expect("tmp");
    let original = "class A { // é\n};\n".repeat(20_000);
    assert!(original.len() > 300_000);
    fs::write(
        tmp.path().join("a.pbo"),
        make_pbo(&[("big.c", original.as_bytes())]),
    )
    .expect("write");
    let got = fetch_in_chunks(
        "pbo_cat",
        &json!({"pbo":"a.pbo","file":"big.c"}),
        tmp.path(),
    );
    assert_eq!(got, original);
    // an explicit length
    let r = run(
        &[call(
            1,
            "pbo_cat",
            &json!({"pbo":"a.pbo","file":"big.c","offset":6,"length":4}),
        )],
        tmp.path(),
    );
    assert!(
        text(&r.replies[0]).starts_with("A { "),
        "{}",
        text(&r.replies[0])
    );
    assert!(
        text(&r.replies[0]).contains("offset=10]"),
        "{}",
        text(&r.replies[0])
    );
}

#[test]
fn mcp_api_source_cat_chunks_and_target() {
    let w = fake_steam();
    let env = [
        ("STEAM_ROOT", w.root.as_path()),
        ("DAYZMAKE_CACHE", w.cache.as_path()),
        ("HOME", w.home.as_path()),
    ];
    let whole = run_raw(
        lines(&[call(1, "api_source", &json!({"name":"Base","cat":true}))]),
        &env,
        &w.home,
    );
    let full = text(&whole.replies[0]).to_string();
    // two chunks of 100 bytes each, reassembled
    let a = run_raw(
        lines(&[call(
            1,
            "api_source",
            &json!({"name":"Base","cat":true,"length":100}),
        )]),
        &env,
        &w.home,
    );
    let first = text(&a.replies[0]);
    let (body1, note) = first.rsplit_once("\n[truncated: ").expect("truncated");
    assert!(note.contains("showing bytes 0-100 of"), "{note}");
    assert!(note.contains("offset=100]"), "{note}");
    let b = run_raw(
        lines(&[call(
            1,
            "api_source",
            &json!({"name":"Base","cat":true,"offset":100}),
        )]),
        &env,
        &w.home,
    );
    let (body2, last) = text(&b.replies[0])
        .rsplit_once("\n[showing bytes ")
        .expect("a closing note");
    assert!(last.starts_with("100-"), "{last}");
    assert_eq!(format!("{body1}{body2}"), full);
    // target writes the file instead
    let target = w.home.join("Base.c");
    let t = run_raw(
        lines(&[call(
            1,
            "api_source",
            &json!({"name":"Base","cat":true,"target":s(&target)}),
        )]),
        &env,
        &w.home,
    );
    assert!(!is_error(&t.replies[0]), "{}", text(&t.replies[0]));
    assert_eq!(fs::read_to_string(&target).expect("read"), full);
}

#[test]
fn mcp_mods_arguments_mention_the_slow_first_run() {
    let tmp = tempfile::tempdir().expect("tmp");
    let r = run(
        &[json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})],
        tmp.path(),
    );
    let tools = r.replies[0]["result"]["tools"].as_array().expect("tools");
    let find = |name: &str| tools.iter().find(|t| t["name"] == name).expect("tool");
    let mods = find("api_class")["inputSchema"]["properties"]["mods"]["description"]
        .as_str()
        .expect("mods");
    assert!(
        mods.contains("first run") && mods.contains("api_update"),
        "{mods}"
    );
    let api_mods = find("api_mods")["description"].as_str().expect("desc");
    assert!(
        api_mods.contains("first run") && api_mods.contains("api_update"),
        "{api_mods}"
    );
}

#[test]
fn mcp_every_tool_that_writes_a_target_offers_force() {
    let tmp = tempfile::tempdir().expect("tmp");
    let r = run(
        &[json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})],
        tmp.path(),
    );
    for t in r.replies[0]["result"]["tools"].as_array().expect("tools") {
        let props = &t["inputSchema"]["properties"];
        if props.get("target").is_some() {
            assert!(props.get("force").is_some(), "{} has no force", t["name"]);
        }
    }
}

/// 12 pre-rapified configs: one `prerapified-file` warning each when built.
fn quota_dir() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().expect("tempdir");
    let work = root.path().canonicalize().expect("canonical").join("q");
    fs::create_dir_all(&work).expect("mkdir");
    for i in 0..12 {
        fs::write(work.join(format!("c{i:02}.cpp")), b"\0raP\0\0\0\0").expect("write");
    }
    (root, work)
}

fn prerapified_warnings(extra: &[&str]) -> usize {
    let (_root, work) = quota_dir();
    let req = call(
        1,
        "pbo_build",
        &json!({"source": ".", "target": "../a.pbo"}),
    );
    let r = run_with(extra, lines(&[req]), &[], &work);
    text(&r.replies[0]).matches("[prerapified-file]").count()
}

// on Windows the build of a model needs the real binarize.exe
#[cfg(unix)]
#[test]
fn mcp_pbo_build_checks_models_only_with_check_models() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    fs::create_dir(&src).unwrap();
    // The fixture has UV sets of the wrong size, which only the model check reports.
    let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mlod/small.p3d");
    fs::copy(model, src.join("model.p3d")).unwrap();
    let build = |id, check: bool| {
        call(
            id,
            "pbo_build",
            &json!({"source": "src", "target": "out.pbo", "force": true, "check_models": check}),
        )
    };
    let replies = run(&[build(1, false), build(2, true)], tmp.path()).replies;
    assert!(!text(&replies[0]).contains("[model-bad-tag]"));
    assert!(!is_error(&replies[1]));
    assert!(
        text(&replies[1]).contains("[model-bad-tag]"),
        "{}",
        text(&replies[1])
    );
}

#[test]
fn mcp_verbose_keeps_all_warnings() {
    assert_eq!(prerapified_warnings(&["-v"]), 12);
    assert_eq!(prerapified_warnings(&[]), 10);
}

#[test]
fn mcp_failed_build_keeps_the_existing_target() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    fs::create_dir(p.join("src")).unwrap();
    fs::write(p.join("src/config.cpp"), "class A {\n").unwrap();
    fs::write(p.join("out.pbo"), b"good pbo bytes").unwrap();
    let r = run(
        &[
            call(
                1,
                "pbo_build",
                &json!({"source":"src","target":"out.pbo","force":true}),
            ),
            call(
                2,
                "pbo_build",
                &json!({"source":"nodir","target":"new.pbo"}),
            ),
        ],
        p,
    );
    assert!(is_error(&r.replies[0]), "{}", text(&r.replies[0]));
    assert!(is_error(&r.replies[1]), "{}", text(&r.replies[1]));
    assert_eq!(fs::read(p.join("out.pbo")).unwrap(), b"good pbo bytes");
    assert!(!p.join("new.pbo").exists());
    let mut names: Vec<_> = fs::read_dir(p)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["out.pbo", "src"]);
}

#[cfg(unix)]
#[test]
fn mcp_key_generate_creates_the_private_key_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let r = run(
        &[call(1, "key_generate", &json!({"name": s(&p.join("k"))}))],
        p,
    );
    assert!(!is_error(&r.replies[0]), "{}", text(&r.replies[0]));
    let mode = fs::metadata(p.join("k.biprivatekey"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
fn mcp_verify_and_sign_reject_a_pbo_with_a_stale_trailer() {
    let tmp = tempfile::tempdir().expect("tmp");
    let sign = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bi/sign");
    let mut bytes = fs::read(sign.join("testsig.pbo")).expect("read");
    *bytes.get_mut(261).unwrap() ^= 0x20;
    fs::write(tmp.path().join("t.pbo"), bytes).expect("write");
    let r = run(
        &[
            call(
                1,
                "pbo_verify",
                &json!({"public_key":s(&sign.join("armk.bikey")),"pbo":"t.pbo","signature":s(&sign.join("testsig.pbo.armk.bisign"))}),
            ),
            call(
                2,
                "pbo_sign",
                &json!({"private_key":s(&sign.join("armk.biprivatekey")),"pbo":"t.pbo"}),
            ),
        ],
        tmp.path(),
    );
    for reply in &r.replies {
        assert!(is_error(reply), "{}", text(reply));
        assert!(text(reply).contains("checksum mismatch"), "{}", text(reply));
    }
}

#[test]
fn mcp_config_derapify_indent() {
    let tmp = tempfile::tempdir().expect("tmp");
    let p = tmp.path();
    fs::write(p.join("c.cpp"), "class A { x = 1; };\n").expect("write");
    let r = run(
        &[
            call(
                1,
                "config_rapify",
                &json!({"source":"c.cpp","target":"c.bin"}),
            ),
            call(
                2,
                "config_derapify",
                &json!({"source":"c.bin","indent":"\t"}),
            ),
            call(
                3,
                "config_derapify",
                &json!({"source":"c.bin","indent":"x"}),
            ),
        ],
        p,
    );
    assert!(
        text(&r.replies[1]).contains("\n\tx = 1;"),
        "{}",
        text(&r.replies[1])
    );
    assert!(is_error(&r.replies[2]));
    assert!(
        text(&r.replies[2]).contains("indent"),
        "{}",
        text(&r.replies[2])
    );
}

#[test]
fn mcp_image_to_paa_compress() {
    let tmp = tempfile::tempdir().expect("tmp");
    let p = tmp.path();
    image::RgbImage::from_fn(256, 256, |x, y| {
        image::Rgb([
            u8::try_from(x / 4).unwrap_or(255),
            u8::try_from(y / 4).unwrap_or(255),
            9,
        ])
    })
    .save(p.join("in.png"))
    .expect("png");
    let r = run(
        &[call(
            1,
            "image_to_paa",
            &json!({"source":"in.png","target":"o.paa","type":"dxt1","compress":true}),
        )],
        p,
    );
    assert!(!is_error(&r.replies[0]), "{}", text(&r.replies[0]));
    assert!(p.join("o.paa").is_file());
}

#[test]
fn mcp_unpack_filters_with_exclude_and_only() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(
        tmp.path().join("a.pbo"),
        make_pbo(&[
            ("scripts\\a.c", b"c"),
            ("model.p3d", b"p"),
            ("config.bin", b"b"),
            ("data\\x.paa", b"t"),
        ]),
    )
    .expect("write");
    let r = run(
        &[
            call(
                1,
                "pbo_unpack",
                &json!({"pbo":"a.pbo","target":"only","only":["*.c","*config.bin"]}),
            ),
            call(
                2,
                "pbo_unpack",
                &json!({"pbo":"a.pbo","target":"excl","exclude":["*.p3d"]}),
            ),
            call(
                3,
                "pbo_unpack",
                &json!({"pbo":"a.pbo","target":"both","only":["*.c","*.p3d"],"exclude":["scripts/*"]}),
            ),
        ],
        tmp.path(),
    );
    for reply in &r.replies {
        assert!(!is_error(reply), "{}", text(reply));
    }
    let p = tmp.path();
    assert!(p.join("only/scripts/a.c").is_file());
    assert!(p.join("only/config.bin").is_file());
    assert!(!p.join("only/model.p3d").exists());
    assert!(!p.join("only/data/x.paa").exists());
    assert!(!p.join("excl/model.p3d").exists());
    assert!(p.join("excl/data/x.paa").is_file());
    assert!(!p.join("both/scripts/a.c").exists());
    assert!(p.join("both/model.p3d").is_file());
    assert!(!p.join("both/config.bin").exists());
}

#[test]
fn extract_tool_unpacks_an_install_and_replaces_with_force() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::create_dir_all(tmp.path().join("install/dta")).expect("mkdir");
    fs::write(
        tmp.path().join("install/dta/a.pbo"),
        support::raw_pbo(&[("x.txt", b"x"), ("y.c", b"y")], &[("prefix", "p")]),
    )
    .expect("write");
    let r = run(
        &[
            call(
                1,
                "extract",
                &json!({"source":"install","target":"out","only":["*.c"]}),
            ),
            call(2, "extract", &json!({"source":"install","target":"out"})),
            call(
                3,
                "extract",
                &json!({"source":"install","target":"out","force":true}),
            ),
        ],
        tmp.path(),
    );
    assert!(!is_error(&r.replies[0]), "{}", text(&r.replies[0]));
    assert_eq!(text(&r.replies[0]), "extracted 1 files from 1 PBOs to out");
    assert!(is_error(&r.replies[1]));
    assert!(
        text(&r.replies[1]).contains("force"),
        "{}",
        text(&r.replies[1])
    );
    assert!(!is_error(&r.replies[2]), "{}", text(&r.replies[2]));
    assert!(tmp.path().join("out/p/x.txt").is_file());
    assert_eq!(
        fs::read(tmp.path().join("out/pbo-map.tsv")).expect("map"),
        b"p\tdta/a.pbo\n"
    );
}

/// The fake install plus `dta/cfg.pbo`, which holds a text config.
fn fake_steam_with_config() -> FakeSteam {
    let w = fake_steam();
    let cfg = make_pbo(&[(
        "config.cpp",
        b"class CfgVehicles { class Base { a = 1; }; class Kid: Base { b = 2; }; };",
    )]);
    fs::write(w.root.join("steamapps/common/DayZ/dta/cfg.pbo"), cfg).expect("write");
    w
}

fn api_env(w: &FakeSteam) -> [(&'static str, &Path); 3] {
    [
        ("STEAM_ROOT", &w.root),
        ("DAYZMAKE_CACHE", &w.cache),
        ("HOME", &w.home),
    ]
}

#[test]
fn mcp_every_api_tool_maps_its_arguments() {
    let w = fake_steam_with_config();
    let moddir = w.home.join("@Def");
    fs::create_dir_all(moddir.join("addons")).expect("mkdir");
    fs::write(
        moddir.join("addons/d.pbo"),
        support::raw_pbo(
            &[("X.c", b"#define MCP_DEF_ZZ\nclass McpDef\n{\n}\n")],
            &[("prefix", "mcpdef")],
        ),
    )
    .expect("pbo");
    let r = run_raw(
        lines(&[
            call(
                1,
                "api_class",
                &json!({"name":"Base","inherited":true,"mods_only":false}),
            ),
            call(2, "api_find", &json!({"regex":"Get","class":"AIAgent"})),
            call(3, "api_subclasses", &json!({"name":"Base","all":true})),
            call(4, "api_enum", &json!({"name":"AIStatus"})),
            call(5, "api_chain", &json!({"name":"Variant"})),
            call(
                6,
                "api_defines",
                &json!({"regex":"MCP_DEF","mods":s(&moddir)}),
            ),
            call(7, "api_config", &json!({"path":"CfgVehicles/Kid"})),
            call(
                8,
                "api_config",
                &json!({"path":"CfgVehicles/Kid","json":true}),
            ),
            call(9, "api_config", &json!({"path":"CfgVehicles/Nope"})),
        ]),
        &api_env(&w),
        &w.home,
    );
    for reply in &r.replies[..8] {
        assert!(!is_error(reply), "{}", text(reply));
    }
    // one fact per tool that only the mapped argument can produce
    assert!(
        text(&r.replies[0]).contains("m_Count"),
        "inherited member: {}",
        text(&r.replies[0])
    );
    let found = text(&r.replies[1]);
    assert!(found.contains("GetStatus"), "{found}");
    assert!(
        !found.contains("GetInstance"),
        "only members of AIAgent: {found}"
    );
    assert!(
        text(&r.replies[2]).contains("Crlf"),
        "{}",
        text(&r.replies[2])
    );
    assert!(
        text(&r.replies[3]).contains("HEX"),
        "{}",
        text(&r.replies[3])
    );
    assert!(
        text(&r.replies[4]).contains("Base"),
        "{}",
        text(&r.replies[4])
    );
    assert!(
        text(&r.replies[5]).contains("MCP_DEF_ZZ"),
        "{}",
        text(&r.replies[5])
    );
    assert!(
        text(&r.replies[6]).contains("Kid : Base"),
        "{}",
        text(&r.replies[6])
    );
    assert!(
        text(&r.replies[6]).contains("a = 1"),
        "{}",
        text(&r.replies[6])
    );
    let j: Value = serde_json::from_str(text(&r.replies[7])).expect("json text");
    assert_eq!(j["name"], "Kid");
    assert!(is_error(&r.replies[8]));
}

#[test]
fn mcp_api_source_argument_errors_windows_and_target() {
    let w = fake_steam();
    let target = w.home.join("base.c.txt");
    let r = run_raw(
        lines(&[
            call(1, "api_source", &json!({"name":"Base","context":"x"})),
            call(2, "api_source", &json!({"name":"Base","offset":-1})),
            call(
                3,
                "api_source",
                &json!({"name":"Base","cat":true,"offset":999_999}),
            ),
            call(
                4,
                "api_source",
                &json!({"name":"Base","cat":true,"target":s(&target)}),
            ),
            call(
                5,
                "api_source",
                &json!({"name":"Base","cat":true,"target":s(&target)}),
            ),
            call(
                6,
                "api_source",
                &json!({"name":"Base","cat":true,"target":s(&target),"force":true}),
            ),
        ]),
        &api_env(&w),
        &w.home,
    );
    assert!(is_error(&r.replies[0]), "{}", text(&r.replies[0]));
    assert!(
        text(&r.replies[0]).contains("context"),
        "{}",
        text(&r.replies[0])
    );
    assert!(is_error(&r.replies[1]), "{}", text(&r.replies[1]));
    assert!(
        text(&r.replies[1]).contains("offset"),
        "{}",
        text(&r.replies[1])
    );
    assert!(
        text(&r.replies[2]).contains("past the end"),
        "{}",
        text(&r.replies[2])
    );
    assert!(!is_error(&r.replies[3]), "{}", text(&r.replies[3]));
    assert!(
        fs::read_to_string(&target)
            .expect("read")
            .contains("class Base")
    );
    assert!(is_error(&r.replies[4]), "an existing target needs force");
    assert!(!is_error(&r.replies[5]), "{}", text(&r.replies[5]));
}

#[test]
fn mcp_rejects_malformed_requests_and_arguments() {
    let tmp = tempfile::tempdir().expect("tmp");
    let mut input = lines(&[
        json!({"jsonrpc":"2.0","id":[1],"method":"ping"}),
        json!({"jsonrpc":"2.0","id":2,"result":{}}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"pbo_inspect","arguments":5}}),
        call(
            4,
            "pbo_unpack",
            &json!({"pbo":"a.pbo","target":"o","exclude":"x"}),
        ),
        call(
            5,
            "pbo_unpack",
            &json!({"pbo":"a.pbo","target":"o","exclude":[1]}),
        ),
    ]);
    // an overlong last line without a newline
    input.extend(std::iter::repeat_n(b'x', (16 << 20) + 10));
    let r = run_raw(input, &[], tmp.path());
    assert_eq!(r.replies[0]["error"]["code"], -32600);
    // the response to nothing gets no reply: the next reply is the one for id 3
    assert_eq!(r.replies[1]["id"], 3);
    assert_eq!(r.replies[1]["error"]["code"], -32602);
    for reply in &r.replies[2..4] {
        assert!(is_error(reply), "{}", text(reply));
        assert!(text(reply).contains("array of strings"), "{}", text(reply));
    }
    assert_eq!(r.replies.len(), 5, "{}", r.stdout);
    assert_eq!(r.replies[4]["error"]["code"], -32600);
}

#[test]
fn mcp_config_tools_write_targets_and_sign_v2() {
    let tmp = tempfile::tempdir().expect("tmp");
    let p = tmp.path();
    fs::write(p.join("c.cpp"), "class A { x = 1; };\n").expect("write");
    let sign = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bi/sign");
    fs::copy(sign.join("testsig.pbo"), p.join("t.pbo")).expect("copy");
    let r = run(
        &[
            call(
                1,
                "config_rapify",
                &json!({"source":"c.cpp","target":"c.bin"}),
            ),
            call(
                2,
                "config_derapify",
                &json!({"source":"c.bin","target":"back.cpp"}),
            ),
            call(3, "config_preprocess", &json!({"source":"c.cpp"})),
            call(
                4,
                "pbo_sign",
                &json!({"private_key":s(&sign.join("armk.biprivatekey")),"pbo":"t.pbo","v2":true}),
            ),
        ],
        p,
    );
    for reply in &r.replies {
        assert!(!is_error(reply), "{}", text(reply));
    }
    assert!(
        fs::read_to_string(p.join("back.cpp"))
            .expect("read")
            .contains("x = 1;")
    );
    assert_eq!(text(&r.replies[3]), "signed");
    assert!(p.join("t.pbo.armk.bisign").is_file());
}

// ---- navmesh ----

#[cfg(unix)]
#[path = "../crates/dayzmake-core/src/navmesh/testing/server.rs"]
mod navmesh_server;
#[cfg(unix)]
#[path = "../crates/dayzmake-core/src/navmesh/testing/world.rs"]
mod navmesh_world;

#[cfg(unix)]
mod navmesh {
    use super::*;
    use dayzmake_core::navmesh::capture::CaptureWriter;

    use super::navmesh_server::{FakeServer, Faults};
    use super::navmesh_world::synthetic_world;

    fn capture(dir: &Path) -> PathBuf {
        let (params, tiles) = synthetic_world();
        let path = dir.join("world.dzgeo");
        let file = fs::File::create(&path).expect("create capture");
        let mut writer = CaptureWriter::new(file, &params).expect("capture header");
        for tile in &tiles {
            writer.add(tile).expect("capture tile");
        }
        path
    }

    #[test]
    fn mcp_navmesh_generate_from_capture() {
        let tmp = tempfile::tempdir().expect("tmp");
        let cap = capture(tmp.path());
        let r = run(
            &[
                call(
                    1,
                    "navmesh_generate",
                    &json!({"capture": s(&cap), "target": "out.nm", "threads": 2}),
                ),
                // an existing target needs force
                call(
                    2,
                    "navmesh_generate",
                    &json!({"capture": s(&cap), "target": "out.nm"}),
                ),
                call(
                    3,
                    "navmesh_generate",
                    &json!({"capture": s(&cap), "target": "out.nm", "force": true, "threads": "2", "range": "0,0,1,1"}),
                ),
                call(4, "navmesh_info", &json!({"source": "out.nm"})),
            ],
            tmp.path(),
        );
        assert!(!is_error(&r.replies[0]), "{}", text(&r.replies[0]));
        assert!(
            text(&r.replies[0]).contains("built 9 tiles"),
            "{}",
            text(&r.replies[0])
        );
        // progress never reaches the channel: one frame per request
        assert_eq!(r.stdout.lines().count(), 4, "{}", r.stdout);
        assert!(is_error(&r.replies[1]));
        assert!(
            text(&r.replies[1]).contains("already exists") && text(&r.replies[1]).contains("force"),
            "{}",
            text(&r.replies[1])
        );
        assert!(!is_error(&r.replies[2]), "{}", text(&r.replies[2]));
        assert!(
            text(&r.replies[2]).contains("built 4 tiles"),
            "{}",
            text(&r.replies[2])
        );
        assert!(tmp.path().join("out.nm").is_file());
        assert!(
            text(&r.replies[3]).contains("tiles 4,"),
            "{}",
            text(&r.replies[3])
        );
    }

    #[test]
    fn mcp_navmesh_generate_rejects_bad_arguments() {
        let tmp = tempfile::tempdir().expect("tmp");
        let cap = capture(tmp.path());
        let r = run(
            &[
                call(
                    1,
                    "navmesh_generate",
                    &json!({"capture": s(&cap), "target": "o.nm", "range": "1,2,3"}),
                ),
                call(2, "navmesh_generate", &json!({"capture": s(&cap)})),
                call(
                    3,
                    "navmesh_generate",
                    &json!({"capture": s(&cap), "server": ["127.0.0.1:1"], "target": "o.nm"}),
                ),
                call(
                    4,
                    "navmesh_generate",
                    &json!({"capture": s(&cap), "target": "o.nm", "threads": true}),
                ),
            ],
            tmp.path(),
        );
        for reply in &r.replies {
            assert!(is_error(reply), "{}", text(reply));
        }
        assert!(
            text(&r.replies[0]).contains("expected x0,z0,x1,z1"),
            "{}",
            text(&r.replies[0])
        );
        assert!(
            text(&r.replies[1]).contains("target"),
            "{}",
            text(&r.replies[1])
        );
        assert!(
            text(&r.replies[2]).contains("not both"),
            "{}",
            text(&r.replies[2])
        );
        assert!(!tmp.path().join("o.nm").exists());
    }

    #[test]
    fn mcp_navmesh_generate_unreachable_server_is_an_error() {
        let tmp = tempfile::tempdir().expect("tmp");
        // Port 1: no test listens there. A port that was bound and freed can go to a parallel test.
        let addr = "127.0.0.1:1";
        let r = run(
            &[call(
                1,
                "navmesh_generate",
                &json!({"server": [addr], "target": "o.nm"}),
            )],
            tmp.path(),
        );
        assert!(is_error(&r.replies[0]));
        assert!(
            text(&r.replies[0]).contains("-startNavmeshDataServer"),
            "{}",
            text(&r.replies[0])
        );
    }

    #[test]
    fn mcp_navmesh_generate_failed_tile_is_an_error_with_summary_and_saved_mesh() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (params, mut tiles) = synthetic_world();
        tiles
            .iter_mut()
            .find(|t| (t.x, t.z) == (2, 0))
            .expect("tile")
            .cell_class = 99;
        let cap = tmp.path().join("bad.dzgeo");
        let mut writer = CaptureWriter::new(fs::File::create(&cap).expect("create"), &params)
            .expect("capture header");
        for tile in &tiles {
            writer.add(tile).expect("capture tile");
        }
        let r = run(
            &[
                call(
                    1,
                    "navmesh_generate",
                    &json!({"capture": s(&cap), "target": "part.nm", "threads": 2, "record": "rec.dzgeo"}),
                ),
                call(
                    2,
                    "navmesh_generate",
                    &json!({"capture": s(&cap), "target": "o.nm", "record": "rec.dzgeo", "sea_level": "x"}),
                ),
            ],
            tmp.path(),
        );
        assert!(is_error(&r.replies[0]));
        let t = text(&r.replies[0]);
        assert!(t.contains("built 8 tiles, 0 empty, 1 failed"), "{t}");
        assert!(t.contains("wrote part.nm"), "{t}");
        // failed tiles would fail again, so (as in the CLI) there is nothing to continue
        assert!(!t.contains("to continue"), "{t}");
        assert!(t.contains("failed: 1 tiles could not be built"), "{t}");
        assert!(tmp.path().join("part.nm").is_file());
        // MCP wording: argument names, and force instead of --force
        let t = text(&r.replies[1]);
        assert!(t.contains("sea_level: ") && !t.contains("--"), "{t}");
    }

    /// `sea_level` is a number in the schema's spirit; a string works as before.
    #[test]
    fn mcp_navmesh_generate_sea_level_accepts_a_number_or_a_string() {
        let tmp = tempfile::tempdir().expect("tmp");
        let cap = capture(tmp.path());
        let call_with = |id, target: &str, sea: Value| {
            call(
                id,
                "navmesh_generate",
                &json!({"capture": s(&cap), "target": target, "threads": 2, "range": "0,0,0,0", "sea_level": sea}),
            )
        };
        let r = run(
            &[
                call_with(1, "n.nm", json!(1.5)),
                call_with(2, "s.nm", json!("1.5")),
                call_with(3, "i.nm", json!(-2)),
                call_with(4, "b.nm", json!(true)),
            ],
            tmp.path(),
        );
        for reply in &r.replies[..3] {
            assert!(!is_error(reply), "{}", text(reply));
        }
        assert_eq!(
            fs::read(tmp.path().join("n.nm")).expect("number"),
            fs::read(tmp.path().join("s.nm")).expect("string")
        );
        assert!(is_error(&r.replies[3]));
        assert!(
            text(&r.replies[3]).contains("sea_level"),
            "{}",
            text(&r.replies[3])
        );
    }

    #[test]
    fn mcp_navmesh_probe_takes_one_server() {
        let tmp = tempfile::tempdir().expect("tmp");
        let r = run(
            &[call(
                1,
                "navmesh_probe",
                &json!({"server": ["127.0.0.1:1", "127.0.0.1:2"]}),
            )],
            tmp.path(),
        );
        assert!(is_error(&r.replies[0]));
        assert!(
            text(&r.replies[0]).contains("probe takes one server"),
            "{}",
            text(&r.replies[0])
        );
    }

    #[test]
    fn mcp_navmesh_generate_existing_record_says_force() {
        let tmp = tempfile::tempdir().expect("tmp");
        let cap = capture(tmp.path());
        fs::write(tmp.path().join("rec.dzgeo"), b"keep").expect("write");
        let r = run(
            &[call(
                1,
                "navmesh_generate",
                &json!({"capture": s(&cap), "target": "o.nm", "record": "rec.dzgeo"}),
            )],
            tmp.path(),
        );
        assert!(is_error(&r.replies[0]));
        assert!(
            text(&r.replies[0]).contains("Pass force to overwrite")
                && !text(&r.replies[0]).contains("--"),
            "{}",
            text(&r.replies[0])
        );
    }

    #[test]
    fn mcp_navmesh_generate_huge_or_negative_counts_are_errors() {
        let tmp = tempfile::tempdir().expect("tmp");
        let cap = capture(tmp.path());
        let r = run(
            &[
                call(
                    1,
                    "navmesh_generate",
                    &json!({"capture": s(&cap), "target": "o.nm", "threads": 100_000_000}),
                ),
                call(
                    2,
                    "navmesh_generate",
                    &json!({"capture": s(&cap), "target": "o.nm", "connections": "100000000"}),
                ),
                call(
                    3,
                    "navmesh_generate",
                    &json!({"capture": s(&cap), "target": "o.nm", "threads": -1}),
                ),
            ],
            tmp.path(),
        );
        for reply in &r.replies {
            assert!(is_error(reply), "{}", text(reply));
        }
        assert!(
            text(&r.replies[0]).contains("threads: at most 256"),
            "{}",
            text(&r.replies[0])
        );
        assert!(
            text(&r.replies[1]).contains("connections: at most 256"),
            "{}",
            text(&r.replies[1])
        );
        assert!(
            text(&r.replies[2]).contains("non-negative integer"),
            "{}",
            text(&r.replies[2])
        );
        assert!(!tmp.path().join("o.nm").exists());
    }

    #[test]
    fn mcp_navmesh_info() {
        let tmp = tempfile::tempdir().expect("tmp");
        let cap = capture(tmp.path());
        let r = run(
            &[
                call(
                    1,
                    "navmesh_generate",
                    &json!({"capture": s(&cap), "target": "out.nm"}),
                ),
                call(2, "navmesh_info", &json!({"source": "out.nm"})),
                call(
                    3,
                    "navmesh_info",
                    &json!({"source": "out.nm", "tiles": true}),
                ),
                call(
                    4,
                    "navmesh_info",
                    &json!({"source": "out.nm", "json": true}),
                ),
                call(5, "navmesh_info", &json!({"source": "missing.nm"})),
            ],
            tmp.path(),
        );
        assert!(
            text(&r.replies[1]).contains("grid 3 x 3 tiles"),
            "{}",
            text(&r.replies[1])
        );
        assert!(
            text(&r.replies[2]).contains("x z ref polys"),
            "{}",
            text(&r.replies[2])
        );
        let json: Value = serde_json::from_str(text(&r.replies[3])).expect("JSON");
        assert_eq!(json["tileCount"], 9);
        assert!(is_error(&r.replies[4]));
    }

    #[test]
    fn mcp_navmesh_probe_against_fake_server() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (params, tiles) = synthetic_world();
        let server = FakeServer::start(params, tiles, Faults::none()).expect("start fake server");
        let addr = server.addr().to_string();
        let r = run(
            &[
                call(1, "navmesh_probe", &json!({"server": addr})),
                call(2, "navmesh_probe", &json!({"server": addr, "tile": "1,1"})),
                call(
                    3,
                    "navmesh_probe",
                    &json!({"server": addr, "tile": "1,1", "json": true}),
                ),
                call(4, "navmesh_probe", &json!({"server": addr, "tile": "x"})),
            ],
            tmp.path(),
        );
        assert!(
            text(&r.replies[0]).contains("world 150.0 x 150.0 m, tiles 3 x 3 of 50.0 x 50.0 m"),
            "{}",
            text(&r.replies[0])
        );
        assert!(
            text(&r.replies[1]).contains("tile (1,1) cell class 1"),
            "{}",
            text(&r.replies[1])
        );
        let json: Value = serde_json::from_str(text(&r.replies[2])).expect("JSON");
        assert_eq!(json["tile"]["x"], 1);
        assert!(is_error(&r.replies[3]));
    }

    #[test]
    fn mcp_navmesh_generate_from_server_with_record() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (params, tiles) = synthetic_world();
        let server = FakeServer::start(params, tiles, Faults::none()).expect("start fake server");
        let addr = server.addr().to_string();
        let r = run(
            &[call(
                1,
                "navmesh_generate",
                &json!({"server": [addr], "range": "0,0,2,0", "record": "rec.dzgeo", "target": "p.nm", "connections": 1}),
            )],
            tmp.path(),
        );
        assert!(!is_error(&r.replies[0]), "{}", text(&r.replies[0]));
        assert!(text(&r.replies[0]).contains("built 3 tiles"));
        assert!(tmp.path().join("rec.dzgeo").is_file());
    }
}

/// A game with the class `Land_Box`, its model and a model `rack` whose proxy is not there.
fn model_game(game: &Path) {
    use odol_builder::{Knobs, Mesh, build_lods_with};

    let positions = [[-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]];
    let model = build_lods_with(
        Knobs {
            empty_class_damage: true,
            ..Knobs::default()
        },
        &[(
            1.0,
            Mesh {
                positions: &positions,
                faces: &[&[0, 1, 1]],
                properties: Some(&[]),
                ..Mesh::default()
            },
        )],
    );
    let config = "class CfgPatches { class P { requiredAddons[] = {}; }; };\nclass CfgVehicles { class Land_Box { scope = 2; model = \"\\dz\\x\\box.p3d\"; }; };\n";
    // a model with a proxy that is not there
    let rack = build_lods_with(
        Knobs {
            empty_class_damage: true,
            ..Knobs::default()
        },
        &[(
            1.0,
            Mesh {
                positions: &[[0.0; 3], [1.0; 3], [9.0; 3]],
                faces: &[&[0, 1, 1], &[2, 2, 2]],
                selections: &[("proxy:x.001", &[2])],
                proxy: Some((
                    [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
                    0,
                )),
                proxy_model: Some("\\dz\\x\\gone.p3d"),
                properties: Some(&[]),
                ..Mesh::default()
            },
        )],
    );
    for (path, entries, prefix) in [
        (
            "dta/scripts.pbo",
            vec![("3_Game/a.c", &b"class A {}\n"[..])],
            "scripts",
        ),
        (
            "addons/x.pbo",
            vec![
                ("config.cpp", config.as_bytes()),
                ("box.p3d", &model[..]),
                ("rack.p3d", &rack[..]),
            ],
            "dz\\x",
        ),
    ] {
        let path = game.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        let entries: Vec<(&str, &[u8])> = entries;
        fs::write(&path, support::raw_pbo(&entries, &[("prefix", prefix)])).expect("write");
    }
}

#[test]
fn mcp_model_info_and_find() {
    let tmp = tempfile::tempdir().expect("tmp");
    let game = tmp.path().join("game");
    model_game(&game);
    let dayz = s(&game);
    let cache = tmp.path().join("cache");
    let replies = run_with(
        &[],
        lines(&[
            call(1, "model_info", &json!({"name": "Land_Box", "dayz": dayz})),
            call(2, "model_find", &json!({"words": "box land", "dayz": dayz})),
            call(3, "model_find", &json!({"min_size": "x3x", "dayz": dayz})),
            call(
                4,
                "model_info",
                &json!({"name": "Land_Box", "dayz": dayz, "json": true}),
            ),
            call(5, "model_info", &json!({"name": "nothing", "dayz": dayz})),
            call(6, "model_info", &json!({"name": "dz/x/rack", "dayz": dayz})),
        ]),
        &[("DAYZMAKE_CACHE", &cache), ("HOME", tmp.path())],
        tmp.path(),
    )
    .replies;
    assert!(
        text(&replies[0]).contains("Size:       W 2.00 (x)"),
        "{}",
        text(&replies[0])
    );
    assert_eq!(
        text(&replies[1]),
        "Land_Box  2.00 x 2.00 x 2.00 m  1.00 m below zero  dz\\x\\box.p3d  vanilla"
    );
    assert_eq!(text(&replies[2]), "no results");
    let json: Value = serde_json::from_str(text(&replies[3])).expect("JSON");
    assert_eq!(json["schema"], 1);
    assert!(is_error(&replies[4]));
    assert!(
        text(&replies[4]).contains("model_find"),
        "{}",
        text(&replies[4])
    );
    let rack = text(&replies[5]);
    assert!(
        rack.contains("1 proxy model is not measured (json names it)"),
        "{rack}"
    );
}

#[test]
fn mcp_model_info_takes_at_yaw_and_only() {
    let tmp = tempfile::tempdir().expect("tmp");
    let game = tmp.path().join("game");
    model_game(&game);
    let dayz = s(&game);
    let cache = tmp.path().join("cache");
    let replies = run_with(
        &[],
        lines(&[
            call(1, "model_info", &json!({"name": "Land_Box", "dayz": dayz})),
            call(
                2,
                "model_info",
                &json!({"name": "Land_Box", "dayz": dayz, "json": true, "at": "10,20,30", "yaw": 90}),
            ),
            call(
                3,
                "model_info",
                &json!({"name": "Land_Box", "dayz": dayz, "json": true, "only": "doors,proxies"}),
            ),
            call(
                4,
                "model_info",
                &json!({"name": "Land_Box", "dayz": dayz, "only": "doors"}),
            ),
            call(
                5,
                "model_info",
                &json!({"name": "Land_Box", "dayz": dayz, "only": "door"}),
            ),
            call(6, "model_info", &json!({"name": "Land_Box", "dayz": dayz, "yaw": 45})),
            call(
                7,
                "model_info",
                &json!({"name": "Land_Box", "dayz": dayz, "at": "10,20"}),
            ),
        ]),
        &[("DAYZMAKE_CACHE", &cache), ("HOME", tmp.path())],
        tmp.path(),
    )
    .replies;
    // the text says why the model has no doors
    assert!(
        text(&replies[0]).contains("No doors:"),
        "{}",
        text(&replies[0])
    );
    let json: Value = serde_json::from_str(text(&replies[1])).expect("JSON");
    let world = &json["entries"][0]["world"];
    assert_eq!(world["at"]["x"], 10.0);
    assert_eq!(world["at"]["y"], 20.0);
    assert_eq!(world["at"]["z"], 30.0);
    assert_eq!(world["yaw"], 90.0);
    // `only` keeps the header and the doors, and leaves the rest out
    let only: Value = serde_json::from_str(text(&replies[2])).expect("JSON");
    let entry = &only["entries"][0];
    assert!(entry["doors"].is_object(), "{entry}");
    assert!(entry["proxies"].is_array(), "{entry}");
    assert_eq!(entry["world"], Value::Null);
    assert_eq!(entry["ground"], Value::Null);
    assert_eq!(entry["memory_points"], Value::Null);
    assert!(entry["size"].is_object(), "{entry}");
    // the text of the same answer
    assert!(
        text(&replies[3]).contains("No doors:"),
        "{}",
        text(&replies[3])
    );
    assert!(
        !text(&replies[3]).contains("Ground:"),
        "{}",
        text(&replies[3])
    );
    // a wrong section, a yaw without a position and a position that is no position are tool errors
    assert!(is_error(&replies[4]));
    assert!(
        text(&replies[4]).contains("is not a section"),
        "{}",
        text(&replies[4])
    );
    assert!(is_error(&replies[5]));
    assert!(
        text(&replies[5]).contains("--yaw needs --at"),
        "{}",
        text(&replies[5])
    );
    assert!(is_error(&replies[6]));
    assert!(
        text(&replies[6]).contains("--at must be three numbers"),
        "{}",
        text(&replies[6])
    );
}

#[test]
fn model_render_returns_an_image() {
    use base64::Engine as _;
    let tmp = tempfile::tempdir().expect("tmp");
    let game = tmp.path().join("game");
    model_game(&game);
    let dayz = s(&game);
    let cache = tmp.path().join("cache");
    let target = tmp.path().join("box.png");
    let replies = run_with(
        &[],
        lines(&[
            call(
                1,
                "model_render",
                &json!({"name": "Land_Box", "dayz": dayz, "target": s(&target)}),
            ),
            call(
                2,
                "model_render",
                &json!({"name": "Land_Box", "dayz": dayz, "view": "top", "size": 128}),
            ),
            call(
                3,
                "model_render",
                &json!({"name": "Land_Box", "dayz": dayz, "target": s(&target)}),
            ),
            call(4, "model_render", &json!({"name": "nothing", "dayz": dayz})),
            call(
                5,
                "model_render",
                &json!({"name": "Land_Box", "dayz": dayz, "view": "back"}),
            ),
            call(
                6,
                "model_render",
                &json!({"name": "dz/x/rack", "dayz": dayz}),
            ),
            call(
                7,
                "model_render",
                &json!({"name": "Land_Box", "dayz": dayz, "view": "front", "turn": -270}),
            ),
            call(
                8,
                "model_render",
                &json!({"name": "Land_Box", "dayz": dayz, "view": "side", "turn": "0"}),
            ),
            call(
                9,
                "model_render",
                &json!({"name": "Land_Box", "dayz": dayz, "turn": 22.5}),
            ),
            call(
                10,
                "model_render",
                &json!({"name": "Land_Box", "dayz": dayz, "background": "dark"}),
            ),
        ]),
        &[("DAYZMAKE_CACHE", &cache), ("HOME", tmp.path())],
        tmp.path(),
    )
    .replies;
    let image = |reply: &Value| {
        let content = &reply["result"]["content"][1];
        assert_eq!(content["type"], "image", "{reply}");
        assert_eq!(content["mimeType"], "image/png");
        base64::engine::general_purpose::STANDARD
            .decode(content["data"].as_str().expect("data"))
            .expect("base64")
    };
    assert!(!is_error(&replies[0]), "{}", text(&replies[0]));
    assert_eq!(
        text(&replies[0]),
        format!("wrote {} (1024 x 1024 px)", s(&target))
    );
    assert_eq!(image(&replies[0]), fs::read(&target).expect("the file"));
    // without a target, the text names the file in the cache
    let named = text(&replies[1]);
    let path = named
        .strip_prefix("picture ")
        .and_then(|rest| rest.strip_suffix(" (128 x 128 px)"))
        .expect("the path");
    assert!(
        Path::new(path).starts_with(cache.join("pictures")),
        "{path}"
    );
    assert_eq!(image(&replies[1]), fs::read(path).expect("the file"));
    // an existing target needs force; an error has no image
    for reply in &replies[2..5] {
        assert!(is_error(reply), "{}", text(reply));
        assert_eq!(reply["result"]["content"].as_array().map(Vec::len), Some(1));
    }
    assert!(text(&replies[2]).contains("already exists"));
    assert!(text(&replies[3]).contains("model_find"));
    let rack = text(&replies[5]);
    assert!(rack.contains("render-missing-proxy"), "{rack}");
    image(&replies[5]);
    assert_eq!(image(&replies[6]), image(&replies[7]));
    assert!(text(&replies[8]).contains("multiple of 90"));
    let dark = image::load_from_memory(&image(&replies[9])).expect("PNG");
    assert_eq!(dark.to_rgb8().get_pixel(0, 0).0, [0, 0, 0]);
}

#[test]
fn model_render_without_a_cache_warns_and_names_the_empty_slots() {
    let tmp = tempfile::tempdir().expect("tmp");
    let game = tmp.path().join("game");
    model_game(&game);
    // a mesh with a proxy of an item that goes into a slot
    let slot = {
        use odol_builder::{Knobs, Mesh, build_lods_with};
        build_lods_with(
            Knobs {
                empty_class_damage: true,
                ..Knobs::default()
            },
            &[(
                1.0,
                Mesh {
                    positions: &[[0.0; 3], [1.0; 3], [9.0; 3]],
                    faces: &[&[0, 1, 1], &[2, 2, 2]],
                    selections: &[("proxy:x.001", &[2])],
                    proxy: Some((
                        [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
                        0,
                    )),
                    proxy_model: Some("\\dz\\y\\flag.p3d"),
                    properties: Some(&[]),
                    ..Mesh::default()
                },
            )],
        )
    };
    let config = "class CfgPatches { class Y { requiredAddons[] = {}; }; };\nclass CfgVehicles { class Land_Slot { scope = 2; reversed = 1; model = \"\\dz\\y\\slot.p3d\"; }; };\nclass CfgNonAIVehicles { class ProxyFlag { model = \"\\dz\\y\\flag.p3d\"; inventorySlot[] = {\"Flag\"}; }; };\n";
    fs::write(
        game.join("addons/y.pbo"),
        support::raw_pbo(
            &[("config.cpp", config.as_bytes()), ("slot.p3d", &slot)],
            &[("prefix", "dz\\y")],
        ),
    )
    .expect("write");
    let dayz = s(&game);
    let cache = tmp.path().join("cache");
    fs::write(&cache, b"").expect("write");
    let replies = run_with(
        &[],
        lines(&[call(
            1,
            "model_render",
            &json!({"name": "Land_Slot", "dayz": dayz}),
        )]),
        &[("DAYZMAKE_CACHE", &cache), ("HOME", tmp.path())],
        tmp.path(),
    )
    .replies;
    assert!(!is_error(&replies[0]), "{}", text(&replies[0]));
    let answer = text(&replies[0]);
    assert!(answer.contains("the picture is not stored"), "{answer}");
    assert!(answer.contains("drawn without a cache"), "{answer}");
    assert!(
        answer.contains("\nTurned:     placed by class name")
            && answer.contains("\nNot drawn: 1 attachment (empty slot)"),
        "{answer}"
    );
    assert_eq!(replies[0]["result"]["content"][1]["type"], "image");
}

/// The line about the storeys of the synthetic house: floors at 0.1 m and 2.5 m.
const PLAN_STOREYS: &str = "Storeys:    2, the walls cut at 1.30 m and 3.70 m";

#[test]
fn model_plan_gives_a_png() {
    use base64::Engine as _;
    let tmp = tempfile::tempdir().expect("tmp");
    let game = tmp.path().join("game");
    model_game(&game);
    let cache = tmp.path().join("cache");
    fs::write(
        tmp.path().join("house.p3d"),
        house_mlod::mlod(&house::house()),
    )
    .expect("write");
    let replies = run_with(
        &[],
        lines(&[
            call(1, "model_plan", &json!({"name": "house.p3d"})),
            call(
                2,
                "model_plan",
                &json!({"name": "house.p3d", "size": 128, "cut": 2.5, "background": "dark"}),
            ),
            call(
                3,
                "model_plan",
                &json!({"name": "Land_Box", "dayz": s(&game)}),
            ),
            call(4, "model_plan", &json!({"name": "house.p3d", "cut": "abc"})),
        ]),
        &[("DAYZMAKE_CACHE", &cache), ("HOME", tmp.path())],
        tmp.path(),
    )
    .replies;
    for (reply, side) in replies.iter().zip([1024, 128]) {
        assert!(!is_error(reply), "{}", text(reply));
        assert_eq!(
            text(reply),
            format!("plan of house.p3d ({side} x {side} px)\n{PLAN_STOREYS}")
        );
        let content = &reply["result"]["content"][1];
        assert_eq!(content["type"], "image", "{reply}");
        assert_eq!(content["mimeType"], "image/png");
        let png = base64::engine::general_purpose::STANDARD
            .decode(content["data"].as_str().expect("data"))
            .expect("base64");
        let picture = image::load_from_memory(&png).expect("PNG");
        assert_eq!(picture.to_rgb8().dimensions(), (side, side));
    }
    for (reply, message) in replies[2..].iter().zip([
        "dz\\x\\box.p3d has no Geometry LOD, so it has no plan",
        "the cut must be \"all\" or a number of metres",
    ]) {
        assert!(is_error(reply), "{}", text(reply));
        assert!(text(reply).contains(message), "{}", text(reply));
        assert_eq!(reply["result"]["content"].as_array().map(Vec::len), Some(1));
    }
}

#[test]
fn model_plan_writes_a_target() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(
        tmp.path().join("house.p3d"),
        house_mlod::mlod(&house::house()),
    )
    .expect("write");
    let cache = tmp.path().join("cache");
    let (svg, png) = (tmp.path().join("plan.svg"), tmp.path().join("plan.png"));
    let plan = |id, target: &Path| {
        call(
            id,
            "model_plan",
            &json!({"name": "house.p3d", "target": s(target)}),
        )
    };
    let replies = run_with(
        &[],
        lines(&[
            plan(1, &svg),
            plan(2, &png),
            plan(3, &png),
            plan(4, &tmp.path().join("plan.txt")),
            call(
                5,
                "model_plan",
                &json!({"name": "house.p3d", "target": s(&svg), "force": true, "size": 128}),
            ),
        ]),
        &[("DAYZMAKE_CACHE", &cache), ("HOME", tmp.path())],
        tmp.path(),
    )
    .replies;
    assert!(!is_error(&replies[0]), "{}", text(&replies[0]));
    assert_eq!(
        text(&replies[0]),
        format!("wrote {}\n{PLAN_STOREYS}", s(&svg))
    );
    assert!(
        fs::read_to_string(&svg)
            .expect("the plan")
            .starts_with("<svg ")
    );
    // the answer has the picture also for an SVG target
    assert_eq!(replies[0]["result"]["content"][1]["type"], "image");
    assert_eq!(
        text(&replies[1]),
        format!("wrote {} (1024 x 1024 px)\n{PLAN_STOREYS}", s(&png))
    );
    assert!(fs::read(&png).expect("the plan").starts_with(b"\x89PNG"));
    for (reply, message) in replies[2..].iter().zip([
        "already exists",
        "the target must end in .svg or .png",
        "the size and the background are for a .png target only",
    ]) {
        assert!(is_error(reply), "{}", text(reply));
        assert!(text(reply).contains(message), "{}", text(reply));
    }
}

#[test]
fn model_plan_with_cut_all_writes_each_storey() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(
        tmp.path().join("house.p3d"),
        house_mlod::mlod(&house::house()),
    )
    .expect("write");
    let cache = tmp.path().join("cache");
    let target = tmp.path().join("plan.svg");
    let replies = run_with(
        &[],
        lines(&[call(
            1,
            "model_plan",
            &json!({"name": "house.p3d", "target": s(&target), "cut": "all"}),
        )]),
        &[("DAYZMAKE_CACHE", &cache), ("HOME", tmp.path())],
        tmp.path(),
    )
    .replies;
    let reply = &replies[0];
    assert!(!is_error(reply), "{}", text(reply));
    let (first, second) = (
        tmp.path().join("plan-storey-1.svg"),
        tmp.path().join("plan-storey-2.svg"),
    );
    assert_eq!(
        text(reply),
        format!(
            "wrote {} (storey 1, cut 1.30 m)\n\
             wrote {} (storey 2, cut 3.70 m)\n{PLAN_STOREYS}",
            s(&first),
            s(&second)
        )
    );
    assert!(!target.exists(), "the target itself is not written");
    let first = fs::read_to_string(&first).expect("storey 1");
    let second = fs::read_to_string(&second).expect("storey 2");
    assert!(first.starts_with("<svg ") && second.starts_with("<svg "));
    assert_ne!(first, second);
    // the picture is the plan of the lowest storey
    assert_eq!(reply["result"]["content"][1]["type"], "image");
}

/// An MLOD model with floors that cover each other so often that its plan cannot be drawn in pixels.
fn model_too_much_to_draw() -> Vec<u8> {
    let lod = |resolution: f32, points: Vec<(f32, f32)>, faces: Vec<[u32; 3]>| {
        let mut lod = LOD::new(resolution);
        lod.face_normals.push((0.0, 1.0, 0.0));
        for (x, z) in points {
            let mut point = Point::new();
            point.coords = (x, 0.0, z);
            lod.points.push(point);
        }
        for corners in faces {
            let mut face = Face::new();
            for corner in corners {
                let mut vertex = Vertex::new();
                vertex.point_index = corner;
                face.vertices.push(vertex);
            }
            lod.faces.push(face);
        }
        lod
    };
    let mut tops = vec![(-50.0, -50.0), (50.0, -50.0)];
    tops.extend((0..1500_u16).map(|i| (f32::from(i) * 0.05 - 40.0, 50.0)));
    let mut model = P3D::new(0x101);
    model.lods.push(lod(1.0e13, tops.clone(), vec![[0, 1, 2]]));
    let faces = (2..1502).map(|i| [0, 1, i]).collect();
    model.lods.push(lod(3.0e15, tops, faces));
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write");
    bytes
}

#[test]
fn model_plan_keeps_the_svg_when_the_picture_cannot_be_drawn() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("big.p3d"), model_too_much_to_draw()).expect("write");
    let cache = tmp.path().join("cache");
    let svg = tmp.path().join("plan.svg");
    let replies = run_with(
        &[],
        lines(&[
            call(
                1,
                "model_plan",
                &json!({"name": "big.p3d", "target": s(&svg)}),
            ),
            call(2, "model_plan", &json!({"name": "big.p3d"})),
        ]),
        &[("DAYZMAKE_CACHE", &cache), ("HOME", tmp.path())],
        tmp.path(),
    )
    .replies;
    assert!(!is_error(&replies[0]), "{}", text(&replies[0]));
    let answer = text(&replies[0]);
    assert!(
        answer.starts_with(&format!("wrote {}\nNo picture: ", s(&svg)))
            && answer.contains("too much to draw"),
        "{answer}"
    );
    assert!(
        answer.contains("\nNo doors:   the Geometry LOD has no selections Component01"),
        "{answer}"
    );
    assert_eq!(
        replies[0]["result"]["content"].as_array().map(Vec::len),
        Some(1)
    );
    assert!(
        fs::read_to_string(&svg)
            .expect("the plan")
            .starts_with("<svg ")
    );
    assert!(is_error(&replies[1]), "{}", text(&replies[1]));
}

/// An MLOD model with one Geometry LOD: a triangle without a component.
fn model_without_component() -> Vec<u8> {
    let mut lod = LOD::new(1.0e13);
    lod.points = (0..3).map(|_| Point::new()).collect();
    lod.face_normals.push((0.0, 0.0, 0.0));
    let mut face = Face::new();
    face.vertices = (0..3)
        .map(|index| {
            let mut vertex = Vertex::new();
            vertex.point_index = index;
            vertex
        })
        .collect();
    lod.faces.push(face);
    let mut model = P3D::new(0x101);
    model.lods.push(lod);
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    bytes
}

#[test]
fn mcp_model_diff() {
    let tmp = tempfile::tempdir().expect("tmp");
    let a = model_without_component();
    let mut model = P3D::read(&mut std::io::Cursor::new(a.clone())).expect("read MLOD");
    model.lods[0].points[2].coords.1 = 0.25;
    let mut b = Vec::new();
    model.write(&mut b).expect("write MLOD");
    fs::write(tmp.path().join("a.p3d"), a).expect("write");
    fs::write(tmp.path().join("b.p3d"), b).expect("write");
    let pair = json!({"a":"a.p3d","b":"b.p3d"});
    let with = |key: &str, value: Value| {
        let mut args = pair.clone();
        args[key] = value;
        args
    };
    let r = run(
        &[
            call(1, "model_diff", &pair),
            call(2, "model_diff", &with("json", json!(true))),
            call(3, "model_diff", &with("tolerance", json!(1))),
            call(4, "model_diff", &with("tolerance", json!("0"))),
            call(5, "model_diff", &with("tolerance", json!(-1))),
            call(6, "model_diff", &with("tolerance", json!("NaN"))),
            call(7, "model_diff", &with("tolerance", json!(true))),
            call(8, "model_diff", &json!({"a":"a.p3d"})),
            call(9, "model_diff", &json!({"a":"a.p3d","b":"none.p3d"})),
        ],
        tmp.path(),
    );
    let moved = "LOD 0 (Geometry): points: 1 of 3 differ, at most 0.25 m, first 2: (0, 0, 0) != \
                 (0, 0.25, 0)\n1 difference";
    assert_eq!(text(&r.replies[0]), moved);
    // differences are a normal result
    assert!(!is_error(&r.replies[0]));
    let answer: Value = serde_json::from_str(text(&r.replies[1])).expect("JSON");
    assert_eq!(answer["schema"], 1);
    assert_eq!(answer["equal"], false);
    assert_eq!(answer["differences"][0]["what"], "points");
    assert!(!is_error(&r.replies[1]));
    assert_eq!(text(&r.replies[2]), "no differences (tolerance 1)");
    assert_eq!(text(&r.replies[3]), moved);
    for reply in &r.replies[4..6] {
        assert!(is_error(reply), "{}", r.stdout);
        assert!(
            text(reply).starts_with("tolerance must be a number of 0 or more"),
            "{}",
            text(reply)
        );
    }
    for reply in &r.replies[6..] {
        assert!(is_error(reply), "{}", r.stdout);
    }
    assert!(
        text(&r.replies[8]).starts_with("none.p3d: "),
        "{}",
        r.stdout
    );
}

#[test]
fn mcp_model_diff_reads_a_long_result_in_parts() {
    let tmp = tempfile::tempdir().expect("tmp");
    let write = |name: &str, tags: u32| {
        let mut lod = LOD::new(1.0);
        lod.taggs = (0..tags)
            .map(|i| Tagg::new(1, format!("selection{i:05}"), Vec::new()))
            .collect();
        let mut model = P3D::new(0x101);
        model.lods.push(lod);
        let mut bytes = Vec::new();
        model.write(&mut bytes).expect("write MLOD");
        fs::write(tmp.path().join(name), bytes).expect("write");
    };
    write("a.p3d", 5000);
    write("b.p3d", 0);
    let args = |key: &str, value: u32| {
        let mut args = json!({"a":"a.p3d","b":"b.p3d"});
        args[key] = json!(value);
        args
    };
    let r = run(
        &[
            call(1, "model_diff", &json!({"a":"a.p3d","b":"b.p3d"})),
            call(2, "model_diff", &args("offset", 200_000)),
            call(3, "model_diff", &args("length", 100)),
        ],
        tmp.path(),
    );
    let first = text(&r.replies[0]);
    assert!(
        first.contains("call again with offset=200000]"),
        "not cut: {}",
        first.len()
    );
    let second = text(&r.replies[1]);
    assert!(second.contains("\n5000 differences\n"), "{second}");
    let short = text(&r.replies[2]);
    assert!(short.contains("showing bytes 0-100 of "), "{short}");
}

#[test]
fn mcp_model_check_returns_findings() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("a.p3d"), model_without_component()).expect("write");
    let r = run(
        &[
            call(1, "model_check", &json!({"paths":["a.p3d"]})),
            call(2, "model_check", &json!({"paths":["a.p3d"],"notes":true})),
            call(3, "model_check", &json!({"paths":["a.p3d"],"json":true})),
            call(4, "model_check", &json!({"paths":"a.p3d"})),
            call(5, "model_check", &json!({})),
        ],
        tmp.path(),
    );
    let plain = text(&r.replies[0]);
    assert!(!is_error(&r.replies[0]), "{plain}");
    let lines: Vec<&str> = plain.lines().collect();
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("a.p3d: error: LOD 0 (Geometry): ")
                && l.ends_with("[model-no-component]")),
        "{plain}"
    );
    assert!(!plain.contains("note: "), "{plain}");
    assert!(plain.contains("\nchecked 1 model: "), "{plain}");
    assert!(
        lines
            .last()
            .is_some_and(|l| l.starts_with("the check found ")),
        "{plain}"
    );
    assert!(
        text(&r.replies[1]).contains("a.p3d: note: "),
        "{}",
        r.stdout
    );
    let answer: Value = serde_json::from_str(text(&r.replies[2])).expect("JSON");
    assert_eq!(answer["models"][0]["path"], "a.p3d");
    assert!(!is_error(&r.replies[2]));
    for reply in &r.replies[3..] {
        assert!(is_error(reply), "{}", r.stdout);
    }
}

#[test]
fn mcp_model_check_needs_no_install() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::create_dir(tmp.path().join("empty")).expect("mkdir");
    let none = tmp.path().join("none");
    let r = run_raw(
        lines(&[call(1, "model_check", &json!({"paths":["empty"]}))]),
        &[("STEAM_ROOT", &none), ("HOME", tmp.path())],
        tmp.path(),
    );
    assert!(is_error(&r.replies[0]), "{}", r.stdout);
    assert_eq!(
        text(&r.replies[0]),
        "checked 0 models: 0 errors, 0 warnings, 0 notes\nno models to check"
    );
}

#[test]
fn mcp_model_check_require_lods_makes_a_missing_lod_an_error() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("a.p3d"), model_without_component()).expect("write");
    let r = run(
        &[
            call(
                1,
                "model_check",
                &json!({"paths":["a.p3d"], "require_lods":["fire-geometry", "memory"]}),
            ),
            call(
                2,
                "model_check",
                &json!({"paths":["a.p3d"], "require_lods":["geo"]}),
            ),
        ],
        tmp.path(),
    );
    let found = text(&r.replies[0]);
    // a missing LOD is a finding, not a failure of the tool
    assert!(!is_error(&r.replies[0]), "{found}");
    assert!(
        found.lines().any(|line| line
            == "a.p3d: error: the model has no Memory LOD and no Fire Geometry LOD, which must be \
                there [model-no-lod]"),
        "{found}"
    );
    // a wrong name is a usage error, before a model is read
    assert!(is_error(&r.replies[1]), "{}", r.stdout);
    assert!(
        text(&r.replies[1]).starts_with(
            "require_lods must be visual, view-gunner, view-pilot, view-cargo, shadow-volume, \
             geometry, memory, land-contact, roadway, paths, hit-points, view-geometry or \
             fire-geometry, not \"geo\""
        ),
        "{}",
        text(&r.replies[1])
    );
}

#[test]
fn mcp_model_check_profile_with_a_wrong_name_is_an_error() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("a.p3d"), model_without_component()).expect("write");
    let r = run(
        &[
            call(
                1,
                "model_check",
                &json!({"paths":["a.p3d"], "profile":"boat"}),
            ),
            call(
                2,
                "model_check",
                &json!({"paths":["a.p3d"], "profile":"vehicle", "notes": true}),
            ),
        ],
        tmp.path(),
    );
    // The findings of the profile never make the call fail.
    assert!(!is_error(&r.replies[1]), "{}", r.stdout);
    let found = text(&r.replies[1]);
    assert!(
        found.contains("the LOD has no property \"class\" = \"vehicle\" [model-vehicle-class]"),
        "{found}"
    );
    // A wrong name is a usage error, before a model is read, and it names the argument of the tool.
    assert!(is_error(&r.replies[0]), "{}", r.stdout);
    assert!(
        text(&r.replies[0]).starts_with("profile must be vehicle, not \"boat\""),
        "{}",
        text(&r.replies[0])
    );
}

/// A box of 1 m in a Geometry LOD and in a Fire Geometry LOD, with the selection `slot` in the
/// Fire Geometry LOD.
fn vehicle_with_slot(slot: &str) -> Vec<u8> {
    const SIDES: [[u32; 4]; 6] = [
        [2, 6, 4, 0],
        [5, 7, 3, 1],
        [4, 5, 1, 0],
        [3, 7, 6, 2],
        [1, 3, 2, 0],
        [6, 7, 5, 4],
    ];
    let mut lod = LOD::new(1.0e13);
    lod.points = (0..8u32)
        .map(|corner| {
            let mut point = Point::new();
            point.coords = (
                f32::from(u8::try_from(corner & 1).expect("one bit")),
                f32::from(u8::try_from((corner >> 1) & 1).expect("one bit")),
                f32::from(u8::try_from((corner >> 2) & 1).expect("one bit")),
            );
            point
        })
        .collect();
    lod.face_normals.push((0.0, 0.0, 0.0));
    for side in SIDES {
        let mut face = Face::new();
        face.material = "m.rvmat".into();
        face.vertices = side
            .iter()
            .map(|&index| {
                let mut vertex = Vertex::new();
                vertex.point_index = index;
                vertex
            })
            .collect();
        lod.faces.push(face);
    }
    let mut geometry = lod.clone();
    geometry.resolution = 1.0e13;
    geometry
        .taggs
        .push(Tagg::new(1, "Component01", vec![1; 14]));
    let mut fire = lod;
    fire.resolution = 7.0e15;
    fire.taggs.push(Tagg::new(1, "Component01", vec![1; 14]));
    fire.taggs.push(Tagg::new(1, slot, vec![1; 14]));
    let mut model = P3D::new(0x101);
    model.lods.push(geometry);
    model.lods.push(fire);
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    bytes
}

/// A `config.cpp` with the slot `wheel_1_1`, which selects `selection`.
fn wheel_config(selection: &str) -> String {
    format!(
        r#"class CfgSlots {{
    class Slot_Wheel_1_1 {{
        name = "wheel_1_1";
        selection = "{selection}";
    }};
}};
class CfgVehicles {{
    class Car {{
        class SimulationModule {{
            class Axles {{
                class Front {{
                    class Left {{
                        inventorySlot = "wheel_1_1";
                    }};
                }};
            }};
        }};
    }};
}};
"#
    )
}

#[test]
fn mcp_model_check_reads_the_wheel_slots_of_a_config() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("car.p3d"), vehicle_with_slot("wheel_1_1")).expect("write");
    fs::write(tmp.path().join("config.cpp"), wheel_config("wheel_1_1")).expect("write");
    fs::write(tmp.path().join("other.cpp"), wheel_config("wheel_2_1")).expect("write");
    let r = run(
        &[
            call(
                1,
                "model_check",
                &json!({"paths":["car.p3d"], "profile":"vehicle", "config":"config.cpp"}),
            ),
            call(
                2,
                "model_check",
                &json!({"paths":["car.p3d"], "profile":"vehicle", "config":"other.cpp"}),
            ),
            // the config needs the profile of a vehicle
            call(
                3,
                "model_check",
                &json!({"paths":["car.p3d"], "config":"config.cpp"}),
            ),
        ],
        tmp.path(),
    );
    let found = text(&r.replies[0]);
    assert!(!found.contains("model-vehicle-wheel-slot"), "{found}");
    assert!(!is_error(&r.replies[0]), "{found}");
    let found = text(&r.replies[1]);
    assert!(
        found.contains("no Fire Geometry selection with a face for wheel slot \"wheel_2_1\""),
        "{found}"
    );
    // A wrong use of the arguments is a usage error, before a model is read.
    assert!(is_error(&r.replies[2]), "{}", r.stdout);
    assert_eq!(text(&r.replies[2]), "config needs profile vehicle");
}

#[test]
fn mcp_model_check_fails_when_a_named_path_was_not_checked() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("a.p3d"), model_without_component()).expect("write");
    fs::create_dir(tmp.path().join("empty")).expect("mkdir");
    fs::create_dir(tmp.path().join("mixed")).expect("mkdir");
    fs::write(tmp.path().join("mixed/a.p3d"), model_without_component()).expect("write");
    fs::write(tmp.path().join("mixed/bad.p3d"), b"MLOD").expect("write");
    let cases = [
        (json!({"paths": ["a.p3d"]}), false),
        (json!({"paths": ["a.p3d", "none.p3d"]}), true),
        (json!({"paths": ["a.p3d", "none.p3d"], "json": true}), true),
        (json!({"paths": ["empty"]}), true),
        (json!({"paths": ["empty"], "json": true}), true),
        // a bad file in a folder is a finding of the folder
        (json!({"paths": ["mixed"]}), false),
    ];
    let calls: Vec<_> = (1..)
        .zip(&cases)
        .map(|(id, (args, _))| call(id, "model_check", args))
        .collect();
    let r = run(&calls, tmp.path());
    for (reply, (args, wanted)) in r.replies.iter().zip(&cases) {
        assert_eq!(is_error(reply), *wanted, "{args}: {}", text(reply));
    }
    assert!(
        text(&r.replies[1]).contains("[model-no-component]"),
        "{}",
        r.stdout
    );
}

#[test]
fn mcp_model_check_reads_a_long_result_in_parts() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("a.p3d"), model_without_component()).expect("write");
    // the same model many times: each time gives its lines again
    let paths = vec!["a.p3d"; 1000];
    let r = run(
        &[
            call(1, "model_check", &json!({"paths": paths})),
            call(
                2,
                "model_check",
                &json!({"paths": paths, "offset": 200_000}),
            ),
            call(3, "model_check", &json!({"paths": paths, "length": 100})),
        ],
        tmp.path(),
    );
    let first = text(&r.replies[0]);
    assert!(
        first.contains("call again with offset=200000]"),
        "not cut: {}",
        first.len()
    );
    let second = text(&r.replies[1]);
    assert!(second.contains("\nchecked 1000 models: "), "{second}");
    assert!(second.contains("\nthe check found "), "{second}");
    let short = text(&r.replies[2]);
    assert!(short.contains("showing bytes 0-100 of "), "{short}");
}

#[test]
fn mcp_model_edit() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("a.p3d"), model_without_component()).expect("write");
    let edit = json!({
        "source": "a.p3d",
        "target": "b.p3d",
        "mass": 6,
        "memory_points": ["axis=1,2,3"],
    });
    let with = |key: &str, value: Value| {
        let mut args = edit.clone();
        args[key] = value;
        args
    };
    let r = run(
        &[
            call(1, "model_edit", &edit),
            call(2, "model_edit", &edit),
            call(3, "model_edit", &with("force", json!(true))),
            call(4, "model_edit", &json!({"source":"a.p3d","target":"c.p3d"})),
            call(5, "model_edit", &{
                let mut args = with("mass", json!("NaN"));
                args["target"] = json!("e.p3d");
                args
            }),
            call(6, "model_edit", &{
                let mut args = with("memory_points", json!("axis=1,2,3"));
                args["target"] = json!("f.p3d");
                args
            }),
            call(
                7,
                "model_edit",
                &json!({"source":"a.p3d","target":"d.p3d","from_blender":true,
                    "double_sided":true,"triangulate":true,"add_proxies":["x=0,0,0"],
                    "remove_proxies":["proxy:none.001"]}),
            ),
        ],
        tmp.path(),
    );
    let done = "mass: 6 kg on 3 points of LOD 0 (Geometry)\n\
                memory point: \"axis\" is point 0 of LOD 1 (Memory) at (1, 2, 3)";
    assert_eq!(text(&r.replies[0]), done);
    assert!(!is_error(&r.replies[0]));
    assert!(is_error(&r.replies[1]), "the target exists: {}", r.stdout);
    assert_eq!(text(&r.replies[2]), done);
    assert!(is_error(&r.replies[3]));
    assert!(text(&r.replies[3]).contains("no edit is given"));
    for reply in &r.replies[4..] {
        assert!(is_error(reply), "{}", r.stdout);
    }
    assert!(
        text(&r.replies[4]).contains("mass"),
        "{}",
        text(&r.replies[4])
    );
    assert!(!tmp.path().join("c.p3d").exists());
    assert!(!tmp.path().join("e.p3d").exists());
    assert!(
        text(&r.replies[5]).contains("memory_points"),
        "{}",
        text(&r.replies[5])
    );
    assert!(!tmp.path().join("f.p3d").exists());
    assert!(!tmp.path().join("d.p3d").exists());

    // the edits of a visual LOD
    let mut model =
        P3D::read(&mut std::io::Cursor::new(model_without_component())).expect("read MLOD");
    model.lods[0].resolution = 1.0;
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    fs::write(tmp.path().join("v.p3d"), bytes).expect("write");
    let r = run(
        &[call(
            1,
            "model_edit",
            &json!({"source":"v.p3d","target":"w.p3d","from_blender":true,"double_sided":true,
                "triangulate":true,"add_proxies":["x=1,2,3"]}),
        )],
        tmp.path(),
    );
    assert_eq!(
        text(&r.replies[0]),
        "from-blender: converted 1 LOD\n\
         double-sided: 1 face added in 1 visual LOD\n\
         triangulate: 0 quads split in 0 LODs\n\
         add-proxy: \"proxy:x.001\" at (1, 2, 3) in 1 visual LOD"
    );
    assert!(!is_error(&r.replies[0]));
}

#[test]
fn mcp_model_edit_moves() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("a.p3d"), model_without_component()).expect("write");
    let r = run(
        &[
            call(
                1,
                "model_edit",
                &json!({"source":"a.p3d","target":"b.p3d","scale":2,
                    "rotate":["y=90"],"move":"1,2,3"}),
            ),
            call(
                2,
                "model_edit",
                &json!({"source":"a.p3d","target":"c.p3d","move":"1,2,3","weighted":true}),
            ),
            call(
                3,
                "model_edit",
                &json!({"source":"a.p3d","target":"d.p3d","rotate":["y=90"],"only_lods":["9"]}),
            ),
        ],
        tmp.path(),
    );
    assert_eq!(
        text(&r.replies[0]),
        "scale: 2\nrotate: 90 degrees around y\nmove: (1, 2, 3)\nmoved 3 points of 1 LOD"
    );
    assert!(!is_error(&r.replies[0]));
    let bytes = fs::read(tmp.path().join("b.p3d")).expect("read b.p3d");
    let model = P3D::read(&mut std::io::Cursor::new(bytes)).expect("read MLOD");
    // the points are at the zero, so only the move changes them
    assert_eq!(
        <[f32; 3]>::from(model.lods[0].points[0].coords),
        [1.0, 2.0, 3.0]
    );
    assert!(is_error(&r.replies[1]), "{}", r.stdout);
    assert!(
        text(&r.replies[1]).contains("--weighted needs --only-selection"),
        "{}",
        text(&r.replies[1])
    );
    assert!(is_error(&r.replies[2]), "{}", r.stdout);
    assert!(
        text(&r.replies[2]).contains("--only-lod: the model has no LOD \"9\""),
        "{}",
        text(&r.replies[2])
    );
    for name in ["c.p3d", "d.p3d"] {
        assert!(!tmp.path().join(name).exists(), "{name}");
    }
}

#[test]
fn mcp_model_edit_moves_and_turns_proxies() {
    let tmp = tempfile::tempdir().expect("tmp");
    let mut model =
        P3D::read(&mut std::io::Cursor::new(model_without_component())).expect("read MLOD");
    // a visual LOD, which is where a proxy goes
    model.lods[0].resolution = 1.0;
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    fs::write(tmp.path().join("a.p3d"), bytes).expect("write");
    let r = run(
        &[
            call(
                1,
                "model_edit",
                &json!({"source":"a.p3d","target":"w.p3d",
                    "add_proxies":["x=0,1,0;1,0,0;0,1,0"]}),
            ),
            call(
                2,
                "model_edit",
                &json!({"source":"w.p3d","target":"y.p3d",
                    "move_proxies":["proxy:x.001=1,2,3"]}),
            ),
            call(
                3,
                "model_edit",
                &json!({"source":"y.p3d","target":"z.p3d",
                    "turn_proxies":["proxy:x.001=0,0,1;0,1,0"]}),
            ),
            call(
                4,
                "model_edit",
                &json!({"source":"z.p3d","target":"e.p3d",
                    "turn_proxies":["proxy:x.001=0,0,1;0,0,1"]}),
            ),
        ],
        tmp.path(),
    );
    assert_eq!(
        text(&r.replies[0]),
        "add-proxy: \"proxy:x.001\" at (0, 1, 0) forward (1, 0, 0), up (0, 1, 0) in 1 visual LOD"
    );
    assert_eq!(
        text(&r.replies[1]),
        "move-proxy: \"proxy:x.001\" at (1, 2, 3) in LOD 0 (Resolution 1)"
    );
    assert_eq!(
        text(&r.replies[2]),
        "turn-proxy: \"proxy:x.001\" forward (0, 0, 1), up (0, 1, 0) in LOD 0 (Resolution 1)"
    );
    for reply in &r.replies[..3] {
        assert!(!is_error(reply), "{}", r.stdout);
    }
    assert!(is_error(&r.replies[3]), "{}", r.stdout);
    assert!(
        text(&r.replies[3]).contains("it must be from 0.1 to 179.9"),
        "{}",
        text(&r.replies[3])
    );
    assert!(!tmp.path().join("e.p3d").exists());

    let bytes = fs::read(tmp.path().join("z.p3d")).expect("read z.p3d");
    let model = P3D::read(&mut std::io::Cursor::new(bytes)).expect("read MLOD");
    let proxy = model.lods[0].proxy("proxy:x.001").expect("proxy");
    assert_eq!(proxy.position, [1.0, 2.0, 3.0]);
    assert_eq!(
        proxy.engine_frame(),
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
    );
}

#[test]
fn mcp_model_edit_sets_and_removes_properties() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("a.p3d"), model_without_component()).expect("write");
    let r = run(
        &[
            call(
                1,
                "model_edit",
                &json!({"source":"a.p3d","target":"p.p3d",
                    "properties":["autocenter=0","class=house"]}),
            ),
            call(
                2,
                "model_edit",
                &json!({"source":"p.p3d","target":"q.p3d","properties":["class=vehicle"],
                    "remove_properties":["class"],"property_lod":"geometry"}),
            ),
            call(
                3,
                "model_edit",
                &json!({"source":"a.p3d","target":"r.p3d","properties":["a=\u{0}"]}),
            ),
        ],
        tmp.path(),
    );
    assert_eq!(
        text(&r.replies[0]),
        "property: \"autocenter\" = \"0\" in LOD 0 (Geometry)\n\
         property: \"class\" = \"house\" in LOD 0 (Geometry)"
    );
    assert_eq!(
        text(&r.replies[1]),
        "remove-property: \"class\" removed from LOD 0 (Geometry)\n\
         property: \"class\" = \"vehicle\" in LOD 0 (Geometry)"
    );
    // core refuses the NUL in a name or a value
    assert!(is_error(&r.replies[2]), "{}", r.stdout);
    assert!(
        text(&r.replies[2]).contains("contains a NUL"),
        "{}",
        text(&r.replies[2])
    );
    assert!(!tmp.path().join("r.p3d").exists());
}

#[test]
fn mcp_model_edit_adds_boxes() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("a.p3d"), model_without_component()).expect("write");
    let r = run(
        &[
            call(
                1,
                "model_edit",
                &json!({"source":"a.p3d","target":"b.p3d",
                    "add_boxes":["geometry=0,0,0;1,1,1"],
                    "box_material":"dz\\data\\data\\penetration\\wood.rvmat"}),
            ),
            call(
                2,
                "model_edit",
                &json!({"source":"a.p3d","target":"c.p3d","box_material":"x.rvmat"}),
            ),
            call(
                3,
                "model_edit",
                &json!({"source":"a.p3d","target":"d.p3d","add_boxes":["visual=0,0,0;1,1,1"]}),
            ),
            call(
                4,
                "model_edit",
                &json!({"source":"a.p3d","target":"e.p3d","add_boxes":["geometry=0,0,0;1,0,1"]}),
            ),
        ],
        tmp.path(),
    );
    assert_eq!(
        text(&r.replies[0]),
        "add-box: \"Component01\" in LOD 0 (Geometry), from (0, 0, 0) to (1, 1, 1)"
    );
    assert!(!is_error(&r.replies[0]), "{}", r.stdout);
    for (reply, wanted) in [
        (&r.replies[1], "--box-material needs --add-box"),
        (&r.replies[2], "is not a collision LOD"),
        (&r.replies[3], "not above 1 mm"),
    ] {
        assert!(is_error(reply), "{}", r.stdout);
        assert!(text(reply).contains(wanted), "{wanted}: {}", text(reply));
    }
    for name in ["c.p3d", "d.p3d", "e.p3d"] {
        assert!(!tmp.path().join(name).exists(), "{name}");
    }
}

#[test]
fn mcp_model_edit_copies_a_collision_lod() {
    let tmp = tempfile::tempdir().expect("tmp");
    let mut bytes = Vec::new();
    collision_lods::house_model()
        .write(&mut bytes)
        .expect("write MLOD");
    fs::write(tmp.path().join("a.p3d"), bytes).expect("write");
    let r = run(
        &[
            call(
                1,
                "model_edit",
                &json!({"source":"a.p3d","target":"b.p3d",
                    "copy_lods":["geometry=view-geometry"],
                    "material":"dz\\data\\data\\penetration\\metal.rvmat"}),
            ),
            call(
                2,
                "model_edit",
                &json!({"source":"a.p3d","target":"c.p3d",
                    "copy_lods":["geometry=fire-geometry"]}),
            ),
            call(
                3,
                "model_edit",
                &json!({"source":"a.p3d","target":"d.p3d","material":"x.rvmat"}),
            ),
            call(
                4,
                "model_edit",
                &json!({"source":"a.p3d","target":"e.p3d",
                    "copy_lods":["geometry=view-geometry"],"material":"x\u{0}.rvmat"}),
            ),
        ],
        tmp.path(),
    );
    assert_eq!(
        text(&r.replies[0]),
        "copy-lod: LOD 1 (Geometry) to LOD 2 (View Geometry) (7 faces)"
    );
    assert!(!is_error(&r.replies[0]), "{}", r.stdout);
    // a copy without a material is no error: the face without one stays without one
    assert_eq!(
        text(&r.replies[1]),
        "copy-lod: LOD 1 (Geometry) to LOD 2 (Fire Geometry) (7 faces)"
    );
    assert!(!is_error(&r.replies[1]), "{}", r.stdout);
    for (reply, wanted) in [
        (&r.replies[2], "--material needs --copy-lod"),
        (&r.replies[3], "contains a NUL"),
    ] {
        assert!(is_error(reply), "{}", r.stdout);
        assert!(text(reply).contains(wanted), "{wanted}: {}", text(reply));
    }
    for name in ["d.p3d", "e.p3d"] {
        assert!(!tmp.path().join(name).exists(), "{name}");
    }
    // the copy has the tags of the source, and the material only on the face that had none
    let bytes = fs::read(tmp.path().join("b.p3d")).expect("read b.p3d");
    let model = P3D::read(&mut std::io::Cursor::new(bytes)).expect("read MLOD");
    assert_eq!(model.lods.len(), 3);
    let copied = &model.lods[2];
    assert_eq!(copied.kind(), Some(LodKind::ViewGeometry));
    assert_eq!(copied.points.len(), collision_lods::POINTS);
    assert_eq!(
        copied.faces[3].material,
        "dz\\data\\data\\penetration\\metal.rvmat"
    );
    assert_eq!(copied.faces[0].material, collision_lods::MATERIAL);
    assert_eq!(copied.faces[6].material, "");
    assert!(copied.selections().contains(&"Component01"));
    // the copy without a material has the empty material of the source
    let bytes = fs::read(tmp.path().join("c.p3d")).expect("read c.p3d");
    let model = P3D::read(&mut std::io::Cursor::new(bytes)).expect("read MLOD");
    let copied = &model.lods[2];
    assert_eq!(copied.kind(), Some(LodKind::FireGeometry));
    assert_eq!(copied.faces[3].material, "");
    assert_eq!(copied.faces[0].material, collision_lods::MATERIAL);
}

/// A model with two visual LODs, each a triangle.
fn triangle_model() -> Vec<u8> {
    let mut lod = LOD::new(1.0);
    lod.points = (0..3).map(|_| Point::new()).collect();
    lod.points[1].coords = (1.0, 0.0, 0.0);
    lod.points[2].coords = (0.0, 1.0, 0.0);
    lod.face_normals.push((0.0, 0.0, -1.0));
    let mut face = Face::new();
    face.vertices = (0..3)
        .map(|index| {
            let mut vertex = Vertex::new();
            vertex.point_index = index;
            vertex
        })
        .collect();
    lod.faces.push(face);
    let mut model = P3D::new(0x101);
    let mut second = lod.clone();
    second.resolution = 2.0;
    model.lods = vec![lod, second];
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    bytes
}

#[test]
fn mcp_export_writes_a_glb_file() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("a.p3d"), triangle_model()).expect("write");
    let r = run(
        &[
            call(
                1,
                "model_export",
                &json!({"source":"a.p3d","target":"a.GLB"}),
            ),
            call(
                2,
                "model_export",
                &json!({"source":"a.p3d","target":"a.GLB"}),
            ),
            call(
                3,
                "model_export",
                &json!({"source":"a.p3d","target":"a.GLB","force":true,"lods":["0"]}),
            ),
            call(
                4,
                "model_export",
                &json!({"source":"a.p3d","target":"b.glb","lods":["visual"]}),
            ),
        ],
        tmp.path(),
    );
    assert!(!is_error(&r.replies[0]), "{}", text(&r.replies[0]));
    assert_eq!(text(&r.replies[0]), "exported a.p3d to a.GLB");
    let bytes = fs::read(tmp.path().join("a.GLB")).expect("read");
    assert!(bytes.starts_with(b"glTF"), "{}", text(&r.replies[0]));
    assert!(is_error(&r.replies[1]), "the target exists");
    assert!(!is_error(&r.replies[2]), "{}", text(&r.replies[2]));
    // One LOD is enough for a GLB file, and two are one too many.
    assert!(is_error(&r.replies[3]), "{}", text(&r.replies[3]));
    assert!(
        text(&r.replies[3]).contains("a GLB file has one LOD"),
        "{}",
        text(&r.replies[3])
    );
    assert!(!tmp.path().join("b.glb").exists());
}

#[test]
fn mcp_export_and_import() {
    let tmp = tempfile::tempdir().expect("tmp");
    let model = model_without_component();
    fs::write(tmp.path().join("a.p3d"), &model).expect("write");
    // a model with a JSON text of more than 200000 bytes
    let mut large = P3D::read(&mut std::io::Cursor::new(model.clone())).expect("read MLOD");
    let point = large.lods[0].points[0].clone();
    large.lods[0].points.resize(20_000, point);
    large.lods[0].taggs.clear();
    // a Memory LOD, whose JSON text is short
    let mut memory = LOD::new(1.0e15);
    memory.points = vec![Point::new(); 3];
    memory.face_normals.push((0.0, 0.0, 0.0));
    let mut face = Face::new();
    face.vertices = (0..3)
        .map(|index| {
            let mut vertex = Vertex::new();
            vertex.point_index = index;
            vertex
        })
        .collect();
    memory.faces.push(face);
    large.lods.push(memory);
    let mut bytes = Vec::new();
    large.write(&mut bytes).expect("write MLOD");
    fs::write(tmp.path().join("large.p3d"), bytes).expect("write");
    fs::write(tmp.path().join("bad.json"), "{").expect("write");

    let file = json!({"source":"a.p3d","target":"a.json"});
    let back = json!({"source":"a.json","target":"b.p3d"});
    let r = run(
        &[
            call(1, "model_export", &json!({"source":"a.p3d"})),
            call(2, "model_export", &file),
            call(3, "model_export", &file),
            call(
                4,
                "model_export",
                &json!({"source":"a.p3d","target":"a.json","force":true}),
            ),
            call(5, "model_import", &back),
            call(6, "model_import", &back),
            call(
                7,
                "model_import",
                &json!({"source":"a.json","target":"b.p3d","force":true}),
            ),
            call(
                8,
                "model_import",
                &json!({"source":"bad.json","target":"c.p3d"}),
            ),
            call(9, "model_export", &json!({"source":"large.p3d"})),
            call(
                10,
                "model_export",
                &json!({"source":"large.p3d","target":"large.json"}),
            ),
            call(
                11,
                "model_export",
                &json!({"source":"large.p3d","lods":["memory"]}),
            ),
            call(
                12,
                "model_export",
                &json!({"source":"large.p3d","no_proxies":true}),
            ),
        ],
        tmp.path(),
    );
    let json = fs::read_to_string(tmp.path().join("a.json")).expect("read");
    assert_eq!(text(&r.replies[0]), json);
    assert_eq!(text(&r.replies[1]), "exported a.p3d to a.json");
    assert!(is_error(&r.replies[2]), "the target exists: {}", r.stdout);
    assert_eq!(text(&r.replies[3]), "exported a.p3d to a.json");
    assert_eq!(text(&r.replies[4]), "imported a.json to b.p3d");
    assert!(is_error(&r.replies[5]), "the target exists: {}", r.stdout);
    assert_eq!(text(&r.replies[6]), "imported a.json to b.p3d");
    assert_eq!(fs::read(tmp.path().join("b.p3d")).expect("read"), model);
    assert!(is_error(&r.replies[7]));
    assert!(text(&r.replies[7]).contains("bad.json: invalid model JSON:"));
    assert!(!tmp.path().join("c.p3d").exists());
    assert!(is_error(&r.replies[8]));
    assert!(
        text(&r.replies[8])
            .contains("more than 200000 bytes; give a target, or select LODs with lods"),
        "{}",
        text(&r.replies[8])
    );
    assert!(!is_error(&r.replies[9]), "{}", text(&r.replies[9]));
    // A text of some LODs is short enough for the answer, and it says that it is partial.
    assert!(!is_error(&r.replies[10]), "{}", text(&r.replies[10]));
    let partial: Value = serde_json::from_str(text(&r.replies[10])).expect("JSON");
    assert_eq!(partial["partial"], json!(true));
    assert_eq!(partial["lods"].as_array().expect("LODs").len(), 1);
    assert_eq!(partial["lods"][0]["index"], json!(1));
    assert_eq!(partial["lods"][0]["resolution"], json!(1.0e15));
    // The many points of the other LOD are the error, also without the proxies.
    assert!(is_error(&r.replies[11]), "{}", text(&r.replies[11]));
}

#[test]
fn mcp_model_edit_sets_the_points_of_an_axis() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("a.p3d"), model_without_component()).expect("write");
    let edit = |target: &str, points: &str| json!({"source":"a.p3d","target":target,"memory_points":[points]});
    let r = run(
        &[
            call(1, "model_edit", &edit("b.p3d", "axis=1,2,3;4,5,6")),
            call(2, "model_edit", &edit("c.p3d", "axis=1,2,3;")),
            call(3, "model_edit", &edit("d.p3d", "axis=;1,2,3")),
            // the axis of b.p3d: one position is not enough, and the error shows the form
            call(
                4,
                "model_edit",
                &json!({"source":"b.p3d","target":"e.p3d","memory_points":["axis=1,2,3"]}),
            ),
        ],
        tmp.path(),
    );
    assert_eq!(
        text(&r.replies[0]),
        "memory point: \"axis\" is points 0, 1 of LOD 1 (Memory) at (1, 2, 3), (4, 5, 6)"
    );
    assert!(!is_error(&r.replies[0]));
    for (reply, target) in r.replies[1..3].iter().zip(["c.p3d", "d.p3d"]) {
        assert!(is_error(reply), "{}", r.stdout);
        assert!(text(reply).contains("--memory-point"), "{}", text(reply));
        assert!(!tmp.path().join(target).exists());
    }
    // the hint names the value and the argument of this tool
    let err = text(&r.replies[3]);
    assert!(is_error(&r.replies[3]), "{}", r.stdout);
    for part in [
        "axis",
        "--memory-point \"axis=x,y,z;x,y,z\"",
        "memory_points",
    ] {
        assert!(err.contains(part), "{part}: {err}");
    }
    assert!(!tmp.path().join("e.p3d").exists());
}
