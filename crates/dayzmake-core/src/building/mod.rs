//! The outline, the foundation, the entrances and the inner doors of building models.
//!
//! [`Meshes`] reads the collision mesh and the floors of a model, MLOD or binarized. [`building_shape`] gets from
//! them the outline of the body near the ground, the height, the depth of the foundation, the floor, the ways in
//! (doors and openings without a door) and the doors between two rooms. Lengths are metres; x and z are the plane, y is up,
//! and zero is the zero of the author of the model. A [`Point`] is (x, z).
//!
//! The same input gives the same result. A limit on the work stops a model that would take too long.
//!
//! # Example
//!
//! ```no_run
//! use dayzmake_core::building::{Meshes, building_shape};
//!
//! let bytes = std::fs::read("house.p3d")?;
//! if let Some(meshes) = Meshes::read(&bytes)?
//!     && let Some(shape) = building_shape(&meshes)?
//! {
//!     println!("{} entrances", shape.entrances.len());
//! }
//! # Ok::<(), std::io::Error>(())
//! ```

mod entrances;
mod grid;
mod meshes;
mod openings;
mod plane;
mod shape;

pub use meshes::{Mesh, Meshes, Selection};
pub use plane::{Point, Rect};
pub use shape::{BuildingShape, Entrance, EntranceKind, InnerDoor, building_shape};
