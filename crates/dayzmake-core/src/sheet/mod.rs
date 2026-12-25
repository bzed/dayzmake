//! One record for each model of a selection, for a catalogue of models (features `index` and `render`).
//!
//! 1. [`index::load`](crate::index::load) gives the catalogue of a game folder and of mod folders.
//! 2. [`select`] gives the model paths of a [`Selection`]: the buildings, all models, or named models.
//! 3. [`sheet`] reads each model and gives its [`ModelRecord`] to a callback: the classes that use it, the
//!    measurements, the placement heights, the proxies, the building shape and kind, and the floor plan.
//!
//! A record describes the whole model in the axes of its file, as `dayzmake model info` does for a model path: no
//! part is hidden and nothing is turned. So [`ModelRecord::plan`] agrees with the measurements.
//! [`ModelRecord::is_building`] says whether the model is one of the buildings, also in a sheet of all models.
//!
//! [`select`] and [`sheet`] read the models with several threads. [`sheet`] calls the callback on the thread of
//! the caller, in the order of the models. The records and the warnings are the same for each number of threads.
//!
//! # Example
//!
//! ```
//! use std::fs::{self, File};
//! use dayzmake_core::building::BuildingFilter;
//! use dayzmake_core::index::cache::CacheOptions;
//! use dayzmake_core::index::load::{LoadOptions, load};
//! use dayzmake_core::index::steam::Branch;
//! use dayzmake_core::pbo::PBO;
//! use dayzmake_core::sheet::{SelectOptions, Selection, SheetOptions, select, sheet};
//! use dayzmake_core::warning::Warnings;
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! // a game folder with a config and no model
//! let tmp = tempfile::tempdir()?;
//! let game = tmp.path().join("game");
//! fs::create_dir_all(game.join("addons"))?;
//! fs::create_dir_all(tmp.path().join("cache"))?;
//! let mut pbo = PBO::new();
//! pbo.insert_entry("config.cpp", b"class CfgVehicles {};".to_vec())?;
//! pbo.write(&mut File::create(game.join("addons/config.pbo"))?)?;
//!
//! let cache = CacheOptions::new(tmp.path().join("cache"), "1.0");
//! let mut warnings = Warnings::new();
//! let loaded = load(&game, &[], &LoadOptions::new(cache, Branch::Stable, "1"), &mut warnings)?;
//!
//! let buildings = Selection::Buildings(BuildingFilter::default());
//! let models = select(&loaded, &buildings, &SelectOptions::default())?;
//! sheet(
//!     &loaded,
//!     &models,
//!     &SheetOptions::default(),
//!     &mut |record| {
//!         println!("{}: {} classes", record.model, record.classes.len());
//!         Ok(())
//!     },
//!     &mut warnings,
//! )?;
//! assert!(models.is_empty());
//! # Ok(())
//! # }
//! ```

mod pool;
mod record;
mod select;

pub use record::{Building, ClassUse, ModelRecord, Place, ProxyUse, SheetOptions, sheet};
pub use select::{SelectOptions, Selection, select};
