//! Script sources of the installed game and mods: the PBOs and the script index.
//!
//! The mod selection and the installed mods are [`dayzmake_core::index::mods`]; this module reads the `.c`
//! entries and builds the index from them.
//!
//! PBO bytes, prefixes and entry names are untrusted. Text is read lossily, entries and prefixes that fail
//! [`safe_relative_path`] are skipped with a warning, and no file system path is ever built from PBO content.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Cursor, Error};
use std::path::Path;

use dayzmake_core::config::Config;
use dayzmake_core::error;
use dayzmake_core::error::printable;
pub use dayzmake_core::index::mods::{
    InstalledMod, ModFolder, ModSource, ModSpec, installed_mod_folders, installed_mods,
    installed_source, match_installed, match_mod_folder, meta_name, parse_mods, resolve_mod,
};
use dayzmake_core::pbo::{PBO, safe_relative_path};
use dayzmake_core::warning::{Warning, WarningSink};

use super::model::{ApiIndex, Module};
use super::parse::{ScriptFile, active_defines, collect_defines, index_scripts};
use super::steam::Branch;

/// Whether `name` is a `.c` script entry.
fn is_script(name: &str) -> bool {
    Path::new(&name.replace('\\', "/"))
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("c"))
}

/// Whether `name` is the config of a PBO (`config.bin` or `config.cpp` at the top level).
fn is_config(name: &str) -> bool {
    name.eq_ignore_ascii_case("config.bin") || name.eq_ignore_ascii_case("config.cpp")
}

/// The decoded text of the selected entries of a PBO; `.c` entries with an unsafe name and entries that
/// cannot be read are skipped with a warning. Config entries come back as (name, bytes) in `config`.
struct Selected {
    prefix_ext: Option<String>,
    config: Vec<(String, Vec<u8>)>,
    texts: Vec<(String, String)>,
}

/// Read the `.c` entries and the config of a PBO by seeking to them; the rest of the PBO is never read.
fn read_selected(
    path: &Path,
    origin: &str,
    with_config: bool,
    warnings: &mut dyn WarningSink,
) -> Result<Selected, Error> {
    let mut file =
        File::open(path).map_err(|e| error!("{}: {e}", printable(&path.display().to_string())))?;
    let sel = PBO::read_entries(&mut file, |n| is_script(n) || (with_config && is_config(n)))
        .map_err(|e| error!("{}: {e}", printable(&path.display().to_string())))?;
    let mut out = Selected {
        prefix_ext: sel.header_extension("prefix").map(str::to_string),
        config: Vec::new(),
        texts: Vec::new(),
    };
    for entry in sel.entries() {
        let name = entry.name().to_string();
        let bytes = match entry.data() {
            Ok(b) => b,
            Err(e) => {
                warnings.warn(
                    Warning::new(
                        Some("api-bad-entry"),
                        format!("cannot read \"{}\": {e}", printable(&name)),
                    )
                    .in_file(origin.to_string()),
                );
                continue;
            }
        };
        if is_config(&name) {
            out.config.push((name, bytes.to_vec()));
        } else if let Some(index_name) = index_entry_name(&name) {
            out.texts
                .push((index_name, String::from_utf8_lossy(bytes).into_owned()));
        } else {
            warnings.warn(
                Warning::new(
                    Some("api-unsafe-entry"),
                    format!("skipping unsafe entry name \"{}\"", printable(&name)),
                )
                .in_file(origin.to_string()),
            );
        }
    }
    Ok(out)
}

/// The name an entry gets in the index: leading, trailing and doubled separators dropped, `\` between
/// components. The index builds no file-system path from it, so only names that could not be one
/// (`.`/`..` components, a drive letter or other `:`, a control character, no name at all) are refused.
pub(crate) fn index_entry_name(name: &str) -> Option<String> {
    let mut parts = Vec::new();
    for part in name.split(['\\', '/']).filter(|p| !p.is_empty()) {
        if part == "." || part == ".." || part.chars().any(|c| c == ':' || c.is_control()) {
            return None;
        }
        parts.push(part);
    }
    (!parts.is_empty()).then(|| parts.join("\\"))
}

/// The PBO prefix and the `.c` entries (index entry name, text) of one script PBO.
pub(crate) type ScriptTexts = (String, Vec<(String, String)>);

/// The `.c` entries of one script PBO as (index entry name, text), read as `api` indexes them, with the PBO
/// prefix in `\` form (`scripts` for the game's `scripts.pbo` when `vanilla`). `None` when the PBO has no
/// scripts or an unsafe prefix (a warning says why).
///
/// # Errors
///
/// Returns an error when the PBO cannot be read.
pub(crate) fn script_texts(
    path: &Path,
    vanilla: bool,
    warnings: &mut dyn WarningSink,
) -> Result<Option<ScriptTexts>, Error> {
    let origin = path.display().to_string();
    let sel = read_selected(path, &origin, false, warnings)?;
    if sel.texts.is_empty() {
        return Ok(None);
    }
    let prefix = if vanilla {
        Some("scripts".to_string())
    } else {
        pbo_prefix(sel.prefix_ext.as_ref(), path, &origin, warnings)
    };
    Ok(prefix.map(|p| (p, sel.texts)))
}

/// Index `dta/scripts.pbo`: one module, prefix `scripts`.
///
/// # Errors
///
/// Returns an error when the PBO cannot be read.
pub fn build_vanilla(
    scripts_pbo: &Path,
    branch: Branch,
    build: &str,
    warnings: &mut dyn WarningSink,
) -> Result<ApiIndex, Error> {
    let origin = scripts_pbo.display().to_string();
    let texts = read_selected(scripts_pbo, &origin, false, warnings)?.texts;
    let files: Vec<ScriptFile<'_>> = texts
        .iter()
        .map(|(path, text)| ScriptFile {
            module: 0,
            path,
            text,
        })
        .collect();
    let mut index = ApiIndex::new("vanilla", "DayZ vanilla scripts", build);
    index.modules.push(Module {
        prefix: "scripts".to_string(),
        pbo: "dta/scripts.pbo".to_string(),
    });
    index_scripts(&files, &active_defines(branch), &mut index);
    Ok(index)
}

/// The `config.bin` (derapified) or `config.cpp` text of a PBO, empty when there is none.
fn config_text(
    config: &[(String, Vec<u8>)],
    origin: &str,
    warnings: &mut dyn WarningSink,
) -> String {
    let find = |wanted: &str| config.iter().find(|(n, _)| n.eq_ignore_ascii_case(wanted));
    if let Some((_, bytes)) = find("config.bin") {
        return match Config::read_rapified(&mut Cursor::new(bytes)).and_then(|c| c.to_string()) {
            Ok(text) => text,
            Err(e) => {
                warnings.warn(
                    Warning::new(
                        Some("api-bad-config"),
                        format!("cannot read config.bin: {e}"),
                    )
                    .in_file(origin.to_string()),
                );
                String::new()
            }
        };
    }
    if let Some((_, bytes)) = find("config.cpp") {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    String::new()
}

/// One readable PBO of a mod.
struct ModPbo {
    prefix: String,
    rel: String,
    config: String,
    texts: Vec<(String, String)>,
}

/// The PBO prefix in `\` form; the file stem when there is none. `None` when it is unsafe.
pub(crate) fn pbo_prefix(
    prefix_ext: Option<&String>,
    path: &Path,
    origin: &str,
    warnings: &mut dyn WarningSink,
) -> Option<String> {
    let prefix = match prefix_ext {
        Some(p) if !p.trim().is_empty() => {
            p.trim().replace('/', "\\").trim_matches('\\').to_string()
        }
        _ => path.file_stem()?.to_string_lossy().into_owned(),
    };
    if safe_relative_path(&prefix).is_none() {
        warnings.warn(
            Warning::new(
                Some("api-unsafe-prefix"),
                format!("skipping PBO with unsafe prefix \"{}\"", printable(&prefix)),
            )
            .in_file(origin.to_string()),
        );
        return None;
    }
    Some(prefix)
}

/// Index the script PBOs of a mod: one module per PBO.
///
/// The defines of the index are those of a dedicated server plus everything the mod's `config.cpp` or
/// `config.bin` files and scripts define.
///
/// # Errors
///
/// Never fails for a bad PBO (it is skipped with a warning); the `Result` is kept for the callers' sake.
pub fn build_mod(
    m: &ModSource,
    branch: Branch,
    warnings: &mut dyn WarningSink,
) -> Result<ApiIndex, Error> {
    let mut pbos: Vec<ModPbo> = Vec::new();
    for path in &m.pbos {
        let origin = path.display().to_string();
        let sel = match read_selected(path, &origin, true, warnings) {
            Ok(sel) => sel,
            Err(e) => {
                warnings.warn(
                    Warning::new(Some("api-bad-pbo"), format!("skipping unreadable PBO: {e}"))
                        .in_file(origin),
                );
                continue;
            }
        };
        if sel.texts.is_empty() && sel.config.is_empty() {
            continue;
        }
        let Some(prefix) = pbo_prefix(sel.prefix_ext.as_ref(), path, &origin, warnings) else {
            continue;
        };
        let rel = path
            .strip_prefix(&m.dir)
            .unwrap_or(path)
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        pbos.push(ModPbo {
            prefix,
            rel,
            config: config_text(&sel.config, &origin, warnings),
            texts: sel.texts,
        });
    }

    let title = meta_name(&m.dir).unwrap_or_else(|| {
        m.dir
            .file_name()
            .map_or_else(|| m.name.clone(), |n| n.to_string_lossy().into_owned())
    });
    let title = match m.workshop {
        Some(id) => format!("{title} (workshop {id})"),
        None => title,
    };
    let mut index = ApiIndex::new(&m.name, &title, branch.name());
    let mut defines: BTreeSet<String> = active_defines(branch);
    let mut files: Vec<ScriptFile<'_>> = Vec::new();
    for (module, p) in pbos.iter().enumerate() {
        index.modules.push(Module {
            prefix: p.prefix.clone(),
            pbo: p.rel.clone(),
        });
        let scripts: Vec<ScriptFile<'_>> = p
            .texts
            .iter()
            .map(|(path, text)| ScriptFile { module, path, text })
            .collect();
        let found = collect_defines(&p.config, &scripts);
        defines.extend(found.iter().cloned());
        if !found.is_empty() {
            index.defines.insert(p.prefix.clone(), found);
        }
        files.extend(scripts);
    }
    index_scripts(&files, &defines, &mut index);
    Ok(index)
}
