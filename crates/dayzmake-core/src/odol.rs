//! Reading binarized ODOL models of versions 53 to 56. Every `.p3d` in the DayZ game files is version 56; DayZ
//! mods also ship the older versions.
//!
//! [`Odol::read`](crate::odol::Odol::read) reads what a listing needs: the model-level properties, the bounding and
//! visual boxes, the bounding centre, the bones of the skeleton, the animation
//! classes with their hide animations and, per LOD, the vertex and face counts, textures, materials, proxies, named selections and
//! properties. [`Odol::read_with`] also decodes the meshes the caller asks for:
//! positions, normals, UV set 0, triangles, sections, proxies with their transform and the vertices and
//! triangles of the named selections. Every count and size in the file is checked against the bytes left and against a limit
//! before it is used, and a LOD that fails to parse is reported with its index and file offset.
//!
//! [`Odol::hidden_selections`](crate::odol::Odol::hidden_selections) tells which parts the hide animations
//! hide for the values of their sources.
//!
//! A mesh that fails to decode does not fail the model: that LOD keeps its listing, its `mesh` is
//! [`None`] and its `mesh_error` says why.
//!
//! The reader seeks a lot and reads small values, so it reads the header part through its own buffer and the bytes
//! of each LOD into memory in one piece (at most 256 MiB per LOD), then parses them from there. Pass a
//! [`std::fs::File`] directly; a [`std::io::BufReader`] around it is not needed.
//!
//! The layout of version 56 is in `docs/superpowers/specs/2026-11-16-odol-v56-layout.md`, the differences of
//! versions 53 to 55 are in `docs/superpowers/specs/2026-12-22-odol-v53-v55-layout.md`.
//!
//! # Example
//!
//! Read the listing of a model from a DayZ install, with the mesh of every LOD. The example does not run: it
//! needs a game file.
//!
//! ```no_run
//! use std::fs::File;
//!
//! use dayzmake_core::odol::{MeshLods, Odol, ReadOptions};
//!
//! let mut file = File::open("P:/DZ/data/civilian/offroad/offroad.p3d")?;
//! let options = ReadOptions::new().meshes(MeshLods::All);
//! let model = Odol::read_with(&mut file, &options)?;
//!
//! println!("{} LODs, {} bones", model.lods.len(), model.bone_count);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufReader, Cursor, Error, ErrorKind, Read, Seek, SeekFrom};

use byteorder::{LittleEndian, ReadBytesExt};

use crate::error::ErrorExt;
use crate::rvmat::UvTransform;

/// The oldest ODOL version this reader understands.
const OLDEST_VERSION: u32 = 53;
/// The newest ODOL version this reader understands. The note of `inspect` in the CLI names both versions as text.
const NEWEST_VERSION: u32 = 56;
/// Longest string accepted.
const MAX_STRING: usize = 64 * 1024;
/// Most LODs, proxies, textures, materials, sections, selections, properties and similar lists.
const MAX_ITEMS: u32 = 1 << 16;
/// The number of stages (and transforms) of a material that are kept. A material of the game files has
/// at most 16.
const MAX_STAGES: usize = 32;
/// Largest decompressed array.
const MAX_ARRAY_BYTES: usize = 64 * 1024 * 1024;
/// Arrays of at least this many bytes are LZO compressed.
const COMPRESSION_THRESHOLD: usize = 1024;
/// Most bytes all arrays of one file may decompress to together. LZO shrinks 255:1, so without a total a file of
/// a megabyte could ask for terabytes.
const MAX_TOTAL_ARRAY_BYTES: u64 = 256 * 1024 * 1024;
/// Most bytes of one LOD that are read into memory.
const MAX_LOD_BYTES: u64 = 256 * 1024 * 1024;
/// Most vertices of one LOD.
const MAX_VERTICES: u32 = 4_000_000;
/// Most triangles of one LOD.
const MAX_TRIANGLES: u32 = 8_000_000;
/// Most triangle entries of all selections of all LODs of a file together, counted before duplicates are
/// removed. Many LODs with many selections can list the same faces, so only a limit for the whole file bounds
/// the memory: this many entries are 32 MiB. The largest model of the game has about 230,000.
const MAX_SELECTION_TRIANGLES: usize = 1 << 23;
/// How much two resolutions may differ and still name the same LOD, relative to the larger one.
const RESOLUTION_TOLERANCE: f32 = 1.0e-6;
/// Resolution of the Geometry LOD: the small LOD that the game uses for collision.
///
/// The game files store this value a little below 10¹³. Compare resolutions with a relative
/// tolerance, never with `==`.
pub const RESOLUTION_GEOMETRY: f32 = 1.0e13;
/// Resolution of the memory LOD: the LOD that holds the memory points as named selections.
///
/// The game files store this value a little below 10¹⁵. Compare resolutions with a relative
/// tolerance, never with `==`.
pub const RESOLUTION_MEMORY: f32 = 1.0e15;
/// Resolution of the Roadway LOD: the surface that a vehicle drives on.
///
/// The game files store this value a little below 3·10¹⁵. Compare resolutions with a relative
/// tolerance, never with `==`.
pub const RESOLUTION_ROADWAY: f32 = 3.0e15;
/// One unit of a packed normal.
const NORMAL_UNIT: f32 = 1.0 / 511.0;

/// The sizes of the model info that depend on the ODOL version; everything else is the same in all of them.
struct Layout {
    /// Number of `f32` values after the five flags that follow the inverse inertia.
    floats: u64,
    /// Number of LOD indices of the special LODs.
    special_lods: u64,
    /// Number of flag bytes after the model strings.
    end_flags: u64,
}

impl Layout {
    fn of(version: u32) -> Self {
        Self {
            floats: if version >= 56 { 8 } else { 7 },
            special_lods: if version >= 54 { 13 } else { 12 },
            end_flags: u64::from(version >= 55),
        }
    }
}

/// A binarized model: the model-level facts and the LODs.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Odol {
    /// Format version of the file (53 to 56).
    pub version: u32,
    /// The model's `class` property (for example `house`); empty if none.
    pub property_class: String,
    /// The model's `damage` property (for example `tent`); empty if none.
    pub property_damage: String,
    /// Skeleton name, empty if the model has none.
    pub skeleton_name: String,
    /// Number of bones in the skeleton.
    pub bone_count: u32,
    /// Mass of the model.
    pub mass: f32,
    /// Bounding box minimum, model space.
    pub bbox_min: [f32; 3],
    /// Bounding box maximum, model space.
    pub bbox_max: [f32; 3],
    /// Visual bounding box minimum, model space.
    pub visual_min: [f32; 3],
    /// Visual bounding box maximum, model space.
    pub visual_max: [f32; 3],
    /// The bounding centre: a vertex of the model plus this value gives the coordinates of the author.
    pub bounding_center: [f32; 3],
    /// Whether the binarizer moved the model to its bounding centre (`autocenter`).
    pub auto_center: bool,
    /// The bones of the skeleton, in file order and with the names of the file.
    pub bones: Vec<OdolBone>,
    /// Animation classes, in file order.
    pub animations: Vec<OdolAnimation>,
    /// The hide animations, in the order of their animation classes.
    pub hides: Vec<OdolHide>,
    /// The LODs, in file order.
    pub lods: Vec<OdolLod>,
}

/// An animation class of the model (a `model.cfg` animation, baked into the model).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct OdolAnimation {
    /// Animation type: 0 rotation, 1 to 3 rotationX/Y/Z, 4 translation, 5 to 7 translationX/Y/Z, 8 direct,
    /// 9 hide.
    pub kind: u32,
    /// Class name (for example `Door1`).
    pub name: String,
    /// Animation source (for example `door1`).
    pub source: String,
}

/// A bone of the skeleton of a model.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct OdolBone {
    /// Name of the bone.
    pub name: String,
    /// Name of the parent bone, empty for a bone without parent.
    pub parent: String,
}

/// An animation of type 9 (hide): the bones that it hides, and when.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct OdolHide {
    /// Index of the animation class in [`Odol::animations`].
    pub animation: usize,
    /// The names of the bones of the animation over all LODs, lower-case, sorted and without duplicates.
    /// The child bones are not in this list.
    pub bones: Vec<String>,
    /// `minPhase` of the class. It does not decide when the bones are hidden.
    pub min_phase: f32,
    /// `maxPhase` of the class. It does not decide when the bones are hidden.
    pub max_phase: f32,
    /// Source value at which the animation starts.
    pub min_value: f32,
    /// Source value at which the animation ends.
    pub max_value: f32,
    /// What happens to a source value outside the limits: 0 clamp, 1 loop, 2 mirror.
    pub source_address: u32,
    /// The bones are hidden from this part (0 to 1) of the way from `min_value` to `max_value`.
    pub hide_value: f32,
}

impl OdolHide {
    /// Whether the bones are hidden when the source has the value `value`.
    fn hides_at(&self, value: f32) -> bool {
        hides_at(
            value,
            (self.min_value, self.max_value),
            self.source_address,
            self.hide_value,
        )
    }
}

/// Whether a hide animation hides its bones when its source has the value `value`; see
/// [`Odol::hidden_selections`] for the rule.
pub(crate) fn hides_at(
    value: f32,
    (min_value, max_value): (f32, f32),
    source_address: u32,
    hide_value: f32,
) -> bool {
    let (value, min, max) = (f64::from(value), f64::from(min_value), f64::from(max_value));
    if !(value.is_finite() && min.is_finite() && max.is_finite()) {
        return false;
    }
    // with reversed or equal limits the game keeps the phase at 0
    let phase = if max > min {
        // the source address says what happens outside the limits, not on them
        let value = if value >= min && value <= max {
            value
        } else {
            let range = max - min;
            match source_address {
                1 => min + (value - min).rem_euclid(range),
                2 => {
                    let way = (value - min).rem_euclid(2.0 * range);
                    min + way.min(2.0 * range - way)
                }
                _ => value.clamp(min, max),
            }
        };
        (value - min) / (max - min)
    } else {
        0.0
    };
    phase >= f64::from(hide_value)
}

/// The bones of a model as a graph, for the hide animations. A bone is known by the rank of its lower-case
/// name, so the walk over the graph compares no names.
pub(crate) struct BoneTree {
    /// The names of the bones, their parents and the bones of the hides; lower-case, sorted, no duplicates.
    names: Vec<String>,
    /// The ranks of the child bones of each bone, sorted, no duplicates.
    children: Vec<Vec<usize>>,
}

impl BoneTree {
    pub(crate) fn new(model: &Odol) -> Self {
        let mut names: Vec<String> = model
            .bones
            .iter()
            .flat_map(|bone| [&bone.name, &bone.parent])
            .chain(model.hides.iter().flat_map(|hide| &hide.bones))
            .map(|name| name.to_ascii_lowercase())
            .collect();
        names.sort_unstable();
        names.dedup();
        let mut tree = Self {
            children: vec![Vec::new(); names.len()],
            names,
        };
        for bone in model.bones.iter().filter(|bone| !bone.parent.is_empty()) {
            let parent = tree.rank(&bone.parent.to_ascii_lowercase());
            let child = tree.rank(&bone.name.to_ascii_lowercase());
            if let (Some(parent), Some(child)) = (parent, child)
                && let Some(children) = tree.children.get_mut(parent)
            {
                children.push(child);
            }
        }
        for children in &mut tree.children {
            children.sort_unstable();
            children.dedup();
        }
        tree
    }

    /// The rank of the bone with the lower-case name `name`.
    pub(crate) fn rank(&self, name: &str) -> Option<usize> {
        self.names
            .binary_search_by(|other| other.as_str().cmp(name))
            .ok()
    }

    /// The bones `bones` (lower-case names) and all their child bones, as ranks. Each step of the walk
    /// takes 1 from `budget`; [`None`] if it does not suffice.
    pub(crate) fn with_children<'a>(
        &self,
        bones: impl Iterator<Item = &'a str>,
        budget: &mut usize,
    ) -> Option<BTreeSet<usize>> {
        let mut found = BTreeSet::new();
        let mut open: Vec<usize> = bones.filter_map(|name| self.rank(name)).collect();
        // A bone is expanded only when it enters the set, so a cycle of parents ends.
        while let Some(rank) = open.pop() {
            *budget = budget.checked_sub(1)?;
            if found.insert(rank)
                && let Some(children) = self.children.get(rank)
            {
                open.extend(children);
            }
        }
        Some(found)
    }
}

/// A LOD of a binarized model.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct OdolLod {
    /// LOD resolution; special LODs (geometry, memory, ...) have large well known values.
    pub resolution: f32,
    /// Number of vertices.
    pub vertex_count: u32,
    /// Number of faces.
    pub face_count: u32,
    /// Texture paths used by faces.
    pub textures: Vec<String>,
    /// Materials with the texture paths of their stages.
    pub materials: Vec<OdolMaterial>,
    /// Proxy model paths.
    pub proxies: Vec<String>,
    /// Named selection names.
    pub selections: Vec<String>,
    /// LOD properties as (name, value) pairs.
    pub properties: Vec<(String, String)>,
    /// The decoded mesh, if the `meshes` of the [`ReadOptions`] asked for it and it decodes.
    pub mesh: Option<OdolMesh>,
    /// Why the mesh does not decode, if it was asked for and failed; [`None`] if it was not asked for
    /// or it decodes. The listing is complete in this case.
    pub mesh_error: Option<String>,
}

/// A material of a LOD.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct OdolMaterial {
    /// Material path (`.rvmat`), empty for built-in materials.
    pub name: String,
    /// Texture paths of the stages, empty entries left out.
    pub textures: Vec<String>,
    /// The id of the pixel shader, for example 102 (`Super`) or 103 (`Multi`).
    pub pixel_shader: u32,
    /// The first 32 stages by position (the `StageN` of the `.rvmat`), with the empty ones.
    pub stages: Vec<OdolStage>,
}

/// A stage of an embedded material.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct OdolStage {
    /// The texture of the stage: a path or a procedural texture; empty if the stage has none.
    pub texture: String,
    /// The UV source: 1 is UV set 0 (`tex`), 5 is UV set 1 (`tex1`); 0 is none.
    pub uv_source: u32,
    /// The UV transform of the stage.
    pub transform: UvTransform,
}

/// Which LOD meshes a reader decodes.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub enum MeshLods {
    /// No mesh: the reader stops after the LOD listing.
    #[default]
    None,
    /// The mesh of every LOD.
    All,
    /// The meshes of the LODs whose resolution is one of these values.
    Resolutions(Vec<f32>),
}

/// The options of [`Odol::read_with`].
///
/// The default reads the listing and no mesh.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct ReadOptions {
    /// Which LOD meshes to decode.
    pub meshes: MeshLods,
}

impl ReadOptions {
    /// The default options: the listing, no mesh.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// These options with `meshes` set.
    #[must_use]
    pub fn meshes(mut self, meshes: MeshLods) -> Self {
        self.meshes = meshes;
        self
    }
}

/// The decoded mesh of a LOD.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct OdolMesh {
    /// Vertices, in file order, in model space.
    pub positions: Vec<[f32; 3]>,
    /// The normal of each vertex; empty if the LOD has none.
    pub normals: Vec<[f32; 3]>,
    /// The UV coordinate of each vertex in UV set 0; empty if the LOD has none.
    pub uvs: Vec<[f32; 2]>,
    /// The UV coordinate of each vertex in UV set 1; empty if the LOD has only one set.
    pub second_uvs: Vec<[f32; 2]>,
    /// The faces as triangles: a quad `a b c d` is the triangles `a b c` and `a c d`, in file order.
    pub triangles: Vec<[u32; 3]>,
    /// The sections, in file order; their triangle ranges count triangles after the split.
    pub sections: Vec<OdolSection>,
    /// The proxies, in file order.
    pub proxies: Vec<OdolProxy>,
    /// The named selections, in file order.
    pub selections: Vec<OdolSelection>,
}

/// A section of a LOD: triangles that share a texture and a material.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct OdolSection {
    /// Index of the first triangle in the `triangles` of the [`OdolMesh`].
    pub first_triangle: u32,
    /// Number of triangles of the section.
    pub triangle_count: u32,
    /// Index into the `textures` of the [`OdolLod`]; [`None`] if the section names no texture.
    pub texture: Option<u32>,
    /// Index into the `materials` of the [`OdolLod`]; [`None`] for an embedded material.
    pub material: Option<u32>,
}

/// A proxy of a LOD: another model that the game places here.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct OdolProxy {
    /// Path of the proxy model.
    pub model: String,
    /// The rows of the 3×4 matrix that places the proxy, in model space: `transform * (x, y, z, 1)` is the place
    /// of the point `(x, y, z)` of the proxy. The first three columns are the local x, y and z axis of the proxy,
    /// the last column is its position.
    pub transform: [[f32; 4]; 3],
    /// Index of the named selection that the proxy belongs to; [`u32::MAX`] if it has none.
    pub selection: u32,
}

/// A named selection of a LOD.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct OdolSelection {
    /// Name of the selection, as the file stores it.
    pub name: String,
    /// The vertices of the selection, as indices into the `positions` of the [`OdolMesh`], in file order. The
    /// list is empty for many selections that have faces.
    pub vertices: Vec<u32>,
    /// The triangles of the faces of the selection, as indices into the `triangles` of the [`OdolMesh`],
    /// ascending and without duplicates; a quad face gives both its triangles. A face index past the faces of
    /// the LOD does not count. The list is empty for some selections that have vertices.
    pub triangles: Vec<u32>,
}

impl OdolLod {
    /// Human readable name of this LOD (for example "Geometry", or its resolution), as for MLOD LODs.
    #[must_use]
    pub fn name(&self) -> String {
        crate::p3d::resolution_name(self.resolution)
    }
}

/// A [`BufReader`] whose relative seeks keep the buffer (the plain one drops it on every `Current` seek, and
/// each skip would then cost a refill).
struct Buffered<R: Read + Seek>(BufReader<R>);

impl<R: Read + Seek> Read for Buffered<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

impl<R: Read + Seek> Seek for Buffered<R> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        if let SeekFrom::Current(n) = pos {
            self.0.seek_relative(n)?;
            return self.0.stream_position();
        }
        self.0.seek(pos)
    }

    fn stream_position(&mut self) -> std::io::Result<u64> {
        self.0.stream_position()
    }
}

/// What is left of `budget` after `total` more decompressed bytes; `limit` is the whole budget, named in the error.
fn spend(budget: u64, total: u64, limit: u64) -> Result<u64, Error> {
    budget
        .checked_sub(total)
        .ok_or_else(|| error!("the arrays of the file decompress to more than {limit} bytes"))
}

/// A reader that knows how many bytes are left.
struct Rd<'a, R: Read + Seek> {
    r: &'a mut R,
    len: u64,
    /// Decompressed bytes still allowed for this file.
    budget: u64,
    /// The whole budget of the file, named in the error.
    limit: u64,
    /// Selection triangle entries still allowed for this file.
    selection_left: usize,
}

impl<R: Read + Seek> Rd<'_, R> {
    fn pos(&mut self) -> Result<u64, Error> {
        self.r.stream_position()
    }

    fn left(&mut self) -> Result<u64, Error> {
        let pos = self.pos()?;
        Ok(self.len.saturating_sub(pos))
    }

    fn need(&mut self, n: u64) -> Result<(), Error> {
        if n > self.left()? {
            return Err(error!("{n} bytes wanted, the file ends sooner"));
        }
        Ok(())
    }

    fn skip(&mut self, n: u64) -> Result<(), Error> {
        self.need(n)?;
        let n = i64::try_from(n).map_err(|_| error!("skip too long"))?;
        self.r.seek(SeekFrom::Current(n))?;
        Ok(())
    }

    fn u8(&mut self) -> Result<u8, Error> {
        self.r.read_u8()
    }

    fn u16(&mut self) -> Result<u16, Error> {
        self.r.read_u16::<LittleEndian>()
    }

    fn i16(&mut self) -> Result<i16, Error> {
        self.r.read_i16::<LittleEndian>()
    }

    fn i32(&mut self) -> Result<i32, Error> {
        self.r.read_i32::<LittleEndian>()
    }

    fn u32(&mut self) -> Result<u32, Error> {
        self.r.read_u32::<LittleEndian>()
    }

    fn f32(&mut self) -> Result<f32, Error> {
        self.r.read_f32::<LittleEndian>()
    }

    fn vec3(&mut self) -> Result<[f32; 3], Error> {
        Ok([self.f32()?, self.f32()?, self.f32()?])
    }

    /// A NUL terminated string of at most [`MAX_STRING`] bytes.
    fn cstr(&mut self) -> Result<String, Error> {
        let mut bytes = Vec::new();
        loop {
            let b = self.u8().map_err(|e| {
                if e.kind() == ErrorKind::UnexpectedEof {
                    error!("a string without end: the file ends inside it")
                } else {
                    e
                }
            })?;
            if b == 0 {
                break;
            }
            if bytes.len() >= MAX_STRING {
                return Err(error!("a string without end within {MAX_STRING} bytes"));
            }
            bytes.push(b);
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// A count of elements that take at least `min_size` bytes each, checked against the bytes left and `max`.
    fn count(&mut self, what: &str, max: u32, min_size: u64) -> Result<usize, Error> {
        let n = self.u32()?;
        if n > max {
            return Err(error!("too many {what}: {n}"));
        }
        let bytes = u64::from(n)
            .checked_mul(min_size)
            .ok_or_else(|| error!("too many {what}: {n}"))?;
        if bytes > self.left()? {
            return Err(error!("{n} {what} don't fit into the rest of the file"));
        }
        usize::try_from(n).map_err(|_| error!("too many {what}: {n}"))
    }

    /// The bytes of an array of `count` elements of `size` bytes: raw below the compression threshold,
    /// an LZO stream (without a stored length; the reader stops after its end marker) from it.
    fn array(&mut self, count: usize, size: usize) -> Result<Vec<u8>, Error> {
        let total = count
            .checked_mul(size)
            .filter(|t| *t <= MAX_ARRAY_BYTES)
            .ok_or_else(|| error!("array of {count} elements is too large"))?;
        self.budget = spend(self.budget, total as u64, self.limit)?;
        if total < COMPRESSION_THRESHOLD {
            self.need(total as u64)?;
            let mut buf = vec![0; total];
            self.r.read_exact(&mut buf)?;
            return Ok(buf);
        }
        let out = lzokay_native::decompress_bounded(&mut *self.r, total)
            .map_err(|e| error!("LZO stream of {total} bytes: {e}"))?;
        if out.len() != total {
            return Err(error!(
                "LZO stream gave {} bytes, {total} declared",
                out.len()
            ));
        }
        Ok(out)
    }

    /// Skips `n` items of `size` bytes each.
    fn skip_items(&mut self, n: usize, size: u64, what: &str) -> Result<(), Error> {
        let bytes = u64::try_from(n)
            .ok()
            .and_then(|n| n.checked_mul(size))
            .ok_or_else(|| error!("too many {what}: {n}"))?;
        self.skip(bytes)
    }

    /// A counted array whose contents are not needed.
    fn skip_array(&mut self, size: usize) -> Result<(), Error> {
        let count = usize::try_from(self.u32()?).map_err(|_| error!("count too large"))?;
        self.array(count, size).map(drop)
    }

    /// A count of the elements of an array that may be stored compressed. Only `max` is checked: the
    /// bytes of a compressed array are fewer than its count times the element size.
    fn array_count(&mut self, what: &str, max: u32) -> Result<usize, Error> {
        let n = self.u32()?;
        if n > max {
            return Err(error!("too many {what}: {n}"));
        }
        usize::try_from(n).map_err(|_| error!("too many {what}: {n}"))
    }
}

/// A condensed array whose values are not needed: a count, a "filled" flag, and then one element for
/// all of them or the array itself.
fn skip_condensed<R: Read + Seek>(rd: &mut Rd<'_, R>, size: usize) -> Result<(), Error> {
    let count = rd.array_count("condensed values", MAX_VERTICES)?;
    if rd.u8()? != 0 {
        rd.skip(u64::try_from(size).map_err(|_| error!("too many bytes"))?)?;
    } else {
        rd.array(count, size)?;
    }
    Ok(())
}

/// Whether two LOD resolutions name the same LOD. The files store 10¹³ as 9.99…·10¹², so they are
/// compared with a relative tolerance and never with `==`. An infinite or missing number names no LOD.
pub(crate) fn same_resolution(a: f32, b: f32) -> bool {
    if !(a.is_finite() && b.is_finite()) {
        return false;
    }
    let scale = a.abs().max(b.abs());
    (a - b).abs() <= scale * RESOLUTION_TOLERANCE
}

/// Whether `resolution` is `lowest` or more. The files store 10¹³ as 9.99…·10¹², so a value a little below
/// `lowest` counts too.
pub(crate) fn at_least(resolution: f32, lowest: f32) -> bool {
    resolution >= lowest || same_resolution(resolution, lowest)
}

impl Odol {
    /// Whether [`Odol::read`] and [`Odol::read_with`] read ODOL files of this version: 53 to 56.
    #[must_use]
    pub fn supports(version: u32) -> bool {
        (OLDEST_VERSION..=NEWEST_VERSION).contains(&version)
    }

    /// Reads a model, with the listing only.
    ///
    /// # Errors
    /// Fails for a file that is not ODOL, for a version other than 53 to 56, for truncated or corrupt data
    /// and for sizes above the reader's limits. An error in a LOD names the LOD and its file offset.
    pub fn read<R: Read + Seek>(input: &mut R) -> Result<Odol, Error> {
        Self::read_with_limit(input, MAX_TOTAL_ARRAY_BYTES)
    }

    /// Reads a model with the options given, for example the meshes of some LODs.
    ///
    /// A LOD whose mesh fails to decode keeps its listing: its `mesh` is [`None`] and its `mesh_error`
    /// says why.
    ///
    /// # Errors
    /// The same errors as [`Odol::read`]. A mesh that does not decode is not one of them.
    pub fn read_with<R: Read + Seek>(input: &mut R, options: &ReadOptions) -> Result<Odol, Error> {
        Self::read_with_options_limit(input, options, MAX_TOTAL_ARRAY_BYTES)
    }

    /// [`Odol::read`] with the total of decompressed array bytes limited to `limit` (a test makes it small).
    fn read_with_limit<R: Read + Seek>(input: &mut R, limit: u64) -> Result<Odol, Error> {
        Self::read_with_options_limit(input, &ReadOptions::default(), limit)
    }

    /// [`Odol::read_with`] with the total of decompressed array bytes limited to `limit`.
    fn read_with_options_limit<R: Read + Seek>(
        input: &mut R,
        options: &ReadOptions,
        limit: u64,
    ) -> Result<Odol, Error> {
        let len = input.seek(SeekFrom::End(0))?;
        input.seek(SeekFrom::Start(0))?;
        // the header part is read through a buffer; each LOD is read into memory in one piece
        let mut buffered = Buffered(BufReader::new(input));
        let mut rd = Rd {
            r: &mut buffered,
            len,
            budget: limit,
            limit,
            selection_left: MAX_SELECTION_TRIANGLES,
        };

        let mut magic = [0; 4];
        rd.r.read_exact(&mut magic)?;
        if &magic != b"ODOL" {
            return Err(error!("not an ODOL model"));
        }
        let version = rd.u32()?;
        if !Self::supports(version) {
            return Err(error!(
                "ODOL version {version} is not supported, only {OLDEST_VERSION} to {NEWEST_VERSION}"
            ));
        }
        let lod_count = rd.count("LODs", MAX_ITEMS, 12)?;
        let mut resolutions = Vec::with_capacity(lod_count);
        for _ in 0..lod_count {
            resolutions.push(rd.f32()?);
        }

        let mut model = Odol {
            version,
            property_class: String::new(),
            property_damage: String::new(),
            skeleton_name: String::new(),
            bone_count: 0,
            mass: 0.0,
            bbox_min: [0.0; 3],
            bbox_max: [0.0; 3],
            visual_min: [0.0; 3],
            visual_max: [0.0; 3],
            bounding_center: [0.0; 3],
            auto_center: false,
            bones: Vec::new(),
            animations: Vec::new(),
            hides: Vec::new(),
            lods: Vec::new(),
        };
        model_info(&mut rd, &mut model).prepend_error("ODOL model info:")?;
        if rd.u8()? != 0 {
            animations(&mut rd, &mut model, lod_count).prepend_error("ODOL animations:")?;
        }

        let mut starts = Vec::with_capacity(lod_count);
        for _ in 0..lod_count {
            starts.push(rd.u32()?);
        }
        let mut ends = Vec::with_capacity(lod_count);
        for _ in 0..lod_count {
            ends.push(rd.u32()?);
        }

        // The LOD data is read in one piece each, without read-ahead: back to the plain input.
        let budget = rd.budget;
        let input = buffered.0.into_inner();
        let wanted: Vec<bool> = resolutions
            .iter()
            .map(|resolution| match &options.meshes {
                MeshLods::None => false,
                MeshLods::All => true,
                MeshLods::Resolutions(wanted) => wanted
                    .iter()
                    .any(|value| same_resolution(*resolution, *value)),
            })
            .collect();
        model.lods = read_lods(
            input,
            &LodTable {
                starts: &starts,
                ends: &ends,
                resolutions: &resolutions,
                wanted: &wanted,
            },
            len,
            (budget, limit),
        )?;
        Ok(model)
    }

    /// The names of the bones that the hide animations hide when each animation source has the value
    /// `value(source)`. A child of a hidden bone is hidden too.
    ///
    /// The names are lower-case. A bone hides the named selections with its name. `value` gets the source
    /// name as the file stores it.
    ///
    /// The source address applies to a value outside `min_value..max_value`: 0 (and any unknown number)
    /// clamps, 1 repeats, 2 mirrors at the nearer limit. The bones are hidden when
    /// `(v - min_value) / (max_value - min_value)` is at least `hide_value`. When `max_value` is not larger
    /// than `min_value`, this part is 0 for every source address, so the bones are hidden only when
    /// `hide_value` is 0 or less. A value or a limit that is not finite hides nothing.
    #[must_use]
    pub fn hidden_selections(&self, value: &dyn Fn(&str) -> f32) -> BTreeSet<String> {
        self.hidden_selections_by(&|animation| value(&animation.source))
    }

    /// As [`Odol::hidden_selections`], with a value for each animation in place of each source.
    ///
    /// Two animations can have the same source and different values: the game gives each animation with the source
    /// `user` its own value. See [`crate::measure::controller_key`].
    #[must_use]
    pub fn hidden_selections_by(&self, value: &dyn Fn(&OdolAnimation) -> f32) -> BTreeSet<String> {
        let tree = BoneTree::new(self);
        let bones = self
            .hides
            .iter()
            .filter(|hide| {
                self.animations
                    .get(hide.animation)
                    .is_some_and(|animation| hide.hides_at(value(animation)))
            })
            .flat_map(|hide| hide.bones.iter().map(String::as_str));
        // no budget: the walk visits each bone and each child entry at most once per start
        let mut budget = usize::MAX;
        tree.with_children(bones, &mut budget)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|rank| tree.names.get(rank).cloned())
            .collect()
    }

    /// The memory points of the model: the named selections of the memory LOD, with the position of each
    /// vertex of the selection.
    ///
    /// The names are lower-cased and the list is sorted by name. The points are in model space.
    ///
    /// The list is empty in two cases: the model has no memory LOD, or the mesh of the memory LOD is not
    /// read. The mesh is read only when [`MeshLods`] of the [`ReadOptions`] asks for resolution
    /// [`RESOLUTION_MEMORY`] or for [`MeshLods::All`].
    #[must_use]
    pub fn memory_points(&self) -> Vec<(String, Vec<[f32; 3]>)> {
        let Some(mesh) = self.lod_mesh(RESOLUTION_MEMORY) else {
            return Vec::new();
        };
        let position = |index: &u32| {
            mesh.positions
                .get(usize::try_from(*index).unwrap_or(usize::MAX))
                .copied()
        };
        let mut points: Vec<(String, Vec<[f32; 3]>)> = mesh
            .selections
            .iter()
            .map(|selection| {
                // The reader rejects a selection that names a missing vertex, so nothing is dropped here.
                (
                    selection.name.to_ascii_lowercase(),
                    selection.vertices.iter().filter_map(position).collect(),
                )
            })
            .collect();
        points.sort_by(|a, b| a.0.cmp(&b.0));
        points
    }

    /// The mesh of the Geometry LOD (resolution [`RESOLUTION_GEOMETRY`]), if the model has that LOD and its
    /// mesh is read.
    ///
    /// The mesh is read only when [`MeshLods`] of the [`ReadOptions`] asks for that resolution or for
    /// [`MeshLods::All`].
    #[must_use]
    pub fn geometry(&self) -> Option<&OdolMesh> {
        self.lod_mesh(RESOLUTION_GEOMETRY)
    }

    /// The mesh of the Roadway LOD (resolution [`RESOLUTION_ROADWAY`]), if the model has that LOD and its
    /// mesh is read.
    ///
    /// The mesh is read only when [`MeshLods`] of the [`ReadOptions`] asks for that resolution or for
    /// [`MeshLods::All`].
    #[must_use]
    pub fn roadway(&self) -> Option<&OdolMesh> {
        self.lod_mesh(RESOLUTION_ROADWAY)
    }

    /// The named properties of the geometry-type LODs: those with a resolution of
    /// [`RESOLUTION_GEOMETRY`] or more, in the order of the LODs.
    ///
    /// The first LOD that sets a property gives its value. The list is sorted by name.
    ///
    /// The properties are part of the listing, so no mesh is needed.
    #[must_use]
    pub fn geometry_properties(&self) -> Vec<(String, String)> {
        let mut properties: BTreeMap<&str, &str> = BTreeMap::new();
        for lod in self
            .lods
            .iter()
            .filter(|lod| at_least(lod.resolution, RESOLUTION_GEOMETRY))
        {
            for (name, value) in &lod.properties {
                properties.entry(name.as_str()).or_insert(value.as_str());
            }
        }
        properties
            .into_iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    }

    /// The mesh of the first LOD with the resolution `wanted`, if its mesh is read.
    fn lod_mesh(&self, wanted: f32) -> Option<&OdolMesh> {
        self.lods
            .iter()
            .find(|lod| same_resolution(lod.resolution, wanted))
            .and_then(|lod| lod.mesh.as_ref())
    }
}

/// The offsets, end offsets and resolutions of the LODs, as the header lists them, and which of them
/// need a mesh.
struct LodTable<'a> {
    starts: &'a [u32],
    ends: &'a [u32],
    resolutions: &'a [f32],
    wanted: &'a [bool],
}

/// Reads the LODs of a file of `len` bytes, each from its offset, and returns them in header order.
fn read_lods<R: Read + Seek>(
    input: &mut R,
    table: &LodTable<'_>,
    len: u64,
    (mut budget, limit): (u64, u64),
) -> Result<Vec<OdolLod>, Error> {
    let (starts, ends, resolutions) = (table.starts, table.ends, table.resolutions);
    let wanted = table.wanted;
    let lod_count = starts.len();
    // Parse the LODs in file order and let none reach into the data of the one before it: LODs that
    // share or overlap data would make a small file cost as much work as a big one.
    let mut order: Vec<usize> = (0..lod_count).collect();
    order.sort_by_key(|i| starts.get(*i).copied().unwrap_or(0));
    let mut parsed = Vec::with_capacity(lod_count);
    let mut previous_end = 0;
    let mut total_read = 0u64;
    let mut selection_left = MAX_SELECTION_TRIANGLES;
    for (rank, &index) in order.iter().enumerate() {
        let start = u64::from(starts.get(index).copied().unwrap_or(0));
        let end = u64::from(ends.get(index).copied().unwrap_or(0));
        let context = format!("ODOL LOD {index} at offset {start}:");
        if start >= len {
            return Err(error!("{context}\nstarts past the end of the file"));
        }
        if start < previous_end {
            return Err(error!(
                "{context}\nstarts inside the data of the LOD before it"
            ));
        }
        // The bytes of this LOD go into memory: the parser seeks a lot, and counts are checked against
        // the bytes of this LOD, not those of the whole file.
        // A LOD never reads past the start of the next one (the file end for the last), and the bytes
        // read over all LODs never exceed the file: the cost stays linear whatever the declared ends.
        let next_start = order
            .iter()
            .skip(rank + 1)
            .map(|next| u64::from(starts.get(*next).copied().unwrap_or(0)))
            .find(|next| *next > start)
            .unwrap_or(len);
        let stop = end.min(len).min(next_start);
        let size = stop.saturating_sub(start);
        total_read = total_read.saturating_add(size);
        if total_read > len {
            return Err(error!(
                "{context}\nthe LODs together hold more bytes than the file"
            ));
        }
        if size > MAX_LOD_BYTES {
            return Err(error!(
                "{context}\nthe LOD is {size} bytes, more than the {MAX_LOD_BYTES} accepted"
            ));
        }
        input.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        (&mut *input).take(size).read_to_end(&mut bytes)?;
        let mut cursor = Cursor::new(bytes);
        let mut lod_rd = Rd {
            r: &mut cursor,
            len: size,
            budget,
            limit,
            selection_left,
        };
        let resolution = resolutions.get(index).copied().unwrap_or(0.0);
        let want_mesh = wanted.get(index).copied().unwrap_or(false);
        let lod = read_lod(&mut lod_rd, resolution, want_mesh).prepend_error(&context)?;
        budget = lod_rd.budget;
        selection_left = lod_rd.selection_left;
        previous_end = start
            .checked_add(lod_rd.pos()?)
            .ok_or_else(|| error!("{context}\nthe LOD ends beyond the file"))?;
        parsed.push((index, lod));
    }
    parsed.sort_by_key(|(index, _)| *index);
    Ok(parsed.into_iter().map(|(_, lod)| lod).collect())
}

fn model_info<R: Read + Seek>(rd: &mut Rd<'_, R>, model: &mut Odol) -> Result<(), Error> {
    // index, two sphere radii, remarks, hints, aiming center, colors, view density
    rd.skip(48)?;
    model.bbox_min = rd.vec3()?;
    model.bbox_max = rd.vec3()?;
    model.visual_min = rd.vec3()?;
    model.visual_max = rd.vec3()?;
    model.bounding_center = rd.vec3()?;
    for (what, value) in [
        ("bounding box", model.bbox_min),
        ("bounding box", model.bbox_max),
        ("visual box", model.visual_min),
        ("visual box", model.visual_max),
        ("bounding centre", model.bounding_center),
    ] {
        if !value.iter().all(|c| c.is_finite()) {
            return Err(error!("the {what} is not finite"));
        }
    }
    // geometry centre, centre of mass, inverse inertia
    rd.skip(12 + 12 + 36)?;
    model.auto_center = rd.u8()? != 0;
    let layout = Layout::of(model.version);
    // 4 flags, the floats, then 3 flags with a shadow mode and offset
    rd.skip(4 + 4 * layout.floats + 1 + 4 + 1 + 4 + 1)?;

    model.skeleton_name = rd.cstr()?;
    if !model.skeleton_name.is_empty() {
        rd.u8()?; // is_discrete
        let bones = rd.count("bones", MAX_ITEMS, 2)?;
        for _ in 0..bones {
            let name = rd.cstr()?;
            let parent = rd.cstr()?;
            model.bones.push(OdolBone { name, parent });
        }
        model.bone_count = u32::try_from(bones).unwrap_or(u32::MAX);
        rd.cstr()?; // pivots name
    }
    rd.u8()?; // map type
    rd.skip_array(4)?; // mass array
    model.mass = rd.f32()?;
    // inverse mass, alt masses, the special LOD indices, min shadow, can blend
    rd.skip(4 + 4 + 4 + layout.special_lods + 4 + 1)?;
    model.property_class = rd.cstr()?;
    model.property_damage = rd.cstr()?;
    rd.u8()?; // property_frequent
    let extra = rd.count("model strings", MAX_ITEMS, 1)?;
    for _ in 0..extra {
        rd.cstr()?;
    }
    rd.skip(layout.end_flags)?; // unknown flag
    Ok(())
}

fn animations<R: Read + Seek>(
    rd: &mut Rd<'_, R>,
    model: &mut Odol,
    lod_count: usize,
) -> Result<(), Error> {
    let classes = rd.count("animation classes", MAX_ITEMS, 40)?;
    // Per class: its type and, for a hide, the bone indices of all LOD blocks.
    let mut kinds = Vec::with_capacity(classes);
    for animation in 0..classes {
        let kind = rd.u32()?;
        let name = rd.cstr()?;
        let source = rd.cstr()?;
        let (min_phase, max_phase) = (rd.f32()?, rd.f32()?);
        let (min_value, max_value) = (rd.f32()?, rd.f32()?);
        let source_address = rd.u32()?;
        match kind {
            0..=7 => rd.skip(8)?,
            8 => rd.skip(32)?,
            9 => model.hides.push(OdolHide {
                animation,
                bones: Vec::new(),
                min_phase,
                max_phase,
                min_value,
                max_value,
                source_address,
                hide_value: rd.f32()?,
            }),
            _ => return Err(error!("unknown animation type {kind}")),
        }
        kinds.push((kind, (kind == 9).then(BTreeSet::new)));
        model.animations.push(OdolAnimation { kind, name, source });
    }
    // Without animation classes the block count is 0 and no blocks follow.
    let resolutions = rd.u32()?;
    let blocks = usize::try_from(resolutions)
        .map_err(|_| error!("too many animation blocks: {resolutions}"))?;
    if blocks != lod_count && !(classes == 0 && blocks == 0) {
        return Err(error!(
            "{resolutions} animation LOD blocks for {lod_count} LODs"
        ));
    }
    for _ in 0..blocks {
        let bones = rd.count("animated bones", MAX_ITEMS, 4)?;
        for _ in 0..bones {
            let n = rd.count("bone animations", MAX_ITEMS, 4)?;
            rd.skip_items(n, 4, "bone animation indices")?;
        }
    }
    for _ in 0..blocks {
        for (kind, hidden) in &mut kinds {
            let bone = rd.u32()?;
            if bone == u32::MAX {
                continue;
            }
            if let Some(hidden) = hidden {
                let index = usize::try_from(bone)
                    .ok()
                    .filter(|index| *index < model.bones.len())
                    .ok_or_else(|| {
                        error!(
                            "bone {bone} of a hide animation, but the skeleton has {} bones",
                            model.bones.len()
                        )
                    })?;
                hidden.insert(index);
            } else if *kind != 8 {
                rd.skip(24)?;
            }
        }
    }
    name_hidden_bones(model, kinds.into_iter().filter_map(|(_, hidden)| hidden))
}

/// Gives each hide its bone names; `indices` holds the bone indices of the hides, in the same order.
///
/// Many hides can name one bone with a long name, so the copies of all names together are limited.
fn name_hidden_bones(
    model: &mut Odol,
    indices: impl Iterator<Item = BTreeSet<usize>>,
) -> Result<(), Error> {
    let lower: Vec<String> = model
        .bones
        .iter()
        .map(|bone| bone.name.to_ascii_lowercase())
        .collect();
    // The names are compared here only: each hide works with their ranks, so its cost does not grow with the
    // length of the names.
    let mut names: Vec<&str> = lower.iter().map(String::as_str).collect();
    names.sort_unstable();
    names.dedup();
    let ranks: Vec<usize> = lower
        .iter()
        .map(|name| names.partition_point(|other| *other < name.as_str()))
        .collect();
    let mut left = MAX_ARRAY_BYTES;
    for (hide, indices) in model.hides.iter_mut().zip(indices) {
        let bones: BTreeSet<usize> = indices
            .iter()
            .filter_map(|index| ranks.get(*index).copied())
            .collect();
        for name in bones.iter().filter_map(|rank| names.get(*rank)) {
            left = left.checked_sub(name.len()).ok_or_else(|| {
                error!(
                    "the bone names of the hide animations are more than {MAX_ARRAY_BYTES} bytes"
                )
            })?;
            hide.bones.push((*name).to_owned());
        }
    }
    Ok(())
}

/// What the listing pass collects for the mesh of a LOD.
#[derive(Default)]
struct Drawing {
    proxies: Vec<OdolProxy>,
    sections: Vec<OdolSection>,
    selections: Vec<SelectionLists>,
    triangles: Vec<[u32; 3]>,
    /// The index of the first triangle of each face.
    face_triangles: Vec<u32>,
}

/// A named selection as the file stores it.
struct SelectionLists {
    name: String,
    faces: Vec<u16>,
    vertices: Vec<u16>,
}

fn read_lod<R: Read + Seek>(
    rd: &mut Rd<'_, R>,
    resolution: f32,
    want_mesh: bool,
) -> Result<OdolLod, Error> {
    let mut drawing = Drawing::default();
    let (proxies, proxy_list) = read_proxies(rd, want_mesh)?;
    drawing.proxies = proxy_list;
    let items = rd.count("items", u32::MAX, 4)?;
    rd.skip_items(items, 4, "items")?;
    let links = rd.count("bone links", MAX_ITEMS * 16, 4)?;
    for _ in 0..links {
        let n = rd.count("bone link entries", u32::MAX, 4)?;
        rd.skip_items(n, 4, "bone link entries")?;
    }
    let vertex_count = rd.u32()?;
    // face area, hints, bounding box, center, radius
    rd.skip(4 + 8 + 36 + 4)?;
    let textures = read_textures(rd)?;
    let materials = read_materials(rd)?;
    rd.skip_array(2)?; // edges
    rd.skip_array(2)?;
    let face_count = rd.u32()?;
    let face_bytes = rd.u32()?;
    rd.skip(2)?;
    if face_count > MAX_TRIANGLES {
        return Err(error!("too many faces: {face_count}"));
    }
    if u64::from(face_count) > rd.left()? / 7 {
        return Err(error!(
            "{face_count} faces don't fit into the rest of the file"
        ));
    }
    let (face_starts, triangle_starts) =
        read_faces(rd, face_count, face_bytes, want_mesh, &mut drawing)?;
    let sections = read_sections(rd)?;
    let selections = read_selections(rd, want_mesh, &mut drawing)?;
    let properties = read_properties(rd)?;
    if rd.pos()? > rd.len {
        return Err(error!("the LOD reads past its end offset"));
    }
    let mut lod = OdolLod {
        resolution,
        vertex_count,
        face_count,
        textures,
        materials,
        proxies,
        selections,
        properties,
        mesh: None,
        mesh_error: None,
    };
    if want_mesh {
        drawing.sections = section_ranges(
            &sections,
            &face_starts,
            &triangle_starts,
            drawing.triangles.len(),
        );
        drawing.face_triangles = triangle_starts;
        match read_mesh(rd, drawing) {
            Ok(mesh) => lod.mesh = Some(mesh),
            Err(e) => lod.mesh_error = Some(e.to_string()),
        }
    }
    Ok(lod)
}

/// The proxies of a LOD: the model paths of the listing, and the proxies of the mesh.
fn read_proxies<R: Read + Seek>(
    rd: &mut Rd<'_, R>,
    want_mesh: bool,
) -> Result<(Vec<String>, Vec<OdolProxy>), Error> {
    let proxy_count = rd.count("proxies", MAX_ITEMS, 1 + 48 + 16)?;
    let mut models = Vec::with_capacity(proxy_count);
    let mut proxies = Vec::new();
    for _ in 0..proxy_count {
        let model = rd.cstr()?;
        // the orientation of the proxy, then its position
        let mut matrix = [0.0f32; 12];
        for value in &mut matrix {
            *value = rd.f32()?;
        }
        rd.skip(4)?; // sequence id
        let selection = rd.i32()?;
        rd.skip(8)?; // bone, section
        if want_mesh {
            proxies.push(OdolProxy {
                model: model.clone(),
                transform: matrix_rows(matrix),
                selection: u32::try_from(selection).unwrap_or(u32::MAX),
            });
        }
        models.push(model);
    }
    Ok((models, proxies))
}

/// The texture paths of a LOD.
fn read_textures<R: Read + Seek>(rd: &mut Rd<'_, R>) -> Result<Vec<String>, Error> {
    let texture_count = rd.count("textures", MAX_ITEMS, 1)?;
    let mut textures = Vec::with_capacity(texture_count);
    for _ in 0..texture_count {
        textures.push(rd.cstr()?);
    }
    Ok(textures)
}

/// The materials of a LOD.
fn read_materials<R: Read + Seek>(rd: &mut Rd<'_, R>) -> Result<Vec<OdolMaterial>, Error> {
    let material_count = rd.count("materials", MAX_ITEMS, 8)?;
    let mut materials = Vec::with_capacity(material_count);
    for _ in 0..material_count {
        materials.push(read_material(rd)?);
    }
    Ok(materials)
}

/// The faces of a LOD, kept as triangles in `drawing` if `want_mesh`. Returns the offset of each face
/// and the index of its first triangle, in the units of the face block.
fn read_faces<R: Read + Seek>(
    rd: &mut Rd<'_, R>,
    face_count: u32,
    face_bytes: u32,
    want_mesh: bool,
    drawing: &mut Drawing,
) -> Result<(Vec<u32>, Vec<u32>), Error> {
    // Each face is a u8 vertex count (3 or 4) and that many u16 indices. The declared size counts every
    // face as a u16 vertex count plus one u16 each; the sections count faces in the same units.
    let mut declared = 0u64;
    let mut face_starts: Vec<u32> = Vec::new();
    let mut triangle_starts: Vec<u32> = Vec::new();
    for _ in 0..face_count {
        let n = rd.u8()?;
        if n != 3 && n != 4 {
            return Err(error!("a face with {n} vertices"));
        }
        if want_mesh {
            let mut corners = [0u16; 4];
            for slot in corners.iter_mut().take(usize::from(n)) {
                *slot = rd.u16()?;
            }
            let first = u32::try_from(drawing.triangles.len()).unwrap_or(u32::MAX);
            if first.saturating_add(2) > MAX_TRIANGLES {
                return Err(error!("the LOD has more than {MAX_TRIANGLES} triangles"));
            }
            face_starts.push(u32::try_from(declared).unwrap_or(u32::MAX));
            triangle_starts.push(first);
            let corner = |at: usize| u32::from(corners.get(at).copied().unwrap_or(0));
            drawing.triangles.push([corner(0), corner(1), corner(2)]);
            if n == 4 {
                drawing.triangles.push([corner(0), corner(2), corner(3)]);
            }
        } else {
            rd.skip(u64::from(n) * 2)?;
        }
        declared += u64::from(n) * 2 + 2;
    }
    if declared != u64::from(face_bytes) {
        return Err(error!(
            "the faces take {declared} bytes, {face_bytes} declared"
        ));
    }
    Ok((face_starts, triangle_starts))
}

/// The sections of a LOD: the range of their faces, their texture index and their material index.
fn read_sections<R: Read + Seek>(rd: &mut Rd<'_, R>) -> Result<Vec<(u32, u32, i16, u32)>, Error> {
    let section_count = rd.count("sections", MAX_ITEMS, 34)?;
    let mut sections = Vec::with_capacity(section_count);
    for _ in 0..section_count {
        let face_start = rd.u32()?;
        let face_end = rd.u32()?;
        rd.skip(12)?; // minimum bone, bone count, point user value
        let texture = rd.i16()?;
        rd.skip(4)?; // face flags
        let material = rd.u32()?;
        if material == u32::MAX {
            rd.cstr()?; // the path of an embedded material
        }
        let stages = rd.count("section stages", MAX_ITEMS, 4)?;
        rd.skip_items(stages, 4, "section stages")?;
        sections.push((face_start, face_end, texture, material));
    }
    Ok(sections)
}

/// The named selections of a LOD: the names of the listing, and the vertices of the mesh if `want_mesh`.
fn read_selections<R: Read + Seek>(
    rd: &mut Rd<'_, R>,
    want_mesh: bool,
    drawing: &mut Drawing,
) -> Result<Vec<String>, Error> {
    let selection_count = rd.count("selections", MAX_ITEMS, 22)?;
    let mut names = Vec::with_capacity(selection_count);
    for _ in 0..selection_count {
        let name = rd.cstr()?;
        let faces = if want_mesh {
            read_indices(rd, "selection faces", MAX_TRIANGLES)?
        } else {
            rd.skip_array(2)?;
            Vec::new()
        };
        rd.skip(4 + 1)?; // zero, is_sectional
        rd.skip_array(4)?; // sections
        if want_mesh {
            let vertices = read_indices(rd, "selection vertices", MAX_VERTICES)?;
            drawing.selections.push(SelectionLists {
                name: name.clone(),
                faces,
                vertices,
            });
        } else {
            rd.skip_array(2)?;
        }
        rd.skip_array(1)?; // weights
        names.push(name);
    }
    Ok(names)
}

/// An array of `u16` indices with its count, at most `limit` of them.
fn read_indices<R: Read + Seek>(
    rd: &mut Rd<'_, R>,
    what: &str,
    limit: u32,
) -> Result<Vec<u16>, Error> {
    let count = rd.array_count(what, limit)?;
    let bytes = rd.array(count, 2)?;
    Ok(bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect())
}

/// The triangles of the faces `faces` of a selection, ascending; a face that the LOD does not have does not
/// count. `face_triangles` holds the first triangle of each face, `total` is the number of triangles and `left` the entries that the file may still hold.
fn selection_triangles(
    faces: &[u16],
    face_triangles: &[u32],
    total: u32,
    left: &mut usize,
) -> Result<Vec<u32>, Error> {
    let mut triangles = Vec::new();
    for face in faces {
        let index = usize::from(*face);
        // models of mods have such entries, and the game loads these models
        let Some(first) = face_triangles.get(index) else {
            continue;
        };
        let end = face_triangles.get(index + 1).copied().unwrap_or(total);
        let count = usize::try_from(end.saturating_sub(*first)).unwrap_or(usize::MAX);
        *left = left.checked_sub(count).ok_or_else(|| {
            error!("the selections of the file hold more than {MAX_SELECTION_TRIANGLES} triangles")
        })?;
        triangles.extend(*first..end);
    }
    triangles.sort_unstable();
    triangles.dedup();
    Ok(triangles)
}

/// The named properties of a LOD.
fn read_properties<R: Read + Seek>(rd: &mut Rd<'_, R>) -> Result<Vec<(String, String)>, Error> {
    let property_count = rd.count("properties", MAX_ITEMS, 2)?;
    let mut properties = Vec::with_capacity(property_count);
    for _ in 0..property_count {
        let name = rd.cstr()?;
        let value = rd.cstr()?;
        properties.push((name, value));
    }
    Ok(properties)
}

/// The sections with the triangles they cover. `face_start` and `face_end` count faces in the units of
/// the face block, where a face is a `u16` corner count plus its indices.
fn section_ranges(
    sections: &[(u32, u32, i16, u32)],
    face_starts: &[u32],
    triangle_starts: &[u32],
    triangles: usize,
) -> Vec<OdolSection> {
    let total = u32::try_from(triangles).unwrap_or(u32::MAX);
    let at = |index: usize| triangle_starts.get(index).copied().unwrap_or(total);
    sections
        .iter()
        .map(|(face_start, face_end, texture, material)| {
            let first = face_starts.partition_point(|start| start < face_start);
            let last = face_starts.partition_point(|start| start < face_end);
            let first_triangle = at(first);
            OdolSection {
                first_triangle,
                triangle_count: at(last).saturating_sub(first_triangle),
                texture: u32::try_from(*texture).ok(),
                material: (*material != u32::MAX).then_some(*material),
            }
        })
        .collect()
}

/// The rows of a 3×4 matrix from the 12 values of the format: the local x, y and z axis, which are the
/// columns of the matrix, then the position.
fn matrix_rows(values: [f32; 12]) -> [[f32; 4]; 3] {
    let at = |index: usize| values.get(index).copied().unwrap_or(0.0);
    [
        [at(0), at(3), at(6), at(9)],
        [at(1), at(4), at(7), at(10)],
        [at(2), at(5), at(8), at(11)],
    ]
}

/// Reads what follows the named properties, and assembles the mesh from it and from what the listing
/// pass collected: the key frames, the clip flags, the UV sets and the two vertex tables.
fn read_mesh<R: Read + Seek>(rd: &mut Rd<'_, R>, drawing: Drawing) -> Result<OdolMesh, Error> {
    // key frames: a time and a position for every bone
    let frames = rd.count("frames", MAX_ITEMS, 8)?;
    for _ in 0..frames {
        rd.skip(4)?; // time
        let bones = rd.array_count("key frame bones", MAX_VERTICES)?;
        rd.skip_items(bones, 12, "key frame bones")?;
    }
    // icon color, selected color, special, the bone-ref flag and the size of the rest
    rd.skip(12 + 1 + 4)?;
    skip_condensed(rd, 4)?; // clip flags
    let (uvs, second_uvs) = read_uv_sets(rd)?;
    let count = rd.array_count("vertices", MAX_VERTICES)?;
    let positions: Vec<[f32; 3]> = rd
        .array(count, 12)?
        .as_chunks::<12>()
        .0
        .iter()
        .map(decode_position)
        .collect();
    let normals = read_normals(rd)?.expand(positions.len(), "normals")?;
    let uvs = uvs.expand(positions.len(), "UV coordinates")?;
    let second_uvs = match second_uvs {
        Some(uvs) => uvs.expand(positions.len(), "coordinates of UV set 1")?,
        None => Vec::new(),
    };

    // The faces name vertices; a LOD without vertices has no faces to map.
    let mut triangles = drawing.triangles;
    let mut sections = drawing.sections;
    if positions.is_empty() {
        triangles.clear();
        for section in &mut sections {
            section.first_triangle = 0;
            section.triangle_count = 0;
        }
    } else {
        for triangle in &triangles {
            for index in triangle {
                if usize::try_from(*index).unwrap_or(usize::MAX) >= positions.len() {
                    return Err(error!(
                        "a face names vertex {index}, but the LOD has {} vertices",
                        positions.len()
                    ));
                }
            }
        }
    }
    for proxy in &drawing.proxies {
        if !proxy
            .transform
            .iter()
            .flatten()
            .all(|value| value.is_finite())
        {
            return Err(error!(
                "the proxy {:?} has a transform with a value that is not finite",
                proxy.model
            ));
        }
    }
    let total = u32::try_from(triangles.len()).unwrap_or(u32::MAX);
    let mut selections = Vec::with_capacity(drawing.selections.len());
    for lists in drawing.selections {
        let SelectionLists {
            name,
            faces,
            vertices: indices,
        } = lists;
        let mut selected = selection_triangles(
            &faces,
            &drawing.face_triangles,
            total,
            &mut rd.selection_left,
        )?;
        // the triangles of a LOD without vertices are dropped
        selected.retain(|triangle| *triangle < total);
        let mut vertices = Vec::with_capacity(indices.len());
        for index in indices {
            if usize::from(index) >= positions.len() {
                return Err(error!(
                    "the selection {name:?} names vertex {index}, but the LOD has {} vertices",
                    positions.len()
                ));
            }
            vertices.push(u32::from(index));
        }
        selections.push(OdolSelection {
            name,
            vertices,
            triangles: selected,
        });
    }
    Ok(OdolMesh {
        positions,
        normals,
        uvs,
        second_uvs,
        triangles,
        sections,
        proxies: drawing.proxies,
        selections,
    })
}

/// A position of a vertex table.
fn decode_position(vertex: &[u8; 12]) -> [f32; 3] {
    let axis = |index: usize| {
        vertex
            .get(index * 4..index * 4 + 4)
            .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
            .map_or(0.0, f32::from_le_bytes)
    };
    [axis(0), axis(1), axis(2)]
}

/// The normals of a LOD: a condensed array of three signed 10-bit values per normal, each 1/511 of a
/// unit long.
fn read_normals<R: Read + Seek>(rd: &mut Rd<'_, R>) -> Result<PerVertex<[f32; 3]>, Error> {
    let count = rd.array_count("normals", MAX_VERTICES)?;
    let filled = rd.u8()? != 0;
    let bytes = rd.array(if filled { 1 } else { count }, 4)?;
    let normals: Vec<[f32; 3]> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|packed| decode_normal(*packed))
        .collect();
    Ok(PerVertex::of(normals, filled, count))
}

/// A packed normal: three signed 10-bit values, low bits first.
fn decode_normal(packed: [u8; 4]) -> [f32; 3] {
    let raw = i32::from_le_bytes(packed);
    let axis = |shift: u32| {
        let value = (raw >> shift) & 1023;
        let signed = if value > 511 { value - 1024 } else { value };
        f32::from(i16::try_from(signed).unwrap_or(0)) * NORMAL_UNIT
    };
    [axis(0), axis(10), axis(20)]
}

/// UV set 0, and UV set 1 if the LOD has one.
type UvSets = (PerVertex<[f32; 2]>, Option<PerVertex<[f32; 2]>>);

/// The UV sets of a LOD: set 0, the number of sets and the further sets. Sets after set 1 are read and
/// dropped.
fn read_uv_sets<R: Read + Seek>(rd: &mut Rd<'_, R>) -> Result<UvSets, Error> {
    let first = read_uv_set(rd)?;
    let sets = rd.u32()?;
    if sets > MAX_ITEMS {
        return Err(error!("too many UV sets: {sets}"));
    }
    let mut second = None;
    for set in 1..sets {
        let uvs = read_uv_set(rd)?;
        if set == 1 {
            second = Some(uvs);
        }
    }
    Ok((first, second))
}

/// One UV set of a LOD: the range of the coordinates, then one `i16` pair per vertex, or one pair for all
/// of them.
fn read_uv_set<R: Read + Seek>(rd: &mut Rd<'_, R>) -> Result<PerVertex<[f32; 2]>, Error> {
    let min_u = rd.f32()?;
    let min_v = rd.f32()?;
    let max_u = rd.f32()?;
    let max_v = rd.f32()?;
    let count = rd.array_count("UV coordinates", MAX_VERTICES)?;
    let filled = rd.u8()? != 0;
    let bytes = rd.array(if filled { 1 } else { count }, 4)?;
    let uvs: Vec<[f32; 2]> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pair| {
            let axis = |index: usize| {
                pair.get(index * 2..index * 2 + 2)
                    .and_then(|bytes| <[u8; 2]>::try_from(bytes).ok())
                    .map_or(0, i16::from_le_bytes)
            };
            [
                spread_uv(axis(0), min_u, max_u),
                spread_uv(axis(1), min_v, max_v),
            ]
        })
        .collect();
    Ok(PerVertex::of(uvs, filled, count))
}

/// A per-vertex array as the file stores it. A filled array holds one value for `count` vertices; it is
/// expanded only after the positions are read and the count is checked against them, so a count from the
/// file never sizes an allocation by itself.
enum PerVertex<T> {
    /// One value for each vertex, read from the file.
    Values(Vec<T>),
    /// One value for `count` vertices.
    Filled(T, usize),
}

impl<T: Copy + Default> PerVertex<T> {
    fn of(values: Vec<T>, filled: bool, count: usize) -> Self {
        if filled {
            PerVertex::Filled(values.first().copied().unwrap_or_default(), count)
        } else {
            PerVertex::Values(values)
        }
    }

    /// The values for `vertices` vertices. An empty array stays empty; any other length than the vertex count
    /// is an error.
    fn expand(self, vertices: usize, what: &str) -> Result<Vec<T>, Error> {
        let count = match &self {
            PerVertex::Values(values) => values.len(),
            PerVertex::Filled(_, count) => *count,
        };
        if count != 0 && count != vertices {
            return Err(error!("the LOD has {count} {what} for {vertices} vertices"));
        }
        Ok(match self {
            PerVertex::Values(values) => values,
            PerVertex::Filled(one, count) => vec![one; count],
        })
    }
}

/// A discretized coordinate: an `i16` spread over the range of its UV set.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the value lies between the two f32 bounds of the set, so no precision is lost"
)]
fn spread_uv(raw: i16, min: f32, max: f32) -> f32 {
    let step = (f64::from(raw) + 32_767.0) / 65_534.0;
    step.mul_add(f64::from(max) - f64::from(min), f64::from(min)) as f32
}

/// The bytes of colours and lighting values of a material of `version`; [`None`] for a version this reader
/// does not know. The material version stands in each material and does not follow from the ODOL version.
fn material_light_bytes(version: u32) -> Option<u64> {
    match version {
        15 => Some(136),
        16 => Some(152),
        20 => Some(200),
        _ => None,
    }
}

/// A stage texture: render flags, path, stage id, "use world environment" flag. Returns the path and the id.
fn read_stage<R: Read + Seek>(rd: &mut Rd<'_, R>) -> Result<(String, u32), Error> {
    rd.skip(4)?;
    let texture = rd.cstr()?;
    let id = rd.u32()?;
    rd.skip(1)?;
    Ok((texture, id))
}

/// A stage transform: the UV source and the matrix (aside, up, dir, pos).
fn read_stage_transform<R: Read + Seek>(rd: &mut Rd<'_, R>) -> Result<(u32, UvTransform), Error> {
    let uv_source = rd.u32()?;
    let mut vectors = [[0.0; 3]; 4];
    for value in vectors.iter_mut().flatten() {
        *value = rd.f32()?;
    }
    let [aside, up, dir, pos] = vectors;
    Ok((uv_source, UvTransform::new(aside, up, dir, pos)))
}

fn read_material<R: Read + Seek>(rd: &mut Rd<'_, R>) -> Result<OdolMaterial, Error> {
    let name = rd.cstr()?;
    let version = rd.u32()?;
    let light_bytes = material_light_bytes(version).ok_or_else(|| {
        error!("material {name:?} has version {version}, only 15, 16 and 20 are supported")
    })?;
    // colors and lighting values, specular power
    rd.skip(light_bytes + 4)?;
    let pixel_shader = rd.u32()?;
    rd.skip(12)?; // vertex shader, main light, fog mode
    rd.cstr()?; // surface
    rd.skip(8)?; // render flag count and flags
    let stages = rd.count("material stages", MAX_ITEMS, 10)?;
    let transforms = rd.count("material transforms", MAX_ITEMS, 52)?;
    let mut textures = Vec::new();
    let mut first: Vec<(String, u32)> = Vec::new();
    for _ in 0..stages {
        let (texture, id) = read_stage(rd)?;
        if !texture.is_empty() {
            textures.push(texture.clone());
        }
        if first.len() < MAX_STAGES {
            first.push((texture, id));
        }
    }
    // a stage names a transform by its index
    let kept = transforms.min(MAX_STAGES);
    let mut read = Vec::with_capacity(kept);
    for _ in 0..kept {
        read.push(read_stage_transform(rd)?);
    }
    rd.skip_items(transforms - kept, 52, "material transforms")?;
    read_stage(rd)?; // the dummy stage after the transforms
    let stages = first
        .into_iter()
        .map(|(texture, id)| {
            let (uv_source, transform) = usize::try_from(id)
                .ok()
                .and_then(|id| read.get(id))
                .copied()
                .unwrap_or_default();
            OdolStage {
                texture,
                uv_source,
                transform,
            }
        })
        .collect();
    Ok(OdolMaterial {
        name,
        textures,
        pixel_shader,
        stages,
    })
}

/// The synthetic model of the integration tests, for a test of the private limit.
#[cfg(test)]
#[path = "../tests/support/odol_builder.rs"]
mod odol_builder;

#[cfg(test)]
mod tests {
    use super::{Odol, odol_builder, spend};
    use std::io::Cursor;

    fn spend_all(limit: u64, arrays: &[u64]) -> Result<u64, std::io::Error> {
        let mut budget = limit;
        for a in arrays {
            budget = spend(budget, *a, limit)?;
        }
        Ok(budget)
    }

    #[test]
    fn arrays_up_to_the_limit_pass() {
        assert_eq!(spend_all(100, &[40, 60]).unwrap(), 0);
        assert_eq!(spend_all(100, &[30, 30]).unwrap(), 40);
    }

    #[test]
    fn arrays_together_past_the_limit_fail() {
        let err = spend_all(100, &[40, 40, 21]).unwrap_err();
        assert!(err.to_string().contains("more than 100 bytes"), "{err}");
        assert!(spend_all(100, &[101]).is_err());
    }

    /// The array budget is one for the whole file: the arrays of the LODs add up, so two LODs whose arrays
    /// together, but not each alone, pass the limit are refused.
    #[test]
    fn the_array_budget_carries_over_across_lods() {
        // The arrays of the synthetic model cost 15 bytes in LOD 0 and 2400 bytes in LOD 1.
        let bytes = odol_builder::build(odol_builder::Knobs::default());
        let reads = |limit: u64| Odol::read_with_limit(&mut Cursor::new(&bytes), limit);
        assert!(reads(2415).is_ok());
        // 2414 holds each LOD alone, but not LOD 1 after LOD 0
        let err = reads(2414).unwrap_err().to_string();
        assert!(err.contains("LOD 1"), "{err}");
        assert!(err.contains("more than 2414 bytes"), "{err}");
    }
}
