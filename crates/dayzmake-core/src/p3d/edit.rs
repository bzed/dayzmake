//! The edits of MLOD models.
//!
//! Each edit keeps the tags of the LOD correct: selections, masses, UV sets, sharp edges and
//! animation frames follow the points, faces and corners. An edit that fails changes nothing: it
//! does all that can fail before it changes the LOD. A tag that an edit does not change keeps its
//! bytes.

use std::collections::BTreeMap;
use std::io::{Error, ErrorKind};

use super::check::parts::proxy_faces;
use super::proxy::narrow_value;
use super::{Face, LOD, LodKind, Point, TagData, Tagg, Weights, invalid};
use crate::error::printable;

fn refused<S: Into<String>>(msg: S) -> Error {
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

    /// The first point of the selection `name` that no face, no other selection and no sharp edge
    /// uses. `#Selected#`, `#Lock#` and `#Hide#` do not use a point. A selection or sharp edges
    /// that do not decode can use each point.
    fn free_point(&self, lod: &LOD, name: &str) -> Option<usize> {
        let mut used = vec![false; lod.points.len()];
        let mut mark = |point: usize| {
            if let Some(used) = used.get_mut(point) {
                *used = true;
            }
        };
        for vertex in lod.faces.iter().flat_map(|face| &face.vertices) {
            mark(usize::try_from(vertex.point_index).unwrap_or(usize::MAX));
        }
        let mut own = None;
        for Entry { tagg, data, .. } in &self.entries {
            if tagg.active == 0 {
                continue;
            }
            if tagg.name == name {
                own.get_or_insert(data);
            } else if tagg.is_selection() {
                let Data::Typed(TagData::Weights(weights)) = data else {
                    return None;
                };
                weights.point_indices().for_each(&mut mark);
            } else if tagg.name == "#SharpEdges#" {
                let Data::Typed(TagData::SharpEdges(edges)) = data else {
                    return None;
                };
                for &point in edges.iter().flatten() {
                    mark(usize::try_from(point).unwrap_or(usize::MAX));
                }
            }
        }
        let Some(Data::Typed(TagData::Weights(weights))) = own else {
            return None;
        };
        weights
            .point_indices()
            .find(|&point| used.get(point) == Some(&false))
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
    /// If the selection `name` has a point that no face, no other selection and no sharp edge
    /// uses, the first such point moves, also in each animation frame. `#Selected#`, `#Lock#` and
    /// `#Hide#` do not count. Else the LOD gets a new point, with the mass 0, in no other
    /// selection, and at `position` in each animation frame. After the edit, the selection holds
    /// only this point, with the weight 1.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` if the name is empty or has a `#` or a NUL, or if
    /// a coordinate is not finite. Returns an error of kind `InvalidData` if the edit cannot keep
    /// a tag: an `#Animation#` that does not decode and, for a new point, each other tag that
    /// depends on the counts and does not decode, or an unknown `#...#` tag.
    pub fn set_memory_point(&mut self, name: &str, position: [f32; 3]) -> Result<u32, Error> {
        check_selection_name(name)?;
        if !position.iter().all(|value| value.is_finite()) {
            return Err(refused(format!(
                "LOD {}: memory point \"{}\": the position is not finite",
                self.name(),
                printable(name)
            )));
        }
        let free = Tags::read(self, Touch::TagsOnly)?.free_point(self, name);
        let point = free.unwrap_or(self.points.len());
        let index = u32::try_from(point)
            .map_err(|_| refused(format!("LOD {}: too many points", self.name())))?;
        let position = position.into();
        if free.is_some() {
            let mut tags = Tags::read(self, Touch::Points)?;
            tags.move_point(point, position);
            tags.write(self)?;
        } else {
            let mut tags = Tags::read(self, Touch::Counts)?;
            tags.add_point(position);
            tags.write(self)?;
            self.points.push(Point::new());
        }
        if let Some(moved) = self.points.get_mut(point) {
            moved.coords = position;
        }
        let mut data = vec![0; self.points.len()];
        if let Some(weight) = data.get_mut(point) {
            *weight = 1;
        }
        data.resize(self.points.len().saturating_add(self.faces.len()), 0);
        self.put_selection(name, data);
        Ok(index)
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
