//! The movement of a model: its points, its animation frames and its normals.
//!
//! [`Movement`] is a matrix, an offset, the LODs and the selection that a movement applies to.
//! [`P3D::apply_movement`] applies it to a model. [`P3D::transform`] turns, mirrors and scales a
//! whole model, and [`P3D::convert_from_blender`] converts the axes of a whole model.
//!
//! A movement whose rotation is the identity leaves the normals as they are. Else a normal turns
//! and keeps the length that it had. With a selection, a corner whose point does not move keeps
//! the normal that it had, so one normal of the model can become two.

use std::collections::BTreeMap;
use std::io::Error;

use super::super::check::parts::{cross, dot, length, sub};
use super::super::proxy::{frame_of, narrow_value, triangle_of};
use super::{
    Data, LOD, P3D, Pick, TagData, Tags, Touch, Weights, normal_key, picked_faces, refused,
};
use crate::error::printable;
use crate::measure::proxy_path;

/// What [`P3D::apply_movement`] does: each point `p` becomes `matrix * p + offset`.
///
/// The movement turns each normal by the rotation of `matrix`, which has no scale: the normal
/// keeps the length that it had. A movement whose rotation is the identity does not touch the
/// normals at all.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Movement {
    /// The matrix: the row `i` of it is the row `i` of the matrix, and `p` is a column vector.
    pub matrix: [[f64; 3]; 3],
    /// The offset in metres, which the movement adds after the matrix.
    pub offset: [f64; 3],
    /// The indices of the LODs that the movement changes; `None` for all LODs.
    pub lods: Option<Vec<usize>>,
    /// The name of the selection whose points move; `None` for all points.
    pub selection: Option<String>,
    /// Whether a point with the weight `w` goes the share `w` of the way, and not all of it.
    pub weighted: bool,
}

impl Movement {
    /// A movement of all LODs and of all points: `p` becomes `matrix * p + offset`.
    #[must_use]
    pub fn new(matrix: [[f64; 3]; 3], offset: [f64; 3]) -> Movement {
        Movement {
            matrix,
            offset,
            lods: None,
            selection: None,
            weighted: false,
        }
    }
}

/// Whether `matrix` turns or mirrors, and not only scales: a value off the diagonal is not zero,
/// or a value of the diagonal is not 1.
fn turns(matrix: &[[f64; 3]; 3]) -> bool {
    let same = |value: f64, wanted: f64| (value + 0.0).to_bits() == (wanted + 0.0).to_bits();
    matrix.iter().enumerate().any(|(row, line)| {
        line.iter()
            .enumerate()
            .any(|(column, &value)| !same(value, if row == column { 1.0 } else { 0.0 }))
    })
}

/// The share of the movement of each point of `lod`, and whether the LOD has the selection.
///
/// Without a selection each point goes all the way. A point whose weight byte is 0 is in no
/// selection and does not move.
fn point_shares(lod: &LOD, movement: &Movement) -> Result<(bool, Vec<f64>), Error> {
    let Some(name) = movement.selection.as_deref() else {
        return Ok((true, vec![1.0; lod.points.len()]));
    };
    let Some(weights) = lod.selection(name)? else {
        return Ok((false, Vec::new()));
    };
    let share = |byte: u8| {
        if byte == 0 {
            0.0
        } else if movement.weighted {
            f64::from(Weights::weight(byte))
        } else {
            1.0
        }
    };
    Ok((true, weights.points.iter().copied().map(share).collect()))
}

/// The matrix times the column vector, and then the offset.
fn placed(matrix: &[[f64; 3]; 3], offset: &[f64; 3], vector: (f32, f32, f32)) -> [f64; 3] {
    let at = apply(matrix, vector);
    std::array::from_fn(|axis| {
        at.get(axis).copied().unwrap_or_default() + offset.get(axis).copied().unwrap_or_default()
    })
}

/// The position that the point `old` gets when it goes the share `share` of the way.
///
/// # Errors
///
/// Returns an error of kind `InvalidInput` if a point that is finite gets a position that does
/// not fit in `f32`. The message names the LOD `lod`.
fn moved_point(
    movement: &Movement,
    old: (f32, f32, f32),
    share: f64,
    lod: &str,
) -> Result<(f32, f32, f32), Error> {
    let target = placed(&movement.matrix, &movement.offset, old);
    let new = if share >= 1.0 {
        target
    } else {
        let from = <[f32; 3]>::from(old).map(f64::from);
        let between = sub(target, from);
        std::array::from_fn(|axis| {
            from.get(axis).copied().unwrap_or_default()
                + share * between.get(axis).copied().unwrap_or_default()
        })
    };
    let narrow: [f32; 3] = new.map(narrow_value);
    let finite = |values: [f32; 3]| values.iter().all(|value| value.is_finite());
    if finite(old.into()) && !finite(narrow) {
        return Err(refused(format!(
            "LOD {lod}: a point gets a position that does not fit in f32"
        )));
    }
    Ok(narrow.into())
}

/// `vector` with the length `wanted`. A vector whose length is 0 or is not finite stays as it is.
fn with_length(vector: [f64; 3], wanted: f64) -> [f64; 3] {
    let size = length(vector);
    if size > 0.0 && size.is_finite() {
        vector.map(|value| value * (wanted / size))
    } else {
        vector
    }
}

/// The normal `old` turned by the rotation of `unit` and the share `share` of the way, with the
/// length that `old` has. A normal without a length stays as it is, and so does one that has none
/// after a part of the way. `unit` can have a scale, which has no effect.
fn turned_normal(old: (f32, f32, f32), share: f64, unit: &[[f64; 3]; 3]) -> (f32, f32, f32) {
    let from = <[f32; 3]>::from(old).map(f64::from);
    let size = length(from);
    // Without the scale of `unit`, so that the share is a share of the turn.
    let target = with_length(apply(unit, old), size);
    if share >= 1.0 {
        return if size > 0.0 {
            target.map(narrow_value).into()
        } else {
            old
        };
    }
    let between = sub(target, from);
    let mixed = std::array::from_fn(|axis| {
        from.get(axis).copied().unwrap_or_default()
            + share * between.get(axis).copied().unwrap_or_default()
    });
    if length(mixed) <= 0.0 {
        return old;
    }
    with_length(mixed, size).map(narrow_value).into()
}

/// Turns the normals of a LOD: each one of them without a selection, else the normals of the
/// corners that move. A corner that does not move keeps the index of its normal, so a normal that
/// two corners share can become two normals.
///
/// # Errors
///
/// Returns an error of kind `InvalidInput` if an index of a new normal does not fit in 32 bits.
fn turn_normals(lod: &mut LOD, unit: &[[f64; 3]; 3], shares: Option<&[f64]>) -> Result<(), Error> {
    let Some(shares) = shares else {
        for normal in &mut lod.face_normals {
            *normal = turned_normal(*normal, 1.0, unit);
        }
        return Ok(());
    };
    let name = lod.name();
    let old = lod.face_normals.clone();
    let mut normals = old.clone();
    // The new normal of each (index of the old normal, share): so the number of the new normals
    // stays low, and two corners that share a normal and a share get the same normal.
    let mut keyed: BTreeMap<(u32, u64), u32> = BTreeMap::new();
    let faces = lod.faces.len();
    for face in 0..faces {
        let Some(face) = lod.faces.get_mut(face) else {
            continue;
        };
        for vertex in &mut face.vertices {
            let point = usize::try_from(vertex.point_index).unwrap_or(usize::MAX);
            let share = shares.get(point).copied().unwrap_or_default();
            if share <= 0.0 {
                continue;
            }
            let at = usize::try_from(vertex.normal_index).unwrap_or(usize::MAX);
            let Some(&normal) = old.get(at) else {
                continue;
            };
            let value = turned_normal(normal, share, unit);
            if normal_key(value) == normal_key(normal) {
                continue;
            }
            let key = (vertex.normal_index, share.to_bits());
            let index = match keyed.entry(key) {
                std::collections::btree_map::Entry::Occupied(slot) => *slot.get(),
                std::collections::btree_map::Entry::Vacant(slot) => {
                    let next = u32::try_from(normals.len()).map_err(|_| {
                        refused(format!("LOD {name}: the LOD has too many normals"))
                    })?;
                    normals.push(value);
                    slot.insert(next);
                    next
                }
            };
            vertex.normal_index = index;
        }
    }
    lod.face_normals = normals;
    Ok(())
}

/// The triangle of a proxy before the movement, for [`check_shapes`].
struct ProxyShape {
    /// The name of the selection.
    name: String,
    /// The points of the triangle, in the order of its corners.
    points: [usize; 3],
    /// The corners in the order anchor, +y, +z. [`None`] if the order is not clear.
    order: Option<[usize; 3]>,
}

/// The coordinates of the three points.
fn corners_of(lod: &LOD, points: [usize; 3]) -> [[f64; 3]; 3] {
    points.map(|point| {
        lod.points.get(point).map_or([f64::NAN; 3], |point| {
            <[f32; 3]>::from(point.coords).map(f64::from)
        })
    })
}

/// The triangles of the proxies of `lod`. A triangle without area is not in the list.
fn proxy_shapes(lod: &LOD) -> Vec<ProxyShape> {
    let counts = lod.counts();
    lod.taggs
        .iter()
        .filter(|tagg| tagg.active != 0 && proxy_path(&tagg.name).is_some())
        .filter_map(|tagg| {
            // a selection that has not the shape of a proxy is no proxy
            let (_, points) = triangle_of(lod, tagg, counts).ok()?;
            let (order, _, ambiguous) = frame_of(corners_of(lod, points))?;
            Some(ProxyShape {
                name: tagg.name.clone(),
                points,
                order: (!ambiguous).then_some(order),
            })
        })
        .collect()
}

/// Refuses a movement after which the reader finds no axes, or other axes, in the triangle of a
/// proxy. The step of `f32` is large far from the zero, so a small triangle can lose its shape.
fn check_shapes(lod: &LOD, shapes: &[ProxyShape]) -> Result<(), Error> {
    for shape in shapes {
        let new = frame_of(corners_of(lod, shape.points)).map(|(order, _, _)| order);
        let same = new.is_some_and(|new| shape.order.is_none_or(|old| old == new));
        if !same {
            return Err(refused(format!(
                "LOD {}: proxy \"{}\": the rounding of f32 at the new position changes the shape \
                 of its triangle, which is too small there",
                lod.name(),
                printable(&shape.name)
            )));
        }
    }
    Ok(())
}

/// Refuses a proxy triangle that the selection takes only in part. With `weighted`, it also
/// refuses a triangle whose points have weights that differ, and, if the movement turns, a
/// triangle that goes only a part of the way: the triangle would lose its shape.
fn check_proxies(lod: &LOD, shares: &[f64], weighted: bool, turn: bool) -> Result<(), Error> {
    let counts = lod.counts();
    for tagg in &lod.taggs {
        if tagg.active == 0 || proxy_path(&tagg.name).is_none() {
            continue;
        }
        let Ok((_, points)) = triangle_of(lod, tagg, counts) else {
            continue;
        };
        let weights: Vec<f64> = points
            .iter()
            .map(|&point| shares.get(point).copied().unwrap_or_default())
            .collect();
        let inside = weights.iter().filter(|&&share| share > 0.0).count();
        let context = || format!("LOD {}: proxy \"{}\"", lod.name(), printable(&tagg.name));
        if inside != 0 && inside != weights.len() {
            return Err(refused(format!(
                "{}: the selection takes only a part of its triangle",
                context()
            )));
        }
        if weighted && inside == weights.len() {
            let first = weights.first().copied().unwrap_or_default().to_bits();
            if weights.iter().any(|share| share.to_bits() != first) {
                return Err(refused(format!(
                    "{}: the weights of its points differ, so the weighted movement would change \
                     the shape of its triangle",
                    context()
                )));
            }
            // a part of the way to a turned position is nearer to the axis of the turn
            if turn && weights.iter().any(|&share| share < 1.0) {
                return Err(refused(format!(
                    "{}: its points have a weight below 1, so the weighted turn would change the \
                     shape of its triangle",
                    context()
                )));
            }
        }
    }
    Ok(())
}

impl P3D {
    /// Turns, scales and moves the points of the LODs that `movement` names: each point `p`
    /// becomes `matrix * p + offset`, with `p` as a column vector.
    ///
    /// The matrix must be a rotation or a reflection times one scale above 0. The points and the
    /// animation frames of each LOD go through the matrix and the offset. Each normal turns by the
    /// rotation of the matrix, without its scale, and keeps the length that it had; a zero normal
    /// stays. Masses, UVs, properties and the order of the corners do not change. A reflection (a
    /// negative determinant) also reverses the order of the corners of each face, with their UVs,
    /// so that the faces and the normals still point to the same side of a solid, and it needs no
    /// selection.
    ///
    /// With a selection, only its points move. A point with a weight byte of 0 does not move and
    /// keeps its bytes. With `weighted`, a point with the weight `w` goes the share `w` of the way
    /// and its normal is `n + w * (R * n - n)` with the length of `n`. Without `weighted`, each
    /// point of the selection moves all the way. A proxy moves with its triangle, so a selection
    /// that takes only a part of the triangle of a proxy is an error. With `weighted`, a proxy can
    /// move and scale a part of the way, but not turn a part of the way.
    ///
    /// The edit reads each LOD before it changes the first one, so a model does not change when a
    /// part of the movement fails.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` if the matrix has a value that is not finite, has
    /// the scale 0, or is not a rotation or reflection times one scale (relative tolerance 1e-6);
    /// if the offset is not finite; if the movement names a LOD that the model does not have; if
    /// the selection is in none of these LODs; if a reflection comes with a selection; if a proxy
    /// triangle is only in part in the selection, or a weighted movement would change its shape; if
    /// the rounding to `f32` changes the shape of a proxy triangle; or if a finite point gets a
    /// position that does not fit in `f32`.
    ///
    /// Returns an error of kind `InvalidData` if the edit cannot keep a tag: an `#Animation#` that
    /// does not decode and, for a reflection, a `#UVSet#` that does not decode or an unknown
    /// `#...#` tag.
    pub fn apply_movement(&mut self, movement: &Movement) -> Result<usize, Error> {
        let (unit, reflection) = similarity(&movement.matrix)?;
        if !movement.offset.iter().all(|value| value.is_finite()) {
            return Err(refused("the offset of the movement is not a finite number"));
        }
        if reflection && movement.selection.is_some() {
            return Err(refused(
                "a reflection and a selection do not go together: the edit would reverse the \
                 corners of the faces of one part only",
            ));
        }
        let lods = self.movement_lods(movement)?;
        let turn = turns(&unit);
        // Each LOD is read and moved before it is put back: a failure changes nothing.
        let mut moved_lods = self.lods.clone();
        let mut moved = 0usize;
        let mut found = movement.selection.is_none();
        for &index in &lods {
            let name = self.lods.get(index).map_or_else(String::new, LOD::name);
            let Some(lod) = moved_lods.get_mut(index) else {
                continue;
            };
            let (has, shares) = point_shares(lod, movement)?;
            if !has {
                continue;
            }
            found = true;
            if movement.selection.is_some() {
                check_proxies(lod, &shares, movement.weighted, turn)?;
            }
            let touch = if reflection {
                Touch::Corners
            } else {
                Touch::Points
            };
            let mut tags = Tags::read(lod, touch)?;
            let triangles = proxy_shapes(lod);
            let mut count = 0usize;
            for (index, &share) in shares.iter().enumerate() {
                if share <= 0.0 {
                    continue;
                }
                let Some(point) = lod.points.get_mut(index) else {
                    continue;
                };
                point.coords = moved_point(movement, point.coords, share, &name)?;
                count = count.saturating_add(1);
            }
            check_shapes(lod, &triangles)?;
            tags.map_frames(|index, position| {
                let share = shares.get(index).copied().unwrap_or_default();
                if share <= 0.0 {
                    return Ok(position);
                }
                moved_point(movement, position, share, &name)
            })?;
            if turn {
                let selection = movement.selection.as_ref().map(|_| shares.as_slice());
                turn_normals(lod, &unit, selection)?;
            }
            if reflection {
                // Mirroring keeps the faces and the normals on the same side of a solid when the
                // order of the corners turns round.
                let picks: Vec<Pick> = lod
                    .faces
                    .iter()
                    .enumerate()
                    .map(|(face, old)| Pick {
                        face,
                        corners: (0..old.vertices.len()).rev().collect(),
                    })
                    .collect();
                tags.pick_faces(&picks);
                lod.faces = picked_faces(&lod.faces, &picks);
            }
            tags.write(lod)?;
            moved = moved.saturating_add(count);
        }
        if !found {
            return Err(refused(format!(
                "the selection \"{}\" is in none of the LODs of the movement",
                printable(movement.selection.as_deref().unwrap_or_default())
            )));
        }
        self.lods = moved_lods;
        Ok(moved)
    }

    /// The indices of the LODs that `movement` names, each one time, in file order.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` if the movement names a LOD that the model does not
    /// have.
    fn movement_lods(&self, movement: &Movement) -> Result<Vec<usize>, Error> {
        let Some(wanted) = movement.lods.as_ref() else {
            return Ok((0..self.lods.len()).collect());
        };
        let mut lods = Vec::with_capacity(wanted.len());
        for &index in wanted {
            if index >= self.lods.len() {
                return Err(refused(format!(
                    "the movement names LOD {index}, but the model has {} LODs",
                    self.lods.len()
                )));
            }
            lods.push(index);
        }
        lods.sort_unstable();
        lods.dedup();
        Ok(lods)
    }
}

/// `matrix` without its scale, so that no result of it can overflow, and whether it is a
/// reflection.
fn similarity(matrix: &[[f64; 3]; 3]) -> Result<([[f64; 3]; 3], bool), Error> {
    let values = matrix.iter().flatten();
    if !values.clone().all(|value| value.is_finite()) {
        return Err(refused("the matrix has a value that is not finite"));
    }
    let largest = values.fold(0.0f64, |largest, value| largest.max(value.abs()));
    // All values are finite here.
    if largest <= 0.0 {
        return Err(refused("the matrix has the scale 0"));
    }
    let unit = matrix.map(|row| row.map(|value| value / largest));
    let [a, b, c] = unit;
    let columns = [0, 1, 2].map(|i| [a, b, c].map(|row| row.get(i).copied().unwrap_or_default()));
    let [first, second, third] = columns;
    // The square of the scale of `unit`, which is at least 1/3: one value of `unit` is 1.
    let square = (dot(first, first) + dot(second, second) + dot(third, third)) / 3.0;
    let similar = columns.iter().enumerate().all(|(i, &left)| {
        columns.iter().enumerate().all(|(j, &right)| {
            let want = if i == j { square } else { 0.0 };
            (dot(left, right) - want).abs() <= 1e-6 * square
        })
    });
    if !similar {
        return Err(refused(
            "the matrix is not a rotation or a reflection times one scale",
        ));
    }
    Ok((unit, dot(first, cross(second, third)) < 0.0))
}

/// The matrix times the column vector.
fn apply(matrix: &[[f64; 3]; 3], vector: (f32, f32, f32)) -> [f64; 3] {
    let vector = <[f32; 3]>::from(vector).map(f64::from);
    matrix.map(|row| dot(row, vector))
}

impl LOD {
    /// A copy of the LOD with each point of the model and of the animation frames through
    /// `point`, and each normal through `normal`. With `reverse`, each face gets its corners in
    /// reverse order, with their UVs.
    fn mapped(
        &self,
        point: impl Fn((f32, f32, f32)) -> Result<(f32, f32, f32), Error>,
        normal: impl Fn((f32, f32, f32)) -> (f32, f32, f32),
        reverse: bool,
    ) -> Result<LOD, Error> {
        let touch = if reverse {
            Touch::Corners
        } else {
            Touch::Points
        };
        let mut lod = self.clone();
        let mut tags = Tags::read(&lod, touch)?;
        for old in &mut lod.points {
            old.coords = point(old.coords)?;
        }
        tags.map_frames(|_, position| point(position))?;
        for old in &mut lod.face_normals {
            *old = normal(*old);
        }
        if reverse {
            let picks: Vec<Pick> = lod
                .faces
                .iter()
                .enumerate()
                .map(|(face, old)| Pick {
                    face,
                    corners: (0..old.vertices.len()).rev().collect(),
                })
                .collect();
            tags.pick_faces(&picks);
            lod.faces = picked_faces(&lod.faces, &picks);
        }
        tags.write(&mut lod)?;
        Ok(lod)
    }
}

impl Tags {
    /// Changes the positions of each animation frame. `map` gets the index of the point and its
    /// position.
    fn map_frames(
        &mut self,
        map: impl Fn(usize, (f32, f32, f32)) -> Result<(f32, f32, f32), Error>,
    ) -> Result<(), Error> {
        for entry in &mut self.entries {
            if let Data::Typed(TagData::Animation { points, .. }) = &mut entry.data {
                for (index, point) in points.iter_mut().enumerate() {
                    *point = map(index, *point)?;
                }
                entry.changed = true;
            }
        }
        Ok(())
    }
}

impl P3D {
    /// Turns, mirrors and scales the model: each point `p` becomes `matrix * p`, with `p` as a
    /// column vector, so `matrix[i]` is row `i`.
    ///
    /// The matrix must be a rotation or a reflection times one scale. The points and the
    /// animation frames of each LOD go through the matrix. The normals go through it and get the
    /// length 1; a zero normal stays. A reflection (a negative determinant) also reverses the
    /// order of the corners of each face, with their UVs, so that the faces and the normals still
    /// point to the same side of a solid. Properties such as `autocenter` and the masses do not
    /// change. The edit reads all LODs before it changes the first one.
    ///
    /// A proxy moves with its triangle. The frame that the triangle gives is always a rotation,
    /// so a reflection does not mirror the attached model. A scale changes the position and
    /// [`Proxy::size`](crate::p3d::Proxy::size) of a proxy, but not the size of the attached model.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` if the matrix has a value that is not finite, has
    /// the scale 0, or is not a rotation or reflection times one scale (relative tolerance
    /// 1e-6). It also returns this error if a finite point gets a position that does not fit in
    /// `f32`. Returns an error of kind `InvalidData` if the edit cannot keep a tag: an
    /// `#Animation#` that does not decode and, for a reflection, a `#UVSet#` that does not decode
    /// or an unknown `#...#` tag.
    pub fn transform(&mut self, matrix: &[[f64; 3]; 3]) -> Result<(), Error> {
        let (unit, reflection) = similarity(matrix)?;
        let lods = self
            .lods
            .iter()
            .map(|lod| {
                let point = |old: (f32, f32, f32)| {
                    let new = apply(matrix, old).map(narrow_value);
                    let finite = |values: [f32; 3]| values.iter().all(|value| value.is_finite());
                    if finite(old.into()) && !finite(new) {
                        return Err(refused(format!(
                            "LOD {}: a point gets a position that does not fit in f32",
                            lod.name()
                        )));
                    }
                    Ok(new.into())
                };
                let normal = |old: (f32, f32, f32)| {
                    let new = apply(&unit, old);
                    let size = length(new);
                    if size > 0.0 && size.is_finite() {
                        new.map(|value| narrow_value(value / size)).into()
                    } else if size <= 0.0 {
                        old
                    } else {
                        new.map(narrow_value).into()
                    }
                };
                lod.mapped(point, normal, reflection)
            })
            .collect::<Result<Vec<_>, Error>>()?;
        self.lods = lods;
        Ok(())
    }

    /// Converts a model with the axes of Blender to the axes of DayZ.
    ///
    /// Each point `(x, y, z)` of each LOD and of each animation frame becomes `(x, z, y)`. Each
    /// normal `(x, y, z)` becomes `(-x, -z, -y)`, with the same length. The order of the corners
    /// does not change. Thus faces and normals that point out of a solid in Blender point into it
    /// in DayZ. The edit reads all LODs before it changes the first one.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidData` if an `#Animation#` does not decode.
    pub fn convert_from_blender(&mut self) -> Result<(), Error> {
        let lods = self
            .lods
            .iter()
            .map(|lod| lod.mapped(|(x, y, z)| Ok((x, z, y)), |(x, y, z)| (-x, -z, -y), false))
            .collect::<Result<Vec<_>, Error>>()?;
        self.lods = lods;
        Ok(())
    }
}
