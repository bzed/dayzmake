//! The buildings of the game and of mods: which models are buildings, their shape and their kind.
//!
//! 1. [`BuildingFilter`] tells by the path alone which models can be buildings.
//! 2. [`Meshes`] reads the collision mesh and the floors of a model, MLOD or binarized.
//! 3. [`building_shape`] gets from them the shape: the outline of the body near the ground, the height, the depth of
//!    the foundation, the floor, the ways in (doors and openings without a door) and the doors between two rooms.
//!    A model under 9 m2 or 1.8 m high is no building.
//! 4. [`kind`] gives the category, the style and the number of storeys by rules.
//!
//! # The rule of a selection
//!
//! A [`Selection`] holds the triangles that it lists, or, when it lists none, the triangles whose corners are all in
//! its vertices. This is the rule of [`measure`](crate::measure), and the shapes of an MLOD and of the binarized
//! model of the same data agree because of it.
//!
//! A triangle of a `proxy:` selection only marks where the attached model stands. It is no part of a component, it
//! counts in no height, depth or grid, and it is no floor of the Roadway LOD. A point that no triangle uses does not
//! count either: the height and the depth of a building come from the corners of triangles.
//!
//! Lengths are metres; x and z are the plane, y is up, and zero is the zero of the author of the model. A [`Point`]
//! is (x, z). The same input gives the same result. A limit on the work stops a model that would take too long.
//!
//! The result is also the same on every machine: the module calls the functions of `libm`, and not those of `f64`
//! whose last bit Rust does not specify. A floor plan promises the same bytes on every machine, and its rectangle
//! comes from these numbers.
//!
//! [`KindOptions`] has what you know besides the path and the shape. Its `map` is the property `map` of the model. For
//! a binarized model, [`Odol::geometry_properties`](crate::odol::Odol::geometry_properties) gives it. For an MLOD
//! model, it is in a `#Property#` tag of the Geometry LOD, which [`Tagg::property`](crate::p3d::Tagg::property)
//! reads. A model does not contain the loot usages. Without them, the style comes from the path only.
//!
//! With the feature `index`, the types of the filter, the shape and the kind have the `serde` traits, but not the
//! meshes ([`Meshes`], [`Mesh`] and [`Selection`]) and not the corrections.
//!
//! # Corrections
//!
//! The rules are not always right. With the feature `index`, `Corrections` has what a person corrects for a model:
//! the category, the style, the storeys, the entrances, or that the model is left out. `Corrections::shipped` gives
//! those of this crate for models of the game. `fingerprint` ties a correction to a version of its model: the
//! entrances and the storeys of a correction count only for that version. `apply_correction` is the rule; `sheet`
//! calls it.
//!
//! # Example
//!
//! ```no_run
//! use dayzmake_core::building::{BuildingFilter, Meshes, building_shape, kind, KindOptions};
//!
//! let path = r"dz\structures\residential\houses\house_1w01.p3d";
//! if BuildingFilter::default().accepts(path)
//!     && let Some(meshes) = Meshes::read(&std::fs::read("house_1w01.p3d")?)?
//!     && let Some(shape) = building_shape(&meshes)?
//! {
//!     let kind = kind(path, &shape, &KindOptions::default());
//!     println!("{}, {} storeys, {} entrances", kind.category.key(), kind.storeys, shape.entrances.len());
//! }
//! # Ok::<(), std::io::Error>(())
//! ```

#[cfg(feature = "index")]
mod corrections;
mod entrances;
mod filter;
mod grid;
mod meshes;
mod openings;
mod plane;
mod rules;
mod shape;

#[cfg(feature = "index")]
pub use corrections::{
    Building, Computed, Correction, CorrectionOptions, CorrectionState, Corrections, Field,
    Fingerprint, MadeFor, apply_correction, fingerprint,
};
pub use filter::BuildingFilter;
pub(crate) use meshes::{MAX_COORDINATE_M, sane};
pub use meshes::{Mesh, Meshes, Selection};
pub use plane::{Point, Rect};
pub use rules::{Category, Kind, KindOptions, Style, kind};
pub use shape::{BuildingShape, Entrance, EntranceKind, InnerDoor, building_shape};
pub(crate) use shape::{LEVEL_NORMAL, proxy_triangles};
