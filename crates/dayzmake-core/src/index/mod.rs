//! Indexes of an installed game and of its mods: the config index, the file index, the stringtables, mod discovery
//! and the Steam lookup.
//!
//! The library reads no environment variable. The caller gives the locations in
//! [`SteamOptions`](crate::index::steam::SteamOptions) and [`CacheOptions`](crate::index::cache::CacheOptions);
//! the dayzmake CLI reads them from its environment.
//!
//! - [`catalogue`]: the models and classes of the game and of the selected mods with their sizes, and the cached
//!   shapes of the models of one source.
//! - [`config`]: the classes of every config of the game and of the selected mods,
//!   merged the way the engine merges them.
//! - [`config_query`]: the lookup of one class of the merged config, and a view for the inherited properties of
//!   many classes.
//! - [`mods`]: the mods a user selected, and the mods an install has.
//! - [`steam`]: the DayZ install and the workshop folder in the Steam libraries.
//! - [`stringtable`]: the texts of the `$STR_` keys per language.
//! - [`load`]: the catalogue, the files and the config of a game folder and of mod folders, in one call.
//! - [`find`]: the search of the catalogue by words, a regular expression and size.
//! - [`files`]: the files of an install or of a mod, with a filter of extensions, the bytes of one file or of many
//!   files, the file that the game opens for a path, and the cached index of one source.
//! - [`models`]: the models of an install or of a mod, and the bytes of one model.
//! - [`cache`]: one JSON file per index, rebuilt when an input file changes.
//!
//! All input is untrusted: PBO bytes, `.vdf` and `.acf` files, config classes, stringtable cells and directory
//! listings. No file-system path is built from content, every reader is bounded and every size comes from a
//! checked conversion.

pub mod cache;
pub mod catalogue;
pub mod config;
pub mod config_query;
pub mod files;
pub mod find;
#[cfg(feature = "render")]
pub(crate) mod headers;
pub mod load;
pub mod models;
pub mod mods;
pub(crate) mod recorded;
pub mod steam;
pub mod stringtable;
