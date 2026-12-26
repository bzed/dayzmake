//! The folder of a sheet: the files of the site, `sheet.json` and the rule for what may be replaced and removed.
//!
//! A [`Store`] writes one version of a site into a folder. `sheet.json` is the [`Manifest`] of the version and
//! the last file that the store writes. While a version is written, the folder has no `sheet.json` but the list
//! `sheet.partial`, which names each file before the store writes it. So a later run knows the files of a run
//! that did not finish.
//!
//! A store takes only a folder that is missing, empty, or has `sheet.json` or `sheet.partial`; the last needs
//! `force`. The content of these two is untrusted. A path in them must be a path that a sheet has: `index.html`,
//! `a/<sha1>.css` or `.js`, `g/<group>.html`, `m/<name>_<40 hex digits>.html`, `img/<sha1>.webp` or
//! `plan/<sha1>.svg`, and no folder on the way can be a symbolic link. The store replaces or removes a file only
//! when the file still has the size and the SHA-1 that one of the two names for it. A file that is missing is no
//! error. Another file with the same bytes as the new one is not taken over. The store never writes through a
//! symbolic link. `sheet.json` names a file only when the file is there with its size at the end of the run.
//!
//! The store syncs the content of each file before it renames the file into place, and the line of `sheet.partial`
//! before the file that the line names, once for a group of files. It does not sync folders. So after a loss of
//! power, a file can still differ from what the lists say, and the store then refuses it: move that file, or write
//! into a new folder. A list that is damaged needs a new folder.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Read as _, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use dayzmake_core::error;
use dayzmake_core::error::printable;
use dayzmake_core::pbo::is_device_name;

use super::GeneratedFile;
use crate::cli_io::AtomicTarget;

/// The name of the manifest in the folder of a sheet.
const MANIFEST: &str = "sheet.json";
/// The name of the list of a version that is not finished.
const PARTIAL: &str = "sheet.partial";
/// The most bytes of a manifest or of a list that are read or written. A sheet of all models has about 10 MB.
const MOST_BYTES: u64 = 64 * 1024 * 1024;
/// The most changed files that an error names.
const MOST_NAMED: usize = 5;
/// The store writes files in groups of at most this many, or of about this many bytes, so that one sync of
/// `sheet.partial` serves a group.
const GROUP_FILES: usize = 64;
const GROUP_BYTES: usize = 8 * 1024 * 1024;

/// A file of a sheet, as the manifest names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ManifestFile {
    /// The number of bytes.
    pub size: u64,
    /// The SHA-1 of the bytes, as 40 hex digits.
    pub sha1: String,
    /// The content type for HTTP.
    pub content_type: String,
}

impl ManifestFile {
    /// The entry of a file with these bytes and this content type.
    #[must_use]
    pub fn new(body: &[u8], content_type: impl Into<String>) -> Self {
        Self {
            size: u64::try_from(body.len()).unwrap_or(u64::MAX),
            sha1: sha1_of(body),
            content_type: content_type.into(),
        }
    }
}

/// The files of one version of a sheet, by their `/`-separated paths below its folder. `sheet.json` is not in it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Manifest {
    /// The files.
    pub files: BTreeMap<String, ManifestFile>,
}

/// A content that a file of a sheet can have: its size and its SHA-1.
type Content = (u64, String);

/// Writes one version of a sheet into a folder: [`Store::open`], [`Store::write`] for each file, then
/// [`Store::finish`].
#[derive(Debug)]
pub struct Store {
    dir: PathBuf,
    /// The files that `sheet.json` and `sheet.partial` name, with their contents: those that the store may replace
    /// and remove.
    known: BTreeMap<String, BTreeSet<Content>>,
    /// The SHA-1 of `sheet.json` and of `sheet.partial` as [`Store::open`] saw them.
    seen: [Option<String>; 2],
    manifest: Manifest,
    /// The files to write, whose lines `sheet.partial` has but did not sync.
    waiting: Vec<(String, Vec<u8>)>,
    /// `sheet.partial`, from the first change of the folder on.
    partial: Option<File>,
    /// Whether files are shared by hard links; see [`Store::sharing`].
    sharing: Option<Sharing>,
}

/// What a store that shares files takes them from.
#[derive(Debug)]
struct Sharing {
    /// The folder and the manifest of the version before.
    earlier: Option<(PathBuf, Manifest)>,
}

impl Store {
    /// The store of the folder `dir`. It changes nothing: the first [`Store::write`] does.
    ///
    /// # Errors
    ///
    /// `dir` is a file, has files and neither `sheet.json` nor `sheet.partial`, or has one of them and `force` is
    /// false. One of them is too large, damaged, a symbolic link, or names a path that no sheet has or that goes
    /// through a symbolic link. A file that they name has another content than they say.
    pub fn open(dir: &Path, force: bool) -> Result<Self, Error> {
        let shown = printable(&dir.display().to_string());
        let mut store = Self {
            dir: dir.to_path_buf(),
            known: BTreeMap::new(),
            seen: [None, None],
            manifest: Manifest::default(),
            waiting: Vec::new(),
            partial: None,
            sharing: None,
        };
        match fs::metadata(dir) {
            Ok(meta) if !meta.is_dir() => return Err(error!("{shown} is no folder")),
            Ok(_) => {}
            Err(why) if why.kind() == ErrorKind::NotFound => return Ok(store),
            Err(why) => return Err(error!("{shown}: {why}")),
        }
        let [manifest, partial] = store.lists()?;
        if manifest.is_none() && partial.is_none() {
            if !is_empty(dir)? {
                return Err(error!(
                    "{shown} has files and no {MANIFEST} of a sheet; give a new or an empty folder"
                ));
            }
            return Ok(store);
        }
        if !force {
            return Err(error!("{shown} has a sheet already; -f replaces it"));
        }
        store.seen = [&manifest, &partial].map(|list| list.as_deref().map(sha1_of));
        if let Some(bytes) = manifest {
            let manifest: Manifest = serde_json::from_slice(&bytes)
                .map_err(|why| error!("{shown}: {MANIFEST} is damaged: {why}"))?;
            for (path, file) in manifest.files {
                let contents = store.known.entry(path).or_default();
                contents.insert((file.size, file.sha1));
            }
        }
        if let Some(bytes) = partial {
            // a line without its end was not written whole, so its file was not written
            let lines = String::from_utf8_lossy(&bytes);
            let whole = lines.split_inclusive('\n');
            for line in whole.filter_map(|line| line.strip_suffix('\n')) {
                let (content, path) = parse_line(line).ok_or_else(|| {
                    error!(
                        "{shown}: {PARTIAL} is damaged at the line \"{}\"",
                        printable(line)
                    )
                })?;
                store.known.entry(path).or_default().insert(content);
            }
        }
        store.check_all()?;
        Ok(store)
    }

    /// Makes the store share files by hard links, for the versions of a served catalogue: a file that the version
    /// `earlier` has with the same content, and each file of [`Store::copy`]. So the store must write into a folder
    /// of its own, and no program may change a shared file in place. A file system without hard links gets copies.
    #[must_use]
    pub(crate) fn sharing(mut self, earlier: Option<(&Path, &Manifest)>) -> Self {
        self.sharing = Some(Sharing {
            earlier: earlier.map(|(dir, manifest)| (dir.to_path_buf(), manifest.clone())),
        });
        self
    }

    /// Puts the content of the file `source` at `path`: a hard link when the store shares files, else a copy.
    /// `sha1` is that of the content.
    ///
    /// # Errors
    ///
    /// `source` cannot be read, and the errors of [`Store::write`].
    pub(crate) fn copy(
        &mut self,
        path: &str,
        source: &Path,
        sha1: &str,
        content_type: &'static str,
    ) -> Result<(), Error> {
        if self.has(path) {
            return Ok(());
        }
        let shown = || printable(&source.display().to_string());
        if self.sharing.is_some() {
            let size = fs::metadata(source)
                .map_err(|why| error!("cannot read {}: {why}", shown()))?
                .len();
            let entry = ManifestFile {
                size,
                sha1: sha1.to_string(),
                content_type: content_type.to_string(),
            };
            if self.link(path, source, entry)? {
                return Ok(());
            }
        }
        let body = fs::read(source).map_err(|why| error!("cannot read {}: {why}", shown()))?;
        self.write(GeneratedFile::new(path, body, content_type))
    }

    /// Links the file `source`, which has the size of `entry`, to `path`. False when no link can be made.
    fn link(&mut self, path: &str, source: &Path, entry: ManifestFile) -> Result<bool, Error> {
        let target = self.target(path)?;
        let fits = fs::symlink_metadata(source)
            .is_ok_and(|meta| meta.is_file() && meta.len() == entry.size);
        if !fits {
            return Ok(false);
        }
        self.begin()?;
        // before the lists name the content: a file at the target is for the writing to check against them
        if fs::symlink_metadata(&target).is_ok() {
            return Ok(false);
        }
        self.name(path, (entry.size, entry.sha1.clone()))?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|why| failed(parent, &why))?;
        }
        // a file system without hard links, or a file that came just now, is for the writing to see
        if fs::hard_link(source, &target).is_err() {
            return Ok(false);
        }
        // the source can be older than this process, with a umask that took no bit
        #[cfg(unix)]
        close_for_others(&target)?;
        self.manifest.files.insert(path.to_string(), entry);
        Ok(true)
    }

    /// Names a content of a file in `sheet.partial`, before the file is there.
    fn name(&mut self, path: &str, content: Content) -> Result<(), Error> {
        let contents = self.known.entry(path.to_string()).or_default();
        if !contents.contains(&content) {
            if let Some(partial) = &mut self.partial {
                partial
                    .write_all(line(&content, path).as_bytes())
                    .map_err(|why| failed(&self.dir.join(PARTIAL), &why))?;
            }
            contents.insert(content);
        }
        Ok(())
    }

    /// Whether this version has the file at `path` already.
    #[must_use]
    pub fn has(&self, path: &str) -> bool {
        self.manifest.files.contains_key(path)
    }

    /// Writes a file of the version. A file that the lists name and that has these bytes already is not written
    /// again. The store can keep a file and write it with a later call, at the latest with [`Store::finish`].
    ///
    /// # Errors
    ///
    /// The path is none that a sheet has, goes through a symbolic link, or has a file that the sheet did not write.
    /// The version has other bytes at this path. The folder changed after [`Store::open`]. A file cannot be
    /// written.
    pub fn write(&mut self, file: GeneratedFile) -> Result<(), Error> {
        let GeneratedFile {
            path,
            body,
            content_type,
        } = file;
        let target = self.target(&path)?;
        let entry = ManifestFile::new(&body, content_type);
        if let Some(there) = self.manifest.files.get(&path) {
            return if *there == entry {
                Ok(())
            } else {
                Err(error!("two files of the sheet have the path {path}"))
            };
        }
        let earlier = self.sharing.as_ref().and_then(|s| s.earlier.as_ref());
        let shared = earlier
            .filter(|(_, manifest)| manifest.files.get(&path) == Some(&entry))
            .map(|(dir, _)| dir.join(&path));
        // the bytes, not only the size: the earlier version can have been changed since
        if let Some(source) = shared
            && fs::read(&source).is_ok_and(|there| there == body)
            && self.link(&path, &source, entry.clone())?
        {
            return Ok(());
        }
        // before the check of the file, so that the time between the check and the change is short
        self.begin()?;
        let same = match fs::symlink_metadata(&target) {
            Ok(meta) => {
                // equal bytes only save the writing: a file that no list names stays the user's
                self.check(&path, &target)?;
                meta.len() == entry.size && fs::read(&target).is_ok_and(|there| there == body)
            }
            Err(why) if why.kind() == ErrorKind::NotFound => false,
            Err(why) => return Err(failed(&target, &why)),
        };
        self.name(&path, (entry.size, entry.sha1.clone()))?;
        self.manifest.files.insert(path.clone(), entry);
        if !same {
            self.waiting.push((path, body));
            let bytes = self.waiting.iter().map(|(_, body)| body.len());
            if self.waiting.len() >= GROUP_FILES || bytes.sum::<usize>() >= GROUP_BYTES {
                self.flush()?;
            }
        }
        Ok(())
    }

    /// Writes the files that wait, after the lines that name them are on the disk. A file that cannot be written
    /// still waits after the error, so that [`Store::finish`] does not name it in `sheet.json` without a file.
    fn flush(&mut self) -> Result<(), Error> {
        if self.waiting.is_empty() {
            return Ok(());
        }
        if let Some(partial) = &self.partial {
            partial
                .sync_data()
                .map_err(|why| failed(&self.dir.join(PARTIAL), &why))?;
        }
        while let Some((path, body)) = self.waiting.last() {
            // again, immediately before the change
            let target = self.target(path)?;
            self.check(path, &target)?;
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|why| failed(parent, &why))?;
            }
            replace(&target, body)?;
            self.waiting.pop();
        }
        Ok(())
    }

    /// Removes the files of the earlier version that this one does not have, then writes `sheet.json`.
    ///
    /// # Errors
    ///
    /// A file cannot be removed or written, a file to remove changed, a file of this version was removed or has
    /// another size now, or the folder changed after [`Store::open`].
    pub fn finish(mut self) -> Result<Manifest, Error> {
        self.begin()?;
        self.flush()?;
        let stale = self.known.keys();
        let stale = stale.filter(|path| !self.manifest.files.contains_key(*path));
        let mut folders = BTreeSet::new();
        for path in stale {
            let target = self.target(path)?;
            self.check(path, &target)?;
            match fs::remove_file(&target) {
                Ok(()) => {}
                Err(why) if why.kind() == ErrorKind::NotFound => {}
                Err(why) => return Err(failed(&target, &why)),
            }
            if path.contains('/') {
                folders.extend(target.parent().map(Path::to_path_buf));
            }
        }
        // deepest first; a folder that still has a file stays, so the error says nothing
        for folder in folders.iter().rev() {
            let _ = fs::remove_dir(folder);
        }
        self.check_written()?;
        let mut text = serde_json::to_vec(&self.manifest)
            .map_err(|why| error!("cannot write {MANIFEST}: {why}"))?;
        text.push(b'\n');
        if u64::try_from(text.len()).map_or(true, |length| length > MOST_BYTES) {
            return Err(error!("the sheet has too many files for {MANIFEST}"));
        }
        replace(&self.dir.join(MANIFEST), &text)?;
        self.partial = None;
        let partial = self.dir.join(PARTIAL);
        fs::remove_file(&partial).map_err(|why| failed(&partial, &why))?;
        Ok(self.manifest)
    }

    /// An error when a file of this version is not there with its size. The content is not read again.
    fn check_written(&self) -> Result<(), Error> {
        let mut gone = Vec::new();
        for (path, file) in &self.manifest.files {
            let target = self.target(path)?;
            match fs::symlink_metadata(&target) {
                Ok(meta) if meta.is_file() && meta.len() == file.size => {}
                Ok(_) => gone.push(path.as_str()),
                Err(why) if why.kind() == ErrorKind::NotFound => gone.push(path.as_str()),
                Err(why) => return Err(failed(&target, &why)),
            }
        }
        if gone.is_empty() {
            return Ok(());
        }
        let why = format!(
            "files of the sheet were removed or changed during the run: {}; run the command again with -f",
            named(&gone)
        );
        Err(failed(&self.dir, &why))
    }

    /// Writes `sheet.partial` and removes `sheet.json`, before the first change of a file of the sheet.
    fn begin(&mut self) -> Result<(), Error> {
        if self.partial.is_some() {
            return Ok(());
        }
        fs::create_dir_all(&self.dir).map_err(|why| failed(&self.dir, &why))?;
        let lists = self.lists()?;
        let now = lists.map(|list| list.as_deref().map(sha1_of));
        let new = self.seen == [None, None];
        if now != self.seen || new && !is_empty(&self.dir)? {
            return Err(failed(
                &self.dir,
                &"the folder changed while the sheet was made; run the command again",
            ));
        }
        // a file can have changed since `open` checked it
        self.check_all()?;
        let partial = self.dir.join(PARTIAL);
        let manifest = self.dir.join(MANIFEST);
        let lines = self
            .known
            .iter()
            .flat_map(|(path, contents)| contents.iter().map(move |content| line(content, path)));
        let lines: String = lines.collect();
        // the handle stays for the lines of this run: the path is not opened again, where a link can be by then
        let file = if new {
            // no temporary file: one that stays would make an empty folder no folder of a sheet. Another run that
            // was faster has made the file.
            Some(File::create_new(&partial).map_err(|why| failed(&partial, &why))?)
        } else {
            written(&partial, lines.as_bytes())?.commit_and_keep()?
        };
        match fs::remove_file(&manifest) {
            Ok(()) => {}
            Err(why) if why.kind() == ErrorKind::NotFound => {}
            Err(why) => return Err(failed(&manifest, &why)),
        }
        self.partial = file;
        Ok(())
    }

    /// An error that names the files of the lists that have another content than these say.
    fn check_all(&self) -> Result<(), Error> {
        let mut changed = Vec::new();
        for path in self.known.keys() {
            if !self.is_unchanged(path, &self.target(path)?)? {
                changed.push(path.as_str());
            }
        }
        if changed.is_empty() {
            Ok(())
        } else {
            Err(self.refused(&changed))
        }
    }

    /// An error when the file `path` at `target` has another content than the lists say.
    fn check(&self, path: &str, target: &Path) -> Result<(), Error> {
        if self.is_unchanged(path, target)? {
            Ok(())
        } else {
            Err(self.refused(&[path]))
        }
    }

    /// Whether nothing is at `target`, or a file with a content that the lists name for `path`.
    fn is_unchanged(&self, path: &str, target: &Path) -> Result<bool, Error> {
        let meta = match fs::symlink_metadata(target) {
            Ok(meta) => meta,
            Err(why) if why.kind() == ErrorKind::NotFound => return Ok(true),
            Err(why) => return Err(failed(target, &why)),
        };
        let contents = self.known.get(path);
        let mut sizes = contents.into_iter().flatten().map(|(size, _)| *size);
        if !meta.is_file() || !sizes.any(|size| size == meta.len()) {
            return Ok(false);
        }
        let found = (meta.len(), sha1_of_file(target)?);
        Ok(contents.is_some_and(|contents| contents.contains(&found)))
    }

    /// The error for files that are not as the sheet wrote them. It names the first [`MOST_NAMED`].
    fn refused(&self, changed: &[&str]) -> Error {
        let (files, them) = match changed.len() {
            1 => ("file is not as the sheet wrote it", "it"),
            _ => ("files are not as the sheet wrote them", "them"),
        };
        let why = format!(
            "{} {files}: {}; move {them}, then run the command again with -f",
            changed.len(),
            named(changed)
        );
        failed(&self.dir, &why)
    }

    /// The bytes of `sheet.json` and of `sheet.partial`.
    fn lists(&self) -> Result<[Option<Vec<u8>>; 2], Error> {
        Ok([self.read(MANIFEST)?, self.read(PARTIAL)?])
    }

    /// The bytes of `sheet.json` or `sheet.partial`; [`None`] without the file.
    fn read(&self, name: &str) -> Result<Option<Vec<u8>>, Error> {
        let path = self.dir.join(name);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => {
                return Err(failed(&path, &"it is a symbolic link or a folder"));
            }
            Err(why) if why.kind() == ErrorKind::NotFound => return Ok(None),
            Err(why) => return Err(failed(&path, &why)),
        }
        let mut bytes = Vec::new();
        File::open(&path)
            .and_then(|file| {
                file.take(MOST_BYTES.saturating_add(1))
                    .read_to_end(&mut bytes)
            })
            .map_err(|why| failed(&path, &why))?;
        if u64::try_from(bytes.len()).map_or(true, |length| length > MOST_BYTES) {
            return Err(failed(&path, &"it is too large for a sheet"));
        }
        Ok(Some(bytes))
    }

    /// Where the file `path` of the sheet is, when a sheet has such a path and no folder on the way is a link.
    fn target(&self, path: &str) -> Result<PathBuf, Error> {
        if !is_sheet_path(path) {
            return Err(error!(
                "\"{}\" is no path of a file of a sheet",
                printable(path)
            ));
        }
        let mut target = self.dir.clone();
        let mut parts = path.split('/').peekable();
        while let Some(part) = parts.next() {
            target.push(part);
            if parts.peek().is_none() {
                break;
            }
            match fs::symlink_metadata(&target) {
                Ok(meta) if !meta.is_dir() => {
                    return Err(failed(
                        &target,
                        &"it is a symbolic link or a file, not a folder",
                    ));
                }
                Ok(_) => {}
                Err(why) if why.kind() == ErrorKind::NotFound => {}
                Err(why) => return Err(failed(&target, &why)),
            }
        }
        Ok(target)
    }
}

/// The manifest of a finished version in the folder `dir`; [`None`] without one that can be read.
pub(crate) fn finished(dir: &Path) -> Option<Manifest> {
    let path = dir.join(MANIFEST);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MOST_BYTES {
        return None;
    }
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// The first [`MOST_NAMED`] of `paths`, for an error.
fn named(paths: &[&str]) -> String {
    let names = paths.iter().take(MOST_NAMED);
    let mut names: Vec<String> = names.map(|path| printable(path)).collect();
    if paths.len() > MOST_NAMED {
        names.push("...".to_string());
    }
    names.join(", ")
}

/// Whether a sheet has files with paths like `path`. No such path leaves the folder, and none is a name of a
/// device or ends in a dot, which Windows drops.
pub(crate) fn is_sheet_path(path: &str) -> bool {
    if path == "index.html" {
        return true;
    }
    let hex_digits = |text: &str, length: usize| {
        text.len() == length && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    };
    let word = |text: &str| {
        text.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    };
    let parts = path.split_once('/');
    let Some((folder, (stem, extension))) =
        parts.and_then(|(folder, file)| Some((folder, file.split_once('.')?)))
    else {
        return false;
    };
    match (folder, extension) {
        ("a", "css" | "js") | ("img", "webp") | ("plan", "svg") => hex_digits(stem, 40),
        // a group, or a later page of it
        ("g", "html") => {
            let (group, page) = stem.split_once('-').unwrap_or((stem, "2"));
            !group.is_empty()
                && word(group)
                && !is_device_name(group)
                && !page.is_empty()
                && page.bytes().all(|b| b.is_ascii_digit())
        }
        ("m", "html") => stem
            .rsplit_once('_')
            .is_some_and(|(name, hash)| word(name) && hex_digits(hash, 40)),
        _ => false,
    }
}

/// The line of `sheet.partial` for a content of a file.
fn line((size, sha1): &Content, path: &str) -> String {
    format!("{sha1} {size} {path}\n")
}

/// The content and the path of a line of `sheet.partial` without its end.
fn parse_line(line: &str) -> Option<(Content, String)> {
    let mut parts = line.splitn(3, ' ');
    let (sha1, size, path) = (parts.next()?, parts.next()?, parts.next()?);
    Some(((size.parse().ok()?, sha1.to_string()), path.to_string()))
}

fn is_empty(dir: &Path) -> Result<bool, Error> {
    let mut entries = fs::read_dir(dir).map_err(|why| failed(dir, &why))?;
    Ok(entries.next().is_none())
}

fn sha1_of(bytes: &[u8]) -> String {
    hex(&Sha1::digest(bytes))
}

/// The SHA-1 of a file, which is read in parts.
fn sha1_of_file(path: &Path) -> Result<String, Error> {
    let mut file = File::open(path).map_err(|why| failed(path, &why))?;
    let mut hash = Sha1::new();
    let mut part = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut part).map_err(|why| failed(path, &why))?;
        if read == 0 {
            return Ok(hex(&hash.finalize()));
        }
        hash.update(part.get(..read).unwrap_or_default());
    }
}

fn failed(path: &Path, why: &dyn std::fmt::Display) -> Error {
    error!("{}: {why}", printable(&path.display().to_string()))
}

/// Takes the write bit of all users from the file at `path`.
#[cfg(unix)]
fn close_for_others(path: &Path) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = fs::symlink_metadata(path)
        .map_err(|why| failed(path, &why))?
        .permissions()
        .mode();
    if mode & 0o002 != 0 {
        fs::set_permissions(path, fs::Permissions::from_mode(mode & 0o7775))
            .map_err(|why| failed(path, &why))?;
    }
    Ok(())
}

/// A target for `path` with all bytes, not committed. It replaces a link at `path` and never follows it.
fn written(path: &Path, bytes: &[u8]) -> Result<AtomicTarget, Error> {
    let mut target = AtomicTarget::create_no_follow(path)?;
    target.write_all(bytes).map_err(|why| failed(path, &why))?;
    Ok(target)
}

/// Writes a whole file or nothing.
fn replace(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    written(path, bytes)?.commit()
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, byte| {
        // writing into a String never fails
        let _ = write!(out, "{byte:02x}");
        out
    })
}

#[cfg(test)]
mod tests {
    use super::{GeneratedFile, Manifest, ManifestFile, Store, fs};

    #[test]
    fn a_file_in_the_way_of_a_link_is_not_taken_over() {
        let tmp = tempfile::tempdir().expect("tmp");
        let source = tmp.path().join("source");
        fs::write(&source, b"same").expect("source");
        let out = tmp.path().join("sheet");
        let earlier = Manifest::default();
        let mut store = Store::open(&out, false)
            .expect("open")
            .sharing(Some((tmp.path(), &earlier)));
        // the folder of the sheet first, then the file of somebody else
        store.begin().expect("begin");
        fs::write(out.join("index.html"), b"same").expect("foreign");
        let entry = ManifestFile::new(b"same", "text/html");
        let error = store
            .copy("index.html", &source, &entry.sha1, "text/html")
            .expect_err("the sheet did not write it");
        assert!(error.to_string().contains("index.html"), "{error}");
        drop(store);
        // so no later run removes it
        let store = Store::open(&out, true).expect("open");
        store.finish().expect("finish");
        assert_eq!(fs::read(out.join("index.html")).expect("read"), b"same");
    }

    #[test]
    fn a_changed_file_of_the_earlier_version_is_not_shared() {
        let tmp = tempfile::tempdir().expect("tmp");
        let page = || GeneratedFile::new("index.html", b"right".to_vec(), "text/html");
        let first = tmp.path().join("1");
        let mut store = Store::open(&first, false).expect("open").sharing(None);
        store.write(page()).expect("write");
        let earlier = store.finish().expect("finish");
        // other bytes of the same size
        fs::write(first.join("index.html"), b"wrong").expect("change");
        let second = tmp.path().join("2");
        let mut store = Store::open(&second, false)
            .expect("open")
            .sharing(Some((&first, &earlier)));
        store.write(page()).expect("write");
        store.finish().expect("finish");
        assert_eq!(fs::read(second.join("index.html")).expect("read"), b"right");
        assert_eq!(fs::read(first.join("index.html")).expect("read"), b"wrong");
    }
}
