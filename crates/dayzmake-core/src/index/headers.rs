//! Single entries of PBOs, for a reader that asks for many files one after another: the header of each PBO is
//! parsed once and kept.

use std::collections::BTreeMap;
use std::fs::{File, Metadata};
use std::io::{Error, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::files::{FileEntry, inner_name, separators, trim_prefix};
use crate::error::printable;
use crate::pbo::{decompress_entry, read_index, safe_relative_path};

/// Most bytes that the kept headers of [`PboHeaders`] take, by [`header_cost`].
const MAX_HEADER_BYTES: usize = 256 * 1024 * 1024;

/// Bytes that a kept entry takes besides its name.
const ENTRY_COST: usize = 96;

/// What [`PboHeaders`] counts for an entry with a name of `name` bytes.
fn header_cost(name: usize) -> usize {
    name.saturating_add(ENTRY_COST)
}

/// Where the data of one entry is in its PBO.
#[derive(Debug, Clone, Copy)]
struct Place {
    offset: u64,
    size: u64,
    original_size: u32,
    compressed: bool,
}

/// Where an entry is now: the stamp of its PBO and the place of its data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Located {
    /// The length of the PBO.
    pub(crate) size: u64,
    /// The time of the PBO in nanoseconds since the Unix epoch; 0 where the system gives none.
    pub(crate) mtime_ns: u128,
    /// Where the data of the entry starts in the PBO.
    pub(crate) offset: u64,
    /// The length of this data, as it is in the PBO.
    pub(crate) length: u64,
}

/// Why [`PboHeaders::read_located`] failed.
#[derive(Debug)]
pub(crate) struct ReadError {
    pub(crate) why: Error,
    /// The place of the entry in the file that was read, when the content of that file is at fault: the entry is
    /// cut, does not decompress, is over the byte limit or has an unsafe name. [`None`] when the file could not be
    /// opened or read, or its header does not parse or does not fit: another try can succeed.
    pub(crate) at: Option<Located>,
}

impl From<Error> for ReadError {
    fn from(why: Error) -> Self {
        Self { why, at: None }
    }
}

/// The parsed header of a PBO.
#[derive(Debug)]
struct Places {
    prefix: Option<String>,
    /// The entries by name, with `\` as the separator.
    entries: BTreeMap<String, Place>,
    /// The length of the file.
    len: u64,
}

/// The length and the time of a file.
type Stamp = (u64, Option<SystemTime>);

fn stamp(metadata: &Metadata) -> Stamp {
    (metadata.len(), metadata.modified().ok())
}

fn located((size, time): Stamp, place: &Place) -> Located {
    let mtime_ns = time
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    Located {
        size,
        mtime_ns,
        offset: place.offset,
        length: place.size,
    }
}

/// What is kept of one PBO: the header, or why it is not there.
#[derive(Debug)]
struct Header {
    /// The length and the time of the file whose header this is.
    stamp: Stamp,
    cost: usize,
    /// [`PboHeaders::clock`] at the last use.
    used: u64,
    places: Result<Places, String>,
}

/// Reads single entries and parses the header of each PBO once.
///
/// A PBO whose length or time changes is parsed again. The kept headers take at most `limit` bytes: the headers
/// that were used longest ago are dropped to make room. The entries of a PBO whose header alone does not fit are
/// errors. So the result of a read does not depend on the reads before it.
#[derive(Debug)]
pub(crate) struct PboHeaders {
    headers: BTreeMap<PathBuf, Header>,
    held: usize,
    limit: usize,
    /// Counts the uses of the headers.
    clock: u64,
}

impl Default for PboHeaders {
    fn default() -> Self {
        Self {
            headers: BTreeMap::new(),
            held: 0,
            limit: MAX_HEADER_BYTES,
            clock: 0,
        }
    }
}

impl PboHeaders {
    /// [`PboHeaders::read_located`] without the place.
    #[cfg(test)]
    fn read(&mut self, root: &Path, entry: &FileEntry, max_bytes: u64) -> Result<Vec<u8>, Error> {
        match self.read_located(root, entry, max_bytes) {
            Ok((data, _)) => Ok(data),
            Err(failed) => Err(failed.why),
        }
    }

    /// Where `entry` is in its PBO below `root` now. The header of a PBO that did not change is not read again.
    /// [`None`] when the PBO or the entry is not there.
    pub(crate) fn locate(&mut self, root: &Path, entry: &FileEntry) -> Option<Located> {
        let path = root.join(safe_relative_path(&entry.pbo.pbo)?);
        let stamp = stamp(&std::fs::metadata(&path).ok()?);
        if !self.touch(&path, stamp) {
            let mut file = File::open(&path).ok()?;
            self.keep(&path, &mut file, stamp);
        }
        let places = self.headers.get(&path)?.places.as_ref().ok()?;
        let name = inner_name(places.prefix.as_deref(), &entry.path)?;
        let place = places.entries.get(&separators(&name))?;
        Some(located(stamp, place))
    }

    /// Marks the kept header of the PBO at `path` as used now. False without one for this `stamp`.
    fn touch(&mut self, path: &Path, stamp: Stamp) -> bool {
        self.clock = self.clock.wrapping_add(1);
        match self.headers.get_mut(path) {
            Some(kept) if kept.stamp == stamp => {
                kept.used = self.clock;
                true
            }
            _ => false,
        }
    }

    /// Drops the headers that were used longest ago until `cost` more bytes fit.
    fn make_room(&mut self, cost: usize) {
        while cost > self.limit.saturating_sub(self.held) {
            let oldest = self
                .headers
                .iter()
                .filter(|(_, header)| header.cost > 0)
                .min_by_key(|(_, header)| header.used)
                .map(|(path, _)| path.clone());
            let Some(header) = oldest.and_then(|path| self.headers.remove(&path)) else {
                return;
            };
            self.held = self.held.saturating_sub(header.cost);
        }
    }

    /// Parses the header of the open PBO at `path` and keeps it.
    fn keep(&mut self, path: &Path, file: &mut File, stamp: Stamp) {
        if let Some(old) = self.headers.remove(path) {
            self.held = self.held.saturating_sub(old.cost);
        }
        let header = self.parse(file, stamp);
        self.held = self.held.saturating_add(header.cost);
        self.headers.insert(path.to_path_buf(), header);
    }

    /// The bytes of `entry`, a file of at most `max_bytes` bytes of a PBO below `root`, and the place that they
    /// are from.
    pub(crate) fn read_located(
        &mut self,
        root: &Path,
        entry: &FileEntry,
        max_bytes: u64,
    ) -> Result<(Vec<u8>, Located), ReadError> {
        let pbo = printable(&entry.pbo.pbo);
        let relative = safe_relative_path(&entry.pbo.pbo)
            .ok_or_else(|| error!("Unsafe path \"{pbo}\" of the PBO of the entry."))?;
        let path = root.join(relative);
        let shown = printable(&path.display().to_string());
        let failed =
            |why: &dyn std::fmt::Display| error!("Failed to read the PBO \"{shown}\":\n{why}");
        let mut file = File::open(&path).map_err(|why| failed(&why))?;
        let metadata = file.metadata().map_err(|why| failed(&why))?;
        let stamp = stamp(&metadata);
        if !self.touch(&path, stamp) {
            self.keep(&path, &mut file, stamp);
        }
        let places = self
            .headers
            .get(&path)
            .ok_or_else(|| failed(&"it has no header"))?
            .places
            .as_ref()
            .map_err(|why| failed(why))?;
        let name = inner_name(places.prefix.as_deref(), &entry.path).ok_or_else(|| {
            error!(
                "The path \"{}\" of the entry does not start with the prefix of the PBO \"{pbo}\".",
                printable(&entry.path)
            )
        })?;
        let inner = printable(&name);
        let place = places.entries.get(&separators(&name)).copied();
        // a fault of the content, with the place of the entry that has it
        let content = |why: Error| ReadError {
            why,
            at: place.map(|place| located(stamp, &place)),
        };
        if safe_relative_path(&name).is_none() {
            return Err(content(error!("Unsafe name \"{inner}\" of a PBO entry.")));
        }
        let place = place
            .ok_or_else(|| error!("The PBO \"{pbo}\" does not hold the entry \"{inner}\"."))?;
        if place
            .offset
            .checked_add(place.size)
            .is_none_or(|end| end > places.len)
        {
            return Err(content(error!(
                "PBO entry \"{inner}\" is truncated (its data ends past the end of the file)."
            )));
        }
        let unpacked = if place.compressed {
            u64::from(place.original_size)
        } else {
            place.size
        };
        if unpacked > max_bytes || place.size > max_bytes {
            return Err(content(error!(
                "PBO entry \"{inner}\" is left unread (the byte limit is reached)."
            )));
        }
        file.seek(SeekFrom::Start(place.offset))
            .map_err(|why| failed(&why))?;
        let mut data = Vec::new();
        file.take(place.size)
            .read_to_end(&mut data)
            .map_err(|why| failed(&why))?;
        // the file got shorter after its length was read
        if u64::try_from(data.len()).ok() != Some(place.size) {
            return Err(ReadError::from(error!(
                "PBO entry \"{inner}\" is truncated (its data ends past the end of the file)."
            )));
        }
        if place.compressed {
            data = decompress_entry(&data, place.original_size).map_err(content)?;
        }
        Ok((data, located(stamp, &place)))
    }

    /// The header of the open PBO `file`, if it fits in the limit; older headers make room for it.
    fn parse(&mut self, file: &mut File, stamp: Stamp) -> Header {
        let used = self.clock;
        let refused = |why: String| Header {
            stamp,
            cost: 0,
            used,
            places: Err(why),
        };
        let index = match read_index(file) {
            Ok(index) => index,
            Err(why) => return refused(why.to_string()),
        };
        let cost = index.entries.iter().fold(0_usize, |sum, entry| {
            sum.saturating_add(header_cost(entry.name.len()))
        });
        if cost > self.limit {
            return refused(format!(
                "The headers of the PBOs that are read need more than {} bytes.",
                self.limit
            ));
        }
        self.make_room(cost);
        let mut entries = BTreeMap::new();
        for entry in index.entries {
            // the first of two entries with one name, as the reading of many entries takes it
            entries.entry(separators(&entry.name)).or_insert(Place {
                offset: entry.offset,
                size: entry.size,
                original_size: entry.original_size,
                compressed: entry.compressed,
            });
        }
        Header {
            stamp,
            cost,
            used,
            places: Ok(Places {
                prefix: trim_prefix(index.prefix.as_deref()),
                entries,
                len: index.len,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};

    use super::{FileEntry, PboHeaders, header_cost};
    use crate::index::config::PboRef;
    use crate::pbo::PBO;

    /// Writes a PBO with the prefix `a` and one entry `name` with the data `one`, after `patch`, and reads it.
    fn read_one(name: &str, max_bytes: u64, patch: impl Fn(&mut Vec<u8>)) -> (bool, String) {
        let tmp = tempfile::tempdir().unwrap();
        let mut pbo = PBO::new();
        pbo.set_header_extension("prefix", "a");
        pbo.insert_entry("qq/x", b"one".to_vec()).unwrap();
        let mut bytes = Vec::new();
        pbo.write(&mut bytes).unwrap();
        patch(&mut bytes);
        fs::write(tmp.path().join("a.pbo"), bytes).unwrap();
        let entry = entry_of("a.pbo", name);
        let mut headers = PboHeaders::default();
        let failed = headers
            .read_located(tmp.path(), &entry, max_bytes)
            .unwrap_err();
        if let Some(at) = failed.at {
            assert_eq!(headers.locate(tmp.path(), &entry), Some(at));
        }
        (failed.at.is_some(), failed.why.to_string())
    }

    fn entry_of(pbo: &str, name: &str) -> FileEntry {
        FileEntry {
            path: name.to_owned(),
            pbo: PboRef {
                source: "vanilla".to_owned(),
                pbo: pbo.to_owned(),
            },
            prefix: "a".to_owned(),
        }
    }

    /// Where the name of the entry ends in the header.
    fn after_name(bytes: &[u8]) -> usize {
        bytes.windows(5).position(|w| w == b"qq\\x\0").unwrap() + 5
    }

    #[test]
    fn only_a_fault_of_the_content_has_a_place() {
        let same = |_: &mut Vec<u8>| {};
        let content = [
            ("over the limit", read_one("a\\qq\\x", 2, same)),
            (
                "cut",
                read_one("a\\qq\\x", 10, |bytes| {
                    // the SHA-1 with its zero byte, and one byte of the data
                    bytes.truncate(bytes.len() - 22);
                }),
            ),
            (
                "does not decompress",
                read_one("a\\qq\\x", 1000, |bytes| {
                    let at = after_name(bytes);
                    bytes[at..at + 4].copy_from_slice(&0x4370_7273_u32.to_le_bytes());
                    bytes[at + 4..at + 8].copy_from_slice(&100_u32.to_le_bytes());
                }),
            ),
            (
                "unsafe name",
                read_one("a\\..\\x", 10, |bytes| {
                    let at = after_name(bytes) - 5;
                    bytes[at..at + 2].copy_from_slice(b"..");
                }),
            ),
        ];
        for (what, (place, why)) in content {
            assert!(place, "{what}: {why}");
        }
        let other = [
            ("no entry", read_one("a\\other", 10, same)),
            ("another prefix", read_one("b\\qq\\x", 10, same)),
            (
                "no header",
                read_one("a\\qq\\x", 10, |bytes| bytes.truncate(3)),
            ),
        ];
        for (what, (place, why)) in other {
            assert!(!place, "{what}: {why}");
        }
    }

    #[test]
    fn a_file_that_cannot_be_opened_or_a_header_that_does_not_fit_has_no_place() {
        let tmp = tempfile::tempdir().unwrap();
        let mut pbo = PBO::new();
        pbo.set_header_extension("prefix", "a");
        pbo.insert_entry("x", b"one".to_vec()).unwrap();
        pbo.write(&mut File::create(tmp.path().join("a.pbo")).unwrap())
            .unwrap();
        fs::create_dir(tmp.path().join("folder.pbo")).unwrap();
        let mut headers = PboHeaders::default();
        for pbo in ["gone.pbo", "folder.pbo", "../a.pbo"] {
            let failed = headers
                .read_located(tmp.path(), &entry_of(pbo, "a\\x"), 10)
                .unwrap_err();
            assert_eq!(failed.at, None, "{pbo}: {}", failed.why);
        }
        let mut full = PboHeaders {
            limit: 0,
            ..PboHeaders::default()
        };
        let failed = full
            .read_located(tmp.path(), &entry_of("a.pbo", "a\\x"), 10)
            .unwrap_err();
        assert_eq!(failed.at, None, "{}", failed.why);
    }

    #[test]
    fn the_kept_headers_of_the_pbos_have_a_limit() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("addons")).unwrap();
        let mut entries = Vec::new();
        for pbo_name in ["a", "b"] {
            let mut pbo = PBO::new();
            pbo.set_header_extension("prefix", pbo_name);
            pbo.insert_entry("one.txt", b"one".to_vec()).unwrap();
            let relative = format!("addons/{pbo_name}.pbo");
            pbo.write(&mut File::create(tmp.path().join(&relative)).unwrap())
                .unwrap();
            entries.push(FileEntry {
                path: format!("{pbo_name}\\one.txt"),
                pbo: PboRef {
                    source: "vanilla".to_owned(),
                    pbo: relative,
                },
                prefix: pbo_name.to_owned(),
            });
        }
        let [first, second] = entries.as_slice() else {
            panic!("two entries");
        };
        let mut headers = PboHeaders {
            limit: header_cost("one.txt".len()),
            ..PboHeaders::default()
        };
        // the header that was used longest ago makes room, so that no read depends on the reads before it
        for entry in [first, second, second, first] {
            assert_eq!(headers.read(tmp.path(), entry, 10).unwrap(), b"one");
            assert!(headers.held <= headers.limit, "{}", headers.held);
        }
        // a header that does not fit alone is refused, and the kept one stays
        let mut small = PboHeaders {
            limit: header_cost("one.txt".len()) - 1,
            ..PboHeaders::default()
        };
        for _ in 0..2 {
            let why = small.read(tmp.path(), second, 10).unwrap_err().to_string();
            assert!(why.contains("headers of the PBOs"), "{why}");
        }
        // a file over the limit of the caller is not read
        let why = headers.read(tmp.path(), first, 2).unwrap_err().to_string();
        assert!(why.contains("byte limit"), "{why}");
    }
}
