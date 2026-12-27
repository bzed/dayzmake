//! The meshes of a model that its shape is read from.

use std::collections::BTreeSet;
use std::io::{Cursor, Error};

use crate::error;
use crate::error::{ErrorExt, printable};
use crate::odol::{
    MeshLods, Odol, OdolMesh, RESOLUTION_GEOMETRY, RESOLUTION_ROADWAY, ReadOptions, same_resolution,
};
use crate::p3d::{LOD, P3D};

use super::grid::Budget;
use super::shape::{MAX_WORK, TRIANGLE_WORK, TooMuchWork};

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

/// A named selection of a [`Mesh`]: the triangles that it lists, or, when it lists none, the triangles whose corners
/// are all in its vertices. Many models fill only one of the two lists. A selection of a `proxy:` name marks where
/// the attached model stands; its triangles count in no measurement and are not drawn.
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

    /// Whether a selection `Component…` has a triangle of the mesh that no `proxy:` selection has.
    /// [`building_shape`](super::building_shape) reads the collision mesh by these selections only, so without one
    /// a model is no building.
    ///
    /// A selection without a triangle list has the triangles whose corners are all in its vertices, as in
    /// [`building_shape`](super::building_shape). A mesh that needs more work than the limit of a shape answers
    /// `false`.
    #[must_use]
    pub fn has_components(&self) -> bool {
        let budget = Budget::new(MAX_WORK);
        let Ok(excluded) = proxies(self, &budget) else {
            return false;
        };
        let mut faces = Triangles::new(self, &budget);
        let mut any = false;
        // All of them, also after the first one: the answer must not depend on the order of the selections.
        for selection in self.selections.iter().filter(|s| s.is_component()) {
            let Ok(found) = faces.of(selection) else {
                return false;
            };
            any = any
                || found
                    .into_iter()
                    .any(|t| counts(&excluded, t) && corners(self, &[t]).next().is_some());
        }
        any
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

/// Whether the triangle of this index counts: it is not in a `proxy:` selection.
pub(super) fn counts(excluded: &[bool], triangle: u32) -> bool {
    usize::try_from(triangle)
        .ok()
        .and_then(|triangle| excluded.get(triangle))
        .is_some_and(|excluded| !excluded)
}

/// The triangles of the selections of a mesh: the triangles that a selection lists, or, when it lists none, the
/// triangles whose corners are all in its vertices. This is the rule of `measure`, for the mesh of a building.
///
/// The work of the second way is charged to the budget before it is done, and the index from a vertex to its
/// triangles is made at most once: selections that name the same vertices cost the budget, not the clock.
pub(super) struct Triangles<'a> {
    mesh: &'a Mesh,
    /// The triangles of each vertex; made at most once.
    by_vertex: Vec<Vec<u32>>,
    budget: &'a Budget,
}

impl<'a> Triangles<'a> {
    pub(super) fn new(mesh: &'a Mesh, budget: &'a Budget) -> Self {
        Self {
            mesh,
            by_vertex: Vec::new(),
            budget,
        }
    }

    /// The triangles of `selection`: those that it lists, in their order, else ascending; an error when the work
    /// of it is not left.
    pub(super) fn of(&mut self, selection: &Selection) -> Result<Vec<u32>, TooMuchWork> {
        if !selection.triangles.is_empty() {
            // Before the copy: many selections can name the same triangles.
            self.budget
                .spend(selection.triangles.len().saturating_mul(TRIANGLE_WORK))?;
            let within = |t: &u32| usize::try_from(*t).is_ok_and(|t| t < self.mesh.triangles.len());
            return Ok(selection
                .triangles
                .iter()
                .filter(|t| within(t))
                .copied()
                .collect());
        }
        self.of_vertices(selection)
    }

    /// The triangles whose corners are all in the vertices of `selection`, ascending. The work is charged before a
    /// triangle is looked at.
    fn of_vertices(&mut self, selection: &Selection) -> Result<Vec<u32>, TooMuchWork> {
        self.budget
            .spend(selection.vertices.len().saturating_mul(TRIANGLE_WORK))?;
        let vertices: BTreeSet<u32> = selection.vertices.iter().copied().collect();
        if vertices.is_empty() {
            return Ok(Vec::new());
        }
        self.index()?;
        let visits = vertices
            .iter()
            .fold(0_usize, |n, v| n.saturating_add(self.at_vertex(*v).len()));
        self.budget.spend(visits)?;
        let mut found = Vec::new();
        for vertex in &vertices {
            for triangle in self.at_vertex(*vertex) {
                let corners = usize::try_from(*triangle)
                    .ok()
                    .and_then(|triangle| self.mesh.triangles.get(triangle));
                let inside =
                    corners.is_some_and(|corners| corners.iter().all(|c| vertices.contains(c)));
                if inside {
                    found.push(*triangle);
                }
            }
        }
        found.sort_unstable();
        found.dedup();
        Ok(found)
    }

    /// The triangles that this vertex has, ascending.
    fn at_vertex(&self, vertex: u32) -> &[u32] {
        usize::try_from(vertex)
            .ok()
            .and_then(|vertex| self.by_vertex.get(vertex))
            .map_or(&[], Vec::as_slice)
    }

    /// The triangles of each vertex; made at most once, and the work is charged before it is made.
    fn index(&mut self) -> Result<(), TooMuchWork> {
        if !self.by_vertex.is_empty() || self.mesh.positions.is_empty() {
            return Ok(());
        }
        let triangles = self.mesh.triangles.len();
        self.budget.spend(
            self.mesh
                .positions
                .len()
                .saturating_add(triangles.saturating_mul(3)),
        )?;
        let mut by_vertex = vec![Vec::new(); self.mesh.positions.len()];
        for (index, corners) in self.mesh.triangles.iter().enumerate() {
            let Ok(index) = u32::try_from(index) else {
                continue;
            };
            for corner in corners.iter().copied().collect::<BTreeSet<u32>>() {
                let found = usize::try_from(corner)
                    .ok()
                    .and_then(|corner| by_vertex.get_mut(corner));
                if let Some(triangles) = found {
                    triangles.push(index);
                }
            }
        }
        self.by_vertex = by_vertex;
        Ok(())
    }
}

/// Whether each triangle of `mesh` is in a `proxy:` selection: such a triangle only marks where a proxy stands, so
/// it counts in no measurement and is not drawn.
pub(super) fn proxies(mesh: &Mesh, budget: &Budget) -> Result<Vec<bool>, TooMuchWork> {
    budget.spend(mesh.triangles.len())?;
    let mut excluded = vec![false; mesh.triangles.len()];
    let mut faces = Triangles::new(mesh, budget);
    for selection in mesh.selections.iter().filter(|s| is_proxy(&s.name)) {
        for triangle in faces.of(selection)? {
            if let Some(marker) = usize::try_from(triangle)
                .ok()
                .and_then(|triangle| excluded.get_mut(triangle))
            {
                *marker = true;
            }
        }
    }
    Ok(excluded)
}

/// Whether a selection is a `proxy:` one, by its name.
fn is_proxy(name: &str) -> bool {
    crate::measure::proxy_path(name).is_some()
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
