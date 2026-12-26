//! A box as a component of a collision LOD.
//!
//! A box has eight points and six quads. The points are in a new selection `Component` and a
//! number, with the weight 1, and the points of the box are in no other selection. The faces and
//! the normals of a box point into the solid, as an MLOD needs.
//!
//! The box of the faces of a LOD, [`LOD::face_box`], is the shape of a visual LOD, so that a
//! collision LOD can take it.

use std::collections::BTreeSet;
use std::io::Error;

use crate::error::printable;
use crate::p3d::check::parts::{self, Mesh, proxy_faces};
use crate::p3d::{Face, LOD, LodKind, Point, Vertex};

use super::{Tags, Touch, refused};

/// The smallest side of a box, in metres. A thinner box has no collision.
const MIN_SIDE: f64 = 1.0e-3;

/// The smallest share of the longest side that each side of a box must have.
const MIN_SHARE: f64 = 1.0e-3;

/// The points of a box. The bit 2 of an index selects the largest x, the bit 1 the largest y and
/// the bit 0 the largest z.
const CORNERS: usize = 8;

/// The faces of a box, each with its inward normal. The normal of a face points into the solid,
/// as the order of its corners does.
const QUADS: [([u32; 4], [f32; 3]); 6] = [
    ([2, 3, 1, 0], [1.0, 0.0, 0.0]),
    ([5, 7, 6, 4], [-1.0, 0.0, 0.0]),
    ([1, 5, 4, 0], [0.0, 1.0, 0.0]),
    ([6, 7, 3, 2], [0.0, -1.0, 0.0]),
    ([4, 6, 2, 0], [0.0, 0.0, 1.0]),
    ([3, 7, 5, 1], [0.0, 0.0, -1.0]),
];

/// The corner of the box with this index.
fn corner(min: [f32; 3], max: [f32; 3], index: usize) -> [f32; 3] {
    std::array::from_fn(|axis| {
        let bit = 2usize.saturating_sub(axis);
        let (low, high) = (
            min.get(axis).copied().unwrap_or_default(),
            max.get(axis).copied().unwrap_or_default(),
        );
        if index >> bit & 1 == 0 { low } else { high }
    })
}

/// The eight corners of the box.
fn corners(min: [f32; 3], max: [f32; 3]) -> impl Iterator<Item = [f32; 3]> {
    (0..CORNERS).map(move |index| corner(min, max, index))
}

/// The two opposite corners, the smallest one first, axis by axis.
fn sorted(a: [f32; 3], b: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let (mut min, mut max) = ([0.0f32; 3], [0.0f32; 3]);
    let axes = min.iter_mut().zip(&mut max).zip(a.iter().zip(&b));
    for ((low, high), (first, second)) in axes {
        *low = first.min(*second);
        *high = first.max(*second);
    }
    (min, max)
}

/// The length of each side of the box, in metres.
fn sides(min: [f32; 3], max: [f32; 3]) -> [f32; 3] {
    let mut sides = [0.0f32; 3];
    for (side, (low, high)) in sides.iter_mut().zip(min.iter().zip(&max)) {
        *side = high - low;
    }
    sides
}

/// The distance of the corner that is the farthest from the zero, at least 1.
fn reach(min: [f32; 3], max: [f32; 3]) -> f32 {
    corners(min, max)
        .flatten()
        .map(f32::abs)
        .fold(1.0f32, f32::max)
}

/// The digits of a name `component` and digits, without regard to case.
fn component_digits(name: &str) -> Option<&str> {
    let (prefix, rest) = name.split_at_checked("component".len())?;
    let digits = !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit());
    (prefix.eq_ignore_ascii_case("component") && digits).then_some(rest)
}

/// The name of the next free component: `Component` and the smallest number from 1 that no active
/// selection `Component` and digits uses, with at least two digits.
fn free_component(lod: &LOD) -> Option<String> {
    let mut used = BTreeSet::new();
    for tagg in &lod.taggs {
        if tagg.active == 0 {
            continue;
        }
        if let Some(digits) = component_digits(&tagg.name)
            && let Ok(number) = digits.parse::<u32>()
        {
            used.insert(number);
        }
    }
    (1..=u32::MAX)
        .find(|number| !used.contains(number))
        .map(|number| format!("Component{number:02}"))
}

/// The first index of the points, the faces and the normals of a new box. `None` when an index
/// would not fit in 32 bits.
fn first_indices(lod: &LOD) -> Option<(u32, u32, u32)> {
    let first = |count: usize, more: u32| {
        u32::try_from(count)
            .ok()
            .filter(|first| first.checked_add(more).is_some())
    };
    Some((
        first(lod.points.len(), 7)?,
        first(lod.faces.len(), 5)?,
        first(lod.face_normals.len(), 5)?,
    ))
}

/// Adds the eight points, the six quads and their normals of the box to the LOD.
fn put_box(lod: &mut LOD, min: [f32; 3], max: [f32; 3], material: &str, first: (u32, u32)) {
    let (first_point, first_normal) = first;
    for at in corners(min, max) {
        let mut point = Point::new();
        point.coords = at.into();
        lod.points.push(point);
    }
    for (normal_index, &([a, b, c, d], normal)) in (first_normal..).zip(QUADS.iter()) {
        let mut face = Face::new();
        for point in [a, b, c, d] {
            let mut vertex = Vertex::new();
            vertex.point_index = first_point.saturating_add(point);
            vertex.normal_index = normal_index;
            face.vertices.push(vertex);
        }
        face.material = material.to_string();
        lod.faces.push(face);
        lod.face_normals.push(normal.into());
    }
}

/// Whether the file keeps the box thick enough to be a solid at its place.
fn solid(min: [f32; 3], max: [f32; 3], resolution: f32) -> bool {
    let mut trial = LOD::new(resolution);
    put_box(&mut trial, min, max, "", (0, 0));
    parts::parts(&Mesh::without(&trial, &[]))
        .iter()
        .all(|part| part.closed)
}

impl LOD {
    /// Adds a box between the two opposite corners `a` and `b` as the next free component, and
    /// returns its name, `Component` and a number with at least two digits.
    ///
    /// The box has eight points and six quads. The faces and their normals point into the solid.
    /// Each face has `material`, and no texture. The points of the box get the mass 0 and are in
    /// no other selection. The new selection holds the eight points and the six faces, each with
    /// the weight 1.
    ///
    /// The number is the smallest from 1 that no active selection `Component` and digits uses, and
    /// names that differ in case are the same component.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` in these cases:
    ///
    /// - The LOD is not a Geometry, View Geometry or Fire Geometry LOD.
    /// - A corner is not finite.
    /// - `material` contains a NUL.
    /// - A side is not above 1 mm, or is below 1/1000 of the longest side.
    /// - The rounding of the file makes the box flat at its distance from the zero.
    /// - An index of the LOD does not fit in 32 bits.
    ///
    /// Returns an error of kind `InvalidData` if the edit cannot keep a tag: a tag that depends on
    /// the counts and does not decode, or an unknown `#...#` tag.
    pub fn add_box(&mut self, a: [f32; 3], b: [f32; 3], material: &str) -> Result<String, Error> {
        if !self.kind().is_some_and(LodKind::is_collision) {
            return Err(refused(format!(
                "LOD {}: a box goes in a Geometry, View Geometry or Fire Geometry LOD",
                self.name()
            )));
        }
        if !a.iter().chain(&b).all(|value| value.is_finite()) {
            return Err(refused(format!(
                "LOD {}: the corners of a box must be finite numbers",
                self.name()
            )));
        }
        if material.contains('\0') {
            return Err(refused(format!(
                "LOD {}: the material \"{}\" contains a NUL",
                self.name(),
                printable(material)
            )));
        }
        let (min, max) = sorted(a, b);
        let lengths = sides(min, max);
        let longest = lengths.iter().copied().fold(0.0f32, f32::max);
        for &side in &lengths {
            if f64::from(side) <= MIN_SIDE {
                return Err(refused(format!(
                    "LOD {}: a side of the box is {side} m, which is not above 1 mm",
                    self.name()
                )));
            }
            if f64::from(side) < f64::from(longest) * MIN_SHARE {
                return Err(refused(format!(
                    "LOD {}: the side {side} m is below 1/1000 of the longest side {longest} m",
                    self.name()
                )));
            }
        }
        if !solid(min, max, self.resolution) {
            return Err(refused(format!(
                "LOD {}: the rounding of the file makes the box flat at {} m from the zero",
                self.name(),
                reach(min, max)
            )));
        }
        let name = free_component(self).ok_or_else(|| {
            refused(format!(
                "LOD {}: no number for a component is free",
                self.name()
            ))
        })?;
        let (first_point, first_face, first_normal) = first_indices(self).ok_or_else(|| {
            refused(format!(
                "LOD {}: the LOD has too many points, faces or normals",
                self.name()
            ))
        })?;

        let mut tags = Tags::read(self, Touch::Counts)?;
        for at in corners(min, max) {
            tags.add_point(at.into());
        }
        for _ in &QUADS {
            tags.add_face(4);
        }
        tags.write(self)?;
        put_box(self, min, max, material, (first_point, first_normal));

        let points: Vec<u32> = (first_point..).take(CORNERS).collect();
        let faces: Vec<u32> = (first_face..).take(QUADS.len()).collect();
        self.set_selection(&name, &points, &faces, 1.0)?;
        Ok(name)
    }

    /// The box of the faces of the LOD, without the triangles of the proxies, as two opposite
    /// corners with the smallest one first. `None` without a face with a finite point.
    #[must_use]
    pub fn face_box(&self) -> Option<([f32; 3], [f32; 3])> {
        let proxies = proxy_faces(self);
        let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        let mut found = false;
        for (index, face) in self.faces.iter().enumerate() {
            if proxies.get(index) == Some(&true) {
                continue;
            }
            for vertex in &face.vertices {
                let at = usize::try_from(vertex.point_index)
                    .ok()
                    .and_then(|point| self.points.get(point));
                let Some(at) = at else {
                    continue;
                };
                let coords: [f32; 3] = at.coords.into();
                if !coords.iter().all(|value| value.is_finite()) {
                    continue;
                }
                found = true;
                for ((low, high), value) in min.iter_mut().zip(&mut max).zip(coords) {
                    *low = low.min(value);
                    *high = high.max(value);
                }
            }
        }
        found.then_some((min, max))
    }
}
