//! The meshes of a model that its shape is read from.

use std::io::{Cursor, Error};

use crate::error;
use crate::error::ErrorExt;
use crate::odol::{
    MeshLods, Odol, OdolMesh, RESOLUTION_GEOMETRY, RESOLUTION_ROADWAY, ReadOptions, same_resolution,
};

/// A model coordinate further than this from the origin, in metres, is not read.
pub(super) const MAX_COORDINATE_M: f64 = 1000.0;

/// The meshes of a model that its shape is read from.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Meshes {
    /// The Geometry LOD: what stops a player.
    pub collision: Mesh,
    /// The Roadway LOD: what a player walks on.
    pub roadway: Option<Mesh>,
    /// What to add to every y to get the height over the author's zero: the bounding centre of a model that
    /// is centred by itself, else 0. The x and z of the meshes count from the author's zero already.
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

    /// The meshes of the bytes of a binarized model, as [`Meshes::of_odol`] gives them.
    ///
    /// # Errors
    /// The file is not a binarized model that [`Odol`] reads, or the errors of [`Meshes::of_odol`].
    pub fn read(bytes: &[u8]) -> Result<Option<Self>, Error> {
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
}

impl Selection {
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

/// Whether every coordinate is a number within [`MAX_COORDINATE_M`] of the origin.
pub(super) fn sane(points: &[[f32; 3]]) -> bool {
    points
        .iter()
        .flatten()
        .all(|c| c.is_finite() && f64::from(*c).abs() <= MAX_COORDINATE_M)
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
        return Err(error!(
            "a vertex is not a number or lies more than {MAX_COORDINATE_M} m out"
        ));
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
