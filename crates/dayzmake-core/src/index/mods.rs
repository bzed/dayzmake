//! The mods a user selected and the mods an install has: aliases, workshop ids, directories and names.
//!
//! PBO headers, `meta.cpp` files and directory listings are untrusted. Only the header block of a PBO is read,
//! `meta.cpp` is read with a size cap, and no file-system path is built from PBO content.
//!
//! The library reads no environment variable: the caller gives the Steam libraries
//! ([`SteamOptions`](crate::index::steam::SteamOptions)) and the game directory.

use std::fs::{self, File};
use std::io::{BufReader, Error, ErrorKind, Read};
use std::path::{Path, PathBuf};

use regex::Regex;

use super::cache::dir_hash;
use super::steam::{Branch, find_workshop_dir, is_absent};
use crate::error::printable;
use crate::pbo::PBO;
use crate::warning::{Warning, WarningSink};

/// Mod aliases: name and Steam workshop id.
const ALIASES: [(&str, u64); 4] = [
    ("cf", 1_559_212_036),
    ("cot", 1_564_026_768),
    ("dabs", 2_545_327_648),
    ("expansion", 2_572_331_007),
];

/// Largest `meta.cpp` that is read.
const MAX_META_BYTES: u64 = 1024 * 1024;

/// A mod as named on the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ModSpec {
    /// A well-known mod: alias and workshop id.
    Alias(&'static str, u64),
    /// A workshop id.
    Workshop(u64),
    /// A mod directory.
    Dir(PathBuf),
    /// Every installed mod that has scripts.
    All,
    /// The name of an installed mod (its `meta.cpp` name or its `@dir` name), matched case-insensitively.
    Name(String),
}

/// Parse a comma separated mod list: an alias (`cf`, `cot`, `dabs`, `expansion`), `aliases` (all four),
/// `all` (every installed mod with scripts), a workshop id (digits), an existing path or anything with a
/// path separator (a directory), or else the name of an installed mod. Duplicates are dropped.
///
/// # Errors
///
/// Returns an error for an empty list or an empty entry.
pub fn parse_mods(spec: &str) -> Result<Vec<ModSpec>, Error> {
    let mut out: Vec<ModSpec> = Vec::new();
    let mut add = |m: ModSpec| {
        if !out.contains(&m) {
            out.push(m);
        }
    };
    for token in spec.split(',').map(str::trim) {
        if token.is_empty() {
            return Err(error!("empty entry in the mod list \"{spec}\""));
        }
        let lower = token.to_ascii_lowercase();
        if lower == "all" {
            add(ModSpec::All);
        } else if lower == "aliases" {
            for (name, id) in ALIASES {
                add(ModSpec::Alias(name, id));
            }
        } else if let Some((name, id)) = ALIASES.iter().find(|(n, _)| *n == lower) {
            add(ModSpec::Alias(name, *id));
        } else if token.bytes().all(|b| b.is_ascii_digit()) {
            let id = token
                .parse::<u64>()
                .map_err(|_| error!("workshop id \"{token}\" is out of range"))?;
            add(ModSpec::Workshop(id));
        } else if Path::new(token).exists() || token.contains(['/', '\\']) {
            add(ModSpec::Dir(PathBuf::from(token)));
        } else {
            add(ModSpec::Name(token.to_string()));
        }
    }
    Ok(out)
}

/// A resolved mod.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModSource {
    /// Alias, or the directory name with everything but `[A-Za-z0-9_.-]` replaced by `_`.
    pub name: String,
    /// The mod directory.
    pub dir: PathBuf,
    /// `<dir>/addons/*.pbo` (the `addons` directory is found case-insensitively), sorted.
    pub pbos: Vec<PathBuf>,
    /// Workshop id, when the mod was named by alias or id.
    pub workshop: Option<u64>,
}

impl ModSource {
    /// The part of a cache key that names this mod: `mod-<name>-<branch>-<hash of the folder>`.
    #[must_use]
    pub fn cache_key(&self, branch: Branch) -> String {
        format!(
            "mod-{}-{}-{}",
            self.name,
            branch.name(),
            dir_hash(&self.dir)
        )
    }
}

/// Makes the names of `mods` unique and different from `vanilla`, the name of the game: a name that is taken
/// gets `-<workshop id>`, else `-2`, `-3`, and so on. Names that are unique already do not change.
pub fn unique_names(mods: &mut [ModSource]) {
    let mut used: Vec<String> = vec!["vanilla".to_string()];
    for m in mods {
        if used.contains(&m.name) {
            let base = m.name.clone();
            let mut candidate = m.workshop.map(|id| format!("{base}-{id}"));
            let mut n = 2;
            while candidate.as_ref().is_none_or(|c| used.contains(c)) {
                candidate = Some(format!("{base}-{n}"));
                n += 1;
            }
            m.name = candidate.unwrap_or(base);
        }
        used.push(m.name.clone());
    }
}

/// Replace everything but `[A-Za-z0-9_.-]` by `_`.
fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// A child of `dir` whose name equals `name` ignoring ASCII case, `None` when there is none.
///
/// # Errors
///
/// Returns an error when `dir` or one of its entries cannot be read.
fn child_ignore_case(dir: &Path, name: &str) -> std::io::Result<Option<PathBuf>> {
    let mut found: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(name)
        {
            found.push(entry.path());
        }
    }
    found.sort();
    Ok(found.into_iter().next())
}

/// The error for a folder or a file of a mod that cannot be read.
fn unreadable(path: &Path, reason: &Error) -> Error {
    error!(
        "cannot read \"{}\": {reason}",
        printable(&path.display().to_string())
    )
}

/// The metadata of `path` (links followed), `None` when there is nothing there (a dangling link).
fn metadata_of(path: &Path) -> Result<Option<fs::Metadata>, Error> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(e) if is_absent(&e) => Ok(None),
        Err(e) => Err(unreadable(path, &e)),
    }
}

/// Most links that [`is_link_loop`] follows; the systems stop at 40 (Linux), 32 (macOS) or 63 (Windows).
const MAX_LINKS: usize = 64;

/// Whether `path` is a link that leads to a link again and again, also through a folder of its target.
/// `ErrorKind::FilesystemLoop` is not stable, and the number of the error differs between systems.
fn is_link_loop(path: &Path) -> bool {
    let mut at = path.to_path_buf();
    for _ in 0..MAX_LINKS {
        let Ok(target) = fs::read_link(&at) else {
            // `at` is not a link, or a folder on its way cannot be resolved: that folder can be the loop
            match at.parent() {
                Some(parent) if fs::metadata(parent).is_err() => at = parent.to_path_buf(),
                _ => return false,
            }
            continue;
        };
        at = at
            .parent()
            .map_or_else(|| target.clone(), |p| p.join(&target));
    }
    true
}

/// The metadata of an entry of `addons`, `None` when the entry leads to nothing: a dangling link or a link loop.
/// Another link that cannot be read is an error, for example a link to a stale network mount.
fn entry_metadata(path: &Path) -> Result<Option<fs::Metadata>, Error> {
    match metadata_of(path) {
        Err(_) if is_link_loop(path) => Ok(None),
        found => found,
    }
}

/// The `addons/*.pbo` entries of a mod directory, sorted, each with whether it is a file. The `addons` folder is
/// found case-insensitively; a mod without one has no entries. A link loop is not a file.
///
/// # Errors
///
/// Returns an error, naming the path, when the mod directory, `addons` or one of its PBO entries cannot be read.
fn addon_pbos(dir: &Path) -> Result<Vec<(PathBuf, bool)>, Error> {
    let Some(addons) = child_ignore_case(dir, "addons").map_err(|e| unreadable(dir, &e))? else {
        return Ok(Vec::new());
    };
    if !metadata_of(&addons)?.is_some_and(|m| m.is_dir()) {
        return Ok(Vec::new());
    }
    let mut pbos = Vec::new();
    for entry in fs::read_dir(&addons).map_err(|e| unreadable(&addons, &e))? {
        let path = entry.map_err(|e| unreadable(&addons, &e))?.path();
        if path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("pbo"))
        {
            let is_file = entry_metadata(&path)?.is_some_and(|m| m.is_file());
            pbos.push((path, is_file));
        }
    }
    pbos.sort();
    Ok(pbos)
}

/// The PBO files of [`addon_pbos`]: what [`ModSource::pbos`] holds.
pub(crate) fn addon_pbo_files(dir: &Path) -> Result<Vec<PathBuf>, Error> {
    Ok(addon_pbos(dir)?
        .into_iter()
        .filter_map(|(path, is_file)| is_file.then_some(path))
        .collect())
}

/// Find the directory of a mod and its PBOs.
///
/// # Errors
///
/// Returns an error when the mod is not installed or the directory does not exist; for a workshop mod that is not
/// installed, its kind is [`std::io::ErrorKind::NotFound`]. Returns an error that names the path and the reason,
/// with another kind, when the workshop content folder, the mod directory, its `addons` folder or a PBO entry
/// there cannot be read. A mod without an `addons` folder is not an error: it has no PBOs.
pub fn resolve_mod(
    spec: &ModSpec,
    branch: Branch,
    libraries: &[PathBuf],
) -> Result<ModSource, Error> {
    let (name, dir, workshop) = match spec {
        ModSpec::Alias(alias, id) => (
            (*alias).to_string(),
            workshop_mod_dir(alias, *id, branch, libraries)?,
            Some(*id),
        ),
        ModSpec::Workshop(id) => (
            id.to_string(),
            workshop_mod_dir(&id.to_string(), *id, branch, libraries)?,
            Some(*id),
        ),
        ModSpec::All | ModSpec::Name(_) => {
            return Err(error!(
                "mod {spec:?} must be resolved against the installed mods"
            ));
        }
        ModSpec::Dir(path) => {
            let dir = path.canonicalize().map_err(|e| {
                error!(
                    "mod directory \"{}\": {e}",
                    printable(&path.display().to_string())
                )
            })?;
            if !dir.is_dir() {
                return Err(error!(
                    "\"{}\" is not a directory",
                    printable(&path.display().to_string())
                ));
            }
            let name = dir
                .file_name()
                .map(|n| sanitize(&n.to_string_lossy()))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "mod".to_string());
            (name, dir, None)
        }
    };
    let pbos = addon_pbo_files(&dir)?;
    Ok(ModSource {
        name,
        dir,
        pbos,
        workshop,
    })
}

/// `<workshop content>/<id>` of the branch.
///
/// # Errors
///
/// An error of the kind [`ErrorKind::NotFound`] when the mod is not installed. An error with the path and the
/// reason when the folder cannot be read.
fn workshop_mod_dir(
    what: &str,
    id: u64,
    branch: Branch,
    libraries: &[PathBuf],
) -> Result<PathBuf, Error> {
    let content =
        find_workshop_dir(branch, libraries).map_err(|(path, e)| unreadable(&path, &e))?;
    if let Some(dir) = content.map(|w| w.join(id.to_string()))
        && metadata_of(&dir)?.is_some_and(|m| m.is_dir())
    {
        return Ok(dir);
    }
    Err(Error::new(
        ErrorKind::NotFound,
        format!(
            "mod {what} (workshop {id}) is not installed for the {} branch; subscribe to it on the Steam workshop or pass its directory",
            branch.name()
        ),
    ))
}

/// Whether `name` is the config of a PBO (`config.bin` or `config.cpp`).
fn is_config(name: &str) -> bool {
    name.eq_ignore_ascii_case("config.bin") || name.eq_ignore_ascii_case("config.cpp")
}

/// The `name` of the `meta.cpp` of a mod directory, `None` when there is none or it cannot be read.
#[must_use]
pub fn meta_name(dir: &Path) -> Option<String> {
    let mut buf = Vec::new();
    File::open(dir.join("meta.cpp"))
        .ok()?
        .take(MAX_META_BYTES)
        .read_to_end(&mut buf)
        .ok()?;
    let text = String::from_utf8_lossy(&buf);
    let re = Regex::new(r#"(?m)^\s*name\s*=\s*"([^"]*)""#).ok()?;
    re.captures(&text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|n| !n.is_empty())
}

/// The extension and entry names of a PBO, read from its header block only.
fn pbo_entry_names(path: &Path) -> Result<Vec<String>, Error> {
    let file =
        File::open(path).map_err(|e| error!("{}: {e}", printable(&path.display().to_string())))?;
    PBO::read_headers(&mut BufReader::new(file))
        .map(|(_, names)| names)
        .map_err(|e| error!("{}: {e}", printable(&path.display().to_string())))
}

/// The extension of an entry name (either path separator).
fn entry_extension(name: &str) -> Option<&str> {
    name.rsplit(['/', '\\'])
        .next()?
        .rsplit_once('.')
        .map(|(_, e)| e)
}

/// A mod found on this machine.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[non_exhaustive]
pub struct InstalledMod {
    /// Workshop id, when the mod lives in the workshop content directory.
    pub id: Option<u64>,
    /// The `name` of its `meta.cpp`, else the directory name.
    pub name: String,
    /// The mod directory (symlinks resolved).
    pub dir: PathBuf,
    /// Whether one of its PBOs has a `.c` entry.
    pub has_scripts: bool,
    /// Whether one of its PBOs has a `config.bin` or `config.cpp` entry. Not part of the JSON listing; `-m all`
    /// of `api config` selects the mods that have scripts or a config.
    #[serde(skip)]
    pub has_config: bool,
    /// The name of the `@` directory in the game install that links to it, when there is one.
    pub link: Option<String>,
}

/// Whether any `addons/*.pbo` of `dir` lists a `.c` entry, and whether any lists a config, as
/// `(has_scripts, has_config)`. Only the PBO headers are read; an unreadable PBO is a warning (`api-bad-pbo`). A
/// mod that cannot be read has neither, with a warning (`api-bad-mod`).
fn dir_contents(dir: &Path, warnings: &mut dyn WarningSink) -> (bool, bool) {
    let pbos = match addon_pbos(dir) {
        Ok(pbos) => pbos,
        Err(e) => {
            let name = dir.file_name().unwrap_or(dir.as_os_str());
            warnings.warn(
                Warning::new(
                    Some("api-bad-mod"),
                    format!(
                        "cannot read the mod {}: {e}",
                        printable(&name.to_string_lossy())
                    ),
                )
                .in_file(dir.display().to_string()),
            );
            return (false, false);
        }
    };
    let (mut scripts, mut config) = (false, false);
    for (path, _) in pbos {
        match pbo_entry_names(&path) {
            Ok(names) => {
                scripts |= names
                    .iter()
                    .any(|n| entry_extension(n).is_some_and(|e| e.eq_ignore_ascii_case("c")));
                // the config index reads `config.*` in folders too
                config |= names
                    .iter()
                    .any(|n| n.rsplit(['/', '\\']).next().is_some_and(is_config));
                if scripts && config {
                    break;
                }
            }
            Err(e) => warnings.warn(
                Warning::new(
                    Some("api-bad-pbo"),
                    format!("cannot read the PBO header: {e}"),
                )
                .in_file(path.display().to_string()),
            ),
        }
    }
    (scripts, config)
}

/// The warning for a folder that holds mods, or for one mod in it, that cannot be read.
fn warn_mod(path: &Path, message: String, warnings: &mut dyn WarningSink) {
    warnings.warn(Warning::new(Some("api-bad-mod"), message).in_file(path.display().to_string()));
}

/// The folders in `dir` as `(name, path)`, sorted; with `only_at`, those whose name starts with `@`. A folder
/// that does not exist has none. A `dir` or an entry that cannot be read is a warning (`api-bad-mod`).
fn mod_folders(
    dir: &Path,
    only_at: bool,
    warnings: &mut dyn WarningSink,
) -> Vec<(String, PathBuf)> {
    let unlisted = |e: &Error, warnings: &mut dyn WarningSink| {
        let message = format!("cannot list the installed mods: {}", unreadable(dir, e));
        warn_mod(dir, message, warnings);
    };
    // `dir/.` fails for a folder that can be listed but whose entries cannot be read: one warning, not one for
    // each entry
    let listed = fs::read_dir(dir).and_then(|entries| fs::metadata(dir.join(".")).map(|_| entries));
    let entries = match listed {
        Ok(entries) => entries,
        Err(e) => {
            if !is_absent(&e) {
                unlisted(&e, warnings);
            }
            return Vec::new();
        }
    };
    let mut paths = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) => paths.push(entry.path()),
            Err(e) => unlisted(&e, warnings),
        }
    }
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if only_at && !name.starts_with('@') {
            continue;
        }
        match metadata_of(&path) {
            Ok(Some(found)) if found.is_dir() => out.push((name, path)),
            Ok(_) => {}
            Err(e) => {
                let message = format!("cannot read the mod {}: {e}", printable(&name));
                warn_mod(&path, message, warnings);
            }
        }
    }
    out
}

/// A mod folder that an install has, without the contents of its PBOs.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModFolder {
    /// Workshop id, when the mod lives in the workshop content directory.
    pub id: Option<u64>,
    /// The `name` of its `meta.cpp`, else the directory name.
    pub name: String,
    /// The mod directory (symlinks resolved).
    pub dir: PathBuf,
    /// The name of the `@` directory in the game install that links to it, when there is one.
    pub link: Option<String>,
}

/// Every mod in the branch's workshop content directory plus every `@*` directory of the game install (the
/// DayZ launcher links mods there), deduplicated by canonical path and sorted by name. Only directory listings
/// and `meta.cpp` files are read: this function opens no PBO. A workshop or game folder that cannot be listed,
/// and an entry there that cannot be read, give a warning (`api-bad-mod`) and are not in the list. A folder that
/// does not exist is silent.
#[must_use]
pub fn installed_mod_folders(
    branch: Branch,
    libraries: &[PathBuf],
    game: Option<&Path>,
    warnings: &mut dyn WarningSink,
) -> Vec<ModFolder> {
    let workshop = match find_workshop_dir(branch, libraries) {
        Ok(workshop) => workshop,
        Err((path, e)) => {
            let message = format!("cannot list the installed mods: {}", unreadable(&path, &e));
            warn_mod(&path, message, warnings);
            None
        }
    };
    let workshop_canon = workshop.as_deref().and_then(|w| w.canonicalize().ok());
    let mut found: Vec<ModFolder> = Vec::new();
    let in_workshop = workshop
        .as_deref()
        .map_or_else(Vec::new, |w| mod_folders(w, false, warnings));
    let in_game = game.map_or_else(Vec::new, |g| mod_folders(g, true, warnings));
    let candidates = in_workshop
        .into_iter()
        .map(|(n, p)| (n, p, false))
        .chain(in_game.into_iter().map(|(n, p)| (n, p, true)));
    for (entry, path, is_link) in candidates {
        let Ok(dir) = path.canonicalize() else {
            continue;
        };
        if let Some(have) = found.iter_mut().find(|m| m.dir == dir) {
            if is_link {
                have.link.get_or_insert(entry);
            }
            continue;
        }
        let id = dir
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| n.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|n| n.parse::<u64>().ok())
            .filter(|_| dir.parent() == workshop_canon.as_deref());
        let dir_name = dir
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        found.push(ModFolder {
            id,
            name: meta_name(&dir).unwrap_or_else(|| if is_link { entry.clone() } else { dir_name }),
            link: is_link.then_some(entry),
            dir,
        });
    }
    found.sort_by_cached_key(|m| (m.name.to_lowercase(), m.dir.clone()));
    found
}

/// Every mod in the branch's workshop content directory plus every `@*` directory of the game install (the
/// DayZ launcher links mods there), deduplicated by canonical path and sorted by name. Only directory
/// listings, `meta.cpp` and PBO header blocks are read. A mod whose `addons` folder cannot be read is in the list
/// without scripts and config, with a warning (`api-bad-mod`). A workshop or game folder that cannot be listed,
/// and an entry there that cannot be read, give the same warning and are not in the list. A folder that does not
/// exist is silent.
#[must_use]
pub fn installed_mods(
    branch: Branch,
    libraries: &[PathBuf],
    game: Option<&Path>,
    warnings: &mut dyn WarningSink,
) -> Vec<InstalledMod> {
    installed_mod_folders(branch, libraries, game, warnings)
        .into_iter()
        .map(|m| {
            let (has_scripts, has_config) = dir_contents(&m.dir, warnings);
            InstalledMod {
                id: m.id,
                name: m.name,
                dir: m.dir,
                has_scripts,
                has_config,
                link: m.link,
            }
        })
        .collect()
}

/// The one mod of `all` that `token` names: an exact (case-insensitive) match of its name or its `@dir` name,
/// else a unique substring match. `names_of` gives the name and the `@dir` name of a mod.
///
/// # Errors
///
/// Returns an error when nothing matches or the match is not unique; it lists up to 10 candidates.
fn match_named<'a, T>(
    token: &str,
    all: &'a [T],
    names_of: impl Fn(&'a T) -> (&'a str, Option<&'a str>),
) -> Result<&'a T, Error> {
    let want = token.to_lowercase();
    let pick = |exact: bool| -> Vec<&'a T> {
        all.iter()
            .filter(|m| {
                let (name, link) = names_of(m);
                [Some(name), link].into_iter().flatten().any(|n| {
                    let n = n.to_lowercase();
                    if exact { n == want } else { n.contains(&want) }
                })
            })
            .collect()
    };
    let mut hits = pick(true);
    if hits.is_empty() {
        hits = pick(false);
    }
    let list = |mods: &[&'a T]| {
        let mut shown: Vec<String> = mods
            .iter()
            .take(10)
            .map(|m| printable(names_of(m).0))
            .collect();
        if mods.len() > 10 {
            shown.push("...".to_string());
        }
        shown.join(", ")
    };
    match hits.as_slice() {
        [one] => Ok(*one),
        [] => {
            let every: Vec<&T> = all.iter().collect();
            Err(error!(
                "no installed mod is named \"{token}\" (installed: {}); see `dayzmake api mods`",
                if every.is_empty() {
                    "none".to_string()
                } else {
                    list(&every)
                }
            ))
        }
        many => Err(error!(
            "\"{token}\" matches more than one installed mod: {}",
            list(many)
        )),
    }
}

/// The installed mod named `token`: an exact (case-insensitive) match of its name or `@dir` name, else a
/// unique substring match.
///
/// # Errors
///
/// Returns an error when nothing matches or the match is not unique; it lists up to 10 candidates.
pub fn match_installed<'a>(
    token: &str,
    installed: &'a [InstalledMod],
) -> Result<&'a InstalledMod, Error> {
    match_named(token, installed, |m| (m.name.as_str(), m.link.as_deref()))
}

/// The mod folder of [`installed_mod_folders`] that `token` names: an exact (case-insensitive) match of its name
/// or `@dir` name, else a unique substring match. See [`match_installed`].
///
/// # Errors
///
/// Returns an error when nothing matches or the match is not unique; it lists up to 10 candidates.
pub fn match_mod_folder<'a>(
    token: &str,
    installed: &'a [ModFolder],
) -> Result<&'a ModFolder, Error> {
    match_named(token, installed, |m| (m.name.as_str(), m.link.as_deref()))
}

/// The alias of a workshop id, if it has one.
fn alias_of(id: u64) -> Option<&'static str> {
    ALIASES.iter().find(|(_, i)| *i == id).map(|(n, _)| *n)
}

/// An installed mod as a source: the index name is the alias for the well-known ids, else its sanitized name.
///
/// # Errors
///
/// Returns an error when the directory vanished or cannot be read (see [`resolve_mod`]).
pub fn installed_source(m: &InstalledMod) -> Result<ModSource, Error> {
    let mut source = resolve_mod(&ModSpec::Dir(m.dir.clone()), Branch::Stable, &[])?;
    let name =
        m.id.and_then(alias_of)
            .map_or_else(|| sanitize(&m.name), str::to_string);
    if !name.is_empty() {
        source.name = name;
    }
    source.workshop = m.id;
    Ok(source)
}
