//! The meshes of a model that its shape is read from.

use std::io::{Cursor, Error};

use crate::error;
use crate::error::{ErrorExt, printable};
use crate::odol::{
    MeshLods, Odol, OdolMesh, RESOLUTION_GEOMETRY, RESOLUTION_ROADWAY, ReadOptions, same_resolution,
};
use crate::p3d::{LOD, P3D};

/// A model coordinate further than this from the origin, in metres, is not read.
pub(crate) const MAX_COORDINATE_M: f64 = 1000.0;

/// The meshes of a model that its shape is read from.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Meshes {
    /// The Geometry LOD: what stops a player.
    pub collision: Mesh,
    /// The Roadway LOD: what a player walks on.
    pub roadway: Option<Mesh>,
    /// What to add to every y to get the height over the author's zero: the bounding centre of a binarized model
    /// that is centred by itself, else 0. The x and z of the meshes count from the author's zero already.
    pub lift: f32,
}

/// Vertices, triangles and named selections of one LOD.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct Mesh {
    /// The vertices.
    pub positions: Vec<[f32; 3]>,
    /// The triangles, as indices into `positions`.
    pub triangles: Vec<[u32; 3]>,
    /// The named selections.
    pub selections: Vec<Selection>,
}

/// A named selection of a [`Mesh`]. Many models fill only one of the two lists.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Selection {
    /// The name, as the file has it.
    pub name: String,
    /// Indices into the positions.
    pub vertices: Vec<u32>,
    /// Indices into the triangles.
    pub triangles: Vec<u32>,
}

impl Meshes {
    /// Meshes with this collision mesh, these floors and this lift.
    #[must_use]
    pub fn new(collision: Mesh, roadway: Option<Mesh>, lift: f32) -> Self {
        Self {
            collision,
            roadway,
            lift,
        }
    }

    /// The meshes of a binarized model that was read with the meshes of the Geometry and Roadway LODs
    /// ([`RESOLUTION_GEOMETRY`], [`RESOLUTION_ROADWAY`]); [`None`] when it has no collision mesh.
    ///
    /// # Errors
    /// The mesh of one of the two LODs does not decode or was not read, a coordinate is not a number or more than
    /// 1000 m out, or an index points past the mesh.
    pub fn of_odol(model: &Odol) -> Result<Option<Self>, Error> {
        for lod in &model.lods {
            let wanted = [RESOLUTION_GEOMETRY, RESOLUTION_ROADWAY]
                .iter()
                .any(|r| same_resolution(lod.resolution, *r));
            if !wanted || lod.mesh.is_some() {
                continue;
            }
            let why = lod.mesh_error.as_deref().unwrap_or("the mesh was not read");
            return Err(error!(
                "its collision mesh or its floors: the {} LOD: {why}",
                lod.name()
            ));
        }
        let centre = if model.auto_center {
            model.bounding_center
        } else {
            [0.0; 3]
        };
        let Some(collision) = model.geometry() else {
            return Ok(None);
        };
        Ok(Some(Self {
            collision: mesh(collision, centre).prepend_error("its collision mesh:")?,
            roadway: model
                .roadway()
                .map(|m| mesh(m, centre))
                .transpose()
                .prepend_error("its floors:")?,
            lift: centre[1],
        }))
    }

    /// The meshes of an MLOD model; [`None`] when it has no Geometry LOD. They are those that
    /// [`Meshes::of_odol`] gives for the binarized model: the lift is 0, and a face `a b c d` is the triangles
    /// `a b c` and `a c d`. A selection has the points and the faces whose weight byte is not 0. A tag that is
    /// off is not read.
    ///
    /// # Errors
    /// In the Geometry or Roadway LOD: a coordinate is not a number or more than 1000 m out, a face does not
    /// have 3 or 4 corners or has a point that is not there, or a selection does not have one byte for each
    /// point and each face.
    pub fn of_mlod(model: &P3D) -> Result<Option<Self>, Error> {
        let lod = |resolution| {
            let mut lods = model.lods.iter();
            lods.find(|lod| same_resolution(lod.resolution, resolution))
        };
        let Some(collision) = lod(RESOLUTION_GEOMETRY) else {
            return Ok(None);
        };
        Ok(Some(Self {
            collision: mlod_mesh(collision).prepend_error("its collision mesh:")?,
            roadway: lod(RESOLUTION_ROADWAY)
                .map(mlod_mesh)
                .transpose()
                .prepend_error("its floors:")?,
            lift: 0.0,
        }))
    }

    /// The meshes of the bytes of a model file, MLOD or binarized, as [`Meshes::of_mlod`] and
    /// [`Meshes::of_odol`] give them.
    ///
    /// # Errors
    /// The file is not a model that [`P3D`] or [`Odol`] reads, or the errors of [`Meshes::of_mlod`] and
    /// [`Meshes::of_odol`].
    pub fn read(bytes: &[u8]) -> Result<Option<Self>, Error> {
        if bytes.starts_with(b"MLOD") {
            return Self::of_mlod(&P3D::read(&mut Cursor::new(bytes))?);
        }
        let wanted = MeshLods::Resolutions(vec![RESOLUTION_GEOMETRY, RESOLUTION_ROADWAY]);
        let options = ReadOptions::new().meshes(wanted);
        Self::of_odol(&Odol::read_with(&mut Cursor::new(bytes), &options)?)
    }
}

impl Mesh {
    /// A mesh of these vertices, triangles and named selections.
    #[must_use]
    pub fn new(
        positions: Vec<[f32; 3]>,
        triangles: Vec<[u32; 3]>,
        selections: Vec<Selection>,
    ) -> Self {
        Self {
            positions,
            triangles,
            selections,
        }
    }

    /// Whether a selection `Component…` has a triangle of the mesh. [`building_shape`](super::building_shape)
    /// reads the collision mesh by these selections only, so without one a model is no building.
    #[must_use]
    pub fn has_components(&self) -> bool {
        self.selections
            .iter()
            .any(|s| s.is_component() && corners(self, &s.triangles).next().is_some())
    }
}

impl Selection {
    /// Whether it is one of the convex parts of a collision mesh, by its name.
    pub(super) fn is_component(&self) -> bool {
        self.name
            .get(..9)
            .is_some_and(|start| start.eq_ignore_ascii_case("component"))
    }

    /// A selection of this name with these vertices and triangles.
    #[must_use]
    pub fn new(name: impl Into<String>, vertices: Vec<u32>, triangles: Vec<u32>) -> Self {
        Self {
            name: name.into(),
            vertices,
            triangles,
        }
    }
}

/// The corners of the triangles with these indices. A triangle with a corner that is not there is passed over.
pub(super) fn corners<'a>(
    mesh: &'a Mesh,
    triangles: &'a [u32],
) -> impl Iterator<Item = [u32; 3]> + 'a {
    triangles
        .iter()
        .filter_map(|t| mesh.triangles.get(usize::try_from(*t).ok()?).copied())
        .filter(|corners| {
            corners
                .iter()
                .all(|i| usize::try_from(*i).is_ok_and(|i| i < mesh.positions.len()))
        })
}

/// Whether every coordinate is a number within [`MAX_COORDINATE_M`] of the origin.
pub(crate) fn sane(points: &[[f32; 3]]) -> bool {
    points
        .iter()
        .flatten()
        .all(|c| c.is_finite() && f64::from(*c).abs() <= MAX_COORDINATE_M)
}

/// The mesh of an MLOD LOD, checked. The work and the memory are in the order of the data of the LOD.
fn mlod_mesh(lod: &LOD) -> Result<Mesh, Error> {
    let positions: Vec<[f32; 3]> = lod.points.iter().map(|p| p.coords.into()).collect();
    if !sane(&positions) {
        return Err(too_far_out());
    }
    let index = |i: usize| u32::try_from(i).map_err(|_| error!("too many points or faces"));
    let mut triangles = Vec::new();
    // the triangles of each face
    let mut of_face = Vec::with_capacity(lod.faces.len());
    for face in &lod.faces {
        let first = index(triangles.len())?;
        let mut corners = [0; 4];
        if !matches!(face.vertices.len(), 3 | 4) {
            return Err(error!("a face does not have 3 or 4 corners"));
        }
        for (corner, vertex) in corners.iter_mut().zip(&face.vertices) {
            if usize::try_from(vertex.point_index).map_or(true, |i| i >= positions.len()) {
                return Err(error!("a face has a vertex that is not there"));
            }
            *corner = vertex.point_index;
        }
        let [a, b, c, d] = corners;
        triangles.push([a, b, c]);
        if face.vertices.len() == 4 {
            triangles.push([a, c, d]);
        }
        of_face.push(first..index(triangles.len())?);
    }
    let mut selections = Vec::new();
    for tagg in lod
        .taggs
        .iter()
        .filter(|tagg| tagg.active != 0 && tagg.is_selection())
    {
        let weights = tagg.data.split_at_checked(positions.len());
        let Some((points, faces)) = weights.filter(|(_, faces)| faces.len() == of_face.len())
        else {
            return Err(error!(
                "the selection {:?} does not have one byte for each point and each face",
                printable(&tagg.name)
            ));
        };
        let mut vertices = Vec::new();
        for (i, weight) in points.iter().enumerate() {
            if *weight != 0 {
                vertices.push(index(i)?);
            }
        }
        let chosen = faces
            .iter()
            .zip(&of_face)
            .filter(|(weight, _)| **weight != 0);
        selections.push(Selection {
            name: tagg.name.clone(),
            vertices,
            triangles: chosen.flat_map(|(_, range)| range.clone()).collect(),
        });
    }
    Ok(Mesh {
        positions,
        triangles,
        selections,
    })
}

fn too_far_out() -> Error {
    error!("a vertex is not a number or lies more than {MAX_COORDINATE_M} m out")
}

/// The part of `from` that is needed, checked, and moved by the x and z of `centre`.
fn mesh(from: &OdolMesh, centre: [f32; 3]) -> Result<Mesh, Error> {
    let [cx, cy, cz] = centre;
    let moved = |lift: f32| -> Vec<[f32; 3]> {
        let points = from.positions.iter();
        points.map(|[x, y, z]| [x + cx, y + lift, z + cz]).collect()
    };
    let positions = moved(0.0);
    if !(sane(&positions) && sane(&moved(cy))) {
        return Err(too_far_out());
    }
    let known = |indices: &[u32], count: usize| {
        let mut all = indices.iter();
        all.all(|i| usize::try_from(*i).is_ok_and(|i| i < count))
    };
    let vertices = from.positions.len();
    if !from.triangles.iter().all(|t| known(t, vertices)) {
        return Err(error!("a face has a vertex that is not there"));
    }
    let mut selections = Vec::with_capacity(from.selections.len());
    for s in &from.selections {
        if !(known(&s.vertices, vertices) && known(&s.triangles, from.triangles.len())) {
            return Err(error!(
                "the selection {:?} has a vertex or a face that is not there",
                s.name
            ));
        }
        selections.push(Selection {
            name: s.name.clone(),
            vertices: s.vertices.clone(),
            triangles: s.triangles.clone(),
        });
    }
    Ok(Mesh {
        positions,
        triangles: from.triangles.clone(),
        selections,
    })
}
