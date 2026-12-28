//! `dayzmake api`: build and query an index of the DayZ script API.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::Serialize;
use sha1::{Digest as _, Sha1};

use dayzmake_core::error;
use dayzmake_core::error::printable;
use dayzmake_core::index::load;
use dayzmake_core::index::mods::unique_names;
use dayzmake_core::pbo::{PBO, PboSelection, safe_relative_path};
use dayzmake_core::warning::{Warning, WarningSink, Warnings};
use model::ApiIndex;
use query::{Query, compile_with, render_json, render_text, run_query, src_files};
use source::{
    InstalledMod, ModSource, ModSpec, build_mod, build_vanilla, index_entry_name,
    installed_mod_folders, installed_mods, installed_source, match_installed, match_mod_folder,
    parse_mods, resolve_mod, script_texts,
};
use steam::{Branch, find_game, libraries, steam_roots, workshop_dir};

/// What to load: the branch, where DayZ is, which mods.
#[derive(Debug, Clone)]
pub struct ApiContext {
    /// Stable or experimental.
    pub branch: Branch,
    /// A DayZ client or server directory (`<dir>/dta/scripts.pbo`); Steam discovery is skipped when set.
    pub dayz: Option<PathBuf>,
    /// Comma separated mod list (see `source::parse_mods`); empty means vanilla only. `all` indexes every
    /// installed mod with scripts, which can take a while the first time.
    pub mods: String,
    /// Rebuild the indexes even when the cache is current.
    pub refresh: bool,
}

/// Everything `ApiContext` points at.
struct Located {
    scripts_pbo: PathBuf,
    /// The game directory (the one with `dta`).
    game: PathBuf,
    build: String,
    mods: Vec<ModSource>,
    /// What identifies the game and the mods, in their order: the game first.
    ids: Vec<SourceId>,
}

/// What identifies a source of a catalogue, in place of its folder, so that a game or a mod that moves keeps its
/// catalogue: see [`catalogue_key`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceId {
    /// The Steam install of the branch. One Steam has one install of a branch, so the folder is not a part of it.
    Steam,
    /// The game that `--dayz` gives, by its folder as the file system resolves it.
    Dayz(PathBuf),
    /// A workshop mod, by its workshop id.
    Workshop(u64),
    /// A mod below the game folder, by its path below the game, with `/` and, on Windows, in lower case.
    InGame(String),
    /// Another mod, by its folder as the file system resolves it.
    Folder(PathBuf),
}

impl SourceId {
    /// Adds the kind and the part of this source to `out`, each one after its length in bytes, so that two
    /// different lists of sources never give the same bytes. The kinds are `steam`, `dayz`, `workshop`, `in-game`
    /// and `folder`.
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Steam => frame(out, b"steam"),
            Self::Dayz(dir) => {
                frame(out, b"dayz");
                frame(out, dir.as_os_str().as_encoded_bytes());
            }
            Self::Workshop(id) => {
                frame(out, b"workshop");
                frame(out, &id.to_le_bytes());
            }
            Self::InGame(path) => {
                frame(out, b"in-game");
                frame(out, path.as_bytes());
            }
            Self::Folder(dir) => {
                frame(out, b"folder");
                frame(out, dir.as_os_str().as_encoded_bytes());
            }
        }
    }
}

/// Adds `part` to `out` after its length in bytes, so that the parts of a list of parts do not run together.
fn frame(out: &mut Vec<u8>, part: &[u8]) {
    out.extend_from_slice(&u64::try_from(part.len()).unwrap_or(u64::MAX).to_le_bytes());
    out.extend_from_slice(part);
}

/// The key of the folder of a catalogue: a SHA-1 of the branch, the selection and what identifies the game and the
/// mods (see [`SourceId`]). It has no path of a Steam install and no path of a workshop mod, so a game or a mod that
/// moves keeps its catalogue.
#[must_use]
pub fn catalogue_key(branch: Branch, all: bool, names: &[String], ids: &[SourceId]) -> String {
    let mut key = Vec::new();
    frame(&mut key, branch.name().as_bytes());
    frame(&mut key, if all { b"all" } else { b"" });
    let mut names: Vec<&String> = names.iter().collect();
    names.sort();
    names.dedup();
    // the number of the names, so that a name is never read as a source
    key.extend_from_slice(&u64::try_from(names.len()).unwrap_or(u64::MAX).to_le_bytes());
    for name in names {
        frame(&mut key, name.as_bytes());
    }
    for id in ids {
        id.encode(&mut key);
    }
    crate::sheet::hex(&Sha1::digest(key))
}

/// What identifies the game and the mods, in their order: the game first. `dayz` says that `--dayz` gives the game.
/// The folders are those that the file system resolves, so that a symbolic link and its target are one folder.
fn source_ids(dayz: bool, game: &Path, mods: &[ModSource]) -> Vec<SourceId> {
    let resolved = |dir: &Path| dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let game = resolved(game);
    let mut ids = vec![if dayz {
        SourceId::Dayz(game.clone())
    } else {
        SourceId::Steam
    }];
    for m in mods {
        let dir = resolved(&m.dir);
        ids.push(match m.workshop {
            Some(id) => SourceId::Workshop(id),
            None => below(&dir, &game).map_or(SourceId::Folder(dir), SourceId::InGame),
        });
    }
    ids
}

/// The path of `dir` below `game`, with `/` and, on Windows, in lower case: one form of one folder. [`None`] when
/// `dir` is not below `game`, and when a name in it is no Unicode text: two such names can give one text.
fn below(dir: &Path, game: &Path) -> Option<String> {
    let rest = dir.strip_prefix(game).ok()?;
    let mut text = String::new();
    for part in rest.components() {
        if !text.is_empty() {
            text.push('/');
        }
        text.push_str(part.as_os_str().to_str()?);
    }
    if text.is_empty() {
        return None;
    }
    Some(if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    })
}

/// Where the game is installed: `--dayz` or the Steam install.
fn game_dir(ctx: &ApiContext, libs: &[PathBuf]) -> Option<PathBuf> {
    ctx.dayz
        .clone()
        .or_else(|| find_game(ctx.branch, libs).map(|g| g.dir))
}

/// Every installed mod of the context, for `dayzmake api mods`.
#[must_use]
pub fn list_mods(ctx: &ApiContext, warnings: &mut dyn WarningSink) -> Vec<InstalledMod> {
    let libs = libraries(&steam_roots());
    installed_mods(ctx.branch, &libs, game_dir(ctx, &libs).as_deref(), warnings)
}

/// `dayzmake api mods`: one line per installed mod (`<id or ->  <name>  <dir>  [scripts]`), or JSON
/// (`{"mods": [...]}`).
///
/// # Errors
///
/// Returns an error when the JSON cannot be produced.
pub fn mods_text(
    ctx: &ApiContext,
    json: bool,
    warnings: &mut dyn WarningSink,
) -> Result<String, Error> {
    let mods = list_mods(ctx, warnings);
    if json {
        return serde_json::to_string(&serde_json::json!({ "mods": mods }))
            .map_err(|e| error!("cannot serialize: {e}"));
    }
    Ok(mods
        .iter()
        .map(|m| {
            format!(
                "{}  {}  {}{}",
                m.id.map_or_else(|| "-".to_string(), |i| i.to_string()),
                printable(&m.name),
                printable(&m.dir.display().to_string()),
                if m.has_scripts { "  scripts" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

fn locate(ctx: &ApiContext, warnings: &mut dyn WarningSink) -> Result<Located, Error> {
    locate_mods(ctx, false, warnings)
}

/// The script PBO of the game, its build and its folder: of `--dayz` or of the Steam install.
fn game_files(ctx: &ApiContext, libs: &[PathBuf]) -> Result<(PathBuf, String, PathBuf), Error> {
    let found = if let Some(dir) = &ctx.dayz {
        let pbo = dir.join("dta/scripts.pbo");
        if !pbo.is_file() {
            return Err(error!(
                "{} not found (--dayz)",
                printable(&pbo.display().to_string())
            ));
        }
        (
            pbo,
            format!("{} build unknown", ctx.branch.name()),
            dir.clone(),
        )
    } else {
        let game = find_game(ctx.branch, libs).ok_or_else(|| {
            error!(
                "no DayZ {} install found in the Steam libraries; pass the install directory with --dayz <dir>",
                ctx.branch.name()
            )
        })?;
        let id = game.buildid.as_deref().unwrap_or("unknown");
        (
            game.dir.join("dta/scripts.pbo"),
            format!("{} build {id}", ctx.branch.name()),
            game.dir.clone(),
        )
    };
    Ok(found)
}

/// Like [`locate`]; with `configs`, `-m all` also selects the mods that have a config but no scripts (the
/// config index reads those, the script index has nothing to take from them).
fn locate_mods(
    ctx: &ApiContext,
    configs: bool,
    warnings: &mut dyn WarningSink,
) -> Result<Located, Error> {
    let libs = libraries(&steam_roots());
    let (scripts_pbo, build, game) = game_files(ctx, &libs)?;
    let mut mods: Vec<ModSource> = Vec::new();
    if !ctx.mods.trim().is_empty() {
        let explicit: Vec<String> = ctx
            .mods
            .split(',')
            .map(|t| t.trim().to_ascii_lowercase())
            .collect();
        let specs = parse_mods(&ctx.mods)?;
        let mut reported = Reported {
            inner: &mut *warnings,
            bad_mods: Vec::new(),
        };
        let installed = if specs
            .iter()
            .any(|s| matches!(s, ModSpec::All | ModSpec::Name(_)))
        {
            installed_mods(
                ctx.branch,
                &libs,
                game_dir(ctx, &libs).as_deref(),
                &mut reported,
            )
        } else {
            Vec::new()
        };
        // the aliases that are left out, with their folder and the reason
        let mut unread: Vec<(&str, Option<PathBuf>, Error)> = Vec::new();
        let mut add = |m: ModSource| {
            let canon = m.dir.canonicalize().unwrap_or_else(|_| m.dir.clone());
            if !mods
                .iter()
                .any(|o| o.dir.canonicalize().unwrap_or_else(|_| o.dir.clone()) == canon)
            {
                mods.push(m);
            }
        };
        for spec in specs {
            match &spec {
                ModSpec::All => {
                    for m in installed
                        .iter()
                        .filter(|m| m.has_scripts || (configs && m.has_config))
                    {
                        match installed_source(m) {
                            Ok(source) => add(source),
                            Err(e) => reported.warn(skipped_mod(&m.name, Some(&m.dir), &e)),
                        }
                    }
                }
                ModSpec::Name(token) => add(installed_source(match_installed(token, &installed)?)?),
                _ => match resolve_mod(&spec, ctx.branch, &libs) {
                    Ok(m) => add(m),
                    // `aliases` means the installed aliases; an alias that is named explicitly must be there.
                    Err(e) => match &spec {
                        ModSpec::Alias(alias, id) if !explicit.iter().any(|x| x == alias) => {
                            // nothing to say about an alias that is not installed
                            if e.kind() != ErrorKind::NotFound {
                                let dir =
                                    workshop_dir(ctx.branch, &libs).map(|w| w.join(id.to_string()));
                                unread.push((alias, dir, e));
                            }
                        }
                        _ => return Err(e),
                    },
                },
            }
        }
        reported.skipped_aliases(unread);
    }
    unique_names(&mut mods);
    let ids = source_ids(ctx.dayz.is_some(), &game, &mods);
    Ok(Located {
        scripts_pbo,
        game,
        build,
        mods,
        ids,
    })
}

/// The folder as the file system resolves it: `path` when that fails.
fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// The folders that a catalogue of `ctx` reads: the game, then the mods that it selects. It reads directory
/// listings and `meta.cpp` files only, so a check of a running command opens no PBO.
///
/// # Errors
///
/// Returns an error when the install is not there, when a mod of the list is missing, and when a folder of it
/// cannot be read.
pub(super) fn locate_mod_folders(
    ctx: &ApiContext,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<PathBuf>, Error> {
    let libs = libraries(&steam_roots());
    let (_scripts_pbo, _build, game) = game_files(ctx, &libs)?;
    let mut folders = vec![canonical(&game)];
    if ctx.mods.trim().is_empty() {
        return Ok(folders);
    }
    let explicit: Vec<String> = ctx
        .mods
        .split(',')
        .map(|t| t.trim().to_ascii_lowercase())
        .collect();
    let specs = parse_mods(&ctx.mods)?;
    let mut reported = Reported {
        inner: &mut *warnings,
        bad_mods: Vec::new(),
    };
    let installed = if specs
        .iter()
        .any(|s| matches!(s, ModSpec::All | ModSpec::Name(_)))
    {
        installed_mod_folders(
            ctx.branch,
            &libs,
            game_dir(ctx, &libs).as_deref(),
            &mut reported,
        )
    } else {
        Vec::new()
    };
    // the aliases that are left out, with their folder and the reason
    let mut unread: Vec<(&str, Option<PathBuf>, Error)> = Vec::new();
    let mut add = |dir: &Path| {
        let dir = canonical(dir);
        if !folders.contains(&dir) {
            folders.push(dir);
        }
    };
    for spec in specs {
        match &spec {
            ModSpec::All => {
                for m in &installed {
                    // a mod without a PBO takes nothing to the catalogue; keep its PBO paths too
                    // so a mod that gains a config PBO after a partial install is noticed
                    if let Ok(resolved) =
                        resolve_mod(&ModSpec::Dir(m.dir.clone()), ctx.branch, &libs)
                        && !resolved.pbos.is_empty()
                    {
                        add(&m.dir);
                        for pbo in &resolved.pbos {
                            add(pbo);
                        }
                    }
                }
            }
            ModSpec::Name(token) => {
                let m = match_mod_folder(token, &installed)?;
                let _ = resolve_mod(&ModSpec::Dir(m.dir.clone()), ctx.branch, &libs)?;
                add(&m.dir);
            }
            _ => match resolve_mod(&spec, ctx.branch, &libs) {
                Ok(m) => add(&m.dir),
                // `aliases` means the installed aliases; an alias that is named explicitly must be there.
                Err(e) => match &spec {
                    ModSpec::Alias(alias, id) if !explicit.iter().any(|x| x == alias) => {
                        // nothing to say about an alias that is not installed
                        if e.kind() != ErrorKind::NotFound {
                            let dir =
                                workshop_dir(ctx.branch, &libs).map(|w| w.join(id.to_string()));
                            unread.push((alias, dir, e));
                        }
                    }
                    _ => return Err(e),
                },
            },
        }
    }
    reported.skipped_aliases(unread);
    Ok(folders)
}

/// Passes the warnings on and keeps those about mods (`api-bad-mod`), so that one folder that cannot be read is
/// reported once, also when the listing of the installed mods and several aliases meet it.
struct Reported<'a> {
    inner: &'a mut dyn WarningSink,
    bad_mods: Vec<Warning>,
}

impl WarningSink for Reported<'_> {
    fn warn(&mut self, warning: Warning) {
        if warning.name == Some("api-bad-mod") {
            self.bad_mods.push(warning.clone());
        }
        self.inner.warn(warning);
    }

    fn is_suppressed(&self, name: Option<&str>) -> bool {
        self.inner.is_suppressed(name)
    }
}

impl Reported<'_> {
    /// Warns about the aliases that are left out: not for what has a warning already, and one warning for all
    /// aliases with the same reason (the workshop folder cannot be read).
    fn skipped_aliases(&mut self, unread: Vec<(&str, Option<PathBuf>, Error)>) {
        let canonical = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let mut groups: Vec<(String, Vec<&str>, Option<PathBuf>, Error)> = Vec::new();
        for (alias, mut dir, mut e) in unread {
            // when the folder that holds the mod cannot be read, it is the reason for all its mods
            if let Some(content) = dir.as_deref().and_then(Path::parent)
                // `content/.` fails when the entries cannot be reached; a folder that only cannot be listed is
                // not the reason
                && let Err(why) = std::fs::metadata(content.join("."))
            {
                let shown = printable(&content.display().to_string());
                e = error!("cannot read \"{shown}\": {why}");
                dir = Some(content.to_path_buf());
            }
            let reason = e.to_string();
            let folder = dir.as_deref().map(canonical);
            let known = self.bad_mods.iter().any(|w| {
                w.message.contains(&reason)
                    || (folder.is_some()
                        && w.file.as_deref().map(|f| canonical(Path::new(f))) == folder)
            });
            if known {
                continue;
            }
            match groups.iter_mut().find(|g| g.0 == reason) {
                Some(group) => group.1.push(alias),
                None => groups.push((reason, vec![alias], dir, e)),
            }
        }
        for (_, aliases, dir, e) in groups {
            self.warn(skipped_mod(&aliases.join(", "), dir.as_deref(), &e));
        }
    }
}

/// The warning for a selected mod that is left out.
fn skipped_mod(name: &str, dir: Option<&Path>, reason: &Error) -> Warning {
    let warning = Warning::new(
        Some("api-bad-mod"),
        format!("skipping mod {}: {reason}", printable(name)),
    );
    match dir {
        Some(dir) => warning.in_file(dir.display().to_string()),
        None => warning,
    }
}

/// Most mod indexes built at once. Each worker holds the scripts of one mod in memory.
const MAX_WORKERS: usize = 4;

/// How many mod indexes are built at once.
fn workers(jobs: usize) -> usize {
    std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .min(MAX_WORKERS)
        .min(jobs)
        .max(1)
}

/// The cached or freshly built index of every mod, in the order of `mods`. A mod that fails is skipped with a
/// warning; so is one whose worker thread panicked. The workers collect their warnings per mod; they are
/// passed on in the order of `mods`, so the output does not depend on thread timing.
fn load_mods(
    found: &Located,
    branch: Branch,
    refresh: bool,
    warnings: &mut dyn WarningSink,
) -> Vec<Option<(String, ApiIndex)>> {
    let next = AtomicUsize::new(0);
    let mut out: Vec<Option<(String, ApiIndex)>> = found.mods.iter().map(|_| None).collect();
    let mut raised: Vec<Vec<Warning>> = found.mods.iter().map(|_| Vec::new()).collect();
    let mut panicked = false;
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers(found.mods.len()))
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(m) = found.mods.get(i) else {
                            break;
                        };
                        let key = m.cache_key(branch);
                        let mut local = Warnings::new();
                        local.unlimited();
                        let index = match cache::cached(&key, &m.pbos, refresh, &mut local, |w| {
                            build_mod(m, branch, w)
                        }) {
                            Ok(index) => Some(index),
                            Err(e) => {
                                local.warn(
                                    Warning::new(
                                        Some("api-bad-mod"),
                                        format!("skipping mod {}: {e}", printable(&m.name)),
                                    )
                                    .in_file(m.dir.display().to_string()),
                                );
                                None
                            }
                        };
                        done.push((i, key, index, local.into_warnings()));
                    }
                    done
                })
            })
            .collect();
        for handle in handles {
            match handle.join() {
                Ok(done) => {
                    for (i, key, index, w) in done {
                        if let Some(slot) = out.get_mut(i) {
                            *slot = index.map(|index| (key, index));
                        }
                        if let Some(slot) = raised.get_mut(i) {
                            *slot = w;
                        }
                    }
                }
                Err(_) => panicked = true,
            }
        }
    });
    for warning in raised.into_iter().flatten() {
        warnings.warn(warning);
    }
    if panicked {
        warnings.warn(Warning::new(
            Some("api-bad-mod"),
            "an indexing thread panicked; its mods are skipped",
        ));
    }
    out
}

/// The indexes of vanilla and of the located mods, with their cache keys.
fn load_located(
    ctx: &ApiContext,
    found: &Located,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<(String, ApiIndex)>, Error> {
    let key = format!("vanilla-{}", ctx.branch.name());
    let index = cache::cached(
        &key,
        std::slice::from_ref(&found.scripts_pbo),
        ctx.refresh,
        warnings,
        |w| build_vanilla(&found.scripts_pbo, ctx.branch, &found.build, w),
    )?;
    let mut out = vec![(key, index)];
    out.extend(
        load_mods(found, ctx.branch, ctx.refresh, warnings)
            .into_iter()
            .flatten(),
    );
    Ok(out)
}

/// The indexes with their cache keys: vanilla first, then the selected mods. The mods that are not cached
/// are indexed in parallel.
///
/// # Errors
///
/// Returns an error when the install or a selected mod is missing or the vanilla PBO or the cache cannot be
/// read. A mod that cannot be indexed is skipped with a warning.
pub fn load_keyed(
    ctx: &ApiContext,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<(String, ApiIndex)>, Error> {
    let found = locate(ctx, warnings)?;
    load_located(ctx, &found, warnings)
}

/// The indexes to query: vanilla at position 0, then the selected mods. Stale caches are rebuilt.
///
/// # Errors
///
/// See [`load_keyed`].
pub fn load_indexes(
    ctx: &ApiContext,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<ApiIndex>, Error> {
    Ok(load_keyed(ctx, warnings)?
        .into_iter()
        .map(|(_, i)| i)
        .collect())
}

/// One source file that declares a class or enum, with its full text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SrcContent {
    /// Name of the index (`vanilla` or the mod).
    pub index: String,
    /// PBO file relative to its install.
    pub pbo: String,
    /// PBO prefix, `\`-separated.
    pub prefix: String,
    /// Entry name inside the PBO, `\`-separated.
    pub path: String,
    /// 1-based line of the declaration.
    pub line: u32,
    /// The whole file, lossily decoded.
    pub text: String,
}

/// Every file that declares the class or enum `name`, read from its PBO again.
///
/// # Errors
///
/// Returns an error when the name is unknown or a PBO cannot be read.
pub fn src_contents(
    ctx: &ApiContext,
    name: &str,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<SrcContent>, Error> {
    let found = locate(ctx, warnings)?;
    let indexes: Vec<ApiIndex> = load_located(ctx, &found, warnings)?
        .into_iter()
        .map(|(_, i)| i)
        .collect();
    let files = src_files(&indexes, name);
    if files.is_empty() {
        return Err(error!("no class or enum named \"{name}\""));
    }
    // Resolve every file to its PBO, then read each PBO once, seeking to just the needed entries.
    let mut paths: Vec<PathBuf> = Vec::new();
    for f in &files {
        // Index names are unique and a mod is never called `vanilla` (see `unique_names`).
        paths.push(if f.index == "vanilla" {
            found.scripts_pbo.clone()
        } else {
            let m = found
                .mods
                .iter()
                .find(|m| m.name == f.index)
                .ok_or_else(|| error!("mod {} is not selected", printable(&f.index)))?;
            let rel = safe_relative_path(&f.pbo)
                .ok_or_else(|| error!("unsafe PBO path \"{}\" in the index", printable(&f.pbo)))?;
            m.dir.join(rel)
        });
    }
    let mut read: BTreeMap<PathBuf, PboSelection> = BTreeMap::new();
    for path in &paths {
        if read.contains_key(path) {
            continue;
        }
        let wanted: BTreeSet<&str> = files
            .iter()
            .zip(&paths)
            .filter(|(_, p)| *p == path)
            .map(|(f, _)| f.path.as_str())
            .collect();
        let mut file = std::fs::File::open(path)
            .map_err(|e| error!("{}: {e}", printable(&path.display().to_string())))?;
        let sel = PBO::read_entries(&mut file, |n| {
            index_entry_name(n).is_some_and(|k| wanted.contains(k.as_str()))
        })
        .map_err(|e| error!("{}: {e}", printable(&path.display().to_string())))?;
        read.insert(path.clone(), sel);
    }
    let mut out = Vec::new();
    for (f, path) in files.into_iter().zip(&paths) {
        let data = match read
            .get(path)
            // two raw names that normalise to one index name resolve to the first match
            .and_then(|sel| {
                sel.entries()
                    .iter()
                    .find(|e| index_entry_name(e.name()).as_deref() == Some(f.path.as_str()))
            }) {
            Some(entry) => match entry.data() {
                Ok(data) => data.to_vec(),
                Err(e) => return Err(error!("{}: {e}", printable(&f.path))),
            },
            None => {
                return Err(error!(
                    "{} not found in {}",
                    printable(&f.path),
                    printable(&path.display().to_string())
                ));
            }
        };
        out.push(SrcContent {
            index: f.index,
            pbo: f.pbo,
            prefix: f.prefix,
            path: f.path,
            line: f.line,
            text: String::from_utf8_lossy(&data).into_owned(),
        });
    }
    Ok(out)
}

/// The text form of [`src_contents`]: `// ==== [<index>] <pbo> <prefix>\<path>:<line>` and the file, a blank
/// line between files.
///
/// # Errors
///
/// See [`src_contents`].
pub fn cat_sources(
    ctx: &ApiContext,
    name: &str,
    warnings: &mut dyn WarningSink,
) -> Result<String, Error> {
    let mut out = String::new();
    for f in src_contents(ctx, name, warnings)? {
        if !out.is_empty() {
            out.push('\n');
        }
        let _ = writeln!(
            out,
            "// ==== [{}] {} {}\\{}:{}",
            f.index, f.pbo, f.prefix, f.path, f.line
        ); // writing to a String cannot fail
        out.push_str(&f.text);
        if !f.text.ends_with('\n') {
            out.push('\n');
        }
    }
    Ok(out)
}

/// One line of a script that `api grep` matched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct GrepHit {
    /// Name of the index (`vanilla` or the mod).
    pub source: String,
    /// `<PBO prefix>\<entry name>`: the path part of what `api src` prints (without the PBO file).
    pub path: String,
    /// 1-based line.
    pub line: u32,
    /// The raw line, lossily decoded; at most [`GREP_LINE_MAX`] bytes (see `truncated`).
    pub text: String,
    /// Whether `text` was cut at [`GREP_LINE_MAX`] bytes (on a character boundary).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

/// The most bytes of a matching line `api grep` returns.
pub const GREP_LINE_MAX: usize = 512;

/// Marker the text output of `api grep` puts after a cut line.
const GREP_CUT_MARKER: &str = " [\u{2026}]";

/// `line` cut to [`GREP_LINE_MAX`] bytes at the previous character boundary, and whether it was cut.
fn cap_line(line: &str) -> (&str, bool) {
    if line.len() <= GREP_LINE_MAX {
        return (line, false);
    }
    let mut end = GREP_LINE_MAX;
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    (line.get(..end).unwrap_or(""), true)
}

/// What `api grep` found: the first `max` hits in order and how many more there were.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct GrepResult {
    /// The hits, sorted by source (vanilla first, then the mods in `-m` order), path and line.
    pub hits: Vec<GrepHit>,
    /// Matching lines beyond `max`, all counted.
    pub more: usize,
    /// Whether more than one source was searched (the text output then tags each line with its source).
    pub multi: bool,
}

/// Searches every `.c` file of vanilla and of the selected mods, straight from the PBOs, for lines that
/// match `regex`. Nothing is written and no index is needed. The whole input is scanned even after `max`
/// hits, so that `more` is exact.
///
/// # Errors
///
/// Returns an error for an invalid regex, a missing install or mod, or an unreadable vanilla PBO. A mod PBO
/// that cannot be read is skipped with a warning.
pub fn grep(
    ctx: &ApiContext,
    regex: &str,
    ignore_case: bool,
    max: usize,
    warnings: &mut dyn WarningSink,
) -> Result<GrepResult, Error> {
    let rx = compile_with(regex, ignore_case)?;
    let found = locate(ctx, warnings)?;
    let mut sources: Vec<(&str, bool, &[PathBuf])> =
        vec![("vanilla", true, std::slice::from_ref(&found.scripts_pbo))];
    sources.extend(
        found
            .mods
            .iter()
            .map(|m| (m.name.as_str(), false, m.pbos.as_slice())),
    );
    let multi = sources.len() > 1;
    let mut result = GrepResult {
        hits: Vec::new(),
        more: 0,
        multi,
    };
    for (name, vanilla, pbos) in sources {
        // the hits of this source; cut to what is left of `max` after every PBO, the rest is only counted
        let mut kept: Vec<GrepHit> = Vec::new();
        let left = max.saturating_sub(result.hits.len());
        for path in pbos {
            let texts = if vanilla {
                script_texts(path, true, warnings)?
            } else {
                match script_texts(path, false, warnings) {
                    Ok(t) => t,
                    Err(e) => {
                        warnings.warn(
                            Warning::new(
                                Some("api-bad-pbo"),
                                format!("skipping unreadable PBO: {e}"),
                            )
                            .in_file(path.display().to_string()),
                        );
                        continue;
                    }
                }
            };
            let mut mine = 0usize;
            let Some((prefix, texts)) = texts else {
                continue;
            };
            // Entries in path order and lines in order give this PBO's hits in output order, so only the
            // first `left` need to be built; the others are counted. Memory follows `left`, not the matches.
            let mut texts = texts;
            texts.sort_by(|a, b| a.0.cmp(&b.0));
            for (entry, text) in &texts {
                let mut shown: Option<String> = None;
                for (i, line) in text.lines().enumerate() {
                    if !rx.is_match(line) {
                        continue;
                    }
                    if mine >= left {
                        result.more += 1;
                        continue;
                    }
                    mine += 1;
                    let path = shown
                        .get_or_insert_with(|| format!("{prefix}\\{entry}"))
                        .clone();
                    let (text, truncated) = cap_line(line);
                    kept.push(GrepHit {
                        source: name.to_string(),
                        path,
                        line: u32::try_from(i + 1).unwrap_or(u32::MAX),
                        text: text.to_string(),
                        truncated,
                    });
                }
            }
            // merge with the PBOs before: keep the first `left` overall, count the others
            kept.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)));
            if kept.len() > left {
                result.more += kept.len() - left;
                kept.truncate(left);
            }
        }
        result.hits.append(&mut kept);
    }
    Ok(result)
}

/// The output of `api grep`: JSON (an array of `{source, path, line, text}` plus `truncated` on cut lines, cut to `max`; lines are cut to [`GREP_LINE_MAX`] bytes) or text lines
/// (`[<source>] <path>:<line>: <text>`, the tag only when mods are selected), then the `... N more lines`
/// note.
///
/// # Errors
///
/// See [`grep`].
pub fn grep_lines(
    ctx: &ApiContext,
    regex: &str,
    ignore_case: bool,
    max: usize,
    json: bool,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<String>, Error> {
    let r = grep(ctx, regex, ignore_case, max, warnings)?;
    if json {
        return Ok(vec![
            serde_json::to_string(&r.hits).map_err(|e| error!("cannot serialize: {e}"))?,
        ]);
    }
    let mut out: Vec<String> = r
        .hits
        .iter()
        .map(|h| {
            let tag = if r.multi {
                format!("[{}] ", h.source)
            } else {
                String::new()
            };
            // paths and text come from files the user did not write
            let mut line = printable(&format!("{tag}{}:{}: {}", h.path, h.line, h.text));
            if h.truncated {
                line.push_str(GREP_CUT_MARKER);
            }
            line
        })
        .collect();
    if out.is_empty() && r.more == 0 {
        out.push(if r.multi {
            "no match".to_string()
        } else {
            "no match  (searched vanilla only; add -m <mod> or -m all for mods)".to_string()
        });
    }
    if r.more > 0 {
        out.push(format!(
            "... {} more lines (raise --max or narrow the query)",
            r.more
        ));
    }
    Ok(out)
}

/// The files of the installed game for `binarize.exe`.
pub mod game_files;
/// Steam and DayZ install discovery, with the locations this program reads from the environment.
pub mod steam;

/// The JSON cache of the indexes, with the cache directory this program reads from the environment.
pub mod cache;
/// The config index of `dayzmake-core`: classes of every config merged the way the engine merges them.
pub use dayzmake_core::index::config as config_index;
/// Lookup of one config class in the config index.
pub mod config_query;
/// Script sources: the PBOs of the game and of mods.
pub mod source;

/// Index model.
pub mod model;
/// The catalogue of the models of the game and of mods, for `dayzmake model`.
pub mod models;
/// Enforce Script declaration parser.
pub mod parse;
/// Lookups on the index and their text and JSON renderers.
pub mod query;
/// Scanner: comments, docs and conditional compilation.
mod scan;

/// One line per index with its key, class count and build, as `dayzmake api update` prints them.
/// The caller sets `refresh` to rebuild the caches.
///
/// # Errors
///
/// See [`load_keyed`].
pub fn update_lines(
    ctx: &ApiContext,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<String>, Error> {
    Ok(load_keyed(ctx, warnings)?
        .into_iter()
        .map(|(key, index)| format!("{key}: {} classes, {}", index.classes.len(), index.build))
        .collect())
}

/// Runs `query` and renders the answer: JSON (one line) or text (at most `max` lines, with a
/// `# <index>: <build>` header per index when `verbose`).
///
/// # Errors
///
/// Returns an error when the indexes cannot be loaded or the query fails.
pub fn answer(
    ctx: &ApiContext,
    query: &Query,
    max: usize,
    json: bool,
    verbose: bool,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<String>, Error> {
    let indexes = load_indexes(ctx, warnings)?;
    let result = run_query(&indexes, query)?;
    if json {
        return Ok(vec![render_json(&result, max)]);
    }
    let mut lines = Vec::new();
    if verbose {
        lines.extend(
            indexes
                .iter()
                .map(|i| printable(&format!("# {}: {}", i.name, i.build))),
        );
    }
    lines.extend(render_text(&result, indexes.len() > 1, max));
    Ok(lines)
}

/// A part of each source file, as `api src --context` and `--lines` select it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SrcRange {
    /// `n` lines before and after the declaration.
    Context(usize),
    /// The lines `from` to `to`, both 1-based and inclusive.
    Lines(usize, usize),
}

impl SrcRange {
    /// The range the options ask for; `None` when neither is given. `--context` and `--lines` exclude each
    /// other and `--cat`.
    ///
    /// # Errors
    ///
    /// Returns an error for a combination of the options, a value that is not a number (`--context`) or
    /// `<from>-<to>` (`--lines`), or `from` greater than `to`.
    pub fn parse(
        cat: bool,
        context: Option<&str>,
        lines: Option<&str>,
    ) -> Result<Option<SrcRange>, Error> {
        if context.is_some() && lines.is_some() {
            return Err(error!("--context and --lines exclude each other"));
        }
        if cat && (context.is_some() || lines.is_some()) {
            return Err(error!("--cat excludes --context and --lines"));
        }
        if let Some(c) = context {
            let n = c
                .trim()
                .parse::<usize>()
                .map_err(|_| error!("--context must be a number, not \"{}\"", printable(c)))?;
            return Ok(Some(SrcRange::Context(n)));
        }
        let Some(l) = lines else { return Ok(None) };
        let bad = || {
            error!(
                "--lines must be <from>-<to>, for example 10-20, not \"{}\"",
                printable(l)
            )
        };
        let (a, b) = l.split_once('-').ok_or_else(bad)?;
        let a = a.trim().parse::<usize>().map_err(|_| bad())?;
        let b = b.trim().parse::<usize>().map_err(|_| bad())?;
        if a > b {
            return Err(error!("--lines {a}-{b}: the start is after the end"));
        }
        Ok(Some(SrcRange::Lines(a, b)))
    }

    /// The 1-based inclusive bounds in a file of `total` lines, clamped to the file; `from > to` means
    /// nothing is selected.
    fn bounds(self, decl: u32, total: usize) -> (usize, usize) {
        let (from, to) = match self {
            SrcRange::Context(n) => {
                let d = usize::try_from(decl).unwrap_or(usize::MAX);
                (d.saturating_sub(n), d.saturating_add(n))
            }
            SrcRange::Lines(a, b) => (a, b),
        };
        (from.max(1), to.min(total))
    }
}

/// `api src --context` or `--lines`: the selected lines of each file that declares `name`, as
/// `// ==== ...` headers followed by `<line>| <text>` (the line number right-aligned to the widest in the range)
/// or as JSON (`{"files": [{..., "lines": [{"line": n, "text": "..."}]}]}`).
///
/// # Errors
///
/// See [`src_contents`].
pub fn src_range(
    ctx: &ApiContext,
    name: &str,
    range: SrcRange,
    json: bool,
    warnings: &mut dyn WarningSink,
) -> Result<String, Error> {
    let files = src_contents(ctx, name, warnings)?;
    let mut out = String::new();
    let mut jfiles = Vec::new();
    for f in &files {
        let total = f.text.lines().count();
        let (from, to) = range.bounds(f.line, total);
        let picked: Vec<(usize, &str)> = if from > to {
            Vec::new()
        } else {
            f.text
                .lines()
                .enumerate()
                .skip(from - 1)
                .take(to - from + 1)
                .map(|(i, t)| (i + 1, t))
                .collect()
        };
        if json {
            let lines: Vec<serde_json::Value> = picked
                .iter()
                .map(|(n, t)| serde_json::json!({"line": n, "text": t}))
                .collect();
            jfiles.push(serde_json::json!({
                "index": f.index, "pbo": f.pbo, "prefix": f.prefix,
                "path": f.path, "line": f.line, "lines": lines,
            }));
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        let _ = writeln!(
            out,
            "// ==== [{}] {} {}\\{}:{}",
            f.index, f.pbo, f.prefix, f.path, f.line
        ); // writing to a String cannot fail
        let width = picked.last().map_or(1, |(n, _)| n.to_string().len());
        for (n, t) in picked {
            let _ = writeln!(out, "{n:>width$}| {t}"); // writing to a String cannot fail
        }
    }
    if json {
        return serde_json::to_string(&serde_json::json!({ "files": jfiles }))
            .map_err(|e| error!("cannot serialize: {e}"));
    }
    Ok(out)
}

/// `api src --cat`: the full source files as JSON (`{"files": [...]}`) or as text.
///
/// # Errors
///
/// Returns an error when the name is unknown or a PBO cannot be read.
pub fn src_cat(
    ctx: &ApiContext,
    name: &str,
    json: bool,
    warnings: &mut dyn WarningSink,
) -> Result<String, Error> {
    if json {
        let files = src_contents(ctx, name, warnings)?;
        serde_json::to_string(&serde_json::json!({ "files": files }))
            .map_err(|e| error!("cannot serialize: {e}"))
    } else {
        cat_sources(ctx, name, warnings)
    }
}

/// The merged config index of the game and of the selected mods, see [`load::load_config`].
/// With `lines`, one `# config <source>: <n> classes, <build>` line per source is added for `-v`.
///
/// # Errors
///
/// Returns an error when the install or a selected mod is missing, the game has no PBOs or the cache cannot
/// be read. A mod or PBO that cannot be read is skipped with a warning.
pub fn load_config(
    ctx: &ApiContext,
    lines: &mut Vec<String>,
    warnings: &mut dyn WarningSink,
) -> Result<config_index::ConfigLayer, Error> {
    let found = locate_mods(ctx, true, warnings)?;
    let options = load_options(ctx, &found);
    let (config, sources) = load::load_config(&found.game, &found.mods, &options, warnings)?;
    lines.extend(config_lines(&sources));
    Ok(config)
}

/// How the catalogue and the config of the located game are loaded, with the cache of this program.
fn load_options(ctx: &ApiContext, found: &Located) -> load::LoadOptions {
    load::LoadOptions::new(cache::options(), ctx.branch, found.build.clone())
        .with_refresh(ctx.refresh)
}

/// The `# config` line of each source whose config was read.
fn config_lines(sources: &[load::SourceInfo]) -> impl Iterator<Item = String> {
    sources.iter().filter_map(|source| {
        let classes = source.classes?;
        let build = source
            .build
            .as_ref()
            .map_or_else(String::new, |build| format!(", {build}"));
        Some(format!(
            "# config {}: {classes} classes{build}",
            printable(&source.name)
        ))
    })
}

/// `dayzmake api config`: the class at `path` with its inheritance chain, resolved properties, subclasses and
/// PBOs, as JSON (one line) or text (at most `max` lines, with `# config ...` lines when `verbose`).
///
/// # Errors
///
/// Returns an error when the config index cannot be loaded or the class does not exist or has an inheritance
/// cycle.
pub fn config_answer(
    ctx: &ApiContext,
    path: &str,
    max: usize,
    json: bool,
    verbose: bool,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<String>, Error> {
    let mut header = Vec::new();
    let layer = load_config(ctx, &mut header, warnings)?;
    let answer = config_query::lookup(&layer, path)?;
    if json {
        return Ok(vec![config_query::render_json(&answer, max)?]);
    }
    let mut lines = Vec::new();
    if verbose {
        lines.extend(header);
    }
    lines.extend(config_query::render_text(&answer, max));
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::{ModSource, ModSpec, SourceId, catalogue_key, resolve_mod, source_ids};
    use crate::api::steam::Branch;

    /// The key of a catalogue of the stable branch, without names, for the sources `ids`.
    fn key(ids: &[SourceId]) -> String {
        catalogue_key(Branch::Stable, false, &[], ids)
    }

    #[test]
    fn two_different_lists_of_sources_never_give_the_same_key() {
        let lists: Vec<Vec<SourceId>> = vec![
            vec![],
            vec![SourceId::Steam],
            vec![SourceId::Steam, SourceId::Steam],
            vec![SourceId::Dayz("game".into())],
            vec![SourceId::Dayz("g".into()), SourceId::Dayz("ame".into())],
            vec![SourceId::Workshop(1)],
            vec![SourceId::Workshop(2)],
            vec![SourceId::Workshop(1), SourceId::Workshop(2)],
            vec![SourceId::Workshop(2), SourceId::Workshop(1)],
            vec![SourceId::InGame("a".to_string())],
            vec![
                SourceId::InGame("a".to_string()),
                SourceId::InGame("b".to_string()),
            ],
            vec![SourceId::InGame("ab".to_string())],
            // the parts of two sources would run together without a length in front of each one
            vec![SourceId::InGame("ain-gameb".to_string())],
            vec![SourceId::Folder("a".into())],
            vec![SourceId::Folder("a".into()), SourceId::Folder("b".into())],
            vec![SourceId::Folder("ab".into())],
            vec![SourceId::Folder("afolderb".into())],
            vec![
                SourceId::Folder("a".into()),
                SourceId::InGame("b".to_string()),
            ],
        ];
        let keys: Vec<String> = lists.iter().map(|ids| key(ids)).collect();
        for (at, one) in keys.iter().enumerate() {
            for (other, two) in keys.iter().enumerate() {
                if at == other {
                    continue;
                }
                assert_ne!(
                    one,
                    two,
                    "{:?} and {:?} give the same key",
                    lists.get(at),
                    lists.get(other)
                );
            }
        }
    }

    #[test]
    fn a_name_of_the_selection_is_no_source() {
        let named = catalogue_key(Branch::Stable, false, &["steam".to_string()], &[]);
        assert_ne!(named, key(&[SourceId::Steam]));
    }

    /// A mod in the folder `dir`, with a workshop id or without one.
    fn source(dir: &Path, workshop: Option<u64>) -> ModSource {
        fs::create_dir_all(dir.join("addons")).unwrap();
        let mut source =
            resolve_mod(&ModSpec::Dir(dir.to_path_buf()), Branch::Stable, &[]).unwrap();
        // as an alias has it: the folder that the user or Steam names
        source.dir = dir.to_path_buf();
        source.workshop = workshop;
        source
    }

    #[test]
    fn a_mod_is_its_workshop_id_or_its_path_below_the_game_or_its_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let ids = |game: &str, dayz: bool| {
            let game = root.join(game);
            let (inside, other) = (game.join("mods/@inside"), root.join("@other"));
            let mods = [
                source(&inside, None),
                source(&other, None),
                source(&inside, Some(7)),
            ];
            source_ids(dayz, &game, &mods)
        };
        let mods = [
            SourceId::InGame("mods/@inside".to_string()),
            SourceId::Folder(root.join("@other")),
            SourceId::Workshop(7),
        ];
        let first = ids("first", false);
        assert_eq!(first[0], SourceId::Steam);
        assert_eq!(first[1..], mods);
        // a Steam game in another folder has the same sources
        assert_eq!(ids("second", false), first);
        // a game of `--dayz` is its folder
        let dayz = ids("second", true);
        assert_eq!(dayz[0], SourceId::Dayz(root.join("second")));
        assert_eq!(dayz[1..], mods);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_folder_is_the_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let game = root.join("game");
        fs::create_dir_all(game.join("@inside")).unwrap();
        std::os::unix::fs::symlink(&game, root.join("link")).unwrap();
        let link = root.join("link");
        assert_eq!(
            source_ids(true, &link, &[source(&game.join("@inside"), None)]),
            source_ids(true, &game, &[source(&link.join("@inside"), None)])
        );
    }

    #[test]
    fn the_names_of_a_selection_do_not_run_together() {
        let two = catalogue_key(
            Branch::Stable,
            false,
            &["a".to_string(), "b".to_string()],
            &[],
        );
        let one = catalogue_key(Branch::Stable, false, &["ab".to_string()], &[]);
        assert_ne!(two, one);
    }

    #[test]
    fn the_branch_and_the_selection_are_a_part_of_the_key() {
        let stable = catalogue_key(Branch::Stable, false, &[], &[]);
        assert_ne!(stable, catalogue_key(Branch::Experimental, false, &[], &[]));
        assert_ne!(stable, catalogue_key(Branch::Stable, true, &[], &[]));
        assert_ne!(
            stable,
            catalogue_key(Branch::Stable, false, &["a".to_string()], &[])
        );
    }
}
