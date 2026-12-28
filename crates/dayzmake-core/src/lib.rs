//! This crate handles the file formats of DayZ. It reads and writes PBO archives, rapified configs, MLOD P3D
//! models, PAA textures, and BI keys and signatures. It reads binarized ODOL models and `.rvmat` materials. It also
//! generates navmeshes (`.nm`).
//!
//! The `index` feature adds an index of an install: the config index, the file index (the models are a part of it),
//! the catalogue of models and classes, the stringtables, mod discovery and the Steam lookup. The preprocessor
//! and the `__EVAL` evaluator that the config pipeline needs are also here.
//!
//! # Modules
//!
//! - [`pbo`]: read, build, pack, unpack and selectively read PBO archives ([`pbo::PBO`]).
//! - [`extract`]: extract a whole install or mod into one tree by prefix.
//! - [`config`], [`preprocess`]: config parsing, rapification and derapification.
//! - [`p3d`]: MLOD models, read and written, with the data of their tags: selections, masses, UV sets, memory points
//!   and proxies (ODOL is only detected there). [`p3d::check`] finds the faults of an MLOD model, also while a PBO is
//!   built ([`pbo::PackOptions::check_models`]). [`p3d::check::CheckOptions`] names the LODs that a model must have,
//!   the budgets of the normals and the vertices of a LOD, and the kind of model, such as a vehicle.
//!   [`p3d::check::wheel_slots_from_config`] gives the selections of the slots of the wheels of a vehicle from its
//!   config. [`p3d::P3D::find_lods`] finds LODs by index, name or kind.
//!   [`p3d::diff`] compares two MLOD models. Methods of [`p3d::LOD`] edit them, their proxies and their collision
//!   boxes. A [`p3d::ProxyPlacement`] gives the place of a proxy from its axes or from two directions of the attached
//!   model. [`p3d::P3D`] transforms models, moves them as a [`p3d::Movement`] says, copies a collision LOD to
//!   another collision LOD, and converts them from the axes of Blender. With the feature `p3d-json`, `p3d::json` writes an MLOD model as JSON and reads it again;
//!   `p3d::json::to_json_with` writes some LODs or leaves the proxies out, and `p3d::glb` writes one LOD of
//!   the model as a GLB file (binary glTF 2.0).
//! - [`odol`]: binarized ODOL models of versions 53 to 56, read for what a listing needs (LODs, textures, materials,
//!   proxies, bones, hide animations), with the meshes on request.
//! - [`building`]: which models are buildings (by their path), the outline, the foundation, the entrances and the
//!   inner doors of a building model (MLOD or ODOL), and its category, style and number of storeys. With `index`,
//!   also the corrections of the game's building models, the rule that applies them and the fingerprint that ties
//!   them to a version of a model.
//! - [`plan`]: the floor plan of a model from its meshes and marks of doors and openings, as SVG (and as pixels in `render`).
//! - `sheet`: one record for each model of a selection (the buildings, all models or named models), with its
//!   measurements, classes, building shape, floor plan and pictures (features `index` and `render`). The drawing
//!   work has two limits: `sheet::PictureOptions::max_work` for one model, and
//!   `sheet::PictureOptions::max_mod_work` for all models of one mod together. Each model of the mod gets an equal
//!   part: the limit divided by the number of model files of the mod. A model of the game that draws a `.p3d` file
//!   of a mod has a quarter of `max_work` instead. The limits are for pictures of up to 400 x 400 pixels, and they
//!   grow with the number of pixels. A model above a limit has no pictures. The methods `with_max_work` and
//!   `with_max_mod_work` set the limits.
//! - [`measure`]: the shape of a model (ODOL or MLOD): its boxes, its parts that animations can hide, how
//!   it stands on the ground and the height to place it at.
//! - `render`: scenes from models and their pictures, and the floor plans of `plan` as pictures, drawn on the
//!   processor (feature `render`). With `index`,
//!   also the files and options of an object of an install, and a cache of the pictures.
//! - [`paa`]: PAA textures, with conversion from and to images (feature `image`).
//! - [`rvmat`]: `.rvmat` materials: their stages and the colour of a procedural texture.
//! - [`sign`]: BI keys and `.bisign` signatures (feature `sign`).
//! - [`navmesh`]: the navmesh data-server client, the tile builder, and the `.nm` reader and writer (feature
//!   `navmesh`).
//! - `index`: the config index with the class lookup, the file index, the catalogue of models and classes and its
//!   search, the stringtables, mod discovery and the Steam lookup (feature `index`). `index::load` gives the
//!   catalogue, the files and the config of a game folder and of mod folders in one call.
//! - `persist`: a rename that does not replace what is at the target (feature `no-replace`).
//! - [`fileid`]: whether two paths name the same file, whatever their spelling.
//! - [`binarize`]: BI's `binarize.exe`, natively on Windows or under Proton, with the files of the game that a model names.
//! - [`warning`]: the warnings that library calls raise.
//! - [`mod@error`]: the `error!` macro, the helpers that add context to an error, and [`error::is_deceptive`],
//!   which tells whether a character can change how a terminal or a page shows the text around it.
//!
//! The library never prints and never exits the process; every reader treats its input as hostile and
//! returns errors instead of panicking.
//!
//! # Warnings
//!
//! Calls that can warn take a `&mut dyn` [`warning::WarningSink`]. [`warning::Warnings`]
//! is the ready-made sink: it collects [`warning::Warning`]s (and plain notes), can mute
//! warnings by name and caps repeats. Warnings are never global: give every thread or job its own sink and
//! its warnings stay with it.
//!
//! # Binarizing
//!
//! [`binarize::Binarizer`] owns the Proton sandbox, if any. Pass it to
//! [`pbo::PBO::from_directory`] and call [`binarize::Binarizer::close`] when done so the
//! sandbox is removed and its warnings reach your sink; dropping it also cleans up, but cannot report.
//!
//! # Features
//!
//! - `sign` (default): the `sign` module.
//! - `image` (default): `Paa::from_dynamic_image`, `Paa::to_dynamic_image` and the
//!   re-exported `image` crate.
//! - `navmesh` (default): the `navmesh` module.
//! - `render`: the `render` module. It makes a scene from a model, draws it into an image, draws a floor
//!   plan into an image and enables `image`.
//!   With `index`, it has `render::LookupAssets`, `render::entry_scene_options`, `render::PictureCache` and the
//!   `sheet` module too.
//! - `p3d-json`: the `p3d::json` and `p3d::glb` modules, the JSON form of MLOD models and the GLB file of one
//!   LOD of such a model. It adds the `serde` and `serde_json` dependencies.
//! - `no-replace`: the `persist` module. `navmesh` enables it. It adds the `tempfile` dependency.
//! - `navmesh-testing`: `navmesh::testing`, a fake navmesh data server and a synthetic world for tests.
//! - `index`: the `index` module: the config index, the class lookup (`index::config_query`), the file index
//!   (`index::files`, with a path lookup and the models of an install), the catalogue of models and classes with
//!   their sizes (`index::catalogue`) and its search (`index::find`), the stringtables (`index::stringtable`),
//!   mod discovery and the Steam lookup, with the JSON cache of the indexes, and `index::load`, which loads all of
//!   it from folders. It adds the `serde`, `serde_json` and
//!   `csv` dependencies. The types of the filter, the shape and the kind of [`building`] then have the `serde`
//!   traits, but not its meshes. It also adds the corrections of buildings (`toml` dependency), whose types have
//!   no `serde` traits.
//!
//! # Licence
//!
//! GPL-2.0-or-later, inherited from armake2. Projects under GPLv3 or AGPL-3.0 may link it.
//!
//! # Example
//!
//! Generate a key, convert an image to PAA, pack and sign a mod folder, and verify the result:
//!
//! ```
//! # #[cfg(all(feature = "sign", feature = "image"))]
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use std::fs::{self, File};
//! use dayzmake_core::image::{DynamicImage, RgbaImage};
//! use dayzmake_core::paa::{Paa, PaaFormat};
//! use dayzmake_core::pbo::{PBO, PackOptions};
//! use dayzmake_core::sign::{BIPrivateKey, BISignVersion, signature_path};
//! use dayzmake_core::warning::Warnings;
//!
//! let tmp = tempfile::tempdir()?;
//! let stage = tmp.path().join("stage");
//! fs::create_dir_all(stage.join("data"))?;
//!
//! // A satellite tile as DXT1.
//! let image = DynamicImage::ImageRgba8(RgbaImage::new(64, 64));
//! let paa = Paa::from_dynamic_image(&image, PaaFormat::Dxt1)?;
//! paa.write(&mut File::create(stage.join("data/s_0.paa"))?)?;
//!
//! // Pack, sign, verify. Each job has its own warnings.
//! let mut warnings = Warnings::new();
//! let pbo = PBO::from_directory(&stage, &PackOptions::pack(), None, &mut warnings)?;
//! let key = BIPrivateKey::generate(1024, "example".to_string())?;
//! let signature = key.sign(&pbo, BISignVersion::V3)?;
//! let pbo_path = tmp.path().join("example.pbo");
//! pbo.write(&mut File::create(&pbo_path)?)?;
//! signature.write(&mut File::create(signature_path(&pbo_path, key.name())?)?)?;
//! key.to_public_key()?.verify(&pbo, &signature)?;
//! # Ok(())
//! # }
//! # #[cfg(not(all(feature = "sign", feature = "image")))]
//! # fn main() {}
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]

/// The `image` crate the PAA conversion API uses, so consumers build against the same version.
#[cfg(feature = "image")]
#[cfg_attr(docsrs, doc(cfg(feature = "image")))]
pub use image;

pub mod binarize;
pub mod building;
pub mod config;
pub mod error;
/// Evaluator for config `__EVAL` / `__EXEC` expressions.
pub(crate) mod eval;
pub mod extract;
pub mod fileid;
#[cfg(feature = "index")]
#[cfg_attr(docsrs, doc(cfg(feature = "index")))]
pub mod index;
/// I/O helpers for the binary formats.
pub(crate) mod io;
/// Bohemia's LZSS compression.
pub(crate) mod lzss;
// Lets the files of `navmesh::testing` keep `use dayzmake_core::...` paths, so test crates can also
// include them with `#[path]`.
#[cfg(feature = "navmesh-testing")]
extern crate self as dayzmake_core;

mod hull;
pub mod measure;
#[cfg(feature = "navmesh")]
#[cfg_attr(docsrs, doc(cfg(feature = "navmesh")))]
pub mod navmesh;
pub mod odol;
/// P3D model reading and inspection.
pub mod p3d;
pub mod paa;
pub mod pbo;
#[cfg(feature = "no-replace")]
#[cfg_attr(docsrs, doc(cfg(feature = "no-replace")))]
pub mod persist;
pub mod plan;
pub mod preprocess;
#[cfg(feature = "render")]
#[cfg_attr(docsrs, doc(cfg(feature = "render")))]
pub mod render;
pub mod rvmat;
#[cfg(all(feature = "index", feature = "render"))]
#[cfg_attr(docsrs, doc(cfg(all(feature = "index", feature = "render"))))]
pub mod sheet;
#[cfg(feature = "sign")]
#[cfg_attr(docsrs, doc(cfg(feature = "sign")))]
pub mod sign;
pub mod warning;
