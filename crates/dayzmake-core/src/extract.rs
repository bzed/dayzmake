//! Extracts a whole DayZ install, a mod or a single PBO into one tree organised by prefix.
//!
//! The tree is written to a staging folder next to the target and swapped in with a rename when
//! everything succeeded, so a failed or repeated run never leaves a half-written or stale tree. The
//! entry names, prefixes and PBO files are untrusted: names are validated like [`crate::pbo::unpack`]
//! does and the offenders are skipped with a warning.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, BufReader, Cursor, Error, ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::config::{Config, WriteOptions, is_rapified};
use crate::error::{ErrorExt, printable};
use crate::pbo::{
    EntryFilter, IndexEntry, decompress_entry, prefix_relative, read_index, safe_relative_path,
    unpack_relative, warn_leading_separator,
};
use crate::warning::{Warning, WarningSink};

/// The file in the target that maps every prefix to its PBO.
const MAP_FILE: &str = "pbo-map.tsv";

/// What [`extract`] does.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct ExtractOptions {
    /// Replace an existing target folder instead of failing.
    pub force: bool,
    /// Write every rapified `*.bin` as text, with the extension `.cpp`.
    pub derapify: bool,
    /// Glob patterns of entries to leave out; see [`EntryFilter`].
    pub exclude: Vec<String>,
    /// Glob patterns of the entries to write; see [`EntryFilter`]. Empty means every entry.
    pub only: Vec<String>,
}

/// What [`extract`] wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExtractSummary {
    pbos: usize,
    files: usize,
}

impl ExtractSummary {
    /// The number of PBOs that were read.
    #[must_use]
    pub fn pbos(&self) -> usize {
        self.pbos
    }

    /// The number of files in the tree, without the PBO map.
    #[must_use]
    pub fn files(&self) -> usize {
        self.files
    }
}

/// A PBO of the source: its path and its path relative to the source with `/` separators.
struct SourcePbo {
    path: PathBuf,
    relative: String,
}

/// Removes the staging folder unless it was handed over.
struct Staging {
    path: PathBuf,
    armed: bool,
}

impl Drop for Staging {
    fn drop(&mut self) {
        if self.armed {
            // best effort on the way out: the error that got us here matters more
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

fn is_dir(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_dir())
}

fn list_folder(dir: &Path) -> Result<fs::ReadDir, Error> {
    fs::read_dir(dir).prepend_error(format!(
        "Failed to read folder \"{}\":",
        printable(&dir.display().to_string())
    ))
}

/// The folders directly in `dir`, with their names. A symbolic link to a folder is a folder.
fn subfolders(dir: &Path) -> Result<Vec<(String, PathBuf)>, Error> {
    let shown = printable(&dir.display().to_string());
    let mut found = Vec::new();
    for entry in list_folder(dir)? {
        let entry = entry.prepend_error(format!("Failed to read folder \"{shown}\":"))?;
        let path = entry.path();
        if is_dir(&path) {
            found.push((entry.file_name().to_string_lossy().into_owned(), path));
        }
    }
    Ok(found)
}

/// The `*.pbo` files directly in `dir`; `shown` is the path of `dir` relative to the source.
fn pbos_in(dir: &Path, shown: &str) -> Result<Vec<SourcePbo>, Error> {
    let mut found = Vec::new();
    for file in list_folder(dir)? {
        let file = file.prepend_error("Failed to read folder entry:")?;
        let path = file.path();
        let is_pbo = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pbo"));
        if !is_pbo {
            continue;
        }
        let is_file = match fs::metadata(&path) {
            Ok(meta) => meta.is_file(),
            // a link to nothing is not a file
            Err(e) if e.kind() == ErrorKind::NotFound => false,
            Err(e) => {
                return Err(e).prepend_error(format!(
                    "Failed to read file \"{}\":",
                    printable(&path.display().to_string())
                ));
            }
        };
        if is_file {
            found.push(SourcePbo {
                relative: format!("{shown}/{}", file.file_name().to_string_lossy()),
                path,
            });
        }
    }
    Ok(found)
}

/// The PBOs of the addons folders (any case) directly in the folder `map` of a game folder; `shown` is its name.
///
/// `seen` holds the resolved paths of the addons folders that are already read. They are not read again.
fn map_pbos(
    map: &Path,
    shown: &str,
    seen: &mut BTreeSet<PathBuf>,
) -> Result<Vec<SourcePbo>, Error> {
    let mut names = Vec::new();
    for entry in list_folder(map)? {
        let name = entry
            .prepend_error("Failed to read folder entry:")?
            .file_name();
        if name.eq_ignore_ascii_case("addons") {
            names.push(name);
        }
    }
    names.sort(); // the first name of a folder with more than one is the one of the PBO map
    let mut found = Vec::new();
    for name in names {
        let path = map.join(&name);
        let resolved = match path.canonicalize() {
            Ok(resolved) => resolved,
            // a link to nothing is not a folder
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(e).prepend_error(format!(
                    "Failed to read folder \"{}\":",
                    printable(&path.display().to_string())
                ));
            }
        };
        if is_dir(&resolved) && seen.insert(resolved) {
            let shown = format!("{shown}/{}", name.to_string_lossy());
            found.append(&mut pbos_in(&path, &shown)?);
        }
    }
    Ok(found)
}

/// The PBOs of `source`, in the order of the extract: the file itself, or the `*.pbo` files directly in the
/// `dta` and `addons` folders of a folder (any case), sorted by path.
///
/// A folder with a `dta` folder is a game folder. The PBOs of its maps (`sakhal/addons`) follow, also sorted by
/// path. The search looks at `<folder>/addons` only: a server can hold workshop items in deeper folders, and
/// folders whose names start with `@` or `!` hold mods.
fn find_pbos(source: &Path, warnings: &mut dyn WarningSink) -> Result<Vec<SourcePbo>, Error> {
    let shown = printable(&source.display().to_string());
    let meta = fs::metadata(source).prepend_error(format!("Failed to read source \"{shown}\":"))?;
    if meta.is_file() {
        let name = source
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        return Ok(vec![SourcePbo {
            path: source.to_path_buf(),
            relative: name,
        }]);
    }
    let is_addons = |name: &str| name.eq_ignore_ascii_case("addons");
    let is_dta = |name: &str| name.eq_ignore_ascii_case("dta");
    let (top, mut others): (Vec<_>, Vec<_>) = subfolders(source)?
        .into_iter()
        .partition(|(name, _)| is_dta(name) || is_addons(name));
    let mut found = Vec::new();
    for (name, path) in &top {
        found.append(&mut pbos_in(path, name)?);
    }
    found.sort_by(|a, b| a.relative.cmp(&b.relative));
    if top.iter().any(|(name, _)| is_dta(name)) {
        others.retain(|(name, _)| !name.starts_with(['@', '!']));
        others.sort(); // the order of the warnings
        // a link can lead to a folder that is already read
        let mut seen: BTreeSet<PathBuf> = top
            .iter()
            .filter_map(|(_, path)| path.canonicalize().ok())
            .collect();
        let mut maps = Vec::new();
        for (name, path) in &others {
            // the folders that a failed map has read are not seen: another map can link them
            let mut tried = seen.clone();
            match map_pbos(path, name, &mut tried) {
                Ok(mut pbos) => {
                    maps.append(&mut pbos);
                    seen = tried;
                }
                // any folder can lie next to the game data: one that cannot be read must not stop the extract
                Err(e) => warnings.warn(Warning::new(
                    Some("extract-folder-unreadable"),
                    format!(
                        "Skipping the folder \"{}\"; the PBOs of its addons folder are missing if it has one: {e}",
                        printable(name)
                    ),
                )),
            }
        }
        maps.sort_by(|a, b| a.relative.cmp(&b.relative));
        found.append(&mut maps);
    }
    if found.is_empty() {
        return Err(error!(
            "Found no PBOs in the dta or addons folder of \"{shown}\"."
        ));
    }
    Ok(found)
}

/// Whether `folder` is empty or holds the `pbo-map.tsv` of an earlier run, so that replacing it cannot
/// destroy anything but an extract result.
fn looks_like_extract_result(folder: &Path) -> bool {
    let is_empty = fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_none());
    is_empty || fs::symlink_metadata(folder.join(MAP_FILE)).is_ok_and(|m| m.is_file())
}

/// `path` with symlinks resolved as far as it exists: the nearest existing ancestor is canonicalized and the
/// missing rest appended. `None` if the missing rest has a `..` or a root, which cannot be resolved by name.
fn resolve_for_comparison(path: &Path) -> Option<PathBuf> {
    let mut existing = path.to_path_buf();
    let mut rest = Vec::new();
    let mut resolved = loop {
        if existing.as_os_str().is_empty() {
            existing = PathBuf::from(".");
        }
        if let Ok(done) = existing.canonicalize() {
            break done;
        }
        rest.push(existing.file_name()?.to_os_string());
        if !existing.pop() {
            return None;
        }
    };
    resolved.extend(rest.iter().rev());
    Some(resolved)
}

/// The error for a target that is there: `meta` is its own, not that of what a link points to.
fn taken_target(meta: &fs::Metadata, shown: &str) -> Error {
    if meta.is_dir() {
        error!("Target folder \"{shown}\" already exists. Use --force to replace it.")
    } else {
        error!("Target \"{shown}\" exists and is not a folder.")
    }
}

/// Checks the target before anything is written: an existing one needs `force`, must be a real folder
/// that is empty or an earlier result, and must neither contain nor lie inside the source.
fn check_target(
    sources: &[SourcePbo],
    source: &Path,
    target: &Path,
    force: bool,
) -> Result<(), Error> {
    let shown = printable(&target.display().to_string());
    match fs::symlink_metadata(target) {
        Ok(meta) => {
            if !meta.is_dir() || !force {
                return Err(taken_target(&meta, &shown));
            }
            // paths that cannot be compared count as overlapping: better refuse than delete the source
            let outer = target.canonicalize();
            let overlaps = |inner: &Path| match (&outer, inner.canonicalize()) {
                (Ok(outer), Ok(inner)) => inner.starts_with(outer),
                _ => true,
            };
            // `find_pbos` has just listed the source, so this fails only if it vanishes in between
            let Ok(resolved_source) = source.canonicalize() else {
                return Err(error!(
                    "Cannot resolve the source folder \"{}\".",
                    printable(&source.display().to_string())
                ));
            };
            let inside = match &outer {
                Ok(outer) => outer.starts_with(resolved_source),
                Err(_) => true,
            };
            if inside {
                return Err(error!(
                    "Target folder \"{shown}\" is inside the source; refusing to replace it."
                ));
            }
            if overlaps(source) || sources.iter().any(|s| overlaps(&s.path)) {
                return Err(error!(
                    "Target folder \"{shown}\" contains the source; refusing to replace it."
                ));
            }
            if !looks_like_extract_result(target) {
                return Err(error!(
                    "Target folder \"{shown}\" is not empty and not the result of an earlier extract (it has no {MAP_FILE}); refusing to replace it."
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            // a new target inside the source would write into it, and the next run with --force would
            // refuse it: refuse before anything is created
            let Some(resolved) = resolve_for_comparison(target) else {
                return Err(error!(
                    "Invalid target folder \"{shown}\": cannot resolve \"..\" after a folder that does not exist."
                ));
            };
            // `find_pbos` has just listed the source, so this fails only if it vanishes in between
            let Ok(source) = source.canonicalize() else {
                return Err(error!(
                    "Cannot resolve the source folder \"{}\".",
                    printable(&source.display().to_string())
                ));
            };
            if resolved.starts_with(source) {
                return Err(error!(
                    "Target folder \"{shown}\" is inside the source; refusing to replace it."
                ));
            }
            Ok(())
        }
        Err(e) => Err(e).prepend_error(format!("Failed to read target \"{shown}\":")),
    }
}

/// The final folder name of `target`; a target that ends in `..` or is a root has none and is refused.
fn target_name(target: &Path) -> Result<String, Error> {
    target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| {
            error!(
                "Invalid target folder \"{}\".",
                printable(&target.display().to_string())
            )
        })
}

/// Creates an empty staging folder next to `target` (same parent, so the final rename stays on one
/// file system).
fn create_staging(target: &Path) -> Result<Staging, Error> {
    let name = target_name(target)?;
    let parent = parent_of(target);
    fs::create_dir_all(&parent).prepend_error("Failed to create the folder of the target:")?;
    for attempt in 0..1000_u32 {
        let path = parent.join(format!(".{name}.extract-{}-{attempt}", std::process::id()));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(Staging { path, armed: true }),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e).prepend_error("Failed to create the staging folder:"),
        }
    }
    Err(error!("Failed to find a free name for the staging folder."))
}

fn parent_of(path: &Path) -> PathBuf {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// `data` as text if it is a rapified config.
fn derapify(data: &[u8]) -> Result<Vec<u8>, Error> {
    let config = Config::read_rapified(&mut Cursor::new(data))?;
    let mut text = Vec::new();
    config.write_with(&mut text, &WriteOptions::new())?;
    Ok(text)
}

/// `bytes` with `\`, TAB, CR and LF escaped as `\\`, `\t`, `\r` and `\n`, so that every `\` of the output starts an
/// escape.
fn escape(bytes: &[u8], out: &mut Vec<u8>) {
    for &b in bytes {
        match b {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\t' => out.extend_from_slice(b"\\t"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\n' => out.extend_from_slice(b"\\n"),
            _ => out.push(b),
        }
    }
}

/// The largest entry that is read into memory (compressed ones and derapify candidates); everything
/// else is copied from the PBO to the file in pieces.
const MAX_IN_MEMORY: u64 = 1 << 29;

/// What an entry's file will hold.
enum Content {
    /// Copy this many bytes from the PBO, starting at the offset.
    Stream {
        offset: u64,
        size: u64,
    },
    Bytes(Vec<u8>),
}

/// The state that spans all PBOs of one run.
struct Run<'a> {
    staging: &'a Path,
    options: &'a ExtractOptions,
    filter: EntryFilter,
    /// The PBO paths, by index.
    names: Vec<String>,
    /// Lowercase relative path of every file written -> (path as written, index of its PBO).
    owners: BTreeMap<String, (PathBuf, usize)>,
    /// Prefix bytes and PBO path of every PBO.
    map: Vec<(Vec<u8>, String)>,
    files: usize,
}

impl Run<'_> {
    /// The file already written that a new file at `relative` (lowercase `key`) cannot coexist with: one at
    /// a parent folder's path, or one below `relative` as a folder. Its path, the index of its PBO and
    /// whether it is the file at a parent folder (the new entry needs a folder there).
    fn clash(&self, relative: &Path, key: &str) -> Option<(PathBuf, usize, bool)> {
        for parent in relative.ancestors().skip(1) {
            let parent = parent.to_string_lossy().to_lowercase();
            if let Some((path, owner)) = self.owners.get(&parent) {
                return Some((path.clone(), *owner, true));
            }
        }
        let below = format!("{key}{}", std::path::MAIN_SEPARATOR);
        let (found, (path, owner)) = self.owners.range(below.clone()..).next()?;
        found
            .starts_with(&below)
            .then(|| (path.clone(), *owner, false))
    }

    /// Warns and returns `true` if the file at `relative` clashes with one written earlier, see [`Run::clash`].
    fn skip_clash(
        &self,
        index: usize,
        relative: &Path,
        key: &str,
        warnings: &mut dyn WarningSink,
    ) -> bool {
        let Some((other, owner, other_is_file)) = self.clash(relative, key) else {
            return false;
        };
        let pbo_name = |i: usize| self.names.get(i).map_or("?", String::as_str);
        // shown with `/` on every platform; the keys stay native paths
        let shown = |p: &Path| {
            let parts: Vec<_> = p
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect();
            printable(&parts.join("/"))
        };
        let (pbo, other_pbo) = (printable(pbo_name(index)), printable(pbo_name(owner)));
        // the existing file is at a parent folder of the new entry, or the new entry is a file where it has a folder
        let message = if other_is_file {
            format!(
                "Skipping \"{}\" from {pbo}: it needs \"{}\" as a folder, but {other_pbo} has a file there.",
                shown(relative),
                shown(&other),
            )
        } else {
            format!(
                "Skipping \"{}\" from {pbo}: it is a file, but {other_pbo} has a folder there.",
                shown(relative),
            )
        };
        warnings.warn(Warning::new(Some("extract-path-clash"), message));
        true
    }

    /// Extracts one PBO. A PBO that cannot be read or an entry that cannot be decompressed or written is
    /// an error; unsafe names are skipped.
    fn pbo(
        &mut self,
        index: usize,
        source: &SourcePbo,
        warnings: &mut dyn WarningSink,
    ) -> Result<(), Error> {
        let shown = printable(&source.relative);
        let mut file = BufReader::new(
            File::open(&source.path).prepend_error(format!("Failed to open PBO \"{shown}\":"))?,
        );
        let pbo_index =
            read_index(&mut file).prepend_error(format!("Failed to read PBO \"{shown}\":"))?;

        let stem = source
            .path
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let prefix = pbo_index.prefix.as_deref();
        let folder = match prefix_relative(prefix) {
            Ok(Some(relative)) => Some(relative),
            Ok(None) => safe_relative_path(&stem),
            Err(_) => None,
        };
        let map_prefix = match (prefix_relative(prefix), pbo_index.prefix_bytes) {
            (Ok(None), _) => stem.as_bytes().to_vec(),
            (_, Some(raw)) => raw,
            (_, None) => prefix.unwrap_or_default().as_bytes().to_vec(),
        };
        // `/` separators like the tree, so that the file needs no `\` of its own
        let map_prefix: Vec<u8> = map_prefix
            .iter()
            .map(|&b| if b == b'\\' { b'/' } else { b })
            .collect();
        self.map.push((map_prefix, source.relative.clone()));
        let folder = folder.filter(|f| {
            !f.components().next().is_some_and(|c| {
                c.as_os_str()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(MAP_FILE)
            })
        });
        let Some(folder) = folder else {
            warnings.warn(Warning::new(
                Some("unsafe-path"),
                format!("Skipping PBO \"{shown}\": its prefix is not a safe folder name."),
            ));
            return Ok(());
        };

        for entry in &pbo_index.entries {
            if !self.filter.matches(&entry.name) {
                continue;
            }
            let end = entry.offset.checked_add(entry.size);
            if end.is_none_or(|end| end > pbo_index.len) {
                return Err(error!(
                    "PBO \"{shown}\": entry \"{}\" is truncated (its data ends past the end of the file).",
                    printable(&entry.name)
                ));
            }
            self.entry(index, &folder, entry, &mut file, warnings)
                .prepend_error(format!("PBO \"{shown}\":"))?;
        }
        Ok(())
    }

    /// Writes one entry below `folder`, or warns why it is skipped.
    fn entry<F: Read + Seek>(
        &mut self,
        index: usize,
        folder: &Path,
        entry: &IndexEntry,
        file: &mut F,
        warnings: &mut dyn WarningSink,
    ) -> Result<(), Error> {
        let name = entry.name.as_str();
        if entry.non_utf8 {
            warnings.warn(Warning::new(
                Some("non-utf8-filename"),
                format!("Entry name {name:?} is not valid UTF-8; extracting it as windows-1252."),
            ));
        }
        let Some((mut relative, stripped)) = unpack_relative(name) else {
            warnings.warn(Warning::new(
                Some("unsafe-path"),
                format!("Skipping \"{}\": unsafe path.", printable(name)),
            ));
            return Ok(());
        };
        if stripped {
            warn_leading_separator(name, &relative, warnings);
        }
        let is_bin = relative
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("bin"));
        let fail = |what: &str| format!("{what} \"{}\":", printable(name));
        let mut content = Content::Stream {
            offset: entry.offset,
            size: entry.size,
        };
        if entry.compressed {
            if entry.size > MAX_IN_MEMORY || u64::from(entry.original_size) > MAX_IN_MEMORY {
                return Err(error!(
                    "Compressed entry \"{}\" is too large.",
                    printable(name)
                ));
            }
            let stored =
                read_at(file, entry.offset, entry.size).prepend_error(fail("Failed to read"))?;
            let data = decompress_entry(&stored, entry.original_size)
                .prepend_error(fail("Failed to decompress"))?;
            content = Content::Bytes(data);
        }
        if self.options.derapify && is_bin {
            let (derapified, kept) = derapify_entry(entry, content, file, warnings)?;
            if derapified {
                relative = relative.with_extension("cpp");
            }
            content = kept;
        }
        let relative = folder.join(relative);
        let key = relative.to_string_lossy().to_lowercase();
        if self.skip_clash(index, &relative, &key, warnings) {
            return Ok(()); // the clash is a warning, not an error
        }
        if let Some((old, owner)) = self.owners.get(&key).cloned() {
            if owner == index {
                warnings.warn(Warning::new(
                    Some("duplicate-entry"),
                    format!(
                        "Skipping \"{}\": an entry with the same path was already extracted.",
                        printable(name)
                    ),
                ));
                return Ok(());
            }
            let pbo_name = |i: usize| self.names.get(i).map_or("?", String::as_str);
            warnings.warn(Warning::new(
                Some("duplicate-path"),
                format!(
                    "\"{}\" is in {} and in {}; keeping the one of {}.",
                    printable(&relative.to_string_lossy()),
                    printable(pbo_name(owner)),
                    printable(pbo_name(index)),
                    printable(pbo_name(index)),
                ),
            ));
            // the file is replaced below; one that is already gone does not matter
            let _ = fs::remove_file(self.staging.join(old));
        }
        let path = self.staging.join(&relative);
        // the staging folder is new and holds nothing but what this run wrote, so no path in it is a symlink
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).prepend_error(fail("Failed to create the folder of"))?;
        }
        match content {
            Content::Bytes(data) => fs::write(&path, data),
            Content::Stream { offset, size } => file
                .seek(SeekFrom::Start(offset))
                .and_then(|_| File::create(&path))
                .and_then(|mut out| {
                    let copied = io::copy(&mut file.by_ref().take(size), &mut out)?;
                    if copied == size {
                        Ok(())
                    } else {
                        Err(Error::new(
                            ErrorKind::UnexpectedEof,
                            "the entry is truncated",
                        ))
                    }
                }),
        }
        .prepend_error(fail("Failed to write"))?;
        if self.owners.insert(key, (relative, index)).is_none() {
            self.files += 1;
        }
        Ok(())
    }
}

/// The content of a `.bin` entry as text when it is a rapified config (`true`), else as it was. A config
/// that cannot be derapified is kept with a `derapify-failed` warning.
fn derapify_entry<F: Read + Seek>(
    entry: &IndexEntry,
    content: Content,
    file: &mut F,
    warnings: &mut dyn WarningSink,
) -> Result<(bool, Content), Error> {
    let name = entry.name.as_str();
    let fail = |what: &str| format!("{what} \"{}\":", printable(name));
    let head = match &content {
        Content::Bytes(data) => data.get(..4).map(<[u8]>::to_vec),
        Content::Stream { offset, size } if *size >= 4 => {
            Some(read_at(file, *offset, 4).prepend_error(fail("Failed to read"))?)
        }
        Content::Stream { .. } => None,
    };
    if !head.is_some_and(|h| is_rapified(&h)) {
        return Ok((false, content));
    }
    let data = match content {
        Content::Bytes(data) => data,
        Content::Stream { offset, size } if size <= MAX_IN_MEMORY => {
            read_at(file, offset, size).prepend_error(fail("Failed to read"))?
        }
        Content::Stream { offset, size } => {
            warnings.warn(Warning::new(
                Some("derapify-failed"),
                format!(
                    "Keeping \"{}\" as it is: the entry is too large to derapify.",
                    printable(name)
                ),
            ));
            return Ok((false, Content::Stream { offset, size }));
        }
    };
    match derapify(&data) {
        Ok(text) => Ok((true, Content::Bytes(text))),
        Err(e) => {
            warnings.warn(Warning::new(
                Some("derapify-failed"),
                format!("Keeping \"{}\" as it is: {e}", printable(name)),
            ));
            Ok((false, Content::Bytes(data)))
        }
    }
}

/// `size` bytes of `file` at `offset`; the caller has checked `size` against `MAX_IN_MEMORY`.
fn read_at<F: Read + Seek>(file: &mut F, offset: u64, size: u64) -> Result<Vec<u8>, Error> {
    file.seek(SeekFrom::Start(offset))?;
    let mut data = Vec::new();
    file.by_ref().take(size).read_to_end(&mut data)?;
    if u64::try_from(data.len()).ok() != Some(size) {
        return Err(Error::new(
            ErrorKind::UnexpectedEof,
            "the entry is truncated",
        ));
    }
    Ok(data)
}

/// Moves the finished `staging` folder to `target` and does not replace what another process made there during
/// the run.
///
/// std has no rename without replacement. On unix, `create_dir` takes the free name in one step, and the rename
/// replaces this empty folder; it fails on a folder with content, a file and a link. One window stays: if
/// another process removes the empty folder and makes its own empty folder between the two steps, the rename
/// replaces that one. On Windows, a rename does not replace a folder, so there is only a check before it, and what
/// another process makes between the two can be replaced.
fn move_to_free_target(staging: &mut Staging, target: &Path) -> Result<(), Error> {
    let shown = printable(&target.display().to_string());
    let context = format!("Failed to move the new tree to \"{shown}\":");
    let taken = || fs::symlink_metadata(target).map(|meta| taken_target(&meta, &shown));
    #[cfg(unix)]
    if let Err(e) = fs::create_dir(target) {
        return match taken() {
            Ok(taken) => Err(taken),
            Err(_) => Err(e).prepend_error(context),
        };
    }
    #[cfg(not(unix))]
    if let Ok(taken) = taken() {
        return Err(taken);
    }
    if let Err(e) = fs::rename(&staging.path, target) {
        // takes our empty folder away again; it fails on anything that another process made
        #[cfg(unix)]
        let _ = fs::remove_dir(target);
        return match taken() {
            Ok(taken) => Err(taken),
            Err(_) => Err(e).prepend_error(context),
        };
    }
    staging.armed = false;
    Ok(())
}

/// Replaces `target` with the finished `staging` folder. The old tree is renamed away first, so a failure
/// puts it back.
fn swap(staging: &mut Staging, target: &Path, warnings: &mut dyn WarningSink) -> Result<(), Error> {
    let shown = printable(&target.display().to_string());
    let old = match fs::symlink_metadata(target) {
        Ok(_) => {
            let mut old = staging.path.clone().into_os_string();
            old.push(".old");
            let old = PathBuf::from(old);
            fs::rename(target, &old)
                .prepend_error(format!("Failed to move the old target \"{shown}\" away:"))?;
            Some(old)
        }
        Err(_) => None,
    };
    if let Err(e) = fs::rename(&staging.path, target) {
        if let Some(old) = &old {
            // put the old tree back; if that fails too the error below names where it is
            if let Err(back) = fs::rename(old, target) {
                return Err(error!(
                    "Failed to move the new tree to \"{shown}\": {e}; the old tree is in \"{}\" ({back}).",
                    printable(&old.display().to_string())
                ));
            }
        }
        return Err(e).prepend_error(format!("Failed to move the new tree to \"{shown}\":"));
    }
    staging.armed = false;
    if let Some(old) = old
        && let Err(e) = fs::remove_dir_all(&old)
    {
        warnings.warn(Warning::new(
            Some("old-tree-left"),
            format!(
                "Could not remove the old tree \"{}\": {e}",
                printable(&old.display().to_string())
            ),
        ));
    }
    Ok(())
}

/// Extracts `source` into `target`.
///
/// `source` is a DayZ client or server folder, a mod folder or a single PBO. For a folder, every `*.pbo`
/// directly in its `dta` and `addons` subfolders (any case) is read, in sorted path order. A folder with a `dta`
/// folder is a game folder: the PBOs in the `addons` folders of its maps, such as `sakhal/addons`, follow, also in
/// sorted path order. Folders whose names start with `@` or `!` hold mods and are not read. A folder next to
/// `dta` and `addons` that cannot be read is skipped with an `extract-folder-unreadable` warning. The entries of
/// each PBO go to `<target>/<prefix>/<entry>`; an empty prefix means the file stem of the PBO. Names are
/// validated like [`crate::pbo::unpack`] does and unsafe ones are skipped with a warning. When two PBOs
/// write the same path (ignoring case), the later one wins and a `duplicate-path` warning names both. When
/// an entry would be a file where an earlier one has a folder, or the reverse, the first stays and the
/// later one is skipped with an `extract-path-clash` warning.
/// With `options.derapify`, a rapified `*.bin` becomes a `.cpp` of the same name, or stays a `.bin` with a
/// `derapify-failed` warning. `options.only` and `options.exclude` select entries like they do for
/// [`crate::pbo::unpack`].
///
/// The tree is written to a staging folder next to `target` and then replaces it with one rename, so a
/// re-run drops files that no longer exist and a failure leaves the old tree alone. The file `pbo-map.tsv`
/// in the target has one line per PBO, `prefix<TAB>path of the PBO relative to source` with `/`
/// separators, sorted by prefix. The prefix is written with `/` instead of `\` (like the tree below the target); then
/// `\`, TAB, CR and LF in either column are written as `\\`, `\t`, `\r` and `\n`, so every `\` in the file starts
/// an escape. The bytes of the prefix as stored are in the `--json` output of `inspect`.
///
/// # Errors
///
/// Returns an error if the source has no PBO or cannot be read, a PBO is malformed or an entry is truncated
/// (its data ends past the end of the file), an entry cannot be read or decompressed, the target exists and
/// `options.force` is not set (also when another process makes it during the run; it stays as it is), the target is not a folder, is inside the source or contains it, the target
/// folder is neither empty nor the result of an earlier extract (no `pbo-map.tsv`), or the tree cannot be
/// written. A failure leaves an existing target alone.
pub fn extract(
    source: &Path,
    target: &Path,
    options: &ExtractOptions,
    warnings: &mut dyn WarningSink,
) -> Result<ExtractSummary, Error> {
    let sources = find_pbos(source, warnings)?;
    // before anything looks at the target: `a/missing/..` must fail the same way where it resolves to `a`
    target_name(target)?;
    check_target(&sources, source, target, options.force)?;
    let mut staging = create_staging(target)?;
    let mut run = Run {
        staging: &staging.path.clone(),
        options,
        names: sources.iter().map(|s| s.relative.clone()).collect(),
        filter: EntryFilter::new(options.only.clone(), options.exclude.clone()),
        owners: BTreeMap::new(),
        map: Vec::new(),
        files: 0,
    };
    for (index, source) in sources.iter().enumerate() {
        run.pbo(index, source, warnings)?;
    }
    run.map.sort();
    let mut text = Vec::new();
    for (prefix, path) in &run.map {
        escape(prefix, &mut text);
        text.push(b'\t');
        escape(path.as_bytes(), &mut text);
        text.push(b'\n');
    }
    fs::write(staging.path.join(MAP_FILE), &text).prepend_error("Failed to write the PBO map:")?;
    let summary = ExtractSummary {
        pbos: sources.len(),
        files: run.files,
    };
    if options.force {
        swap(&mut staging, target, warnings)?;
    } else {
        move_to_free_target(&mut staging, target)?;
    }
    Ok(summary)
}
