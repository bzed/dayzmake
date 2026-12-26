//! The versions of a served catalogue that stay on the disk and in the table of the server.
//!
//! These are the current version and the one before it, the newest complete version, and for some time the
//! complete version before that one. A visitor loads the pictures of a page when he scrolls to them, so a page of
//! an older complete version needs its files for a while.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::commands::model_sheet::own_folder;
use crate::serve::Version;
use crate::sheet::{Manifest, finished};

/// The name of the file that marks the folder of a complete version.
const COMPLETE: &str = "complete";
/// The largest number of a version; a larger one leaves no room to count on.
const LAST: u64 = 1 << 62;

/// A version on the disk.
#[derive(Debug)]
pub(super) struct Published {
    pub(super) folder: PathBuf,
    pub(super) manifest: Manifest,
    /// No model waits for its pictures.
    pub(super) complete: bool,
    /// The number of pictures; 0 for a version of an earlier process.
    pub(super) drawn: usize,
}

impl Published {
    fn table(&self) -> Version {
        Version::new(&self.folder, &self.manifest, None)
    }

    /// Whether the list and the first page of the version are still there.
    pub(super) fn is_there(&self) -> bool {
        ["sheet.json", "index.html"]
            .iter()
            .all(|name| is_file(&self.folder.join(name)))
    }

    /// Marks the folder of a complete version, for a later process.
    pub(super) fn mark_complete(folder: &Path) -> std::io::Result<()> {
        fs::File::create_new(folder.join(COMPLETE)).map(drop)
    }
}

/// The versions that stay.
#[derive(Debug, Default)]
pub(super) struct Kept {
    current: Option<Arc<Published>>,
    previous: Option<Arc<Published>>,
    /// The newest complete version.
    complete: Option<Arc<Published>>,
    /// The complete version before it, and when it goes.
    retired: Option<(Arc<Published>, Instant)>,
}

impl Kept {
    pub(super) fn current(&self) -> Option<&Published> {
        self.current.as_deref()
    }

    /// Makes `version` the current one. A complete version lets the complete one before it stay for `stay`.
    pub(super) fn add(&mut self, version: Published, now: Instant, stay: Duration) {
        let version = Arc::new(version);
        if version.complete
            && let Some(before) = self.complete.replace(Arc::clone(&version))
        {
            self.retired = Some((before, now + stay));
        }
        self.previous = self.current.replace(version);
    }

    /// Drops the complete version whose time is over at `now`; true when the set of versions changed.
    pub(super) fn expire(&mut self, now: Instant) -> bool {
        let over = self
            .retired
            .as_ref()
            .is_some_and(|(_, until)| now >= *until);
        if over {
            self.retired = None;
        }
        over
    }

    /// The versions, the newest first; one can be in the list twice.
    fn all(&self) -> impl Iterator<Item = &Published> {
        [&self.current, &self.previous, &self.complete]
            .into_iter()
            .flatten()
            .chain(self.retired.iter().map(|(version, _)| version))
            .map(AsRef::as_ref)
    }

    pub(super) fn folders(&self) -> Vec<&Path> {
        self.all().map(|version| version.folder.as_path()).collect()
    }

    /// The names of the files of all versions.
    pub(super) fn files(&self) -> impl Iterator<Item = &String> {
        self.all().flat_map(|version| version.manifest.files.keys())
    }

    /// The table of the server: the current version, with the files of the others that a page of them needs.
    pub(super) fn table(&self) -> Version {
        let mut all = self.all();
        let empty = || Version::new(Path::new(""), &Manifest::default(), None);
        let current = all.next().map_or_else(empty, Published::table);
        all.fold(current, |table, older| table.keeping(&older.table()))
    }

    /// The versions that an earlier process left below `versions`, and the number of the next one. The other
    /// versions there are removed. Call it only with the lock.
    pub(super) fn restore(
        versions: &Path,
        now: Instant,
        stay: Duration,
    ) -> std::io::Result<(Self, u64)> {
        let mut numbers = BTreeMap::new();
        match fs::read_dir(versions) {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry?;
                    if let Some(number) = number_of(&entry.file_name()) {
                        // a version that another user could have made is not served
                        if entry.file_type()?.is_dir() {
                            own_folder(&entry.path())?;
                        }
                        numbers.insert(number, entry.path());
                    }
                }
            }
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => {}
            Err(why) => return Err(why),
        }
        let mut found = numbers.into_values().rev().filter_map(|folder| {
            let is_folder = fs::symlink_metadata(&folder).is_ok_and(|meta| meta.is_dir());
            let manifest = is_folder.then(|| finished(&folder)).flatten()?;
            let complete = is_file(&folder.join(COMPLETE));
            Some(Arc::new(Published {
                folder,
                manifest,
                complete,
                drawn: 0,
            }))
        });
        let mut kept = Self {
            current: found.next(),
            previous: found.next(),
            ..Self::default()
        };
        let older: Vec<_> = found.collect();
        let mut complete = [&kept.current, &kept.previous]
            .into_iter()
            .flatten()
            .chain(&older)
            .filter(|version| version.complete)
            .cloned();
        kept.complete = complete.next();
        kept.retired = complete.next().map(|version| (version, now + stay));
        drop(complete);
        remove_others(versions, &kept.folders());
        // above all that stays, also an entry that is no version; a number near the largest one does not count, so
        // that there is room for the next versions
        let next = match fs::read_dir(versions) {
            Ok(entries) => entries
                .flatten()
                .filter_map(|entry| number_of(&entry.file_name()))
                .filter(|number| *number < LAST / 2)
                .max()
                .map_or(1, |n| n + 1),
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => 1,
            Err(why) => return Err(why),
        };
        Ok((kept, next))
    }
}

/// The number of the folder of a version with the name `name`, in the form in which it is written.
fn number_of(name: &std::ffi::OsStr) -> Option<u64> {
    let name = name.to_str()?;
    let number: u64 = name.parse().ok()?;
    (number < LAST && number.to_string() == name).then_some(number)
}

fn is_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
}

/// Removes the folders of the versions below `versions` that are not in `keep`. All else stays. A file that is
/// open on Windows stays until a later start.
pub(super) fn remove_others(versions: &Path, keep: &[&Path]) {
    let Ok(entries) = fs::read_dir(versions) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_version = number_of(&entry.file_name()).is_some()
            && entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_version && !keep.contains(&path.as_path()) {
            // what cannot be removed now is tried again
            let _ = fs::remove_dir_all(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(name: &str, complete: bool) -> Published {
        Published {
            folder: PathBuf::from(name),
            manifest: Manifest::default(),
            complete,
            drawn: 0,
        }
    }

    fn folders(kept: &Kept) -> Vec<&str> {
        let mut names: Vec<&str> = kept.folders().iter().filter_map(|p| p.to_str()).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    #[test]
    fn the_complete_versions_stay_for_their_time() {
        let (start, stay) = (Instant::now(), Duration::from_mins(10));
        let mut kept = Kept::default();
        kept.add(version("1", false), start, stay);
        kept.add(version("2", true), start, stay);
        kept.add(version("3", false), start, stay);
        kept.add(version("4", false), start, stay);
        // the newest complete one stays, however old it is
        assert!(!kept.expire(start + stay * 100));
        assert_eq!(folders(&kept), ["2", "3", "4"]);

        kept.add(version("5", true), start, stay);
        assert_eq!(folders(&kept), ["2", "4", "5"]);
        kept.add(version("6", true), start, stay);
        assert_eq!(folders(&kept), ["5", "6"]);
        kept.add(version("7", false), start, stay);
        assert_eq!(folders(&kept), ["5", "6", "7"]);
        assert!(!kept.expire(start + stay / 2));
        assert!(kept.expire(start + stay));
        assert_eq!(folders(&kept), ["6", "7"]);
    }

    #[test]
    fn only_a_number_in_its_form_is_a_version() {
        for name in ["0", "7", "120"] {
            assert!(number_of(name.as_ref()).is_some(), "{name}");
        }
        for name in ["007", "+7", "-1", "x", "", "18446744073709551615"] {
            assert!(number_of(name.as_ref()).is_none(), "{name}");
        }
    }
}
