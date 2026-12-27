//! The shape of a model and its measurements: the size, the collision box and how the model stands on the
//! ground.
//!
//! [`ModelShape::read`] reads an ODOL or an MLOD model into a
//! [`ModelShape`]. A shape keeps the parts of the model apart that hide animations
//! can hide. [`measure`] then gives the boxes for the values of the animation sources,
//! for example the start state of a config class.
//!
//! All coordinates are in metres, in the model space of the file: x, y (up) and z. In an ODOL model they are
//! relative to the bounding centre, so the zero of the author is at `-center`. An MLOD model holds the
//! coordinates of the author and no centre. [`ModelShape::binarized_center`] gives the centre that
//! `binarize.exe` computes for it.
//!
//! - The visual parts come from the first visual LOD: the LOD with the lowest resolution below 1000. The
//!   collision parts come from the Geometry LOD.
//! - A box holds the corners of triangles. A vertex without a triangle does not count.
//! - A part of the visual LOD also has the corners that can be extreme after a turn: see [`ShapePart::hull`].
//! - A selection has the triangles that it lists (in MLOD: its faces). A selection without such a list has
//!   the triangles whose vertices are all in it.
//! - The triangles of the `proxy:` selections do not count. They only mark where a proxy stands.
//! - A hide animation owns the triangles of the selections of its bones and of their child bones.
//! - A position that is not finite does not count: it is in no box, no Roadway height and no memory point.
//! - [`MAX_MODEL_BYTES`] is the largest model file that a reader of dayzmake accepts: 256 MiB, stored or
//!   decompressed.
//!
//! # Example
//!
//! The example does not run: it needs a game file.
//!
//! ```no_run
//! use dayzmake_core::measure::{ModelShape, measure};
//!
//! let bytes = std::fs::read("P:/DZ/structures/walls/wall_gate_wood1.p3d")?;
//! let shape = ModelShape::read(&bytes)?;
//! // every animation source at 0
//! let measurement = measure(&shape, &|_| 0.0);
//! if let Some(visual) = measurement.visual {
//!     println!("{:?} m", visual.size());
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Cursor, Error, Read};
use std::path::Path;

use crate::error::ErrorExt;
use crate::hull::{Budget, extreme_points};
use crate::odol::{
    BoneTree, MeshLods, Odol, OdolMesh, OdolSelection, RESOLUTION_GEOMETRY, ReadOptions, at_least,
    hides_at,
};
use crate::p3d::{LOD, P3D, Tagg, lod_name};

/// Most bytes of one model file (256 MiB), stored or decompressed.
pub const MAX_MODEL_BYTES: u64 = 1 << 28;
/// Most entries that the hides of a model may need together: the walk over the bones and their child bones,
/// the sets of hides of the parts and the hides of the proxies. Many hides over many bones would otherwise
/// need billions of entries from a file of some megabytes. A real model needs some thousands.
const MAX_HIDE_OWNERSHIP: usize = 1 << 20;
/// Most triangle visits to find the triangles of selections that list none. Many selections that share a
/// vertex with many triangles would otherwise need time that grows with selections times triangles.
pub(crate) const MAX_SELECTION_WORK: usize = 1 << 24;
/// Most points of [`ShapePart::hull`] of all parts of a model. It limits the size of the cache and the time of a
/// measurement.
const MAX_HULL_POINTS: usize = 1024;
/// Most tests of a point against a plane for the hulls of one model.
const MAX_HULL_WORK: usize = 1 << 24;
/// Most Roadway heights of a shape; a surface with a slope has a height for each centimetre.
const MAX_ROADWAY_HEIGHTS: usize = 32;
/// Most memory points of a shape. A binary model can name 65,536 points in one selection, and a damaged file can
/// name that many in each of many selections. Past this number, each selection keeps only its first point.
const MAX_MEMORY_POINTS: usize = 65_536;
/// A model whose zero is this far above its lowest point, or less, stands on its zero: the rest is rounding
/// of the coordinates.
const SINK_THRESHOLD: f32 = 0.001;
/// Resolutions below this value are visual LODs.
const VISUAL_RESOLUTIONS: f32 = 1000.0;
/// Resolutions of the Edit LODs, which `binarize.exe` leaves out of the bounding centre.
const EDIT_RESOLUTIONS: std::ops::Range<f32> = 20000.0..30000.0;

/// Deepest proxy that the walk over the proxies of a model follows.
#[cfg(any(feature = "index", feature = "render"))]
pub(crate) const MAX_PROXY_DEPTH: usize = 4;
/// Most proxies that the walk over the proxies of one model looks at.
#[cfg(any(feature = "index", feature = "render"))]
pub(crate) const MAX_PROXIES: usize = 1000;

/// The rows of a 3×4 matrix.
#[cfg(any(feature = "index", feature = "render"))]
pub(crate) type Affine = [[f32; 4]; 3];

#[cfg(any(feature = "index", feature = "render"))]
pub(crate) const IDENTITY: Affine = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// The point `matrix` * (x, y, z, 1).
#[cfg(any(feature = "index", feature = "render"))]
pub(crate) fn apply(matrix: &Affine, [x, y, z]: [f32; 3]) -> [f32; 3] {
    matrix.map(|[a, b, c, t]| a * x + b * y + c * z + t)
}

/// The matrix that applies `inner` to `v + centre` and then `outer`: the transform of a proxy places the
/// coordinates of the author of the proxy model, which are `v + centre`.
#[cfg(any(feature = "index", feature = "render"))]
#[expect(
    clippy::many_single_char_names,
    reason = "the names of the elements of two matrices"
)]
pub(crate) fn compose(outer: &Affine, inner: &Affine, centre: [f32; 3]) -> Affine {
    let [x, y, z] = apply(inner, centre);
    let [[a, b, c, _], [d, e, f, _], [g, h, i, _]] = *inner;
    outer.map(|[p, q, r, t]| {
        [
            p * a + q * d + r * g,
            p * b + q * e + r * h,
            p * c + q * f + r * i,
            p * x + q * y + r * z + t,
        ]
    })
}

/// A game path in lower case, with `\`: two spellings of one path give the same text.
pub(crate) fn fold_path(path: &str) -> String {
    path.to_lowercase().replace('/', "\\")
}

/// The key of a game path: see `index::files::lookup_key`.
#[cfg(any(feature = "index", feature = "render"))]
pub(crate) fn path_key(path: &str) -> String {
    fold_path(path).trim_matches('\\').to_string()
}

/// The key of a model path: [`path_key`], with `.p3d` added when the file name has no extension.
#[cfg(any(feature = "index", feature = "render"))]
pub(crate) fn model_key(model: &str) -> String {
    let mut key = path_key(model);
    if !key.is_empty()
        && !key
            .rsplit('\\')
            .next()
            .is_some_and(|name| name.contains('.'))
    {
        key.push_str(".p3d");
    }
    key
}

/// A box along the axes.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Bounds {
    /// The smallest x, y and z.
    pub min: [f32; 3],
    /// The largest x, y and z.
    pub max: [f32; 3],
}

impl Bounds {
    /// The box from `min` to `max`.
    #[must_use]
    pub fn new(min: [f32; 3], max: [f32; 3]) -> Self {
        Self { min, max }
    }

    /// The width (x), height (y) and length (z).
    #[must_use]
    pub fn size(&self) -> [f32; 3] {
        let [x0, y0, z0] = self.min;
        let [x1, y1, z1] = self.max;
        [x1 - x0, y1 - y0, z1 - z0]
    }

    /// The box in the axes of the game for a class that the game turns; see [`reversed_point`].
    #[must_use]
    pub fn reversed(self) -> Self {
        let [x0, y0, z0] = reversed_point(self.min);
        let [x1, y1, z1] = reversed_point(self.max);
        Self {
            min: [x1, y0, z1],
            max: [x0, y1, z0],
        }
    }

    /// The smallest box that holds this box and `other`.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        let [x0, y0, z0] = self.min;
        let [x1, y1, z1] = self.max;
        let [u0, v0, w0] = other.min;
        let [u1, v1, w1] = other.max;
        Self {
            min: [x0.min(u0), y0.min(v0), z0.min(w0)],
            max: [x1.max(u1), y1.max(v1), z1.max(w1)],
        }
    }
}

/// The point `point` of a model, in the axes of the game, for an object of a class with `reversed` that is not 0:
/// the game turns the model of such a class by 180 degrees about the vertical axis, so x and z change their sign.
///
/// The game turns an object that is placed by the name of such a class. It does not turn an object that is placed
/// by the path of its model. An object of a world file is turned only when the game gives it such a class. That
/// happens when the model has a `class` property (tested: `house`) and the config has a class `Land_<name of the
/// model file>`. This was checked in the game (DayZ server 1.30.164484).
#[must_use]
pub fn reversed_point([x, y, z]: [f32; 3]) -> [f32; 3] {
    // a subtraction from 0, so that there is no -0
    [0.0 - x, y, 0.0 - z]
}

/// The part of a LOD that the same hide animations own.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct ShapePart {
    /// Indices into [`ModelShape::hides`], ascending. The part is hidden when any of these hides is hidden.
    pub hides: Vec<usize>,
    /// The box of the corners of the triangles of the part.
    pub bounds: Bounds,
    /// The corners of the triangles of the part that are on their convex hull: the box of these points after
    /// any matrix is the box of all corners after that matrix. A part of [`ModelShape::visual`] has them.
    ///
    /// A point that is not in the list is at most 27 µm outside the hull of the list. So a matrix that scales by
    /// `s` makes the box at most `s` × 27 µm too small.
    ///
    /// The list is empty for a part of [`ModelShape::collision`]. It is also empty when the part does not have
    /// one because of a limit: 1024 points for all parts of a model, a limit of work, or a coordinate that is
    /// farther than 16 384 m from the zero. Then the corners of [`ShapePart::bounds`] are the only
    /// points to use, and the box of a turned part is an upper bound.
    pub hull: Vec<[f32; 3]>,
}

/// A hide animation: its source and when it hides. The fields are those of [`crate::odol::OdolHide`].
///
/// A number of the file that is not finite is replaced, with the same effect: a hide that never hides has a
/// `hide_value` of [`f32::MAX`], one that always hides has [`f32::MIN`], and a phase is 0.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct ShapeHide {
    /// The name of the animation class, as the file stores it.
    pub name: String,
    /// The animation source, as the file stores it.
    pub source: String,
    /// What happens to a source value outside the limits: 0 clamp, 1 loop, 2 mirror.
    pub source_address: u32,
    /// `minPhase` of the animation class.
    pub min_phase: f32,
    /// `maxPhase` of the animation class.
    pub max_phase: f32,
    /// Source value at which the animation starts.
    pub min_value: f32,
    /// Source value at which the animation ends.
    pub max_value: f32,
    /// The part is hidden from this part (0 to 1) of the way from `min_value` to `max_value`.
    pub hide_value: f32,
}

impl ShapeHide {
    /// The key of the value that moves this hide, as [`controller_key`] gives it.
    #[must_use]
    pub fn controller(&self) -> Option<String> {
        controller_key(&self.name, &self.source)
    }
}

/// The key of the value that moves the animation with the name `name` and the source `source`, in lower case.
///
/// The value of an animation belongs to its source. An animation with the source `user`, or with an empty source,
/// has a value of its own.
///
/// | Source | Key |
/// |---|---|
/// | `user` | `user/<name>` |
/// | empty | `/<name>` |
/// | `<source>` | `<source>` |
///
/// The result is [`None`] for another source that has a `/` or white space: no config class has such a name, so
/// its value is always 0.
#[must_use]
pub fn controller_key(name: &str, source: &str) -> Option<String> {
    let source = source.to_ascii_lowercase();
    if source.is_empty() || source == "user" {
        Some(format!("{source}/{}", name.to_ascii_lowercase()))
    } else {
        (!source.contains(|c: char| c == '/' || c.is_whitespace())).then_some(source)
    }
}

/// A proxy of the first visual LOD: another model that the game places here.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct ShapeProxy {
    /// Path of the proxy model. For MLOD it is the selection name without `proxy:` and without the number.
    pub model: String,
    /// The 3×4 matrix that places the proxy, as [`crate::odol::OdolProxy::transform`]. [`None`] for a proxy of an
    /// MLOD model whose selection is off or is not a well-formed proxy (see [`LOD::proxy`]).
    pub transform: Option<[[f32; 4]; 3]>,
    /// Indices into [`ModelShape::hides`] of the hides that own the selection of the proxy or one of its
    /// triangles; empty for MLOD.
    pub hides: Vec<usize>,
}

/// The format of a model file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ModelFormat {
    /// A binarized model of this ODOL version.
    Odol(u32),
    /// An editable MLOD model.
    Mlod,
}

/// What a measurement needs from a model.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct ModelShape {
    /// The format of the file.
    pub format: ModelFormat,
    /// The parts of the first visual LOD.
    pub visual: Vec<ShapePart>,
    /// The parts of the Geometry LOD.
    pub collision: Vec<ShapePart>,
    /// The bounding centre; [`None`] for MLOD, which stores none. Code that places an MLOD model as a proxy takes
    /// zero: its coordinates are those of the author.
    pub center: Option<[f32; 3]>,
    /// The bounding centre that `binarize.exe` computes for this MLOD model, in the coordinates of the author;
    /// [`None`] for ODOL, which stores its centre in [`ModelShape::center`].
    ///
    /// It is the middle of the box around the points of all LODs, in x, y and z. As `binarize.exe` does, the
    /// middle is computed in two steps: the middle of the box, plus the middle of the box of the points after
    /// they move by it. The second step corrects the rounding of the first one.
    ///
    /// - A point counts also when no face has it, such as a memory point. The points of proxy triangles count.
    /// - A LOD with a resolution from 20000 to below 30000 (Edit) does not count.
    /// - Another LOD without points counts as one point at (0, 0, 0).
    /// - A point that is not finite does not count.
    ///
    /// The property `autocenter` of the Geometry LOD can set the centre to (0, 0, 0). The case of the letters of
    /// its name is not important, and the first such property of the LOD decides. An empty value and the property
    /// in another LOD have no effect. `binarize.exe` reads the value as the C function
    /// `atoi` does: a value that gives 0, such as `0`, `0.5`, `false` or `yes`, sets the centre to (0, 0, 0).
    ///
    /// `binarize.exe` loses the kind and the tags of a LOD that has an inactive tag. Then the `autocenter` of this
    /// LOD has no effect, and an Edit LOD counts.
    ///
    /// Animations, also those of a `model.cfg` file, do not change the centre. This was measured with
    /// `binarize.exe` 1.30.164484.
    ///
    /// The result is [`None`] also for a model without a point that counts, and when the middle is not finite.
    pub binarized_center: Option<[f32; 3]>,
    /// The hide animations.
    pub hides: Vec<ShapeHide>,
    /// Whether the model has a Land Contact LOD.
    pub land_contact: bool,
    /// The heights of the vertices of the Roadway LOD, in steps of 1 cm, ascending; the lowest 32.
    pub roadway_heights: Vec<f32>,
    /// The named selections of the memory LOD with the positions of their vertices, in file order; the names are
    /// lower-case and the list is sorted by name.
    ///
    /// A point that is not finite does not count, and a selection without a point is not in the list. When the
    /// selections have more than 65,536 points together, each of them keeps only its first point.
    pub memory_points: Vec<(String, Vec<[f32; 3]>)>,
    /// The proxies of the first visual LOD, in file order.
    pub proxies: Vec<ShapeProxy>,
    /// The animation classes as (name, source), in file order; empty for MLOD.
    pub animations: Vec<(String, String)>,
    /// The properties of all LODs, one value for each lower-case name, sorted by name. The Geometry and other
    /// special LODs from 10¹³ on come first; the first value that is not empty counts. For ODOL the `class`
    /// and `damage` of the model info fill in what no LOD gives. An MLOD LOD with an inactive tag gives none,
    /// because `binarize.exe` loses them.
    pub properties: Vec<(String, String)>,
}

/// Where the ground is, as seen from the model.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum Ground {
    /// The zero of the author minus the lowest visual point. Negative: the whole model is above the zero.
    Offset(f32),
    /// The model is made for the ground and its zero is more than 1 mm above its lowest point.
    CanSink {
        /// How far the lowest point is below the zero of the author.
        depth: f32,
        /// The model follows the slope of the ground: its `placement` property begins with `slope`. The
        /// value `slopelandcontact` counts only for a model with a Land Contact LOD, because the engine
        /// ignores it without one.
        follows_slope: bool,
    },
}

/// The measurements of a shape for one state of its animation sources.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Measurement {
    /// The box of the visible mesh; [`None`] if no part of it is there.
    pub visual: Option<Bounds>,
    /// The box of the Geometry LOD; [`None`] if no part of it is there.
    pub collision: Option<Bounds>,
    /// The ground; [`None`] without a centre or without a visible mesh.
    pub ground: Option<Ground>,
}

/// How an object gets into the world. The engine call decides which point of the model the position moves,
/// not the program that writes it. See [`placement_height`] for the rule of each method.
///
/// The engine moves a model that follows the slope (see [`Ground::CanSink`]) a little; [`placement_height`] has
/// the numbers.
///
/// In x and z, too, the position is not the same point for all methods. With `v` a point of the model space of
/// the ODOL model, `c` the [`ModelShape::center`], `s` the scale and `turn` the rotation of the object:
///
/// | Method | The point `v` is at |
/// |---|---|
/// | [`Placement::WorldFile`], [`Placement::ClassName`] | `position + s * turn(v)` |
/// | [`Placement::ModelPath`] | `position + c + s * turn(v)`: `c` is not turned and not scaled |
///
/// The zero of the author is at `v = -c`.
///
/// An MLOD model holds the coordinates of the author, not the coordinates relative to the centre. So for a point
/// `a` of an MLOD model, take `c` from [`ModelShape::binarized_center`] and `v = a - c`, in x, y and z. This is
/// for the model after `binarize.exe`.
///
/// The orientation argument of `CreateStaticObjectUsingP3D` is in radians, and `SetOrientation` takes degrees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum Placement {
    /// A position in the world file of a map. It is the origin of the model, and the scale works around it.
    WorldFile,
    /// An object that is created by class name: `SetPosition` in a script, the object spawner, a DayZ Editor
    /// file. The position is the origin of the model, and the scale works around it.
    ClassName,
    /// An object that is created by the path of its `.p3d` file: `CreateStaticObjectUsingP3D` in a script, the
    /// object spawner, a DayZ Editor file. The engine adds the bounding centre to the position, and it does not
    /// scale or turn this centre.
    ModelPath,
}

/// Which point of the model stands on the ground.
///
/// For a model that follows the slope (see [`Ground::CanSink`]) this point is only accurate to some centimetres;
/// see [`placement_height`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum Anchor {
    /// The zero of the author.
    AuthorZero,
    /// The lowest point of the visible mesh.
    LowestPoint,
}

/// The y to write for `method`, minus the height of the ground, so that `anchor` stands on the ground. It gives
/// no x and z; see [`Placement`] for these.
///
/// With `c` the y of the bounding centre, `low` the lowest y of the visual box in `measurement`, relative to
/// the centre, and `s` the scale:
///
/// | Method | [`Anchor::AuthorZero`] | [`Anchor::LowestPoint`] |
/// |---|---|---|
/// | [`Placement::WorldFile`], [`Placement::ClassName`] | `s*c` | `-s*low` |
/// | [`Placement::ModelPath`] | `s*c - c` | `-s*low - c` |
///
/// The rule was checked in the game (DayZ server 1.30.164484, 2026-12-22) with the scales 0.5, 1 and 2. The
/// engine moves a model that follows the slope (see [`Ground::CanSink`]): by up to about 1 cm for each unit of
/// scale on flat ground, and by up to about 3 cm on a slope of 20 %.
///
/// For an MLOD model, `c` is from [`ModelShape::binarized_center`]. Its box is in the coordinates of the
/// author, so `low` is the lowest y of the box minus `c`. The result is for the model after `binarize.exe`.
///
/// The result is [`None`] for a model without a centre (an MLOD model without a
/// [`ModelShape::binarized_center`]), for [`Anchor::LowestPoint`] without a visual box, for a scale that is not
/// finite or not larger than 0, and for a result that is not finite.
#[must_use]
pub fn placement_height(
    shape: &ModelShape,
    measurement: &Measurement,
    method: Placement,
    anchor: Anchor,
    scale: f32,
) -> Option<f32> {
    // `origin` is the y of the centre in the coordinates of the box
    let (center, origin) = match (shape.center, shape.binarized_center) {
        (Some([_, center, _]), _) => (center, 0.0),
        (None, Some([_, center, _])) => (center, center),
        (None, None) => return None,
    };
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    // the height of the anchor below the origin of the model
    let below = match anchor {
        Anchor::AuthorZero => center,
        Anchor::LowestPoint => {
            let [_, lowest, _] = measurement.visual?.min;
            origin - lowest
        }
    };
    let added_by_the_engine = match method {
        Placement::WorldFile | Placement::ClassName => 0.0,
        Placement::ModelPath => center,
    };
    let height = scale * below - added_by_the_engine;
    height.is_finite().then_some(height)
}

/// Whether each hide of `shape` hides at the given values: one flag for each item of [`ModelShape::hides`].
///
/// `value` gets the key of the hide ([`ShapeHide::controller`]) and gives the value of the animation, 0 for a key
/// that the caller does not know. A hide without a key has the value 0.
#[must_use]
pub fn hidden_hides(shape: &ModelShape, value: &dyn Fn(&str) -> f32) -> Vec<bool> {
    hidden_of(&shape.hides, value)
}

/// [`hidden_hides`] for the hides of a model that has no [`ModelShape`].
pub(crate) fn hidden_of(hides: &[ShapeHide], value: &dyn Fn(&str) -> f32) -> Vec<bool> {
    hides
        .iter()
        .map(|hide| {
            hides_at(
                hide.controller().map_or(0.0, |key| value(&key)),
                (hide.min_value, hide.max_value),
                hide.source_address,
                hide.hide_value,
            )
        })
        .collect()
}

/// The measurements of `shape` when each animation has the value `value(key)`; the keys are those of
/// [`controller_key`]. `value` gives 0 for a key that the caller does not know.
#[must_use]
pub fn measure(shape: &ModelShape, value: &dyn Fn(&str) -> f32) -> Measurement {
    measure_hidden(shape, &hidden_hides(shape, value))
}

/// The measurements of `shape` without the parts of the hides that `hidden` marks, as [`hidden_hides`] gives
/// them. A hide past the end of `hidden` hides nothing.
pub(crate) fn measure_hidden(shape: &ModelShape, hidden: &[bool]) -> Measurement {
    let shown = |parts: &[ShapePart]| {
        shown_parts(parts, hidden)
            .map(|part| part.bounds)
            .reduce(Bounds::union)
    };
    let visual = shown(&shape.visual);
    Measurement {
        visual,
        collision: shown(&shape.collision),
        ground: visual.and_then(|visual| ground(shape, visual)),
    }
}

/// The measurements of the whole model: no part is hidden, whatever the hide animations say. This is the
/// measurement of a model that no class uses.
#[must_use]
pub fn measure_whole(shape: &ModelShape) -> Measurement {
    measure_hidden(shape, &[])
}

/// Whether one of the hides `owners` is one that `hidden` (see [`hidden_hides`]) says hides.
pub(crate) fn is_hidden(owners: &[usize], hidden: &[bool]) -> bool {
    owners
        .iter()
        .any(|hide| hidden.get(*hide).copied().unwrap_or(false))
}

/// The index of the LOD that a measurement and a picture show: the visual LOD with the lowest resolution.
#[cfg(feature = "render")]
pub(crate) fn visual_lod(resolutions: impl Iterator<Item = f32>) -> Option<usize> {
    Needed::of(resolutions).visual
}

/// The ground of a shape with the visible box `visual`.
pub(crate) fn ground(shape: &ModelShape, visual: Bounds) -> Option<Ground> {
    let [_, center, _] = shape.center?;
    let [_, lowest, _] = visual.min;
    let offset = -center - lowest;
    if !offset.is_finite() {
        return None;
    }
    let made_for_the_ground = shape.placement().is_some()
        || shape.land_contact
        || shape.property("class").eq_ignore_ascii_case("house");
    Some(if offset > SINK_THRESHOLD && made_for_the_ground {
        Ground::CanSink {
            depth: offset,
            follows_slope: shape.follows_slope(),
        }
    } else {
        Ground::Offset(offset)
    })
}

/// The bytes of the model file at `path`.
///
/// # Errors
/// Fails when the file cannot be read and when it has more than 256 MiB.
pub fn read_model_file(path: &Path) -> Result<Vec<u8>, Error> {
    let too_large = || error!("the model file has more than {MAX_MODEL_BYTES} bytes");
    let file = File::open(path)?;
    if file.metadata()?.len() > MAX_MODEL_BYTES {
        return Err(too_large());
    }
    let mut data = Vec::new();
    // the file can grow after the check
    file.take(MAX_MODEL_BYTES + 1).read_to_end(&mut data)?;
    if u64::try_from(data.len()).unwrap_or(u64::MAX) > MAX_MODEL_BYTES {
        return Err(too_large());
    }
    Ok(data)
}

impl ModelShape {
    /// The value of the property `wanted`, without regard to case; empty without one.
    pub(crate) fn property(&self, wanted: &str) -> &str {
        self.properties
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
            .map_or("", |(_, value)| value.as_str())
    }

    /// The `placement` property, unless it is empty. The name is compared without regard to case.
    #[must_use]
    pub fn placement(&self) -> Option<&str> {
        Some(self.property("placement")).filter(|value| !value.is_empty())
    }

    /// Whether the model follows the slope of the ground: its `placement` property begins with `slope`. The
    /// value `slopelandcontact` counts only for a model with a Land Contact LOD, because the engine ignores it
    /// without one. This does not depend on whether the model can sink (see [`Ground::CanSink`]).
    #[must_use]
    pub fn follows_slope(&self) -> bool {
        let placement = self.property("placement");
        placement
            .get(..5)
            .is_some_and(|start| start.eq_ignore_ascii_case("slope"))
            && (self.land_contact || !placement.eq_ignore_ascii_case("slopelandcontact"))
    }

    /// Reads the shape of the model file at `path`, as [`ModelShape::read`] does with its bytes.
    ///
    /// # Errors
    /// Fails for the errors of [`read_model_file`] and of [`ModelShape::read`].
    pub fn open(path: &Path) -> Result<Self, Error> {
        Self::read(&read_model_file(path)?)
    }

    /// Reads the shape of an ODOL or MLOD model. It decodes only the meshes that the shape needs.
    ///
    /// # Errors
    /// Fails for bytes that are not a model, for a model that does not read (see [`Odol::read`] and
    /// [`P3D::read`]) and for the errors of [`ModelShape::of_odol`].
    pub fn read(bytes: &[u8]) -> Result<Self, Error> {
        match bytes.get(..4) {
            Some(b"MLOD") => Ok(Self::of_mlod(&P3D::read(&mut Cursor::new(bytes))?)),
            Some(b"ODOL") => {
                let listing = Odol::read(&mut Cursor::new(bytes))?;
                let needed = Needed::of(listing.lods.iter().map(|lod| lod.resolution));
                let resolutions = needed
                    .meshes()
                    .filter_map(|index| listing.lods.get(index))
                    .map(|lod| lod.resolution)
                    .collect();
                let options = ReadOptions::new().meshes(MeshLods::Resolutions(resolutions));
                Self::of_odol(&Odol::read_with(&mut Cursor::new(bytes), &options)?)
            }
            _ => Err(error!("not a model: it is neither ODOL nor MLOD")),
        }
    }

    /// The shape of a binarized model. The model needs the meshes of its first visual LOD and of its
    /// Geometry, Memory and Roadway LODs ([`MeshLods::All`] reads them).
    ///
    /// # Errors
    /// Fails if one of these meshes is not there or does not decode, if the hide animations own more than
    /// 2²⁰ entries over the bones, parts and proxies, and if the selections without a triangle list need
    /// more than 2²⁴ triangle visits.
    pub fn of_odol(model: &Odol) -> Result<Self, Error> {
        let needed = Needed::of(model.lods.iter().map(|lod| lod.resolution));
        let mesh = |index: Option<usize>| -> Result<Option<&OdolMesh>, Error> {
            let Some(lod) = index.and_then(|index| model.lods.get(index)) else {
                return Ok(None);
            };
            lod.mesh.as_ref().map(Some).ok_or_else(|| {
                let reason = lod.mesh_error.as_deref().unwrap_or("it is not read");
                error!("the mesh of LOD {}: {reason}", lod.name())
            })
        };
        let (visual, collision) = (mesh(needed.visual)?, mesh(needed.geometry)?);
        let (memory, roadway) = (mesh(needed.memory)?, mesh(needed.roadway)?);

        let mut hides = Hides::new(model)?;
        let mut shape = Self::empty(ModelFormat::Odol(model.version));
        shape.center = Some(model.bounding_center);
        shape.hides = model
            .hides
            .iter()
            .map(|hide| shape_hide(model, hide))
            .collect();
        shape.land_contact = needed.land_contact;
        shape.animations = model
            .animations
            .iter()
            .map(|animation| (animation.name.clone(), animation.source.clone()))
            .collect();
        shape.properties = properties(
            model
                .lods
                .iter()
                .map(|lod| (lod.resolution, lod.properties.clone())),
            [
                ("class", model.property_class.as_str()),
                ("damage", model.property_damage.as_str()),
            ],
        );
        let mut work = MAX_SELECTION_WORK;
        if let Some(mesh) = visual {
            let mut triangles = Selected::new(mesh, &mut work);
            let groups = hides.groups(&mut triangles)?;
            let mut budget = hull_budget();
            shape.visual = hides.parts(&mut triangles, &groups, Some(&mut budget))?;
            shape.proxies = hides
                .proxies(&mut triangles, &groups)
                .prepend_error("proxies:")?;
        }
        if let Some(mesh) = collision {
            let mut triangles = Selected::new(mesh, &mut work);
            let groups = hides.groups(&mut triangles)?;
            shape.collision = hides.parts(&mut triangles, &groups, None)?;
        }
        if let Some(mesh) = roadway {
            shape.roadway_heights = heights(mesh.positions.iter().copied());
        }
        if let Some(mesh) = memory {
            shape.memory_points = sorted_point_lists(mesh.selections.iter().map(|selection| {
                let points = selection.vertices.iter().filter_map(|&index| {
                    // the reader rejects a selection that names a missing vertex
                    Some(*mesh.positions.get(usize::try_from(index).ok()?)?)
                });
                (selection.name.as_str(), points)
            }));
        }
        Ok(shape)
    }

    /// The shape of an MLOD model. MLOD stores no centre and no animations, so the shape has none; it has the
    /// [`ModelShape::binarized_center`]. The matrix of a proxy comes from its triangle (see
    /// [`Proxy`](crate::p3d::Proxy)). A box holds the points of the faces that no `proxy:` selection has. A
    /// `proxy:` selection counts only if its data has one byte for each point and each face.
    #[must_use]
    pub fn of_mlod(model: &P3D) -> Self {
        let needed = Needed::of(model.lods.iter().map(|lod| lod.resolution));
        let lod = |index: Option<usize>| index.and_then(|index| model.lods.get(index));
        let mut shape = Self::empty(ModelFormat::Mlod);
        shape.land_contact = needed.land_contact;
        shape.binarized_center = binarized_center(model, lod(needed.geometry));
        shape.properties = properties(
            model
                .lods
                .iter()
                .filter(|lod| is_intact(lod))
                .map(|lod| (lod.resolution, lod.properties())),
            [],
        );
        if let Some(lod) = lod(needed.visual) {
            shape.visual = mlod_parts(lod, Some(&mut hull_budget()));
            shape.proxies = lod
                .proxy_transforms()
                .into_iter()
                .map(|(_, path, transform)| ShapeProxy {
                    model: without_number(path).to_owned(),
                    transform,
                    hides: Vec::new(),
                })
                .collect();
        }
        if let Some(lod) = lod(needed.geometry) {
            shape.collision = mlod_parts(lod, None);
        }
        if let Some(lod) = lod(needed.roadway) {
            shape.roadway_heights = heights(lod.points.iter().map(position));
        }
        if let Some(lod) = lod(needed.memory) {
            shape.memory_points = sorted_point_lists(
                lod.taggs
                    .iter()
                    .filter(|tagg| tagg.active != 0 && tagg.is_selection())
                    .map(|tagg| {
                        let points = tagg
                            .data
                            .iter()
                            .take(lod.points.len())
                            .enumerate()
                            .filter(|&(_, weight)| *weight != 0)
                            .filter_map(|(index, _)| lod.points.get(index))
                            .map(position);
                        (tagg.name.as_str(), points)
                    }),
            );
        }
        shape
    }

    fn empty(format: ModelFormat) -> Self {
        Self {
            format,
            visual: Vec::new(),
            collision: Vec::new(),
            center: None,
            binarized_center: None,
            hides: Vec::new(),
            land_contact: false,
            roadway_heights: Vec::new(),
            memory_points: Vec::new(),
            proxies: Vec::new(),
            animations: Vec::new(),
            properties: Vec::new(),
        }
    }
}

/// Whether the binarized model keeps the kind and the tags of `lod`: `binarize.exe` loses them when the LOD has an
/// inactive tag.
fn is_intact(lod: &LOD) -> bool {
    lod.taggs.iter().all(|tagg| tagg.active != 0)
}

/// The centre of [`ModelShape::binarized_center`]; `geometry` is the Geometry LOD of `model`.
fn binarized_center(model: &P3D, geometry: Option<&LOD>) -> Option<[f32; 3]> {
    // only the first property with this name counts, whatever its value
    let autocenter = geometry.filter(|lod| is_intact(lod)).and_then(|lod| {
        lod.taggs
            .iter()
            .filter_map(Tagg::property)
            .find(|(name, _)| name.eq_ignore_ascii_case("autocenter"))
    });
    if autocenter.is_some_and(|(_, value)| !value.is_empty() && atoi_is_zero(&value)) {
        return Some([0.0; 3]);
    }
    let bounds = model
        .lods
        .iter()
        .filter(|lod| !(EDIT_RESOLUTIONS.contains(&lod.resolution) && is_intact(lod)))
        .flat_map(|lod| {
            // a LOD without points counts as one point at the zero
            let empty = lod.points.is_empty().then_some([0.0; 3]);
            lod.points.iter().map(position).chain(empty)
        })
        .filter(|point| point.iter().all(|value| value.is_finite()))
        .map(|point| Bounds::new(point, point))
        .reduce(Bounds::union)?;
    let [x0, y0, z0] = bounds.min;
    let [x1, y1, z1] = bounds.max;
    // binarize.exe centres, then centres the moved points again; one step differs in the last bit for some boxes
    #[expect(
        clippy::manual_midpoint,
        reason = "f32::midpoint cannot overflow; a middle that is not finite must give no centre"
    )]
    let middle = |low: f32, high: f32| {
        let first = (low + high) * 0.5;
        first + ((low - first) + (high - first)) * 0.5
    };
    let center = [middle(x0, x1), middle(y0, y1), middle(z0, z1)];
    center
        .iter()
        .all(|value| value.is_finite())
        .then_some(center)
}

/// Whether the C function `atoi` reads `value` as 0: after white space and a sign, the digits have no digit
/// from 1 to 9.
fn atoi_is_zero(value: &str) -> bool {
    let value = value.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
    digits
        .bytes()
        .take_while(u8::is_ascii_digit)
        .all(|digit| digit == b'0')
}

/// The LODs of a model that a shape reads, as indices.
#[derive(Default)]
struct Needed {
    visual: Option<usize>,
    geometry: Option<usize>,
    memory: Option<usize>,
    roadway: Option<usize>,
    land_contact: bool,
}

impl Needed {
    /// The LODs of a model with these resolutions; of several LODs of one kind the first counts.
    fn of(resolutions: impl Iterator<Item = f32>) -> Self {
        let mut needed = Self::default();
        let mut lowest: Option<f32> = None;
        for (index, resolution) in resolutions.enumerate() {
            if resolution.is_finite()
                && resolution < VISUAL_RESOLUTIONS
                && lowest.is_none_or(|lowest| resolution.total_cmp(&lowest).is_lt())
            {
                lowest = Some(resolution);
                needed.visual = Some(index);
            }
            match lod_name(resolution) {
                Some("Geometry") => needed.geometry = needed.geometry.or(Some(index)),
                Some("Memory") => needed.memory = needed.memory.or(Some(index)),
                Some("Roadway") => needed.roadway = needed.roadway.or(Some(index)),
                Some("Land Contact") => needed.land_contact = true,
                _ => {}
            }
        }
        needed
    }

    /// The LODs whose mesh the shape needs.
    fn meshes(&self) -> impl Iterator<Item = usize> {
        [self.visual, self.geometry, self.memory, self.roadway]
            .into_iter()
            .flatten()
    }
}

/// The hide of a shape for the hide animation `hide`, with finite numbers only.
pub(crate) fn shape_hide(model: &Odol, hide: &crate::odol::OdolHide) -> ShapeHide {
    let finite = |value: f32| if value.is_finite() { value } else { 0.0 };
    let source = model.animations.get(hide.animation);
    // A limit that is not finite hides nothing, and so does a hide without an animation.
    let limits = hide.min_value.is_finite() && hide.max_value.is_finite() && source.is_some();
    let hide_value = match hide.hide_value {
        value if !limits || value.is_nan() => f32::MAX,
        value => value.clamp(f32::MIN, f32::MAX),
    };
    ShapeHide {
        name: source
            .map(|animation| animation.name.clone())
            .unwrap_or_default(),
        source: source
            .map(|animation| animation.source.clone())
            .unwrap_or_default(),
        source_address: hide.source_address,
        min_phase: finite(hide.min_phase),
        max_phase: finite(hide.max_phase),
        min_value: finite(hide.min_value),
        max_value: finite(hide.max_value),
        hide_value,
    }
}

/// The error of a model whose hides own more than [`MAX_HIDE_OWNERSHIP`] entries.
fn too_many_hides() -> Error {
    error!(
        "the hide animations own more than {MAX_HIDE_OWNERSHIP} entries over the bones, parts and proxies"
    )
}

/// The triangles of the selections of a mesh. A selection without a triangle list has the triangles whose
/// vertices are all in it.
pub(crate) struct Selected<'a> {
    mesh: &'a OdolMesh,
    /// The triangles of each vertex; built when a selection without a triangle list needs it.
    by_vertex: Vec<Vec<usize>>,
    /// What is left of [`MAX_SELECTION_WORK`].
    work: &'a mut usize,
}

impl<'a> Selected<'a> {
    pub(crate) fn new(mesh: &'a OdolMesh, work: &'a mut usize) -> Self {
        Self {
            mesh,
            by_vertex: Vec::new(),
            work,
        }
    }

    /// The triangles of `selection`, ascending.
    pub(crate) fn of(&mut self, selection: &OdolSelection) -> Result<Vec<usize>, Error> {
        if !selection.triangles.is_empty() {
            return Ok(selection
                .triangles
                .iter()
                .filter_map(|triangle| usize::try_from(*triangle).ok())
                .collect());
        }
        let vertices: BTreeSet<u32> = selection.vertices.iter().copied().collect();
        if vertices.is_empty() {
            return Ok(Vec::new());
        }
        self.index_vertices();
        let mut found = BTreeSet::new();
        for vertex in &vertices {
            let of_vertex = usize::try_from(*vertex)
                .ok()
                .and_then(|vertex| self.by_vertex.get(vertex))
                .map_or(&[][..], Vec::as_slice);
            *self.work = self.work.checked_sub(of_vertex.len()).ok_or_else(|| {
                error!(
                    "the selections without a triangle list need more than {MAX_SELECTION_WORK} triangle visits"
                )
            })?;
            found.extend(of_vertex.iter().copied().filter(|triangle| {
                self.mesh
                    .triangles
                    .get(*triangle)
                    .is_some_and(|corners| corners.iter().all(|corner| vertices.contains(corner)))
            }));
        }
        Ok(found.into_iter().collect())
    }

    /// Whether each triangle of the mesh is in a `proxy:` selection. Such a triangle only marks where a
    /// proxy stands: it is not measured and not drawn.
    pub(crate) fn proxy_markers(&mut self) -> Result<Vec<bool>, Error> {
        let mesh = self.mesh;
        let mut markers = vec![false; mesh.triangles.len()];
        for selection in &mesh.selections {
            if proxy_path(&selection.name).is_none() {
                continue;
            }
            for triangle in self.of(selection)? {
                if let Some(marker) = markers.get_mut(triangle) {
                    *marker = true;
                }
            }
        }
        Ok(markers)
    }

    fn index_vertices(&mut self) {
        if !self.by_vertex.is_empty() {
            return;
        }
        self.by_vertex = vec![Vec::new(); self.mesh.positions.len()];
        for (index, corners) in self.mesh.triangles.iter().enumerate() {
            for corner in corners.iter().copied().collect::<BTreeSet<u32>>() {
                if let Some(triangles) = usize::try_from(corner)
                    .ok()
                    .and_then(|corner| self.by_vertex.get_mut(corner))
                {
                    triangles.push(index);
                }
            }
        }
    }
}

/// Which hides own which part of a model. A set of hides is known by its index in `sets`; set 0 is empty.
pub(crate) struct Hides {
    tree: BoneTree,
    /// For each bone rank, the hides that own it, ascending.
    owners: BTreeMap<usize, Vec<usize>>,
    pub(crate) sets: Vec<Vec<usize>>,
    ids: BTreeMap<Vec<usize>, usize>,
    /// The set that a set and the owners of a bone give together.
    unions: BTreeMap<(usize, usize), usize>,
    /// What is left of [`MAX_HIDE_OWNERSHIP`].
    budget: usize,
}

impl Hides {
    pub(crate) fn new(model: &Odol) -> Result<Self, Error> {
        let tree = BoneTree::new(model);
        let mut budget = MAX_HIDE_OWNERSHIP;
        let mut owners: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (index, hide) in model.hides.iter().enumerate() {
            let bones = tree
                .with_children(hide.bones.iter().map(String::as_str), &mut budget)
                .ok_or_else(too_many_hides)?;
            for bone in bones {
                owners.entry(bone).or_default().push(index);
            }
        }
        Ok(Self {
            tree,
            owners,
            sets: vec![Vec::new()],
            ids: BTreeMap::from([(Vec::new(), 0)]),
            unions: BTreeMap::new(),
            budget,
        })
    }

    fn spend(&mut self, entries: usize) -> Result<(), Error> {
        self.budget = self
            .budget
            .checked_sub(entries)
            .ok_or_else(too_many_hides)?;
        Ok(())
    }

    /// The bone of the selection `name`, if hides own it.
    fn owned_bone(&self, name: &str) -> Option<usize> {
        self.tree
            .rank(&name.to_ascii_lowercase())
            .filter(|bone| self.owners.contains_key(bone))
    }

    /// The set of the hides of `set` and the owners of `bone`.
    fn union(&mut self, set: usize, bone: usize) -> Result<usize, Error> {
        if let Some(union) = self.unions.get(&(set, bone)) {
            return Ok(*union);
        }
        let old = self.sets.get(set).map_or(0, Vec::len);
        let new = self.owners.get(&bone).map_or(0, Vec::len);
        // the cost is paid before the memory of the union is taken
        self.spend(old.saturating_add(new).max(1))?;
        let old = self.sets.get(set).map_or(&[][..], Vec::as_slice);
        let new = self.owners.get(&bone).map_or(&[][..], Vec::as_slice);
        let union: Vec<usize> = old
            .iter()
            .chain(new)
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let id = self.intern(union);
        self.unions.insert((set, bone), id);
        Ok(id)
    }

    fn intern(&mut self, set: Vec<usize>) -> usize {
        if let Some(id) = self.ids.get(&set) {
            return *id;
        }
        let id = self.sets.len();
        self.ids.insert(set.clone(), id);
        self.sets.push(set);
        id
    }

    /// The set of hides of each triangle. The cost grows with the entries of the selections, not with
    /// triangles times hides.
    pub(crate) fn groups(&mut self, triangles: &mut Selected<'_>) -> Result<Vec<usize>, Error> {
        let mesh = triangles.mesh;
        let mut groups = vec![0; mesh.triangles.len()];
        for selection in &mesh.selections {
            // a selection that no hide owns, such as most `proxy:` selections, changes no group
            let Some(bone) = self.owned_bone(&selection.name) else {
                continue;
            };
            for triangle in triangles.of(selection)? {
                if let Some(group) = groups.get_mut(triangle) {
                    *group = self.union(*group, bone)?;
                }
            }
        }
        Ok(groups)
    }

    /// The parts of the mesh with the triangle sets `groups`, sorted by their hides. With a `budget`, the parts
    /// have their [`ShapePart::hull`].
    fn parts(
        &self,
        triangles: &mut Selected<'_>,
        groups: &[usize],
        mut budget: Option<&mut Budget>,
    ) -> Result<Vec<ShapePart>, Error> {
        let mesh = triangles.mesh;
        let excluded = triangles.proxy_markers()?;
        let mut boxes: BTreeMap<usize, Bounds> = BTreeMap::new();
        // the vertices of each set of hides, for the hulls; `seen` has the last set that each vertex is in, so
        // a vertex is in a list only once unless the sets of its triangles alternate
        let mut vertices: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
        let mut seen = vec![usize::MAX; mesh.positions.len()];
        for ((corners, group), excluded) in mesh.triangles.iter().zip(groups).zip(excluded) {
            if excluded {
                continue;
            }
            for corner in corners {
                if let Some(position) = usize::try_from(*corner)
                    .ok()
                    .and_then(|corner| mesh.positions.get(corner))
                {
                    add_point(&mut boxes, *group, *position);
                }
            }
            if budget.is_some() {
                let list = vertices.entry(*group).or_default();
                for corner in corners {
                    let at = usize::try_from(*corner).ok();
                    if let Some(last) = at.and_then(|at| seen.get_mut(at))
                        && *last != *group
                    {
                        *last = *group;
                        list.push(*corner);
                    }
                }
            }
        }
        let mut parts: Vec<(usize, ShapePart)> = boxes
            .into_iter()
            .map(|(group, bounds)| {
                let part = ShapePart {
                    hides: self.sets.get(group).cloned().unwrap_or_default(),
                    bounds,
                    hull: Vec::new(),
                };
                (group, part)
            })
            .collect();
        parts.sort_by(|(_, a), (_, b)| a.hides.cmp(&b.hides));
        // in the order of the parts, so the limit cuts the same parts each time
        for (group, part) in &mut parts {
            if let (Some(budget), Some(vertices)) = (budget.as_deref_mut(), vertices.remove(group))
            {
                part.hull = hull(vertices, budget, |vertex| {
                    mesh.positions.get(vertex).copied()
                });
            }
        }
        Ok(parts.into_iter().map(|(_, part)| part).collect())
    }

    /// The proxies of the mesh with the hides that own their selection.
    pub(crate) fn proxies(
        &mut self,
        triangles: &mut Selected<'_>,
        groups: &[usize],
    ) -> Result<Vec<ShapeProxy>, Error> {
        let mesh = triangles.mesh;
        // many proxies can name one selection, so the hides of a selection are found once
        let mut found: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        let mut proxies = Vec::with_capacity(mesh.proxies.len());
        for proxy in &mesh.proxies {
            let hides = if let Some(hides) = found.get(&proxy.selection) {
                hides.clone()
            } else {
                let hides = self.selection_hides(triangles, groups, proxy.selection)?;
                found.insert(proxy.selection, hides.clone());
                hides
            };
            self.spend(hides.len())?;
            proxies.push(ShapeProxy {
                model: proxy.model.clone(),
                transform: Some(proxy.transform),
                hides,
            });
        }
        Ok(proxies)
    }

    /// The hides that own the selection `index` or one of its triangles.
    fn selection_hides(
        &mut self,
        triangles: &mut Selected<'_>,
        groups: &[usize],
        index: u32,
    ) -> Result<Vec<usize>, Error> {
        let mesh = triangles.mesh;
        let Some(selection) = usize::try_from(index)
            .ok()
            .and_then(|index| mesh.selections.get(index))
        else {
            return Ok(Vec::new());
        };
        let sets: BTreeSet<usize> = triangles
            .of(selection)?
            .into_iter()
            .filter_map(|triangle| groups.get(triangle).copied())
            .collect();
        let mut hides = BTreeSet::new();
        for set in sets {
            let set = self.sets.get(set).map_or(&[][..], Vec::as_slice);
            let cost = set.len();
            hides.extend(set.iter().copied());
            self.spend(cost)?;
        }
        if let Some(bone) = self.owned_bone(&selection.name) {
            let owners = self.owners.get(&bone).map_or(&[][..], Vec::as_slice);
            let cost = owners.len();
            hides.extend(owners.iter().copied());
            self.spend(cost)?;
        }
        Ok(hides.into_iter().collect())
    }
}

/// The budget of the hulls of one model.
fn hull_budget() -> Budget {
    Budget {
        points: MAX_HULL_POINTS,
        work: MAX_HULL_WORK,
    }
}

/// The [`ShapePart::hull`] of the vertices `vertices`, whose positions `position` gives; empty past a limit.
fn hull(
    vertices: Vec<u32>,
    budget: &mut Budget,
    position: impl Fn(usize) -> Option<[f32; 3]>,
) -> Vec<[f32; 3]> {
    let points: Vec<[f32; 3]> = vertices
        .into_iter()
        .filter_map(|vertex| position(usize::try_from(vertex).ok()?))
        .filter(|point| point.iter().all(|value| value.is_finite()))
        .collect();
    extreme_points(&points, budget).unwrap_or_default()
}

/// The parts that are there when the hides that `hidden` marks hide their parts. A hide past the end of
/// `hidden` hides nothing.
pub(crate) fn shown_parts<'a>(
    parts: &'a [ShapePart],
    hidden: &'a [bool],
) -> impl Iterator<Item = &'a ShapePart> {
    parts.iter().filter(|part| !is_hidden(&part.hides, hidden))
}

/// The path of a `proxy:` selection, without the prefix.
pub(crate) fn proxy_path(selection: &str) -> Option<&str> {
    let (prefix, path) = selection.split_at_checked(6)?;
    prefix.eq_ignore_ascii_case("proxy:").then_some(path)
}

/// A proxy path without the number of its instance (`.001`).
pub(crate) fn without_number(path: &str) -> &str {
    match path.rsplit_once('.') {
        Some((model, number)) if number.bytes().all(|byte| byte.is_ascii_digit()) => model,
        _ => path,
    }
}

/// Widens the box of `key` to hold `point`; a point that is not finite is left out.
fn add_point<K: Ord>(boxes: &mut BTreeMap<K, Bounds>, key: K, point: [f32; 3]) {
    if point.iter().all(|value| value.is_finite()) {
        let new = Bounds::new(point, point);
        boxes
            .entry(key)
            .and_modify(|bounds| *bounds = bounds.union(new))
            .or_insert(new);
    }
}

fn position(point: &crate::p3d::Point) -> [f32; 3] {
    point.coords.into()
}

/// Whether each face of `lod` is in the selection `tagg`: the faces that it lists, or, when it lists none,
/// the faces whose points are all in it. [`None`] for a tagg that is off or has not one byte for each point
/// and each face. The work is then not more than its data.
pub(crate) fn mlod_selection_faces(lod: &LOD, tagg: &Tagg) -> Option<Vec<bool>> {
    let size = lod.points.len().saturating_add(lod.faces.len());
    if tagg.active == 0 || tagg.data.len() != size {
        return None;
    }
    let (points, faces) = tagg.data.split_at_checked(lod.points.len())?;
    let listed = faces.iter().any(|weight| *weight != 0);
    Some(
        lod.faces
            .iter()
            .zip(faces)
            .map(|(face, weight)| {
                if listed {
                    *weight != 0
                } else {
                    face.vertices.iter().all(|vertex| {
                        usize::try_from(vertex.point_index)
                            .ok()
                            .and_then(|index| points.get(index))
                            .is_some_and(|weight| *weight != 0)
                    })
                }
            })
            .collect(),
    )
}

/// Whether each face of `lod` is in a `proxy:` selection: it is not measured and not drawn.
pub(crate) fn mlod_proxy_markers(lod: &LOD) -> Vec<bool> {
    let mut markers = vec![false; lod.faces.len()];
    for tagg in &lod.taggs {
        if proxy_path(&tagg.name).is_none() {
            continue;
        }
        let Some(faces) = mlod_selection_faces(lod, tagg) else {
            continue;
        };
        for (marker, face) in markers.iter_mut().zip(faces) {
            *marker |= face;
        }
    }
    markers
}

/// The part of an MLOD LOD: the points of the faces that no `proxy:` selection has. MLOD has no hide
/// animations, so there is at most one part.
fn mlod_parts(lod: &LOD, budget: Option<&mut Budget>) -> Vec<ShapePart> {
    let excluded = mlod_proxy_markers(lod);
    let mut boxes = BTreeMap::new();
    let mut vertices = Vec::new();
    let mut seen = vec![false; lod.points.len()];
    for (face, excluded) in lod.faces.iter().zip(excluded) {
        if excluded {
            continue;
        }
        for vertex in &face.vertices {
            if let Some(point) = usize::try_from(vertex.point_index)
                .ok()
                .and_then(|index| lod.points.get(index))
            {
                add_point(&mut boxes, (), position(point));
                if budget.is_some()
                    && let Some(seen) = usize::try_from(vertex.point_index)
                        .ok()
                        .and_then(|at| seen.get_mut(at))
                    && !std::mem::replace(seen, true)
                {
                    vertices.push(vertex.point_index);
                }
            }
        }
    }
    let hull = budget.map_or_else(Vec::new, |budget| {
        hull(vertices, budget, |at| lod.points.get(at).map(position))
    });
    boxes
        .into_values()
        .map(|bounds| ShapePart {
            hides: Vec::new(),
            bounds,
            hull: hull.clone(),
        })
        .collect()
}

/// The heights of `points`, rounded to centimetres: the lowest [`MAX_ROADWAY_HEIGHTS`], ascending.
fn heights(points: impl Iterator<Item = [f32; 3]>) -> Vec<f32> {
    let mut heights: Vec<f32> = Vec::new();
    for point in points {
        if !point.iter().all(|value| value.is_finite()) {
            continue;
        }
        let [_, y, _] = point;
        // adding 0 makes -0 to 0
        let height = (y * 100.0).round() / 100.0 + 0.0;
        if !height.is_finite() {
            continue;
        }
        if let Err(at) = heights.binary_search_by(|other| other.total_cmp(&height))
            && at < MAX_ROADWAY_HEIGHTS
        {
            heights.insert(at, height);
            heights.truncate(MAX_ROADWAY_HEIGHTS);
        }
    }
    heights
}

/// Whether `point` is a position that counts.
fn is_position(point: &[f32; 3]) -> bool {
    point.iter().all(|value| value.is_finite())
}

/// The memory points of (selection name, positions) pairs: the name in lower case and the list sorted by name.
///
/// A point that is not finite and a selection without a point are left out. When the selections have more
/// than [`MAX_MEMORY_POINTS`] points together, each selection keeps only its first point, and the points that were
/// read before are dropped at once. Thus a file with many full selections costs at most the limit and one point for
/// each selection, not a copy of all points of the file.
fn sorted_point_lists<'a, I>(
    selections: impl Iterator<Item = (&'a str, I)>,
) -> Vec<(String, Vec<[f32; 3]>)>
where
    I: Iterator<Item = [f32; 3]>,
{
    let mut lists: Vec<(String, Vec<[f32; 3]>)> = Vec::new();
    let mut total = 0;
    let mut full = false;
    for (name, points) in selections {
        let name = name.to_ascii_lowercase();
        if full {
            // only the first point of each later selection, and no list for a selection without one
            if let Some(point) = points.into_iter().find(is_position) {
                lists.push((name, vec![point]));
            }
            continue;
        }
        let mut kept: Vec<[f32; 3]> = Vec::new();
        let mut first: Option<[f32; 3]> = None;
        for point in points {
            if !is_position(&point) {
                continue;
            }
            first.get_or_insert(point);
            if total + kept.len() >= MAX_MEMORY_POINTS {
                // one point more is over the limit, so each selection keeps only its first point
                full = true;
                break;
            }
            kept.push(point);
        }
        if full {
            keep_first(&mut lists);
            if let Some(point) = first {
                lists.push((name, vec![point]));
            }
            continue;
        }
        total += kept.len();
        if !kept.is_empty() {
            lists.push((name, kept));
        }
    }
    lists.sort_by(|a, b| a.0.cmp(&b.0));
    lists
}

/// Drops all points of each list except its first, and the memory of the dropped ones.
fn keep_first(lists: &mut [(String, Vec<[f32; 3]>)]) {
    for (_, points) in lists.iter_mut() {
        if let Some(&first) = points.first() {
            *points = vec![first];
        }
    }
}

/// One value for each property name of the LODs, given as (resolution, properties); see
/// [`ModelShape::properties`]. `fallback` fills in what no LOD gives.
fn properties<const N: usize>(
    lods: impl Iterator<Item = (f32, Vec<(String, String)>)>,
    fallback: [(&str, &str); N],
) -> Vec<(String, String)> {
    let mut lods: Vec<_> = lods.collect();
    lods.sort_by_key(|(resolution, _)| !at_least(*resolution, RESOLUTION_GEOMETRY));
    let fallback = fallback
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .filter(|(_, value)| !value.is_empty());
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    for (name, value) in lods
        .into_iter()
        .flat_map(|(_, properties)| properties)
        .chain(fallback)
    {
        let kept = values.entry(name.to_ascii_lowercase()).or_default();
        if kept.is_empty() {
            *kept = value;
        }
    }
    values.into_iter().collect()
}
