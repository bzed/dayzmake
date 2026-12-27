//! One record for each model of a selection, for a catalogue of models (features `index` and `render`).
//!
//! 1. [`index::load`](crate::index::load) gives the catalogue of a game folder and of mod folders.
//! 2. [`select`] gives the model paths of a [`Selection`]: the buildings, all models, or named models.
//! 3. [`sheet`] reads each model and gives its [`ModelRecord`] to a callback: the classes that use it, the
//!    measurements, the placement heights, the proxies, the building shape and kind, and the floor plan.
//!
//! A record describes the whole model in the axes of its file, as `dayzmake model info` does for a model path: no
//! part is hidden and nothing is turned. So [`ModelRecord::plan`] agrees with the measurements.
//!
//! A building with several storeys has one plan for each storey: [`ModelRecord::storeys`] holds them, the lowest
//! storey first, each with its own cut. [`ModelRecord::plan`] is the plan of the lowest storey.
//! [`ModelRecord::is_building`] says whether the model is one of the buildings, also in a sheet of all models.
//!
//! [`select`] and [`sheet`] read the models with several threads. [`sheet`] calls the callback on the thread of
//! the caller, in the order of the models. The records and the warnings are the same for each number of threads.
//!
//! # Corrections
//!
//! [`ModelRecord::building`] has the values with the correction of the model
//! ([`SheetOptions::corrections`], by default [`Corrections::shipped`](crate::building::Corrections::shipped)), and
//! in [`Building::computed`](crate::building::Building::computed) those without. The floor plan shows the corrected
//! entrances. A model that a correction leaves out has a record too, with
//! [`Building::excluded`](crate::building::Building::excluded).
//! [`apply_correction`](crate::building::apply_correction) is the rule; a caller with loot usages calls it itself.
//!
//! # Pictures
//!
//! With [`SheetOptions::pictures`], each record also has the pictures of its model ([`Shot::SIX`] without other
//! shots), as lossless WebP files in [`PictureOptions::dir`]. A later run draws only the models whose inputs
//! changed: see [`PictureOptions`]. With [`PictureOptions::draw`] off, a run draws nothing and gives only the
//! stored pictures, for a first version of a catalogue. [`ModelRecord::picture_state`] says why a record has no
//! pictures. One folder is for one selection, one set of mods and one set of options.
//!
//! The drawing work has two limits. They count work and not time, so they are the same on each computer, for each
//! number of threads and for each selection. [`PictureOptions::max_work`] is the limit of one model
//! ([`PictureOptions::with_max_work`]), and it grows with the size of the pictures.
//! [`PictureOptions::max_mod_work`] is the limit of all models of one mod together
//! ([`PictureOptions::with_max_mod_work`]): each model of the mod gets an equal part, the limit divided by the number
//! of model files of the mod, which comes from the catalogue and not from the selection. A model of the game that
//! draws a `.p3d` file of a mod has a quarter of [`PictureOptions::max_work`] instead. A model above a limit has no
//! pictures, and a problem says which limit.
//!
//! The bytes of a proxy model are read once for all models of a run, also with several threads: the run keeps at
//! most 64 MiB of proxy models, with at most 16 MiB for one file. A hit gives the same bytes as a reading, so it
//! changes no picture and no list.
//!
//! [`remove_unused_pictures`] removes what a complete run does not need: the lists of other models and the pictures
//! that no list names. Call it only after a complete run. Give it the pictures that you still use
//! ([`UnusedOptions::keep`]). A picture that is younger than 10 minutes stays.
//!
//! # Example
//!
//! ```
//! use std::fs::{self, File};
//! use dayzmake_core::building::BuildingFilter;
//! use dayzmake_core::index::cache::CacheOptions;
//! use dayzmake_core::index::load::{LoadOptions, load};
//! use dayzmake_core::index::steam::Branch;
//! use dayzmake_core::p3d::{Face, LOD, P3D, Point, Vertex};
//! use dayzmake_core::pbo::PBO;
//! use dayzmake_core::sheet::{
//!     PictureOptions, SelectOptions, Selection, SheetOptions, UnusedOptions, remove_unused_pictures,
//!     select, sheet,
//! };
//! use dayzmake_core::warning::Warnings;
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let mut lod = LOD::new(1.0);
//! # lod.face_normals.push((0.0, 0.0, -1.0));
//! # let mut face = Face::new();
//! # for (index, coords) in [(0.0, 0.0, 0.0), (0.0, 2.0, 0.0), (1.0, 0.0, 0.0)].into_iter().enumerate() {
//! #     let mut point = Point::new();
//! #     point.coords = coords;
//! #     lod.points.push(point);
//! #     let mut vertex = Vertex::new();
//! #     vertex.point_index = u32::try_from(index)?;
//! #     face.vertices.push(vertex);
//! # }
//! # lod.faces.push(face);
//! # let mut p3d = P3D::new(257);
//! # p3d.lods.push(lod);
//! # let mut model = Vec::new();
//! # p3d.write(&mut model)?;
//! // a game folder with a config and one model, `model`
//! let tmp = tempfile::tempdir()?;
//! let game = tmp.path().join("game");
//! fs::create_dir_all(game.join("addons"))?;
//! fs::create_dir_all(tmp.path().join("cache"))?;
//! let mut pbo = PBO::new();
//! pbo.insert_entry("config.cpp", b"class CfgVehicles {};".to_vec())?;
//! pbo.write(&mut File::create(game.join("addons/config.pbo"))?)?;
//! let mut pbo = PBO::new();
//! pbo.set_header_extension("prefix", "dz\\structures");
//! pbo.insert_entry("sign.p3d", model)?;
//! pbo.write(&mut File::create(game.join("addons/structures.pbo"))?)?;
//!
//! let cache = CacheOptions::new(tmp.path().join("cache"), "1.0");
//! let mut warnings = Warnings::new();
//! let loaded = load(&game, &[], &LoadOptions::new(cache, Branch::Stable, "1"), &mut warnings)?;
//!
//! // `Selection::Buildings` gives the buildings; this game has none
//! let buildings = Selection::Buildings(BuildingFilter::default());
//! assert!(select(&loaded, &buildings, &SelectOptions::default())?.is_empty());
//!
//! let models = select(&loaded, &Selection::All, &SelectOptions::default())?;
//! let pictures = PictureOptions::new(tmp.path().join("pictures"), "my tool 1.0");
//! sheet(
//!     &loaded,
//!     &models,
//!     &SheetOptions::default().with_pictures(pictures.clone()),
//!     &mut |record| {
//!         println!("{}: {} classes", record.model, record.classes.len());
//!         for picture in &record.pictures {
//!             println!("{}: {}", picture.shot, picture.file.display());
//!         }
//!         assert_eq!(record.pictures.len(), 6);
//!         Ok(())
//!     },
//!     &mut warnings,
//! )?;
//! // after a complete run; the lists name all pictures, so nothing is removed
//! assert_eq!(remove_unused_pictures(&pictures.dir, &UnusedOptions::new(models))?, 0);
//! # Ok(())
//! # }
//! ```

mod pictures;
mod pool;
mod proxies;
mod record;
mod select;

pub use pictures::{Picture, PictureOptions, Shot, UnusedOptions, remove_unused_pictures};
pub use record::{
    ClassUse, ModelRecord, PictureState, Place, ProxyUse, SheetOptions, StoreyPlan, sheet,
};
pub use select::{SelectOptions, Selection, select};
