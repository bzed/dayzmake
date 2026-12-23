//! The cache of pictures: one PNG file for each object, set of options and set of input files.
//!
//! The caller names the folder and the version of its program, as for [`crate::index::cache`].

use std::fmt::Write as _;
use std::fs;
use std::io::Error;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use sha1::{Digest, Sha1};

use super::{RenderOptions, View};
use crate::index::cache::{InputStamp, cache_warning, write_atomic};
use crate::warning::{Warning, WarningKind, WarningSink};

/// The default of [`PictureCache::max_bytes`].
const MAX_BYTES: u64 = 256 * 1024 * 1024;
/// The first bytes of a PNG file.
const PNG_START: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The last bytes of a PNG file: the end chunk `IEND` with its checksum.
const PNG_END: &[u8] = b"\0\0\0\0IEND\xae\x42\x60\x82";
/// The length of the name of a picture without its extension: a SHA-1 as hex digits.
const NAME: usize = 40;

/// What a picture is drawn from. Everything that changes the bytes of the picture belongs into the key.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PictureKey {
    /// The object and all that the caller tells the renderer about it, for example the class, the model
    /// path and the [`SceneOptions`](super::SceneOptions).
    pub object: String,
    /// The size and the view.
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
/// The name of a picture is the SHA-1 of its [`PictureKey`] and of [`PictureCache::tool_version`]. So a
/// picture whose inputs changed is never found again; the size limit removes it later.
///
/// A picture that gave a warning while it was drawn is stored, but the next call draws it again. Thus each
/// call gives the warnings of its picture.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PictureCache {
    /// The folder of the pictures. It is created when it is missing, with mode 0700 on unix.
    pub dir: PathBuf,
    /// Past this total size of the pictures, the oldest ones are removed. The default is 256 MiB.
    pub max_bytes: u64,
    /// The version of the program that draws; a picture of another version is not used.
    pub tool_version: String,
}

/// A sink that notes whether a warning went through it.
struct Watched<'a> {
    inner: &'a mut dyn WarningSink,
    warned: bool,
}

impl WarningSink for Watched<'_> {
    fn warn(&mut self, warning: Warning) {
        self.warned |= warning.kind != WarningKind::Note;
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
        }
    }

    /// The path and the bytes of the picture of `key`: the stored one, else the result of `draw`, which is
    /// then stored. `refresh` always draws. A stored file that is not a whole PNG is drawn again.
    ///
    /// The path is that of the cache file. It does not exist when the folder cannot be written.
    ///
    /// # Errors
    ///
    /// Returns the error of `draw`. A folder that cannot be written is a warning (`api-cache`).
    pub fn get_or_draw(
        &self,
        key: &PictureKey,
        refresh: bool,
        warnings: &mut dyn WarningSink,
        draw: impl FnOnce(&mut dyn WarningSink) -> Result<Vec<u8>, Error>,
    ) -> Result<(PathBuf, Vec<u8>), Error> {
        let stem = self.name(key);
        let name = format!("{stem}.png");
        let path = self.dir.join(&name);
        // the mark of a picture that gave a warning
        let mark = self.dir.join(format!("{stem}.warned"));
        if !refresh
            && !mark.exists()
            && let Some(bytes) = stored(&path, self.max_bytes)
        {
            return Ok((path, bytes));
        }
        let mut watched = Watched {
            inner: warnings,
            warned: false,
        };
        let bytes = draw(&mut watched)?;
        let warned = watched.warned;
        // The picture is right either way; a cache that cannot be written only costs time.
        if let Err(why) = self.store(&name, &bytes, warned.then_some(&mark), &mark) {
            cache_warning(warnings, &format!("cannot write the cache: {why}"));
        }
        Ok((path, bytes))
    }

    /// The name of the picture of `key`, without the extension.
    fn name(&self, key: &PictureKey) -> String {
        let mut hash = Sha1::new();
        // each text with its length, so that no two keys give the same bytes
        let mut text = |bytes: &[u8]| {
            hash.update(u64::try_from(bytes.len()).unwrap_or(u64::MAX).to_le_bytes());
            hash.update(bytes);
        };
        text(self.tool_version.as_bytes());
        text(key.object.as_bytes());
        let view = match key.options.view {
            None => 0,
            Some(View::Front) => 1,
            Some(View::Side) => 2,
            Some(View::Top) => 3,
            Some(View::Angled) => 4,
        };
        text(&key.options.width.to_le_bytes());
        text(&key.options.height.to_le_bytes());
        text(&[view]);
        for input in &key.inputs {
            text(input.path.as_os_str().as_encoded_bytes());
            text(&input.size.to_le_bytes());
            text(&input.mtime_ns.to_le_bytes());
        }
        let mut hex = String::with_capacity(NAME);
        for byte in hash.finalize() {
            let _ = write!(hex, "{byte:02x}"); // writing to a String cannot fail
        }
        hex
    }

    fn store(
        &self,
        name: &str,
        bytes: &[u8],
        set_mark: Option<&PathBuf>,
        mark: &Path,
    ) -> Result<(), Error> {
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
        // the mark is there before the picture, and goes after it
        if let Some(set) = set_mark {
            fs::write(set, b"").map_err(|e| error!("{}: {e}", set.display()))?;
        }
        write_atomic(&self.dir, name, bytes)?;
        if set_mark.is_none() {
            // most pictures have no mark
            let _ = fs::remove_file(mark);
        }
        self.trim(name)
    }

    /// Removes the oldest pictures until the total size is within the limit; `keep` stays.
    fn trim(&self, keep: &str) -> Result<(), Error> {
        let fail = |e: Error| error!("{}: {e}", self.dir.display());
        let mut total = 0_u64;
        let mut pictures: Vec<(SystemTime, String, u64)> = Vec::new();
        for entry in fs::read_dir(&self.dir).map_err(fail)? {
            let entry = entry.map_err(fail)?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !is_picture(&name) {
                continue;
            }
            // another process can remove a picture at any time
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            total = total.saturating_add(meta.len());
            if name != keep {
                let time = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                pictures.push((time, name, meta.len()));
            }
        }
        pictures.sort();
        for (_, name, size) in pictures {
            if total <= self.max_bytes {
                break;
            }
            // a picture that cannot be removed only takes room; most have no mark
            let _ = fs::remove_file(self.dir.join(&name));
            let _ = fs::remove_file(self.dir.join(name.replace(".png", ".warned")));
            total = total.saturating_sub(size);
        }
        Ok(())
    }
}

/// True for the file name of a picture of the cache. The folder can hold other files, which stay.
fn is_picture(name: &str) -> bool {
    name.strip_suffix(".png")
        .is_some_and(|stem| stem.len() == NAME && stem.bytes().all(|b| b.is_ascii_hexdigit()))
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
