//! The typed data of the tags of an MLOD LOD.
//!
//! [`TagData`] is the decoder and the encoder of [`Tagg::data`]. The sizes that a tag must have
//! come from the [`LodCounts`] of its LOD. Nothing keeps decoded tags: [`LOD::taggs`] holds the
//! data of the model.

use std::io::{Error, ErrorKind};

use super::{LOD, LodKind, P3D, Tagg, invalid};
use crate::error::printable;

/// The size of each of the two names of a `#Property#` tag.
const PROPERTY_FIELD: usize = 64;

/// The counts of a LOD that fix the size of its tags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct LodCounts {
    /// Number of points.
    pub points: usize,
    /// Number of faces.
    pub faces: usize,
    /// Number of face corners. The unused fourth vertex of a triangle does not count.
    pub corners: usize,
}

impl LodCounts {
    /// Creates the counts of a LOD.
    #[must_use]
    pub fn new(points: usize, faces: usize, corners: usize) -> Self {
        LodCounts {
            points,
            faces,
            corners,
        }
    }
}

/// The weights of a selection: one byte for each point and one byte for each face.
///
/// A byte of 0 is "not in the selection". A byte of 1 is the weight 1.0. A byte `b` from 2 to 255
/// is the weight `1 - (b - 1) / 255`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Weights {
    /// One byte for each point.
    pub points: Vec<u8>,
    /// One byte for each face.
    pub faces: Vec<u8>,
}

impl Weights {
    /// Creates weights from the bytes of the points and of the faces.
    #[must_use]
    pub fn new(points: Vec<u8>, faces: Vec<u8>) -> Self {
        Weights { points, faces }
    }

    /// The indices of the points in the selection.
    pub fn point_indices(&self) -> impl Iterator<Item = usize> + '_ {
        members(&self.points)
    }

    /// The indices of the faces in the selection.
    pub fn face_indices(&self) -> impl Iterator<Item = usize> + '_ {
        members(&self.faces)
    }

    /// The weight that `byte` stands for, from 0.0 to 1.0.
    #[must_use]
    pub fn weight(byte: u8) -> f32 {
        match byte {
            0 => 0.0,
            _ => 1.0 - f32::from(byte - 1) / 255.0,
        }
    }

    /// The byte for `weight`, or `None` if `weight` is not from 0.0 to 1.0.
    ///
    /// Only the weight 0.0 gives 0. A weight near 0.0 gives 255, so that the point or face stays
    /// in the selection.
    #[must_use]
    pub fn byte(weight: f32) -> Option<u8> {
        if !(0.0..=1.0).contains(&weight) {
            return None;
        }
        if weight <= 0.0 {
            return Some(0);
        }
        // The byte is round((1 - weight) * 255) + 1, at most 255. The search avoids a cast.
        let steps = (1.0 - weight) * 255.0;
        let rounded = (1..u8::MAX)
            .take_while(|&step| f32::from(step) - 0.5 <= steps)
            .last();
        Some(rounded.map_or(1, |step| step + 1))
    }
}

fn members(bytes: &[u8]) -> impl Iterator<Item = usize> + '_ {
    bytes
        .iter()
        .enumerate()
        .filter(|&(_, &byte)| byte != 0)
        .map(|(index, _)| index)
}

/// The decoded data of a [`Tagg`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum TagData {
    /// `#Property#`: a name and a value.
    ///
    /// This variant loses data: bytes after the first NUL and bytes that are not UTF-8 are lost.
    /// Code that keeps or compares bytes uses [`Tagg::data`].
    Property {
        /// The name of the property.
        name: String,
        /// The value of the property.
        value: String,
    },
    /// `#Mass#`: one mass for each point.
    Mass(Vec<f32>),
    /// `#SharpEdges#`: pairs of point indices. The indices are not checked against the LOD.
    SharpEdges(Vec<[u32; 2]>),
    /// `#UVSet#`: one UV pair for each face corner, in the order of the faces and their corners.
    UvSet {
        /// The number of the UV set.
        id: u32,
        /// The UV pairs.
        uvs: Vec<(f32, f32)>,
    },
    /// `#Animation#`: one frame with one position for each point.
    Animation {
        /// The time of the frame.
        time: f32,
        /// The positions of the points.
        points: Vec<(f32, f32, f32)>,
    },
    /// A named selection, `#Selected#`, `#Lock#` or `#Hide#`.
    Weights(Weights),
    /// The raw bytes of an inactive tag or of a `#...#` tag with an unknown name.
    Other(Vec<u8>),
}

impl TagData {
    /// Decodes the data of `tagg`, which belongs to a LOD with these counts.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidData` if the tag is known and its size does not agree with
    /// `counts`.
    pub fn decode(tagg: &Tagg, counts: LodCounts) -> Result<TagData, Error> {
        let data = tagg.data.as_slice();
        if tagg.active == 0 {
            return Ok(TagData::Other(data.to_vec()));
        }
        let decoded = match tagg.name.as_str() {
            "#Property#" => tagg
                .property()
                .map(|(name, value)| TagData::Property { name, value }),
            "#Mass#" => sized(data, counts.points, 4).map(|data| TagData::Mass(floats(data))),
            "#SharpEdges#" => decode_edges(data),
            "#UVSet#" => decode_uv_set(data, counts.corners),
            "#Animation#" => decode_animation(data, counts.points),
            "#Selected#" | "#Lock#" | "#Hide#" => decode_weights(data, counts),
            _ if tagg.is_selection() => decode_weights(data, counts),
            _ => Some(TagData::Other(data.to_vec())),
        };
        decoded.ok_or_else(|| {
            // The size of these two tags does not depend on the counts of the LOD.
            let expected = match tagg.name.as_str() {
                "#Property#" => "but it must have 128".to_string(),
                "#SharpEdges#" => "but it must have a multiple of 8".to_string(),
                _ => format!(
                    "which is the wrong size for {} points, {} faces and {} face corners",
                    counts.points, counts.faces, counts.corners,
                ),
            };
            invalid(format!(
                "tag \"{}\" has {} bytes, {expected}",
                printable(&tagg.name),
                data.len(),
            ))
        })
    }

    /// Encodes the data for [`Tagg::data`].
    ///
    /// The size is not checked against a LOD.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` if the name or the value of a property contains a
    /// NUL or has more than 63 bytes in UTF-8.
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        Ok(match self {
            TagData::Property { name, value } => {
                let mut data = property_field("name", name)?.to_vec();
                data.extend_from_slice(&property_field("value", value)?);
                data
            }
            TagData::Mass(masses) => masses.iter().flat_map(|m| m.to_le_bytes()).collect(),
            TagData::SharpEdges(edges) => edges
                .iter()
                .flatten()
                .flat_map(|index| index.to_le_bytes())
                .collect(),
            TagData::UvSet { id, uvs } => {
                let mut data = id.to_le_bytes().to_vec();
                data.extend(
                    uvs.iter()
                        .flat_map(|&(u, v)| [u, v])
                        .flat_map(f32::to_le_bytes),
                );
                data
            }
            TagData::Animation { time, points } => {
                let mut data = time.to_le_bytes().to_vec();
                data.extend(
                    points
                        .iter()
                        .flat_map(|&(x, y, z)| [x, y, z])
                        .flat_map(f32::to_le_bytes),
                );
                data
            }
            TagData::Weights(weights) => {
                [weights.points.as_slice(), weights.faces.as_slice()].concat()
            }
            TagData::Other(data) => data.clone(),
        })
    }
}

/// `data` if it holds exactly `count` entries of `size` bytes.
fn sized(data: &[u8], count: usize, size: usize) -> Option<&[u8]> {
    (count.checked_mul(size) == Some(data.len())).then_some(data)
}

fn floats(data: &[u8]) -> Vec<f32> {
    let (values, _) = data.as_chunks::<4>();
    values
        .iter()
        .map(|&value| f32::from_le_bytes(value))
        .collect()
}

fn decode_edges(data: &[u8]) -> Option<TagData> {
    let (indices, rest) = data.as_chunks::<4>();
    let (edges, odd) = indices.as_chunks::<2>();
    (rest.is_empty() && odd.is_empty()).then(|| {
        TagData::SharpEdges(
            edges
                .iter()
                .map(|&edge| edge.map(u32::from_le_bytes))
                .collect(),
        )
    })
}

fn decode_uv_set(data: &[u8], corners: usize) -> Option<TagData> {
    let (&id, data) = data.split_first_chunk::<4>()?;
    let values = floats(sized(data, corners, 8)?);
    let (pairs, _) = values.as_chunks::<2>();
    Some(TagData::UvSet {
        id: u32::from_le_bytes(id),
        uvs: pairs.iter().map(|&[u, v]| (u, v)).collect(),
    })
}

fn decode_animation(data: &[u8], points: usize) -> Option<TagData> {
    let (&time, data) = data.split_first_chunk::<4>()?;
    let values = floats(sized(data, points, 12)?);
    let (triples, _) = values.as_chunks::<3>();
    Some(TagData::Animation {
        time: f32::from_le_bytes(time),
        points: triples.iter().map(|&[x, y, z]| (x, y, z)).collect(),
    })
}

fn decode_weights(data: &[u8], counts: LodCounts) -> Option<TagData> {
    let (points, faces) = data.split_at_checked(counts.points)?;
    (faces.len() == counts.faces)
        .then(|| TagData::Weights(Weights::new(points.to_vec(), faces.to_vec())))
}

/// `text` as a NUL padded field of a `#Property#` tag.
fn property_field(what: &str, text: &str) -> Result<[u8; PROPERTY_FIELD], Error> {
    let mut field = [0; PROPERTY_FIELD];
    // The last byte stays NUL.
    match field.get_mut(..text.len()) {
        Some(start) if text.len() < PROPERTY_FIELD && !text.contains('\0') => {
            start.copy_from_slice(text.as_bytes());
            Ok(field)
        }
        _ => Err(Error::new(
            ErrorKind::InvalidInput,
            format!(
                "property {what} \"{}\" contains a NUL or has more than 63 bytes",
                printable(text)
            ),
        )),
    }
}

impl LOD {
    /// The counts that fix the size of the tags of this LOD.
    #[must_use]
    pub fn counts(&self) -> LodCounts {
        let corners = self
            .faces
            .iter()
            .fold(0usize, |sum, face| sum.saturating_add(face.vertices.len()));
        LodCounts::new(self.points.len(), self.faces.len(), corners)
    }

    /// Decodes the data of a tag of this LOD, see [`TagData::decode`].
    ///
    /// Each call counts all face corners of the LOD again. To decode many tags, call
    /// [`LOD::counts`] once and then [`TagData::decode`] for each tag.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidData` if the tag is known and its size does not agree with
    /// the LOD. The message names the LOD and the tag.
    pub fn decode(&self, tagg: &Tagg) -> Result<TagData, Error> {
        self.decode_counted(tagg, self.counts())
    }

    /// [`LOD::decode`] with the counts of this LOD, which the caller has.
    fn decode_counted(&self, tagg: &Tagg, counts: LodCounts) -> Result<TagData, Error> {
        TagData::decode(tagg, counts)
            .map_err(|e| Error::new(e.kind(), format!("LOD {}: {e}", self.name())))
    }

    /// The active tags with this name, in file order.
    fn active<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Tagg> {
        self.taggs
            .iter()
            .filter(move |tagg| tagg.active != 0 && tagg.name == name)
    }

    /// The decoded data of the first active tag with this name.
    fn first(&self, name: &str) -> Result<Option<TagData>, Error> {
        self.active(name)
            .next()
            .map(|tagg| self.decode(tagg))
            .transpose()
    }

    /// The weights of the selection `name`: the first active tag with exactly this name.
    ///
    /// A name that starts with `#` is not the name of a selection and gives `None`.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidData` if the size of the tag does not agree with the LOD.
    pub fn selection(&self, name: &str) -> Result<Option<Weights>, Error> {
        if name.starts_with('#') {
            return Ok(None);
        }
        Ok(match self.first(name)? {
            Some(TagData::Weights(weights)) => Some(weights),
            _ => None,
        })
    }

    /// The weights of the first active `#Selected#` tag.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidData` if the size of the tag does not agree with the LOD.
    pub fn selected(&self) -> Result<Option<Weights>, Error> {
        Ok(match self.first("#Selected#")? {
            Some(TagData::Weights(weights)) => Some(weights),
            _ => None,
        })
    }

    /// The mass of each point, from the first active `#Mass#` tag.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidData` if the size of the tag does not agree with the LOD.
    pub fn masses(&self) -> Result<Option<Vec<f32>>, Error> {
        Ok(match self.first("#Mass#")? {
            Some(TagData::Mass(masses)) => Some(masses),
            _ => None,
        })
    }

    /// The sum of [`LOD::masses`].
    ///
    /// # Errors
    ///
    /// Returns the errors of [`LOD::masses`].
    pub fn total_mass(&self) -> Result<Option<f64>, Error> {
        Ok(self.masses()?.map(|masses| {
            masses
                .into_iter()
                .fold(0.0, |sum, mass| sum + f64::from(mass))
        }))
    }

    /// The pairs of point indices of the first active `#SharpEdges#` tag. The list is empty
    /// without the tag. The indices are not checked against the LOD.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidData` if the tag does not hold pairs of indices.
    pub fn sharp_edges(&self) -> Result<Vec<[u32; 2]>, Error> {
        Ok(match self.first("#SharpEdges#")? {
            Some(TagData::SharpEdges(edges)) => edges,
            _ => Vec::new(),
        })
    }

    /// The number and the UV pairs of each active `#UVSet#` tag, in file order. See
    /// [`TagData::UvSet`] for the order of the pairs.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidData` if the size of one of these tags does not agree with
    /// the LOD.
    #[expect(
        clippy::type_complexity,
        reason = "a list of pairs needs no type of its own"
    )]
    pub fn uv_sets(&self) -> Result<Vec<(u32, Vec<(f32, f32)>)>, Error> {
        let counts = self.counts();
        let mut sets = Vec::new();
        for tagg in self.active("#UVSet#") {
            if let TagData::UvSet { id, uvs } = self.decode_counted(tagg, counts)? {
                sets.push((id, uvs));
            }
        }
        Ok(sets)
    }
}

impl P3D {
    /// The first LOD of this kind in the file. For [`LodKind::Visual`], it is the visual LOD with
    /// the lowest resolution number.
    #[must_use]
    pub fn lod(&self, kind: LodKind) -> Option<&LOD> {
        let mut lods = self.lods.iter().filter(|lod| lod.kind() == Some(kind));
        if kind == LodKind::Visual {
            lods.min_by(|a, b| a.resolution.total_cmp(&b.resolution))
        } else {
            lods.next()
        }
    }

    /// The points of each selection of the Memory LOD, in file order, with the names as in the
    /// file. ([`Odol::memory_points`] has the names in lower case and sorted.)
    ///
    /// The list is empty without a Memory LOD. A selection without points and an inactive tag are
    /// not in it. Two selections with the same name are both in the list, so a search by name finds
    /// the first one that has points. The coordinates are not checked: they can be NaN or
    /// infinite.
    ///
    /// [`Odol::memory_points`]: crate::odol::Odol::memory_points
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidData` if the size of a selection does not agree with the
    /// LOD.
    #[expect(
        clippy::type_complexity,
        reason = "a list of pairs needs no type of its own"
    )]
    pub fn memory_points(&self) -> Result<Vec<(String, Vec<[f32; 3]>)>, Error> {
        let Some(lod) = self.lod(LodKind::Memory) else {
            return Ok(Vec::new());
        };
        let counts = lod.counts();
        let mut selections = Vec::new();
        for tagg in &lod.taggs {
            if tagg.active == 0 || !tagg.is_selection() {
                continue;
            }
            let TagData::Weights(weights) = lod.decode_counted(tagg, counts)? else {
                continue;
            };
            let points: Vec<[f32; 3]> = weights
                .point_indices()
                .filter_map(|index| lod.points.get(index))
                .map(|point| point.coords.into())
                .collect();
            if !points.is_empty() {
                selections.push((tagg.name.clone(), points));
            }
        }
        Ok(selections)
    }
}
