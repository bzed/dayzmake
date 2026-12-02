//! Indexes of an installed game and of its mods: the config index, mod discovery and the Steam lookup.
//!
//! The library reads no environment variable. The caller gives the locations in
//! [`SteamOptions`](crate::index::steam::SteamOptions) and [`CacheOptions`](crate::index::cache::CacheOptions);
//! the dayzmake CLI reads them from its environment.
//!
//! - [`config`](crate::index::config): the classes of every config of the game and of the selected mods,
//!   merged the way the engine merges them.
//! - [`mods`](crate::index::mods): the mods a user selected, and the mods an install has.
//! - [`steam`](crate::index::steam): the DayZ install and the workshop folder in the Steam libraries.
//! - [`cache`](crate::index::cache): one JSON file per index, rebuilt when an input file changes.
//!
//! All input is untrusted: PBO bytes, `.vdf` and `.acf` files, config classes and directory listings. No
//! file-system path is built from content, every reader is bounded and every size comes from a checked
//! conversion.

pub mod cache;
pub mod config;
pub mod mods;
pub mod steam;
