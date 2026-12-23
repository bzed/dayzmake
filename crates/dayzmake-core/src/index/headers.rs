//! Single entries of PBOs, for a reader that asks for many files one after another: the header of each PBO is
//! parsed once and kept.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Error, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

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

/// The parsed header of a PBO.
#[derive(Debug)]
struct Places {
    prefix: Option<String>,
    /// The entries by name, with `\` as the separator.
    entries: BTreeMap<String, Place>,
    /// The length of the file.
    len: u64,
}

/// What is kept of one PBO: the header, or why it is not there.
#[derive(Debug)]
struct Header {
    /// The length and the time of the file whose header this is.
    stamp: (u64, Option<SystemTime>),
    cost: usize,
    places: Result<Places, String>,
}

/// Reads single entries and parses the header of each PBO once.
///
/// A PBO whose length or time changes is parsed again. The kept headers take at most `limit` bytes; the entries
/// of a PBO whose header does not fit any more are errors.
#[derive(Debug)]
pub(crate) struct PboHeaders {
    headers: BTreeMap<PathBuf, Header>,
    held: usize,
    limit: usize,
}

impl Default for PboHeaders {
    fn default() -> Self {
        Self {
            headers: BTreeMap::new(),
            held: 0,
            limit: MAX_HEADER_BYTES,
        }
    }
}

impl PboHeaders {
    /// The bytes of `entry`, a file of at most `max_bytes` bytes of a PBO below `root`.
    pub(crate) fn read(
        &mut self,
        root: &Path,
        entry: &FileEntry,
        max_bytes: u64,
    ) -> Result<Vec<u8>, Error> {
        let pbo = printable(&entry.pbo.pbo);
        let relative = safe_relative_path(&entry.pbo.pbo)
            .ok_or_else(|| error!("Unsafe path \"{pbo}\" of the PBO of the entry."))?;
        let path = root.join(relative);
        let shown = printable(&path.display().to_string());
        let failed =
            |why: &dyn std::fmt::Display| error!("Failed to read the PBO \"{shown}\":\n{why}");
        let mut file = File::open(&path).map_err(|why| failed(&why))?;
        let metadata = file.metadata().map_err(|why| failed(&why))?;
        let stamp = (metadata.len(), metadata.modified().ok());
        if self
            .headers
            .get(&path)
            .is_none_or(|kept| kept.stamp != stamp)
        {
            if let Some(old) = self.headers.remove(&path) {
                self.held = self.held.saturating_sub(old.cost);
            }
            let header = self.parse(&mut file, stamp);
            self.held = self.held.saturating_add(header.cost);
            self.headers.insert(path.clone(), header);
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
        if safe_relative_path(&name).is_none() {
            return Err(error!("Unsafe name \"{inner}\" of a PBO entry."));
        }
        let place = *places
            .entries
            .get(&separators(&name))
            .ok_or_else(|| error!("The PBO \"{pbo}\" does not hold the entry \"{inner}\"."))?;
        if place
            .offset
            .checked_add(place.size)
            .is_none_or(|end| end > places.len)
        {
            return Err(error!(
                "PBO entry \"{inner}\" is truncated (its data ends past the end of the file)."
            ));
        }
        let unpacked = if place.compressed {
            u64::from(place.original_size)
        } else {
            place.size
        };
        if unpacked > max_bytes || place.size > max_bytes {
            return Err(error!(
                "PBO entry \"{inner}\" is left unread (the byte limit is reached)."
            ));
        }
        file.seek(SeekFrom::Start(place.offset))
            .map_err(|why| failed(&why))?;
        let mut data = Vec::new();
        file.take(place.size)
            .read_to_end(&mut data)
            .map_err(|why| failed(&why))?;
        if u64::try_from(data.len()).ok() != Some(place.size) {
            return Err(error!(
                "PBO entry \"{inner}\" is truncated (its data ends past the end of the file)."
            ));
        }
        if place.compressed {
            data = decompress_entry(&data, place.original_size)?;
        }
        Ok(data)
    }

    /// The header of the open PBO `file`, if it fits in what is left of the limit.
    fn parse(&self, file: &mut File, stamp: (u64, Option<SystemTime>)) -> Header {
        let refused = |why: String| Header {
            stamp,
            cost: 0,
            places: Err(why),
        };
        let index = match read_index(file) {
            Ok(index) => index,
            Err(why) => return refused(why.to_string()),
        };
        let cost = index.entries.iter().fold(0_usize, |sum, entry| {
            sum.saturating_add(header_cost(entry.name.len()))
        });
        if cost > self.limit.saturating_sub(self.held) {
            return refused(format!(
                "The headers of the PBOs that are read need more than {} bytes.",
                self.limit
            ));
        }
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
        assert_eq!(headers.read(tmp.path(), first, 10).unwrap(), b"one");
        let why = headers
            .read(tmp.path(), second, 10)
            .unwrap_err()
            .to_string();
        assert!(why.contains("headers of the PBOs"), "{why}");
        // what is kept still reads
        assert_eq!(headers.read(tmp.path(), first, 10).unwrap(), b"one");
        // a file over the limit of the caller is not read
        let why = headers.read(tmp.path(), first, 2).unwrap_err().to_string();
        assert!(why.contains("byte limit"), "{why}");
    }
}
