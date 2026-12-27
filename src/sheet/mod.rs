//! The static pages of a catalogue of models, made from the records of [`dayzmake_core::sheet`].
//!
//! [`Pages`] takes one [`ModelRecord`](dayzmake_core::sheet::ModelRecord) at a time and gives the files of the
//! site. It reads and writes no file. The same records give the same bytes. [`Store`] writes the files into the
//! folder of a sheet.
//!
//! All texts of a record come from files of the game or of a mod, so they are untrusted. The pages escape them and
//! show control characters and bidirectional control characters as `\u{..}`. No page has an inline script or an
//! inline style, and no page loads from a network.
//!
//! The pages name the pictures of a record as [`picture_path`] does. The caller puts the pictures there.

mod pages;
mod store;

pub use pages::Pages;
pub use store::{Manifest, ManifestFile, Store};
pub(crate) use store::{finished, hex, is_sheet_path};

use dayzmake_core::plan::PlanOptions;
use dayzmake_core::sheet::Picture;

/// What the pages of a sheet say besides the records.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct PageOptions {
    /// The name of the site, in the head of each page.
    pub title: String,
    /// The build of the game.
    pub game: String,
    /// The names of the mods.
    pub mods: Vec<String>,
    /// Most models on one list page; 0 counts as 1.
    pub per_page: usize,
    /// The height at which the plans cut the walls, as
    /// [`PlanOptions::cut`](dayzmake_core::plan::PlanOptions::cut) of the run that makes the records. The pages use
    /// it for a plan whose record does not name its storey; a record of [`sheet`](dayzmake_core::sheet::sheet) names
    /// the cut of each storey.
    pub cut: f64,
}

impl PageOptions {
    /// The options of a site with this name for this build of the game, without mods, with 200 models on a page
    /// and the default cut.
    #[must_use]
    pub fn new(title: impl Into<String>, game: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            game: game.into(),
            mods: Vec::new(),
            per_page: 200,
            cut: PlanOptions::default().cut,
        }
    }

    /// Sets [`PageOptions::mods`].
    #[must_use]
    pub fn with_mods(mut self, mods: Vec<String>) -> Self {
        self.mods = mods;
        self
    }

    /// Sets [`PageOptions::cut`].
    #[must_use]
    pub fn with_cut(mut self, cut: f64) -> Self {
        self.cut = cut;
        self
    }

    /// Sets [`PageOptions::per_page`].
    #[must_use]
    pub fn with_per_page(mut self, per_page: usize) -> Self {
        self.per_page = per_page;
        self
    }
}

/// A file of the site.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct GeneratedFile {
    /// The path below the folder of the site, `/`-separated. It has only `[a-z0-9_./-]`.
    pub path: String,
    /// The bytes.
    pub body: Vec<u8>,
    /// The content type for HTTP.
    pub content_type: &'static str,
}

impl GeneratedFile {
    /// The file `path` with these bytes and this content type.
    #[must_use]
    pub fn new(path: impl Into<String>, body: Vec<u8>, content_type: &'static str) -> Self {
        Self {
            path: path.into(),
            body,
            content_type,
        }
    }
}

/// Where the pages expect `picture`: `img/<sha1>.<extension>`. [`None`] when its SHA-1 is not 40 hex digits; the
/// pages then treat the picture as missing.
#[must_use]
pub fn picture_path(picture: &Picture) -> Option<String> {
    let sha1 = &picture.sha1;
    if sha1.len() != 40
        || !sha1
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let extension = picture
        .file
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty() && e.bytes().all(|b| b.is_ascii_lowercase()))
        .unwrap_or("webp");
    Some(format!("img/{sha1}.{extension}"))
}
