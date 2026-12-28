//! The edits of MLOD models.
//!
//! [`LOD`] has the edits of one LOD, also of its proxies: the selections, the properties, the mass,
//! the memory points, the quads, the twins of the faces, the proxies and the boxes.
//! [`LOD::without_proxies`] gives a copy of a LOD without all its proxies.
//! [`P3D::apply_movement`] moves, turns and scales the LODs of a [`Movement`]: all of them, some of
//! them, or the points of a selection. [`P3D::copy_lod`] copies a collision LOD to another collision
//! LOD, and gives its faces a material if they have none. [`P3D::transform`] and
//! [`P3D::convert_from_blender`] change all LODs of a model.
//!
//! Each edit keeps the tags of the LOD correct: selections, masses, UV sets, sharp edges and
//! animation frames follow the points, faces and corners. An edit that fails changes nothing: it
//! does all that can fail before it changes the LOD. A tag that an edit does not change keeps its
//! bytes.
//!
//! The ideas for the edits (double-sided faces, memory points and the conversion from Blender)
//! come from [py3d-dayz](https://github.com/willy92wins/py3d-dayz) (MIT licence, Copyright (c)
//! 2017 Felix Wiegand). The file `LICENSE-py3d` in the folder of the `p3d` module holds the
//! licence text.

mod boxes;
mod movement;

use std::collections::BTreeMap;
use std::io::{Error, ErrorKind};

use super::check::parts::proxy_faces;
use super::proxy::{frame_of, narrow_value, triangle_of};
use super::{
    Face, LOD, LodKind, P3D, Point, ProxyPlacement, TagData, Tagg, Vertex, Weights, invalid,
};
use crate::error::printable;

pub use movement::Movement;

pub(super) fn refused<S: Into<String>>(msg: S) -> Error {
    Error::new(ErrorKind::InvalidInput, msg.into())
}

/// What an edit changes, and thus which tags it must be able to decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Touch {
    /// Only tags. Each tag that does not decode stays raw.
    TagsOnly,
    /// The positions of the points: `#Animation#` must decode.
    Points,
    /// The order of the corners: `#Animation#` and `#UVSet#` must decode, and there is no
    /// unknown `#...#` tag.
    Corners,
    /// The number of points or faces: each tag that depends on them must decode, and there is no
    /// unknown `#...#` tag.
    Counts,
}

/// The decoded form of a tag.
#[derive(Debug)]
enum Data {
    /// A `#Property#`, an inactive tag, an unknown tag or a tag that does not decode.
    Raw,
    /// A decoded tag other than a UV set.
    Typed(TagData),
    /// A UV set, with the pairs of each face.
    Uv {
        id: u32,
        faces: Vec<Vec<(f32, f32)>>,
    },
}

#[derive(Debug)]
struct Entry {
    /// The tag as it was.
    tagg: Tagg,
    data: Data,
    /// Whether [`Tags::write`] must encode `data`.
    changed: bool,
}

/// The tags of a LOD in their order, decoded.
#[derive(Debug)]
pub(super) struct Tags {
    entries: Vec<Entry>,
}

/// The corners (indices into the vertices of the old face) of a new face.
struct Pick {
    face: usize,
    corners: Vec<usize>,
}

/// The pairs of a UV set for each face.
fn by_face(lod: &LOD, uvs: &[(f32, f32)]) -> Vec<Vec<(f32, f32)>> {
    let mut rest = uvs.iter().copied();
    lod.faces
        .iter()
        .map(|face| rest.by_ref().take(face.vertices.len()).collect())
        .collect()
}

impl Tags {
    /// Decodes the tags of `lod` for an edit of this kind.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidData` if the edit needs a tag that does not decode, see
    /// [`Touch`]. The message names the LOD and the tag.
    pub(super) fn read(lod: &LOD, touch: Touch) -> Result<Tags, Error> {
        let counts = lod.counts();
        let mut entries = Vec::with_capacity(lod.taggs.len());
        for tagg in &lod.taggs {
            let data = if tagg.active == 0 || tagg.name == "#Property#" {
                Data::Raw
            } else {
                match TagData::decode(tagg, counts) {
                    Ok(TagData::Other(_)) if touch >= Touch::Corners => {
                        return Err(invalid(format!(
                            "LOD {}: tag \"{}\" is not known, so this edit cannot keep it",
                            lod.name(),
                            printable(&tagg.name),
                        )));
                    }
                    Ok(TagData::Other(_)) => Data::Raw,
                    Ok(TagData::UvSet { id, uvs }) => Data::Uv {
                        id,
                        faces: by_face(lod, &uvs),
                    },
                    Ok(data) => Data::Typed(data),
                    Err(error) => {
                        let needed = match tagg.name.as_str() {
                            "#Animation#" => touch >= Touch::Points,
                            "#UVSet#" => touch >= Touch::Corners,
                            _ => touch == Touch::Counts,
                        };
                        if needed {
                            return Err(invalid(format!("LOD {}: {error}", lod.name())));
                        }
                        Data::Raw
                    }
                }
            };
            entries.push(Entry {
                tagg: tagg.clone(),
                data,
                changed: false,
            });
        }
        Ok(Tags { entries })
    }

    /// Puts the tags back into `lod`. Only the changed ones are encoded.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`TagData::encode`], and then `lod` does not change.
    pub(super) fn write(self, lod: &mut LOD) -> Result<(), Error> {
        let taggs = self
            .entries
            .into_iter()
            .map(|entry| {
                let mut tagg = entry.tagg;
                if entry.changed {
                    tagg.data = match entry.data {
                        Data::Raw => tagg.data,
                        Data::Typed(data) => data.encode()?,
                        Data::Uv { id, faces } => TagData::UvSet {
                            id,
                            uvs: faces.concat(),
                        }
                        .encode()?,
                    };
                }
                Ok(tagg)
            })
            .collect::<Result<Vec<_>, Error>>()?;
        lod.taggs = taggs;
        Ok(())
    }

    /// One flag for each point: a face other than `own_face`, a selection that `own` does not
    /// accept, or a sharp edge uses it. `#Selected#`, `#Lock#` and `#Hide#` do not use a point.
    ///
    /// # Errors
    ///
    /// A selection or sharp edges that do not decode can use each point. The error is the name of
    /// such a tag.
    fn used_points(
        &self,
        lod: &LOD,
        own_face: Option<usize>,
        own: impl Fn(usize, &Tagg) -> bool,
    ) -> Result<Vec<bool>, String> {
        let mut used = vec![false; lod.points.len()];
        let mut mark = |point: usize| {
            if let Some(used) = used.get_mut(point) {
                *used = true;
            }
        };
        for (index, face) in lod.faces.iter().enumerate() {
            if Some(index) != own_face {
                for vertex in &face.vertices {
                    mark(usize::try_from(vertex.point_index).unwrap_or(usize::MAX));
                }
            }
        }
        for (index, Entry { tagg, data, .. }) in self.entries.iter().enumerate() {
            if tagg.active == 0 || own(index, tagg) {
                continue;
            }
            if tagg.is_selection() {
                let Data::Typed(TagData::Weights(weights)) = data else {
                    return Err(tagg.name.clone());
                };
                weights.point_indices().for_each(&mut mark);
            } else if tagg.name == "#SharpEdges#" {
                let Data::Typed(TagData::SharpEdges(edges)) = data else {
                    return Err(tagg.name.clone());
                };
                for &point in edges.iter().flatten() {
                    mark(usize::try_from(point).unwrap_or(usize::MAX));
                }
            }
        }
        Ok(used)
    }

    /// The name of the first active selection other than the tag `own` that has this point.
    fn selection_of(&self, point: usize, own: usize) -> Option<&str> {
        self.entries
            .iter()
            .enumerate()
            .filter(|&(index, entry)| {
                index != own && entry.tagg.active != 0 && entry.tagg.is_selection()
            })
            .find(|(_, entry)| {
                matches!(&entry.data, Data::Typed(TagData::Weights(weights))
                    if weights.points.get(point).is_some_and(|&byte| byte != 0))
            })
            .map(|(_, entry)| entry.tagg.name.as_str())
    }

    /// The index of the first active tag with exactly this name.
    fn position(&self, name: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.tagg.active != 0 && entry.tagg.name == name)
    }

    /// The points of the selection `name` that nothing else uses, in ascending order, see
    /// [`Tags::used_points`].
    fn free_points(&self, lod: &LOD, name: &str) -> Vec<usize> {
        // A tag that does not decode can use each point. Then there is no free point, and an edit
        // that adds a point fails on the counts, which names the tag.
        let Ok(used) = self.used_points(lod, None, |_, tagg| tagg.name == name) else {
            return Vec::new();
        };
        let Some(Data::Typed(TagData::Weights(weights))) = self
            .position(name)
            .and_then(|index| self.entries.get(index))
            .map(|entry| &entry.data)
        else {
            return Vec::new();
        };
        weights
            .point_indices()
            .filter(|&point| used.get(point) == Some(&false))
            .collect()
    }

    /// The points of the selection `name`, in ascending order.
    fn selection_points(&self, name: &str) -> Vec<usize> {
        match self
            .position(name)
            .and_then(|index| self.entries.get(index))
            .map(|entry| &entry.data)
        {
            Some(Data::Typed(TagData::Weights(weights))) => weights.point_indices().collect(),
            _ => Vec::new(),
        }
    }

    /// Gives `point` the position `position` in each animation frame.
    fn move_point(&mut self, point: usize, position: (f32, f32, f32)) {
        for entry in &mut self.entries {
            if let Data::Typed(TagData::Animation { points, .. }) = &mut entry.data
                && let Some(slot) = points.get_mut(point)
            {
                *slot = position;
                entry.changed = true;
            }
        }
    }

    /// Adds a point at the end: mass 0, weight 0, and `position` in each animation frame.
    fn add_point(&mut self, position: (f32, f32, f32)) {
        for entry in &mut self.entries {
            match &mut entry.data {
                Data::Typed(TagData::Mass(masses)) => masses.push(0.0),
                Data::Typed(TagData::Weights(weights)) => weights.points.push(0),
                Data::Typed(TagData::Animation { points, .. }) => points.push(position),
                _ => continue,
            }
            entry.changed = true;
        }
    }

    /// Adds a face with `corners` corners at the end: weight 0 and UVs (0, 0).
    fn add_face(&mut self, corners: usize) {
        for entry in &mut self.entries {
            match &mut entry.data {
                Data::Typed(TagData::Weights(weights)) => weights.faces.push(0),
                Data::Uv { faces, .. } => faces.push(vec![(0.0, 0.0); corners]),
                _ => continue,
            }
            entry.changed = true;
        }
    }

    /// Removes the points whose flag in `keep` is `false`, and gives each sharp edge the number of
    /// its point in `numbers`.
    ///
    /// No sharp edge may use a removed point: the edits keep such a point, or refuse the edit.
    fn remove_points(&mut self, keep: &[bool], numbers: &[Option<u32>]) {
        for entry in &mut self.entries {
            match &mut entry.data {
                Data::Typed(TagData::Mass(masses)) => retained(masses, keep),
                Data::Typed(TagData::Weights(weights)) => retained(&mut weights.points, keep),
                Data::Typed(TagData::Animation { points, .. }) => retained(points, keep),
                Data::Typed(TagData::SharpEdges(edges)) => {
                    for point in edges.iter_mut().flatten() {
                        *point = renumbered(*point, numbers);
                    }
                }
                _ => continue,
            }
            entry.changed = true;
        }
    }

    /// Gives each new face the weights and UVs of the corners that `picks` names.
    fn pick_faces(&mut self, picks: &[Pick]) {
        for entry in &mut self.entries {
            match &mut entry.data {
                Data::Typed(TagData::Weights(weights)) => {
                    weights.faces = picks
                        .iter()
                        .map(|pick| weights.faces.get(pick.face).copied().unwrap_or(0))
                        .collect();
                }
                Data::Uv { faces, .. } => {
                    *faces = picks
                        .iter()
                        .map(|pick| {
                            let old = faces.get(pick.face);
                            pick.corners
                                .iter()
                                .filter_map(|&corner| old?.get(corner).copied())
                                .collect()
                        })
                        .collect();
                }
                _ => continue,
            }
            entry.changed = true;
        }
    }
}

/// Removes the values whose flag in `keep` is `false`.
fn retained<T>(values: &mut Vec<T>, keep: &[bool]) {
    let mut index = 0usize;
    values.retain(|_| {
        let stays = keep.get(index).copied().unwrap_or(false);
        index = index.saturating_add(1);
        stays
    });
}

/// One flag for each of `count` points: `false` for each point of `removed`.
fn kept_points(count: usize, removed: &[usize; 3]) -> Vec<bool> {
    (0..count).map(|at| !removed.contains(&at)).collect()
}

/// The new index of each old point: `None` for a point that goes. The cost does not depend on the
/// number of removed points.
fn point_numbers(keep: &[bool]) -> Vec<Option<u32>> {
    let mut next = 0u32;
    keep.iter()
        .map(|&stays| {
            stays.then(|| {
                let at = next;
                next = next.saturating_add(1);
                at
            })
        })
        .collect()
}

/// The index of the point `point` after a removal, see [`point_numbers`]. A removed point keeps its
/// number, because no edit gives a face or a sharp edge a point that goes.
fn renumbered(point: u32, numbers: &[Option<u32>]) -> u32 {
    usize::try_from(point)
        .ok()
        .and_then(|at| numbers.get(at).copied().flatten())
        .unwrap_or(point)
}

/// The new faces of `picks`, each with the flags, texture and material of its old face.
fn picked_faces(faces: &[Face], picks: &[Pick]) -> Vec<Face> {
    picks
        .iter()
        .filter_map(|pick| {
            let old = faces.get(pick.face)?;
            let vertices = pick
                .corners
                .iter()
                .filter_map(|&corner| old.vertices.get(corner).cloned())
                .collect();
            Some(Face {
                vertices,
                flags: old.flags,
                texture: old.texture.clone(),
                material: old.material.clone(),
                spare_vertex: old
                    .spare_vertex
                    .clone()
                    .filter(|_| pick.corners.len() == old.vertices.len()),
            })
        })
        .collect()
}

/// Puts `new` in the place of the first tag that `same` accepts and removes the other such tags.
/// Without such a tag, `new` goes to the index that `at` gives.
fn put(
    taggs: &mut Vec<Tagg>,
    new: Tagg,
    same: impl Fn(&Tagg) -> bool,
    at: impl FnOnce(&[Tagg]) -> usize,
) {
    let index = taggs.iter().position(&same);
    taggs.retain(|tagg| !same(tagg));
    let index = index.unwrap_or_else(|| at(taggs)).min(taggs.len());
    taggs.insert(index, new);
}

/// Removes the tags that `same` accepts, and tells whether there was one.
fn remove(taggs: &mut Vec<Tagg>, same: impl Fn(&Tagg) -> bool) -> bool {
    let before = taggs.len();
    taggs.retain(|tagg| !same(tagg));
    taggs.len() != before
}

fn check_selection_name(name: &str) -> Result<(), Error> {
    if name.is_empty() || name.contains(['#', '\0']) {
        return Err(refused(format!(
            "\"{}\" is not the name of a selection: it is empty or has a # or a NUL",
            printable(name)
        )));
    }
    Ok(())
}

fn is_property(tagg: &Tagg, name: &str) -> bool {
    tagg.active != 0
        && tagg
            .property()
            .is_some_and(|(found, _)| found.eq_ignore_ascii_case(name))
}

/// A normal as a key of a map: -0.0 is equal to 0.0.
fn normal_key(normal: (f32, f32, f32)) -> [u32; 3] {
    // Adding 0.0 makes -0.0 to 0.0.
    [normal.0, normal.1, normal.2].map(|value| (value + 0.0).to_bits())
}

impl LOD {
    fn put_selection(&mut self, name: &str, data: Vec<u8>) {
        put(
            &mut self.taggs,
            Tagg::new(1, name, data),
            |tagg| tagg.active != 0 && tagg.name == name,
            |taggs| {
                taggs
                    .iter()
                    .position(|tagg| {
                        matches!(tagg.name.as_str(), "#Property#" | "#Mass#" | "#UVSet#")
                    })
                    .unwrap_or(taggs.len())
            },
        );
    }

    /// Makes the selection `name` of these points and faces, each with `weight`.
    ///
    /// It replaces the active selections with exactly this name. The new selection takes the
    /// place of the first of them. Without one, it goes before the first `#Property#`, `#Mass#`
    /// or `#UVSet#` tag.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` if the name is empty or has a `#` or a NUL, if an
    /// index is out of range, or if `weight` is not above 0.0 and at most 1.0.
    pub fn set_selection(
        &mut self,
        name: &str,
        points: &[u32],
        faces: &[u32],
        weight: f32,
    ) -> Result<(), Error> {
        check_selection_name(name)?;
        let context = || format!("LOD {}: selection \"{}\"", self.name(), printable(name));
        let byte = Weights::byte(weight)
            .filter(|&byte| byte != 0)
            .ok_or_else(|| {
                refused(format!(
                    "{}: the weight {weight} is not above 0 and at most 1",
                    context()
                ))
            })?;
        let bytes = |what: &str, indices: &[u32], count: usize| {
            let mut bytes = vec![0; count];
            for &index in indices {
                let slot = usize::try_from(index)
                    .ok()
                    .and_then(|index| bytes.get_mut(index))
                    .ok_or_else(|| {
                        refused(format!(
                            "{}: {what} {index} is out of range, there are {count}",
                            context()
                        ))
                    })?;
                *slot = byte;
            }
            Ok::<_, Error>(bytes)
        };
        let mut data = bytes("point", points, self.points.len())?;
        data.extend(bytes("face", faces, self.faces.len())?);
        self.put_selection(name, data);
        Ok(())
    }

    /// Removes the active selections with exactly this name, and tells whether there was one.
    pub fn remove_selection(&mut self, name: &str) -> bool {
        remove(&mut self.taggs, |tagg| {
            tagg.active != 0 && tagg.is_selection() && tagg.name == name
        })
    }

    /// Sets the property `name` to `value`. The names compare without regard to case.
    ///
    /// It replaces the active properties with this name. The new one takes the place of the first
    /// of them. Without one, it goes after the last property, or else after the last selection.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` if the name or the value contains a NUL or has
    /// more than 63 bytes.
    pub fn set_property(&mut self, name: &str, value: &str) -> Result<(), Error> {
        let data = TagData::Property {
            name: name.to_string(),
            value: value.to_string(),
        }
        .encode()
        .map_err(|error| Error::new(error.kind(), format!("LOD {}: {error}", self.name())))?;
        put(
            &mut self.taggs,
            Tagg::new(1, "#Property#", data),
            |tagg| is_property(tagg, name),
            |taggs| {
                taggs
                    .iter()
                    .rposition(|tagg| tagg.name == "#Property#")
                    .or_else(|| taggs.iter().rposition(Tagg::is_selection))
                    .map_or(taggs.len(), |index| index.saturating_add(1))
            },
        );
        Ok(())
    }

    /// Removes the active properties with this name, without regard to case, and tells whether
    /// there was one.
    pub fn remove_property(&mut self, name: &str) -> bool {
        remove(&mut self.taggs, |tagg| is_property(tagg, name))
    }

    /// Gives each point the same mass, so that the sum is `kg` (as exact as `f32` can be).
    ///
    /// The new `#Mass#` tag takes the place of the first active one. Without one, it goes before
    /// the first `#UVSet#` tag.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` if `kg` is negative or not finite, or if the LOD
    /// has no points.
    pub fn set_total_mass(&mut self, kg: f32) -> Result<(), Error> {
        if !(kg.is_finite() && kg >= 0.0) {
            return Err(refused(format!(
                "LOD {}: the mass {kg} is not a finite number of 0 or more",
                self.name()
            )));
        }
        let count = u32::try_from(self.points.len())
            .ok()
            .filter(|&count| count > 0)
            .ok_or_else(|| {
                refused(format!(
                    "LOD {}: a mass needs points, and their number must fit in 32 bits",
                    self.name()
                ))
            })?;
        let mass = narrow_value(f64::from(kg) / f64::from(count));
        let data = TagData::Mass(vec![mass; self.points.len()]).encode()?;
        put(
            &mut self.taggs,
            Tagg::new(1, "#Mass#", data),
            |tagg| tagg.active != 0 && tagg.name == "#Mass#",
            |taggs| {
                taggs
                    .iter()
                    .position(|tagg| tagg.name == "#UVSet#")
                    .unwrap_or(taggs.len())
            },
        );
        Ok(())
    }

    /// Removes the active `#Mass#` tags, and tells whether there was one.
    pub fn remove_mass(&mut self) -> bool {
        remove(&mut self.taggs, |tagg| {
            tagg.active != 0 && tagg.name == "#Mass#"
        })
    }

    /// Puts the memory point `name` at `position` and returns the index of the point.
    ///
    /// This is [`LOD::set_memory_points`] with one position. Thus an error of kind `InvalidInput`
    /// when the selection `name` has more than one point: an axis needs the position of each of
    /// its points.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`LOD::set_memory_points`].
    pub fn set_memory_point(&mut self, name: &str, position: [f32; 3]) -> Result<u32, Error> {
        match self.set_memory_points(name, &[position])?.as_slice() {
            [point] => Ok(*point),
            // one position gives exactly one point
            _ => Err(invalid(format!(
                "LOD {}: one position gave no point",
                self.name()
            ))),
        }
    }

    /// Gives the selection `name` the points `positions` and returns their indices, ascending.
    ///
    /// The selection keeps its own points that nothing else uses, in ascending order, and gets a
    /// new point for each position that is left. The positions go to these points in ascending
    /// order of the index, so [`P3D::memory_points`] reads them back in the order of `positions`.
    /// The order of the positions is the direction of an axis.
    ///
    /// After the edit the selection holds only these points, with the weight 1, and none of its
    /// faces. A point that another face, another selection or a sharp edge uses does not move;
    /// `#Selected#`, `#Lock#` and `#Hide#` do not count. A new point has the mass 0, is in no
    /// other selection, and has `position` in each animation frame.
    ///
    /// The edit checks all tags before it changes one, so an error changes nothing.
    ///
    /// [`P3D::memory_points`]: crate::p3d::P3D::memory_points
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` if `positions` is empty, if a position is not
    /// finite, if the name is empty or has a `#` or a NUL, or if the selection has more points
    /// than `positions`. Returns an error of kind `InvalidData` if the edit cannot keep a tag: an
    /// `#Animation#` that does not decode and, for a new point, each other tag that depends on the
    /// counts and does not decode, or an unknown `#...#` tag.
    pub fn set_memory_points(
        &mut self,
        name: &str,
        positions: &[[f32; 3]],
    ) -> Result<Vec<u32>, Error> {
        check_selection_name(name)?;
        let context = || format!("LOD {}: memory point \"{}\"", self.name(), printable(name));
        let given = positions.len();
        if given == 0 {
            return Err(refused(format!("{}: no position is given", context())));
        }
        if positions
            .iter()
            .any(|position| !position.iter().all(|value| value.is_finite()))
        {
            return Err(refused(format!("{}: a position is not finite", context())));
        }
        let tags = Tags::read(self, Touch::TagsOnly)?;
        let existing = tags.selection_points(name);
        if existing.len() > given {
            return Err(refused(format!(
                "{}: give {} positions for the {} points of the selection, not {given}",
                context(),
                existing.len(),
                existing.len(),
            )));
        }
        // The points of the selection that are free, and then the new ones. A new point goes
        // after all points that the LOD has, so the list is in ascending order.
        let mut chosen = tags.free_points(self, name);
        chosen.truncate(given);
        let new = given - chosen.len();
        let first_new = self.points.len();
        let total = first_new
            .checked_add(new)
            .ok_or_else(|| refused(format!("LOD {}: too many points", self.name())))?;
        chosen.extend(first_new..total);
        let indices = chosen
            .iter()
            .map(|&point| {
                u32::try_from(point)
                    .map_err(|_| refused(format!("LOD {}: too many points", self.name())))
            })
            .collect::<Result<Vec<u32>, Error>>()?;
        let mut tags = Tags::read(
            self,
            if new > 0 {
                Touch::Counts
            } else {
                Touch::Points
            },
        )?;
        for (&point, &position) in chosen.iter().zip(positions) {
            let position = position.into();
            if point < first_new {
                tags.move_point(point, position);
            } else {
                tags.add_point(position);
            }
        }
        tags.write(self)?;
        self.points.resize(total, Point::new());
        for (&point, &position) in chosen.iter().zip(positions) {
            if let Some(point) = self.points.get_mut(point) {
                point.coords = position.into();
            }
        }
        let mut data = vec![0; total];
        for &point in &chosen {
            if let Some(weight) = data.get_mut(point) {
                *weight = 1;
            }
        }
        data.resize(total.saturating_add(self.faces.len()), 0);
        self.put_selection(name, data);
        Ok(indices)
    }

    /// Splits each quad into the triangles of the corners (0, 1, 2) and (0, 2, 3), and returns
    /// the number of quads.
    ///
    /// The two triangles take the place of the quad. Each has its flags, texture, material and
    /// weights, and each corner keeps its UVs.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidData` if the LOD has a quad and a tag that the edit
    /// cannot keep: a tag that depends on the counts and does not decode, or an unknown `#...#`
    /// tag.
    pub fn triangulate(&mut self) -> Result<usize, Error> {
        let quads = self.faces.iter().filter(|f| f.vertices.len() == 4).count();
        if quads == 0 {
            return Ok(0);
        }
        let mut tags = Tags::read(self, Touch::Counts)?;
        let mut picks = Vec::new();
        for (face, old) in self.faces.iter().enumerate() {
            if old.vertices.len() == 4 {
                for corners in [[0, 1, 2], [0, 2, 3]] {
                    picks.push(Pick {
                        face,
                        corners: corners.to_vec(),
                    });
                }
            } else {
                picks.push(Pick {
                    face,
                    corners: (0..old.vertices.len()).collect(),
                });
            }
        }
        tags.pick_faces(&picks);
        tags.write(self)?;
        self.faces = picked_faces(&self.faces, &picks);
        Ok(quads)
    }

    /// Gives each face of a visual LOD a twin that looks to the other side, and returns the
    /// number of twins. A proxy triangle gets no twin.
    ///
    /// A twin has the corners in reverse order and the normals negated. It has the flags,
    /// texture, material, UVs and weights of its face. The twins go after all faces.
    ///
    /// A second call adds twins again, also for the twins of the first call.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` if the LOD is not a visual LOD. Returns an error
    /// of kind `InvalidData` if a face has a normal index out of range, or if the edit cannot
    /// keep a tag: a tag that depends on the counts and does not decode, or an unknown `#...#`
    /// tag.
    pub fn make_double_sided(&mut self) -> Result<usize, Error> {
        if self.kind() != Some(LodKind::Visual) {
            return Err(refused(format!(
                "LOD {}: only a visual LOD can be double-sided",
                self.name()
            )));
        }
        let proxies = proxy_faces(self);
        let mut picks: Vec<Pick> = Vec::new();
        for (face, old) in self.faces.iter().enumerate() {
            picks.push(Pick {
                face,
                corners: (0..old.vertices.len()).collect(),
            });
        }
        for (face, old) in self.faces.iter().enumerate() {
            if proxies.get(face) != Some(&true) {
                picks.push(Pick {
                    face,
                    corners: (0..old.vertices.len()).rev().collect(),
                });
            }
        }
        let originals = self.faces.len();
        let twins = picks.len().saturating_sub(originals);
        if twins == 0 {
            return Ok(0);
        }
        let mut tags = Tags::read(self, Touch::Counts)?;
        let mut faces = picked_faces(&self.faces, &picks);
        let mut normals = self.face_normals.clone();
        let mut known = BTreeMap::new();
        for (index, &normal) in (0u32..).zip(&normals) {
            known.entry(normal_key(normal)).or_insert(index);
        }
        for (pick, face) in picks.iter().zip(&mut faces).skip(originals) {
            for vertex in &mut face.vertices {
                let (x, y, z) = usize::try_from(vertex.normal_index)
                    .ok()
                    .and_then(|index| self.face_normals.get(index))
                    .copied()
                    .ok_or_else(|| {
                        invalid(format!(
                            "LOD {}: face {} has normal index {} but there are {} normals",
                            self.name(),
                            pick.face,
                            vertex.normal_index,
                            self.face_normals.len(),
                        ))
                    })?;
                let negated = (-x, -y, -z);
                let next = u32::try_from(normals.len())
                    .map_err(|_| refused(format!("LOD {}: too many normals", self.name())))?;
                vertex.normal_index = *known.entry(normal_key(negated)).or_insert(next);
                if vertex.normal_index == next {
                    normals.push(negated);
                }
            }
        }
        tags.pick_faces(&picks);
        tags.write(self)?;
        self.faces = faces;
        self.face_normals = normals;
        Ok(twins)
    }

    /// Adds the proxy of `model` with the number `index`, and returns the name of its selection,
    /// `proxy:<model>.<index as three digits>`.
    ///
    /// The proxy is a new triangle of three new points, with a normal of its own and no texture.
    /// The points get the mass 0 and are in no other selection. See [`ProxyPlacement`] for the
    /// shape of the triangle.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` in these cases:
    ///
    /// - `model` is empty, has a control character, starts with `proxy:` or ends in `.p3d`.
    /// - `index` is 0.
    /// - The LOD has an active tag with the new name, without regard to case.
    /// - The frame is not a rotation (within 1e-4).
    /// - The size is not a finite number above 0, or the position is not finite.
    /// - The rounding to `f32` changes the triangle so much that its anchor or its axes are not
    ///   clear.
    ///
    /// Returns an error of kind `InvalidData` if the edit cannot keep a tag: a tag that depends on
    /// the counts and does not decode, or an unknown `#...#` tag.
    pub fn add_proxy(
        &mut self,
        model: &str,
        index: u32,
        placement: &ProxyPlacement,
    ) -> Result<String, Error> {
        let name = format!("proxy:{model}.{index:03}");
        let context = || format!("LOD {}: proxy \"{}\"", self.name(), printable(&name));
        let fault = |reason: &str| refused(format!("{}: {reason}", context()));
        if model.is_empty() || model.chars().any(char::is_control) {
            return Err(fault("the model is empty or has a control character"));
        }
        if model
            .get(..6)
            .is_some_and(|start| start.eq_ignore_ascii_case("proxy:"))
        {
            return Err(fault("give the model without \"proxy:\""));
        }
        if model.to_ascii_lowercase().ends_with(".p3d") {
            return Err(fault("give the model without the ending .p3d"));
        }
        if index == 0 {
            return Err(fault("the number must be 1 or more"));
        }
        if self
            .taggs
            .iter()
            .any(|tagg| tagg.active != 0 && tagg.name.eq_ignore_ascii_case(&name))
        {
            return Err(fault("the selection exists already"));
        }
        let triangle = placement.triangle().map_err(fault)?;
        // The indices of the three points and of the normal must fit in 32 bits.
        let too_many = || fault("the LOD has too many points or normals");
        let first = u32::try_from(self.points.len())
            .ok()
            .filter(|first| first.checked_add(2).is_some())
            .ok_or_else(too_many)?;
        let normal = u32::try_from(self.face_normals.len()).map_err(|_| too_many())?;

        let mut tags = Tags::read(self, Touch::Counts)?;
        for corner in triangle.corners {
            tags.add_point(corner);
        }
        tags.add_face(triangle.corners.len());
        tags.write(self)?;

        let mut face = Face::new();
        for (point_index, coords) in (first..).zip(triangle.corners) {
            let mut point = Point::new();
            point.coords = coords;
            self.points.push(point);
            let mut vertex = Vertex::new();
            vertex.point_index = point_index;
            vertex.normal_index = normal;
            face.vertices.push(vertex);
        }
        // A file has a fourth, unused vertex for a triangle.
        face.spare_vertex = Some(Vertex::new());
        self.faces.push(face);
        self.face_normals.push(triangle.normal);

        let old_points = self.points.len().saturating_sub(3);
        let old_faces = self.faces.len().saturating_sub(1);
        let mut data = vec![0; old_points];
        data.resize(self.points.len(), 1);
        data.resize(data.len().saturating_add(old_faces), 0);
        data.push(1);
        self.put_selection(&name, data);
        Ok(name)
    }

    /// The face and the points of the proxy `selection`, which nothing else uses, and the tags.
    fn lone_proxy(
        &self,
        selection: &str,
        touch: Touch,
    ) -> Result<(usize, [usize; 3], Tags), Error> {
        // This also tells a wrong name from a malformed proxy.
        self.proxy(selection)?;
        let context = || format!("LOD {}: proxy \"{}\"", self.name(), printable(selection));
        let tags = Tags::read(self, touch)?;
        let found = tags
            .position(selection)
            .and_then(|own| Some((own, &tags.entries.get(own)?.tagg)));
        let Some((own, proxy_tag)) = found else {
            return Err(refused(format!(
                "{}: there is no such selection",
                context()
            )));
        };
        let (face, points) = triangle_of(self, proxy_tag, self.counts())
            .map_err(|reason| invalid(format!("{}: {reason}", context())))?;
        let used = tags
            .used_points(self, Some(face), |index, _| index == own)
            .map_err(|name| {
                invalid(format!(
                    "{}: the tag \"{}\" does not decode and can use its points",
                    context(),
                    printable(&name)
                ))
            })?;
        if let Some(&point) = points
            .iter()
            .find(|&&point| used.get(point) != Some(&false))
        {
            let owner = tags.selection_of(point, own).map_or_else(
                || "another face or a sharp edge".to_string(),
                |name| format!("the selection \"{}\"", printable(name)),
            );
            return Err(invalid(format!(
                "{}: {owner} uses its point {point}",
                context()
            )));
        }
        Ok((face, points, tags))
    }

    /// Puts the proxy `selection` at `placement`.
    ///
    /// The edit moves the three points of the triangle, also in each animation frame, and gives
    /// the three corners the x axis of the raw frame as their normal. It overwrites the old normal
    /// if only this face uses it, else it adds one. See [`ProxyPlacement`] for the shape of the
    /// triangle and for the limit of `f32`.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` if the LOD has no proxy selection with this name,
    /// or for a placement that [`LOD::add_proxy`] refuses. Returns an error of kind `InvalidData`
    /// if the selection is not a well-formed proxy (see [`LOD::proxy`]), or if another face,
    /// selection or sharp edge uses one of its points (`#Selected#`, `#Lock#` and `#Hide#` do not
    /// count). It also returns this error if an `#Animation#` does not decode, or if a selection
    /// or `#SharpEdges#` does not decode, because such a tag can use the points.
    pub fn align_proxy(
        &mut self,
        selection: &str,
        placement: &ProxyPlacement,
    ) -> Result<(), Error> {
        let (face, points, mut tags) = self.lone_proxy(selection, Touch::Points)?;
        let context = || format!("LOD {}: proxy \"{}\"", self.name(), printable(selection));
        let fault = |reason: &str| refused(format!("{}: {reason}", context()));
        let triangle = placement.triangle().map_err(fault)?;
        // The corners of the face in the order anchor, +y, +z. A well-formed proxy has one.
        let coords = points.map(|point| {
            self.points
                .get(point)
                .map_or([0.0; 3], |p| <[f32; 3]>::from(p.coords).map(f64::from))
        });
        let (order, ..) = frame_of(coords).ok_or_else(|| fault("the triangle has no area"))?;
        let points = order.map(|corner| points.get(corner).copied().unwrap_or(usize::MAX));

        let uses = |normal: u32| {
            self.faces.iter().enumerate().any(|(index, other)| {
                index != face && other.vertices.iter().any(|v| v.normal_index == normal)
            })
        };
        let own = self
            .faces
            .get(face)
            .and_then(|face| face.vertices.first())
            .map(|vertex| vertex.normal_index)
            .filter(|&normal| {
                usize::try_from(normal).is_ok_and(|at| at < self.face_normals.len())
                    && !uses(normal)
            });
        let normal = match own {
            Some(normal) => normal,
            None => u32::try_from(self.face_normals.len())
                .map_err(|_| fault("the LOD has too many normals"))?,
        };

        for (&point, &position) in points.iter().zip(&triangle.corners) {
            tags.move_point(point, position);
        }
        tags.write(self)?;
        for (&point, &position) in points.iter().zip(&triangle.corners) {
            if let Some(moved) = self.points.get_mut(point) {
                moved.coords = position;
            }
        }
        match usize::try_from(normal)
            .ok()
            .and_then(|at| self.face_normals.get_mut(at))
        {
            Some(slot) => *slot = triangle.normal,
            None => self.face_normals.push(triangle.normal),
        }
        if let Some(face) = self.faces.get_mut(face) {
            for vertex in &mut face.vertices {
                vertex.normal_index = normal;
            }
        }
        Ok(())
    }

    /// Removes the proxy `selection`: its face, its three points and the selection.
    ///
    /// The other points and faces get new numbers, also in the sharp edges. The normals stay.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` if the LOD has no proxy selection with this name.
    /// Returns an error of kind `InvalidData` if the selection is not a well-formed proxy (see
    /// [`LOD::proxy`]), or if another face, selection or sharp edge uses one of its points
    /// (`#Selected#`, `#Lock#` and `#Hide#` do not count). It also returns this error if a
    /// selection or `#SharpEdges#` does not decode, because such a tag can use the points, and if
    /// the edit cannot keep a tag: a tag that depends on the counts and does not decode, or an
    /// unknown `#...#` tag.
    pub fn remove_proxy(&mut self, selection: &str) -> Result<(), Error> {
        let (face, points, mut tags) = self.lone_proxy(selection, Touch::Counts)?;
        let picks: Vec<Pick> = self
            .faces
            .iter()
            .enumerate()
            .filter(|&(index, _)| index != face)
            .map(|(face, old)| Pick {
                face,
                corners: (0..old.vertices.len()).collect(),
            })
            .collect();
        if let Some(own) = tags.position(selection) {
            tags.entries.remove(own);
        }
        let keep = kept_points(self.points.len(), &points);
        let numbers = point_numbers(&keep);
        tags.pick_faces(&picks);
        tags.remove_points(&keep, &numbers);
        tags.write(self)?;
        self.faces = picked_faces(&self.faces, &picks);
        for vertex in self.faces.iter_mut().flat_map(|face| &mut face.vertices) {
            vertex.point_index = renumbered(vertex.point_index, &numbers);
        }
        retained(&mut self.points, &keep);
        Ok(())
    }

    /// A copy without the well-formed proxies: their faces, their selections, and the points
    /// that nothing else uses.
    ///
    /// A proxy is well-formed if [`LOD::proxies`] lists it. A selection that is not one stays,
    /// also a `proxy:` selection that is off or has no triangle. Two selections can name the
    /// same triangle: then both go, and the face goes one time.
    ///
    /// A point of a removed proxy stays if a face that stays, a sharp edge or a selection that
    /// stays uses it. `#Selected#`, `#Lock#` and `#Hide#` do not count, and a mass does not keep
    /// a point. The points and faces that stay keep their order, and the normals stay.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidData` if the LOD has a proxy to remove and a tag that
    /// this edit cannot keep: a tag that depends on the counts and does not decode, or an
    /// unknown `#...#` tag. The message names the LOD and the tag. A LOD without a proxy gives
    /// an equal copy, also one with such a tag.
    pub fn without_proxies(&self) -> Result<LOD, Error> {
        let proxies = self.proxies_with_selections();
        if proxies.is_empty() {
            return Ok(self.clone());
        }
        let mut tags = Tags::read(self, Touch::Counts)?;
        let mut gone_faces = vec![false; self.faces.len()];
        let mut kept_tags = vec![true; tags.entries.len()];
        for &(tag, face) in &proxies {
            if let Some(slot) = gone_faces.get_mut(face) {
                *slot = true;
            }
            if let Some(slot) = kept_tags.get_mut(tag) {
                *slot = false;
            }
        }
        // Only the points of the removed faces can go: a loose point stays.
        let mut keep = vec![true; self.points.len()];
        for (face, _) in self
            .faces
            .iter()
            .zip(&gone_faces)
            .filter(|(_, gone)| **gone)
        {
            for vertex in &face.vertices {
                let point = usize::try_from(vertex.point_index).unwrap_or(usize::MAX);
                if let Some(slot) = keep.get_mut(point) {
                    *slot = false;
                }
            }
        }
        let mut mark = |point: usize| {
            if let Some(slot) = keep.get_mut(point) {
                *slot = true;
            }
        };
        for (index, face) in self.faces.iter().enumerate() {
            if gone_faces.get(index) == Some(&true) {
                continue;
            }
            for vertex in &face.vertices {
                mark(usize::try_from(vertex.point_index).unwrap_or(usize::MAX));
            }
        }
        for (index, Entry { tagg, data, .. }) in tags.entries.iter().enumerate() {
            if tagg.active == 0 || kept_tags.get(index) == Some(&false) {
                continue;
            }
            match data {
                // `#Selected#`, `#Lock#` and `#Hide#` are no selections here
                Data::Typed(TagData::Weights(weights)) if tagg.is_selection() => {
                    weights.point_indices().for_each(&mut mark);
                }
                Data::Typed(TagData::SharpEdges(edges)) => {
                    for &point in edges.iter().flatten() {
                        mark(usize::try_from(point).unwrap_or(usize::MAX));
                    }
                }
                _ => {}
            }
        }
        let numbers = point_numbers(&keep);
        let picks: Vec<Pick> = self
            .faces
            .iter()
            .enumerate()
            .filter(|&(index, _)| gone_faces.get(index) != Some(&true))
            .map(|(face, old)| Pick {
                face,
                corners: (0..old.vertices.len()).collect(),
            })
            .collect();
        retained(&mut tags.entries, &kept_tags);
        tags.pick_faces(&picks);
        tags.remove_points(&keep, &numbers);
        let mut copy = self.clone();
        tags.write(&mut copy)?;
        copy.faces = picked_faces(&self.faces, &picks);
        for vertex in copy.faces.iter_mut().flat_map(|face| &mut face.vertices) {
            vertex.point_index = renumbered(vertex.point_index, &numbers);
        }
        retained(&mut copy.points, &keep);
        Ok(copy)
    }
}

/// The name of a collision LOD kind, for the messages about a copy.
fn collision_name(kind: LodKind) -> String {
    kind.resolution()
        .map_or_else(|| "collision".to_string(), super::resolution_name)
}

/// Whether a tag of the source LOD goes to a copy: no `#Mass#`, and no property `class`.
fn kept_in_copy(tagg: &Tagg) -> bool {
    if tagg.name == "#Mass#" {
        return false;
    }
    !(tagg.name == "#Property#"
        && tagg
            .property()
            .is_some_and(|(name, _)| name.eq_ignore_ascii_case("class")))
}

impl P3D {
    /// Copies the first LOD of the kind `source` to a LOD of the kind `target`, and returns the
    /// index of the copy.
    ///
    /// `source` and `target` must be collision LODs (Geometry, View Geometry or Fire Geometry), and
    /// they must differ. The copy has the points, the faces, the face normals and all tags of the
    /// source, except each `#Mass#` tag and each property `class`: the points of the copy have no
    /// mass, and the model does not inherit the class of the source.
    ///
    /// A LOD of the kind `target` that has no face takes the copy and keeps its index and its
    /// resolution number. Without such a LOD, the copy goes to the end of the model, with the
    /// resolution number of `target`.
    ///
    /// `material` gives each face of the copy a material if it has none, except the triangle of a
    /// proxy. Without `material`, the faces keep what the source has. A Fire Geometry LOD needs a
    /// material on each face, so [`P3D::check`](crate::p3d::P3D::check) reports the faces that the
    /// copy leaves without one (`model-no-surface-material`). The copy can have such a finding: the
    /// caller decides.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` in these cases:
    ///
    /// - `source` or `target` is no collision LOD, or `source` is `target`.
    /// - `material` contains a NUL.
    /// - The model has no LOD of the kind `source`.
    /// - The LOD of the kind `target` has a face.
    pub fn copy_lod(
        &mut self,
        source: LodKind,
        target: LodKind,
        material: &str,
    ) -> Result<usize, Error> {
        if !source.is_collision() || !target.is_collision() {
            return Err(refused(
                "only a collision LOD takes part in a copy: Geometry, View Geometry or Fire \
                 Geometry",
            ));
        }
        if source == target {
            return Err(refused(format!(
                "the source and the target of a copy are both {}; they must differ",
                collision_name(source)
            )));
        }
        if material.contains('\0') {
            return Err(refused(format!(
                "the material \"{}\" contains a NUL",
                printable(material)
            )));
        }
        let missing = || refused(format!("the model has no {} LOD", collision_name(source)));
        let source_index = self
            .lods
            .iter()
            .position(|lod| lod.kind() == Some(source))
            .ok_or_else(missing)?;
        let existing = self.lods.iter().position(|lod| lod.kind() == Some(target));
        let (index, resolution) = match existing {
            Some(index) => {
                let lod = self.lods.get(index).ok_or_else(missing)?;
                let faces = lod.faces.len();
                if faces > 0 {
                    let plural = if faces == 1 { "" } else { "s" };
                    return Err(refused(format!(
                        "LOD {index} ({}): the target LOD has {faces} face{plural}, so it cannot \
                         take a copy",
                        printable(&lod.name())
                    )));
                }
                (index, lod.resolution)
            }
            None => (
                self.lods.len(),
                target.resolution().ok_or_else(|| {
                    refused(format!("{} has no resolution", collision_name(target)))
                })?,
            ),
        };

        let source_lod = self.lods.get(source_index).ok_or_else(missing)?;
        let proxies = proxy_faces(source_lod);
        let mut copy = source_lod.clone();
        copy.resolution = resolution;
        copy.taggs.retain(kept_in_copy);
        if !material.is_empty() {
            for (face_index, face) in copy.faces.iter_mut().enumerate() {
                if face.material.is_empty() && proxies.get(face_index) != Some(&true) {
                    face.material = material.to_string();
                }
            }
        }

        if index == self.lods.len() {
            self.lods.push(copy);
        } else if let Some(slot) = self.lods.get_mut(index) {
            *slot = copy;
        } else {
            return Err(invalid(format!("LOD {index} is missing")));
        }
        Ok(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_of_the_corner_order_needs_frames_uv_sets_and_known_tags() {
        for name in ["#Animation#", "#UVSet#", "#New#"] {
            let mut lod = LOD::new(1.0);
            lod.taggs.push(Tagg::new(1, name, vec![0]));
            let error = Tags::read(&lod, Touch::Corners).unwrap_err();
            assert!(error.to_string().contains(name), "{error}");
        }
        for name in ["#Mass#", "#Selected#", "#SharpEdges#", "door"] {
            let mut lod = LOD::new(1.0);
            lod.taggs.push(Tagg::new(1, name, vec![0]));
            assert!(Tags::read(&lod, Touch::Corners).is_ok(), "{name}");
        }
    }
}
