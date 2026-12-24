//! The cache of pictures: one PNG file for each object, set of options and set of input files.
//!
//! Next to each picture is a small JSON file with what the drawing said: the warnings and the number of empty
//! slots. It names the SHA-1 of its picture, so it is never used with another one.
//!
//! The caller names the folder and the version of its program, as for [`crate::index::cache`].

use std::fmt::Write as _;
use std::fs;
use std::io::Error;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use super::scene::{FILE_LIMIT, MISSING_PROXY, MISSING_TEXTURE, TEXTURE_BUDGET};
use super::{RenderOptions, View};
use crate::index::cache::{InputStamp, cache_warning, write_unsynced};
use crate::warning::{Warning, WarningKind, WarningSink};

/// The default of [`PictureCache::max_bytes`].
const MAX_BYTES: u64 = 256 * 1024 * 1024;
/// The first bytes of a PNG file.
const PNG_START: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The last bytes of a PNG file: the end chunk `IEND` with its checksum.
const PNG_END: &[u8] = b"\0\0\0\0IEND\xae\x42\x60\x82";
/// The length of the name of a picture without its extension: a SHA-1 as hex digits.
const NAME: usize = 40;
/// The most bytes of the notes of a picture. A picture with more is drawn again each time.
const MAX_NOTES: usize = 64 * 1024;
/// A temporary file of this age was left by a process that was stopped; a write takes much less.
const OLD_TEMP: Duration = Duration::from_hours(1);
/// The names of the warnings that the drawing gives. The notes of a picture hold only these.
const WARNINGS: [&str; 4] = [MISSING_TEXTURE, MISSING_PROXY, TEXTURE_BUDGET, FILE_LIMIT];

/// A drawn picture.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Drawing {
    /// The PNG file.
    pub png: Vec<u8>,
    /// [`Scene::empty_slots`](super::Scene::empty_slots) of the scene of the picture.
    pub empty_slots: usize,
    /// Whether [`PictureCache::get_or_draw`] stores the picture. Set it to false when the inputs of the key
    /// changed while the picture was drawn: the picture can then be a mix of the old and the new files.
    pub keep: bool,
}

impl Drawing {
    /// A picture that the cache stores.
    #[must_use]
    pub fn new(png: Vec<u8>, empty_slots: usize) -> Self {
        Self {
            png,
            empty_slots,
            keep: true,
        }
    }
}

/// The notes of a picture, as their file has them.
#[derive(Serialize, Deserialize)]
struct Notes {
    /// The SHA-1 of the picture, as hex digits.
    picture: String,
    empty_slots: usize,
    warnings: Vec<Noted>,
}

/// A [`Warning`] in [`Notes`].
#[derive(Serialize, Deserialize)]
struct Noted {
    note: bool,
    name: Option<String>,
    message: String,
    file: Option<String>,
    line: Option<u32>,
}

impl Noted {
    /// The warning again; [`None`] for a name that the drawing does not give.
    fn warning(self) -> Option<Warning> {
        let mut warning = if self.note {
            Warning::note(self.message)
        } else {
            Warning::new(None, self.message)
        };
        if let Some(name) = self.name {
            warning.name = Some(*WARNINGS.iter().find(|have| **have == name)?);
        }
        warning.file = self.file;
        warning.line = self.line;
        Some(warning)
    }
}

/// What a picture is drawn from. Everything that changes the bytes of the picture belongs into the key.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PictureKey {
    /// The object and all that the caller tells the renderer about it, for example the class, the model
    /// path and the [`SceneOptions`](super::SceneOptions).
    pub object: String,
    /// The options of the drawing: the size, the view, the decorations and the background colour.
    pub options: RenderOptions,
    /// The files the picture can be drawn from, in the order in which the sources load: a later mod wins.
    pub inputs: Vec<InputStamp>,
}

impl PictureKey {
    /// The key of the picture of `object` with `options`, drawn from `inputs`.
    #[must_use]
    pub fn new(object: impl Into<String>, options: RenderOptions, inputs: Vec<InputStamp>) -> Self {
        Self {
            object: object.into(),
            options,
            inputs,
        }
    }
}

/// Pictures in a folder, with a limit of their total size.
///
/// The name of a picture is the SHA-1 of its [`PictureKey`], of [`PictureCache::tool_version`] and of the
/// version of this library. So a picture whose inputs changed is never found again; the size limit removes it
/// later.
///
/// The warnings of a drawing are stored with the picture, and each call for a stored picture gives them again.
/// Thus each call gives the warnings of its picture.
///
/// A cache keeps an estimate of the size of its folder, which its clones share. It reads the whole folder only at
/// its first store, after a change of [`PictureCache::dir`], and when the estimate is over
/// [`PictureCache::max_bytes`]. A picture that is stored again counts twice until the folder is read. The estimate
/// does not include the pictures of other processes and of other values of [`PictureCache::new`]. Thus the folder
/// can be larger than the limit until a cache reads it again. Two caches are equal when their public fields are.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PictureCache {
    /// The folder of the pictures. It is created when it is missing, with mode 0700 on unix.
    pub dir: PathBuf,
    /// Past this total size of the pictures and their notes, the oldest ones are removed, until at most 9/10 of
    /// it are left. The default is 256 MiB.
    pub max_bytes: u64,
    /// The version of the program that draws; a picture of another version is not used.
    pub tool_version: String,
    estimate: Estimate,
}

/// The folder that was read last and the bytes of its pictures and notes; [`None`] before the first scan and
/// after a failed one.
#[derive(Debug, Clone, Default)]
struct Estimate(Arc<Mutex<Option<(PathBuf, u64)>>>);

/// The estimate is not part of the value of a cache.
impl PartialEq for Estimate {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Estimate {}

/// A sink that keeps the warnings of a drawing.
struct Recorded<'a> {
    inner: &'a mut dyn WarningSink,
    warnings: Vec<Noted>,
    /// The bytes of the texts of `warnings`; past [`MAX_NOTES`] no more are kept.
    bytes: usize,
}

impl WarningSink for Recorded<'_> {
    fn warn(&mut self, warning: Warning) {
        if self.bytes <= MAX_NOTES {
            let file = warning.file.as_ref().map_or(0, String::len);
            self.bytes = self
                .bytes
                .saturating_add(warning.message.len())
                .saturating_add(file);
            self.warnings.push(Noted {
                note: warning.kind == WarningKind::Note,
                name: warning.name.map(str::to_owned),
                message: warning.message.clone(),
                file: warning.file.clone(),
                line: warning.line,
            });
        }
        self.inner.warn(warning);
    }
}

impl PictureCache {
    /// The cache of the program `tool_version` in `dir`.
    #[must_use]
    pub fn new(dir: PathBuf, tool_version: impl Into<String>) -> Self {
        Self {
            dir,
            max_bytes: MAX_BYTES,
            tool_version: tool_version.into(),
            estimate: Estimate::default(),
        }
    }

    /// The path and the picture of `key`: the stored one, else the result of `draw`, which is then stored.
    /// `refresh` always draws. A stored picture whose file is not a whole PNG, or whose notes are missing or
    /// damaged, is drawn again. A stored picture gives the warnings of its drawing to `warnings`.
    ///
    /// The path is that of the cache file. It does not exist when the folder cannot be written and when
    /// [`Drawing::keep`] is false.
    ///
    /// # Errors
    ///
    /// Returns the error of `draw`. A folder that cannot be written is a warning (`api-cache`).
    pub fn get_or_draw(
        &self,
        key: &PictureKey,
        refresh: bool,
        warnings: &mut dyn WarningSink,
        draw: impl FnOnce(&mut dyn WarningSink) -> Result<Drawing, Error>,
    ) -> Result<(PathBuf, Drawing), Error> {
        let stem = self.name(key);
        let path = self.dir.join(format!("{stem}.png"));
        if !refresh && let Some((drawing, noted)) = self.load(&stem) {
            for warning in noted {
                warnings.warn(warning);
            }
            return Ok((path, drawing));
        }
        let mut recorded = Recorded {
            inner: warnings,
            warnings: Vec::new(),
            bytes: 0,
        };
        let drawing = draw(&mut recorded)?;
        let noted = recorded.warnings;
        if !drawing.keep {
            // an older picture of the key is out of date; most calls have none
            let _ = fs::remove_file(self.dir.join(format!("{stem}.json")));
            let _ = fs::remove_file(&path);
        } else if let Err(why) = self.store(&stem, &drawing, noted) {
            // The picture is right either way; a cache that cannot be written only costs time.
            cache_warning(warnings, &format!("cannot write the cache: {why}"));
        }
        Ok((path, drawing))
    }

    /// The stored picture of the name `stem` with the warnings of its drawing.
    fn load(&self, stem: &str) -> Option<(Drawing, Vec<Warning>)> {
        // A file that cannot be read is drawn again.
        let png = stored(&self.dir.join(format!("{stem}.png")), self.max_bytes)?;
        let path = self.dir.join(format!("{stem}.json"));
        let meta = fs::metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > u64::try_from(MAX_NOTES).ok()? {
            return None;
        }
        let notes: Notes = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        if notes.picture != hex(&Sha1::digest(&png)) {
            return None;
        }
        let warnings = notes
            .warnings
            .into_iter()
            .map(Noted::warning)
            .collect::<Option<Vec<_>>>()?;
        Some((Drawing::new(png, notes.empty_slots), warnings))
    }

    /// The name of the picture of `key`, without the extension.
    fn name(&self, key: &PictureKey) -> String {
        self.name_of(env!("CARGO_PKG_VERSION"), key)
    }

    /// [`Self::name`] with this version of the library, which draws the picture.
    fn name_of(&self, library: &str, key: &PictureKey) -> String {
        let mut hash = Sha1::new();
        // each text with its length, so that no two keys give the same bytes
        let mut text = |bytes: &[u8]| {
            hash.update(u64::try_from(bytes.len()).unwrap_or(u64::MAX).to_le_bytes());
            hash.update(bytes);
        };
        text(library.as_bytes());
        text(self.tool_version.as_bytes());
        text(key.object.as_bytes());
        // no `..`: a new option does not compile until it is in the name
        let RenderOptions {
            width,
            height,
            view,
            decorations,
            background,
        } = key.options;
        let view = match view {
            None => 0,
            Some(View::Front) => 1,
            Some(View::Side) => 2,
            Some(View::Top) => 3,
            Some(View::Angled) => 4,
        };
        text(&width.to_le_bytes());
        text(&height.to_le_bytes());
        text(&[view]);
        text(&[u8::from(decorations)]);
        text(&background);
        for input in &key.inputs {
            text(input.path.as_os_str().as_encoded_bytes());
            text(&input.size.to_le_bytes());
            text(&input.mtime_ns.to_le_bytes());
        }
        hex(&hash.finalize())
    }

    /// Writes the picture and, when they can be stored, its notes. Without notes the picture is drawn again.
    fn store(&self, stem: &str, drawing: &Drawing, warnings: Vec<Noted>) -> Result<(), Error> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(&self.dir)
            .map_err(|e| error!("{}: {e}", self.dir.display()))?;
        let name = format!("{stem}.png");
        let notes_name = format!("{stem}.json");
        let replayable = warnings.iter().all(|noted| {
            noted
                .name
                .as_deref()
                .is_none_or(|name| WARNINGS.contains(&name))
        });
        let notes = Notes {
            picture: hex(&Sha1::digest(&drawing.png)),
            empty_slots: drawing.empty_slots,
            warnings,
        };
        let notes = serde_json::to_vec(&notes).map_err(|e| error!("{e}"))?;
        let notes = (replayable && notes.len() <= MAX_NOTES).then_some(notes);
        let written = write_unsynced(&self.dir, &name, &drawing.png).and_then(|()| {
            if let Some(notes) = &notes {
                write_unsynced(&self.dir, &notes_name, notes)
            } else {
                // most pictures have no old notes
                let _ = fs::remove_file(self.dir.join(&notes_name));
                Ok(())
            }
        });
        if written.is_err() {
            // a part can be stored; the next store reads the folder
            *self.lock_estimate() = None;
            return written;
        }
        let added = drawing.png.len() + notes.map_or(0, |notes| notes.len());
        self.account(&name, u64::try_from(added).unwrap_or(u64::MAX))
    }

    /// The estimate. After a panic of another thread it is still a number or [`None`].
    fn lock_estimate(&self) -> std::sync::MutexGuard<'_, Option<(PathBuf, u64)>> {
        self.estimate
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds the `added` bytes of the picture `keep` to the estimate, and trims the folder when there is no
    /// estimate or it is over the limit. The lock stays during the scan, so parallel threads do not scan together.
    fn account(&self, keep: &str, added: u64) -> Result<(), Error> {
        let mut estimate = self.lock_estimate();
        if let Some((dir, size)) = estimate.as_mut()
            && *dir == self.dir
        {
            let sum = size.saturating_add(added);
            if sum <= self.max_bytes {
                *size = sum;
                return Ok(());
            }
        }
        *estimate = None;
        let size = self.trim(keep)?;
        *estimate = Some((self.dir.clone(), size));
        Ok(())
    }

    /// When the total size is over the limit, removes the oldest pictures until at most 9/10 of the limit are
    /// left; `keep` stays. Also removes notes without a picture and old temporary files. Returns the size that is
    /// left.
    fn trim(&self, keep: &str) -> Result<u64, Error> {
        let fail = |e: Error| error!("{}: {e}", self.dir.display());
        let mut total = 0_u64;
        let mut pictures: Vec<(SystemTime, String, u64)> = Vec::new();
        for entry in fs::read_dir(&self.dir).map_err(fail)? {
            let entry = entry.map_err(fail)?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            // another process can remove a file at any time
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if is_temp(&name) {
                let age = meta.modified().ok().and_then(|time| time.elapsed().ok());
                if age.is_some_and(|age| age > OLD_TEMP) {
                    // a file that cannot be removed only takes room
                    let _ = fs::remove_file(entry.path());
                }
            } else if let Some(stem) = stem_of(&name, ".json")
                && !self.dir.join(format!("{stem}.png")).exists()
            {
                let _ = fs::remove_file(entry.path()); // as above
            } else if let Some(stem) = stem_of(&name, ".png") {
                let notes = fs::metadata(self.dir.join(format!("{stem}.json")));
                let size = meta
                    .len()
                    .saturating_add(notes.map_or(0, |notes| notes.len()));
                total = total.saturating_add(size);
                if name != keep {
                    let time = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    pictures.push((time, name, size));
                }
            }
        }
        pictures.sort();
        // 9/10 of the limit, so that the next stores do not have to scan
        let target = if total > self.max_bytes {
            self.max_bytes - self.max_bytes.div_ceil(10)
        } else {
            self.max_bytes
        };
        for (_, name, size) in pictures {
            if total <= target {
                break;
            }
            // a picture that cannot be removed only takes room
            let _ = fs::remove_file(self.dir.join(name.replace(".png", ".json")));
            let _ = fs::remove_file(self.dir.join(&name));
            total = total.saturating_sub(size);
        }
        Ok(total)
    }
}

/// `bytes` as hex digits.
fn hex(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(NAME);
    for byte in bytes {
        let _ = write!(hex, "{byte:02x}"); // writing to a String cannot fail
    }
    hex
}

/// The name without `extension`, when it is a file of the cache. The folder can hold other files, which stay.
fn stem_of<'a>(name: &'a str, extension: &str) -> Option<&'a str> {
    name.strip_suffix(extension)
        .filter(|stem| stem.len() == NAME && stem.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// True for the name of a temporary file of a picture or of its notes: `.<name>.<process>.<time>.tmp`.
fn is_temp(name: &str) -> bool {
    let Some(rest) = name
        .strip_prefix('.')
        .and_then(|rest| rest.strip_suffix(".tmp"))
    else {
        return false;
    };
    let mut parts = rest.split('.');
    let mut next = || parts.next().unwrap_or_default();
    let (stem, extension, process, time) = (next(), next(), next(), next());
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    stem_of(stem, "").is_some()
        && matches!(extension, "png" | "json")
        && number(process)
        && number(time)
        && parts.next().is_none()
}

/// The bytes of a whole PNG file of at most `max` bytes at `path`.
fn stored(path: &Path, max: u64) -> Option<Vec<u8>> {
    // A file that cannot be read is drawn again.
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > max.max(MAX_BYTES) {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    (bytes.starts_with(PNG_START) && bytes.ends_with(PNG_END)).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::{PictureCache, PictureKey, RenderOptions};

    /// A picture that another version of the library drew is not found.
    #[test]
    fn the_version_of_the_library_is_part_of_the_name() {
        let cache = PictureCache::new("pictures".into(), "1.0");
        let key = PictureKey::new("a", RenderOptions::default(), Vec::new());
        assert_eq!(
            cache.name(&key),
            cache.name_of(env!("CARGO_PKG_VERSION"), &key)
        );
        assert_ne!(cache.name_of("0.1.0", &key), cache.name_of("0.2.0", &key));
    }
}
