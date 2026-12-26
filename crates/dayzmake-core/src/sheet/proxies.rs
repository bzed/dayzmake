//! The bytes of the proxy models that the models of one run share.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::index::headers::Located;

/// Most bytes of all proxy models that one run keeps.
const MAX_BYTES: u64 = 64 * 1024 * 1024;
/// Most bytes of one proxy model that one run keeps.
const MAX_FILE: u64 = 16 * 1024 * 1024;

/// The bytes of proxy models for all threads of one run.
///
/// A model that many models use as a proxy is read from its PBO once. The key is the game path of the proxy; the
/// bytes count only while the file is at the same [`Located`] place. A hit gives the same bytes as a reading, so
/// the pictures and their lists do not depend on it.
///
/// A run keeps at most 64 MiB, one file at most 16 MiB, and the file that was used longest ago leaves first. A
/// thread that panics while it holds the cache takes no other thread with it: a lock that it poisoned gives no
/// hits.
#[derive(Debug)]
pub(super) struct ProxyCache {
    /// Most bytes of all files.
    max_bytes: u64,
    /// Most bytes of one file.
    max_file: u64,
    kept: Mutex<Kept>,
}

/// What a [`ProxyCache`] holds.
#[derive(Debug, Default)]
struct Kept {
    entries: BTreeMap<String, Entry>,
    /// The bytes of all `entries`.
    held: u64,
    /// Counts the uses, so that the entry that was used longest ago leaves first.
    clock: u64,
}

/// The bytes of one proxy model, and where they are from.
#[derive(Debug)]
struct Entry {
    place: Located,
    bytes: Arc<Vec<u8>>,
    /// [`Kept::clock`] at the last use.
    used: u64,
}

impl Default for ProxyCache {
    fn default() -> Self {
        Self::with_limits(MAX_BYTES, MAX_FILE)
    }
}

impl ProxyCache {
    /// A cache of at most `max_bytes` bytes with at most `max_file` bytes for one file.
    fn with_limits(max_bytes: u64, max_file: u64) -> Self {
        Self {
            max_bytes,
            max_file,
            kept: Mutex::new(Kept::default()),
        }
    }

    /// The bytes of the model at `path`, when they are kept and the file is still at `place`.
    pub(super) fn get(&self, path: &str, place: Located) -> Option<Arc<Vec<u8>>> {
        let mut kept = self.kept.lock().ok()?;
        kept.clock = kept.clock.wrapping_add(1);
        let clock = kept.clock;
        let entry = kept.entries.get_mut(path)?;
        if entry.place != place {
            return None;
        }
        entry.used = clock;
        Some(Arc::clone(&entry.bytes))
    }

    /// Keeps `bytes` of the model at `path`, which are at `place`. A file over the limit of one file stays out of
    /// the cache, and so do the files that were used longest ago, until these bytes fit.
    pub(super) fn keep(&self, path: &str, place: Located, bytes: &[u8]) {
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if size > self.max_file {
            return;
        }
        let Ok(mut kept) = self.kept.lock() else {
            return;
        };
        kept.clock = kept.clock.wrapping_add(1);
        let used = kept.clock;
        if let Some(old) = kept.entries.remove(path) {
            kept.held = kept.held.saturating_sub(size_of(&old));
        }
        while size > self.max_bytes.saturating_sub(kept.held) {
            let oldest = kept
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.used)
                .map(|(path, _)| path.clone());
            let Some(old) = oldest.and_then(|path| kept.entries.remove(&path)) else {
                // the cache has no room for these bytes
                return;
            };
            kept.held = kept.held.saturating_sub(size_of(&old));
        }
        kept.held = kept.held.saturating_add(size);
        kept.entries.insert(
            path.to_string(),
            Entry {
                place,
                bytes: Arc::new(bytes.to_vec()),
                used,
            },
        );
    }
}

/// The bytes of an [`Entry`].
fn size_of(entry: &Entry) -> u64 {
    u64::try_from(entry.bytes.len()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::ProxyCache;
    use crate::index::headers::Located;

    /// The place of a file in a PBO of `time` nanoseconds: the length, the time and the place in the PBO.
    fn place(time: u128) -> Located {
        Located {
            size: 100,
            mtime_ns: time,
            offset: 4,
            length: 6,
        }
    }

    /// The bytes of a proxy model: from the cache, or taken from its PBO, which `reads` counts.
    struct Files<'a> {
        cache: &'a ProxyCache,
        reads: usize,
    }

    impl Files<'_> {
        fn read(&mut self, path: &str, length: usize) -> Arc<Vec<u8>> {
            if let Some(bytes) = self.cache.get(path, place(1)) {
                return bytes;
            }
            self.reads += 1;
            let bytes: Arc<Vec<u8>> = Arc::new(vec![7; length]);
            self.cache.keep(path, place(1), &bytes);
            bytes
        }
    }

    /// Twenty models that share one proxy model read its PBO once.
    #[test]
    fn the_proxy_of_twenty_models_is_read_once() {
        let cache = ProxyCache::default();
        let mut files = Files {
            cache: &cache,
            reads: 0,
        };
        let read = files.read("dz\\data\\part.p3d", 8);
        let second = files.read("dz\\data\\part.p3d", 8);
        for _ in 2..20 {
            let again = files.read("dz\\data\\part.p3d", 8);
            assert!(Arc::ptr_eq(&again, &second));
        }
        assert_eq!(files.reads, 1);
        // a hit gives the bytes of the reading
        assert_eq!(read.as_slice(), second.as_slice());
        // a file at another place is read again, and then kept for that place
        assert!(cache.get("dz\\data\\part.p3d", place(2)).is_none());
        let bytes: Arc<Vec<u8>> = Arc::new(vec![8; 8]);
        cache.keep("dz\\data\\part.p3d", place(2), &bytes);
        assert!(cache.get("dz\\data\\part.p3d", place(1)).is_none());
        assert_eq!(
            cache
                .get("dz\\data\\part.p3d", place(2))
                .map(|kept| kept[0]),
            Some(8)
        );
    }

    /// The proxy that was used longest ago leaves the cache first.
    #[test]
    fn the_proxies_that_were_used_longest_ago_leave_first() {
        // room for two files of 8 bytes and for no more
        let cache = ProxyCache::with_limits(16, 8);
        let mut files = Files {
            cache: &cache,
            reads: 0,
        };
        files.read("a.p3d", 8);
        files.read("b.p3d", 8);
        // this use makes `b` the file that was used longest ago
        files.read("a.p3d", 8);
        // and so `b` makes room for `c`
        files.read("c.p3d", 8);
        assert_eq!(files.reads, 3);
        assert!(cache.get("a.p3d", place(1)).is_some());
        assert!(cache.get("b.p3d", place(1)).is_none());
        assert!(cache.get("c.p3d", place(1)).is_some());
    }

    /// A proxy over the limit of one file is read but not kept; the others stay.
    #[test]
    fn a_proxy_over_the_limit_of_one_file_is_not_kept() {
        let cache = ProxyCache::with_limits(1 << 20, 4);
        let mut files = Files {
            cache: &cache,
            reads: 0,
        };
        files.read("big.p3d", 5);
        files.read("small.p3d", 4);
        assert!(cache.get("big.p3d", place(1)).is_none());
        assert!(cache.get("small.p3d", place(1)).is_some());
        assert_eq!(files.reads, 2);
    }
}
