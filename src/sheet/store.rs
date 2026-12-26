//! The folder of a sheet: the files of the site, `sheet.json` and the rule for what may be replaced and removed.
//!
//! A [`Store`] writes one version of a site into a folder. `sheet.json` is the [`Manifest`] of the version and
//! the last file that the store writes. While a version is written, the folder has no `sheet.json` but the list
//! `sheet.partial`, which names each file before the store writes it. So a later run knows the files of a run
//! that did not finish.
//!
//! A store takes only a folder that is missing, empty, or has `sheet.json` or `sheet.partial`; the last needs
//! `force`. It replaces and removes only files that these two name. Their content is untrusted: a path with a
//! character outside `[a-z0-9_./-]` or with a part that starts with `.` is refused, as is a path through a
//! symbolic link.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Error, ErrorKind, Read as _, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use dayzmake_core::error;
use dayzmake_core::error::printable;

use super::GeneratedFile;
use crate::cli_io::AtomicTarget;

/// The name of the manifest in the folder of a sheet.
const MANIFEST: &str = "sheet.json";
/// The name of the list of a version that is not finished.
const PARTIAL: &str = "sheet.partial";
/// The most bytes of a manifest or of a list that are read or written. A sheet of all models has about 10 MB.
const MOST_BYTES: u64 = 64 * 1024 * 1024;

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
            sha1: hex(&Sha1::digest(body)),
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

/// Writes one version of a sheet into a folder: [`Store::open`], [`Store::write`] for each file, then
/// [`Store::finish`].
#[derive(Debug)]
pub struct Store {
    dir: PathBuf,
    /// The files that `sheet.json` and `sheet.partial` name: those that the store may replace and remove.
    known: BTreeSet<String>,
    manifest: Manifest,
    /// `sheet.partial`, from the first change of the folder on.
    partial: Option<File>,
}

impl Store {
    /// The store of the folder `dir`. It changes nothing: the first [`Store::write`] does.
    ///
    /// # Errors
    ///
    /// `dir` is a file, has files and neither `sheet.json` nor `sheet.partial`, or has one of them and `force` is
    /// false. One of them is too large, damaged, a symbolic link, or names a path that leaves the folder or goes
    /// through a symbolic link.
    pub fn open(dir: &Path, force: bool) -> Result<Self, Error> {
        let shown = printable(&dir.display().to_string());
        let mut store = Self {
            dir: dir.to_path_buf(),
            known: BTreeSet::new(),
            manifest: Manifest::default(),
            partial: None,
        };
        match fs::metadata(dir) {
            Ok(meta) if !meta.is_dir() => return Err(error!("{shown} is no folder")),
            Ok(_) => {}
            Err(why) if why.kind() == ErrorKind::NotFound => return Ok(store),
            Err(why) => return Err(error!("{shown}: {why}")),
        }
        let manifest = store.read(MANIFEST)?;
        let partial = store.read(PARTIAL)?;
        if manifest.is_none() && partial.is_none() {
            let mut entries = fs::read_dir(dir).map_err(|why| error!("{shown}: {why}"))?;
            if entries.next().is_some() {
                return Err(error!(
                    "{shown} has files and no {MANIFEST} of a sheet; give a new or an empty folder"
                ));
            }
            return Ok(store);
        }
        if !force {
            return Err(error!("{shown} has a sheet already; -f replaces it"));
        }
        if let Some(bytes) = manifest {
            let manifest: Manifest = serde_json::from_slice(&bytes)
                .map_err(|why| error!("{shown}: {MANIFEST} is damaged: {why}"))?;
            store.known.extend(manifest.files.into_keys());
        }
        if let Some(bytes) = partial {
            // a line without its end was not written whole, so its file was not written
            let lines = String::from_utf8_lossy(&bytes);
            let whole = lines.split_inclusive('\n');
            let whole = whole.filter_map(|line| line.strip_suffix('\n'));
            store.known.extend(whole.map(str::to_string));
        }
        for path in &store.known {
            let target = store.target(path)?;
            if fs::symlink_metadata(&target).is_ok_and(|meta| meta.is_dir()) {
                return Err(error!("{shown}: {} is a folder", printable(path)));
            }
        }
        Ok(store)
    }

    /// Whether this version has the file at `path` already.
    #[must_use]
    pub fn has(&self, path: &str) -> bool {
        self.manifest.files.contains_key(path)
    }

    /// Writes a file of the version. A file that has these bytes already is not written again.
    ///
    /// # Errors
    ///
    /// The path leaves the folder, goes through a symbolic link, or has a file that the sheet does not know. The
    /// version has other bytes at this path. A file cannot be written.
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
        let same = match fs::symlink_metadata(&target) {
            Ok(meta) => {
                let same = meta.is_file()
                    && meta.len() == entry.size
                    && fs::read(&target).is_ok_and(|there| there == body);
                if !(same || meta.is_file() && self.known.contains(&path)) {
                    return Err(error!(
                        "{} is there and is not a file of the sheet",
                        printable(&target.display().to_string())
                    ));
                }
                same
            }
            Err(why) if why.kind() == ErrorKind::NotFound => false,
            Err(why) => return Err(failed(&target, &why)),
        };
        self.begin()?;
        if !self.known.contains(&path) {
            if let Some(partial) = &mut self.partial {
                partial
                    .write_all(format!("{path}\n").as_bytes())
                    .map_err(|why| failed(&self.dir.join(PARTIAL), &why))?;
            }
            self.known.insert(path.clone());
        }
        if !same {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|why| failed(parent, &why))?;
            }
            replace(&target, &body)?;
        }
        self.manifest.files.insert(path, entry);
        Ok(())
    }

    /// Removes the files of the earlier version that this one does not have, then writes `sheet.json`.
    ///
    /// # Errors
    ///
    /// A file cannot be removed or written.
    pub fn finish(mut self) -> Result<Manifest, Error> {
        self.begin()?;
        let stale = self.known.iter();
        let stale = stale.filter(|path| !self.manifest.files.contains_key(*path));
        let mut folders = BTreeSet::new();
        for path in stale {
            let target = self.target(path)?;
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

    /// Writes `sheet.partial` and removes `sheet.json`, before the first change of a file of the sheet.
    fn begin(&mut self) -> Result<(), Error> {
        if self.partial.is_some() {
            return Ok(());
        }
        fs::create_dir_all(&self.dir).map_err(|why| failed(&self.dir, &why))?;
        let partial = self.dir.join(PARTIAL);
        let manifest = self.dir.join(MANIFEST);
        let lines = self.known.iter().flat_map(|path| [path.as_str(), "\n"]);
        let lines: String = lines.collect();
        if partial.exists() || manifest.exists() {
            replace(&partial, lines.as_bytes())?;
        } else {
            // no temporary file: one that stays would make an empty folder no folder of a sheet
            File::create_new(&partial).map_err(|why| failed(&partial, &why))?;
        }
        match fs::remove_file(&manifest) {
            Ok(()) => {}
            Err(why) if why.kind() == ErrorKind::NotFound => {}
            Err(why) => return Err(failed(&manifest, &why)),
        }
        let file = OpenOptions::new().append(true).open(&partial);
        self.partial = Some(file.map_err(|why| failed(&partial, &why))?);
        Ok(())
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

    /// Where the file `path` of the sheet is, when it stays in the folder and no folder on the way is a link.
    fn target(&self, path: &str) -> Result<PathBuf, Error> {
        let allowed = path.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-' | b'/')
        });
        let mut parts = path.split('/');
        if !allowed
            || path == MANIFEST
            || path == PARTIAL
            || parts.any(|part| part.is_empty() || part.starts_with('.'))
        {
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

fn failed(path: &Path, why: &dyn std::fmt::Display) -> Error {
    error!("{}: {why}", printable(&path.display().to_string()))
}

/// Writes a whole file or nothing.
fn replace(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let mut target = AtomicTarget::create(path, true)?;
    target.write_all(bytes).map_err(|why| failed(path, &why))?;
    target.commit()
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, byte| {
        // writing into a String never fails
        let _ = write!(out, "{byte:02x}");
        out
    })
}
