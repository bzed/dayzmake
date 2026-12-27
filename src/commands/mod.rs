//! The commands behind the CLI and the MCP tools: they read and write files and streams and call
//! into `dayzmake-core`.

/// `dayzmake binarize`.
pub mod binarize;
/// Rapify, derapify and preprocess.
pub mod config;
/// `dayzmake extract`.
pub mod extract;
/// `model`: the size, ground and placement of models.
pub mod model;
/// `model check`: the faults of MLOD models.
pub mod model_check;
/// `model diff`: what is different between two MLOD models.
pub mod model_diff;
/// `model edit`: changes an MLOD model.
pub mod model_edit;
/// The doors, the proxies and the world place of the values of `model info`.
pub mod model_info;
/// `model export` and `model import`: MLOD models as JSON.
pub mod model_json;
/// `model plan`: the floor plan of a model.
pub mod model_plan;
/// `model serve`: a catalogue of models over HTTP.
pub mod model_serve;
/// `model sheet`: a catalogue of models in a folder.
pub mod model_sheet;
/// `dayzmake navmesh`.
pub mod navmesh;
/// `dayzmake inspect` for models.
pub mod p3d;
/// PAA conversion.
pub mod paa;
/// PBO inspect, cat, pack, build and unpack.
pub mod pbo;
/// Key generation, signing and verification.
pub mod sign;

/// The synthetic house of the tests of the building commands, as meshes and as an MLOD file.
#[cfg(test)]
#[path = "../../crates/dayzmake-core/tests/support/house.rs"]
pub(crate) mod house;
#[cfg(test)]
#[path = "../../crates/dayzmake-core/tests/support/house_mlod.rs"]
pub(crate) mod house_mlod;
