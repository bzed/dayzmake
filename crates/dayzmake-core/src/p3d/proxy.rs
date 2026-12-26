//! The proxies of MLOD models.
//!
//! A proxy is a selection `proxy:<path>.<number>` with one triangle. The corner with the largest
//! angle is the anchor: it is the position of the proxy. In the raw frame ([`Proxy::frame`]), the
//! corner with the middle angle lies in the +y direction from the anchor. The corner with the
//! smallest angle lies in the y-z plane, on the +z side. It lies exactly in the +z direction only
//! if the anchor has a right angle. With the directions `a` and `b` from the anchor to these two
//! corners, the unit axes are `y` along `a`, `x` along `y × b` and `z = x × y`.
//!
//! The source of this frame rule is [py3d-dayz](https://github.com/willy92wins/py3d-dayz) (MIT
//! licence, Copyright (c) 2017 Felix Wiegand). The file `LICENSE-py3d` in the folder of this
//! module holds the licence text.

use std::io::{Error, ErrorKind};

use super::{LOD, LodCounts, TagData, Tagg, invalid};
use crate::error::printable;
use crate::measure::{proxy_path, without_number};

/// A proxy of a LOD: the place where the game puts another model.
///
/// In the file, a proxy is a triangle. The corner with the largest angle is the anchor: it is
/// [`Proxy::position`]. In the raw frame ([`Proxy::frame`]), the corner with the middle angle
/// lies in the +y direction from the anchor. The corner with the smallest angle lies in the y-z
/// plane, on the +z side. It lies exactly in the +z direction only if the anchor has a right angle.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Proxy {
    /// The name of the selection.
    pub selection: String,
    /// The path of the model, without `proxy:` and without the number.
    pub model: String,
    /// The number after the last dot of the name. [`None`] without a number, or with a number
    /// that does not fit in a `u32`.
    pub index: Option<u32>,
    /// The anchor corner of the triangle.
    pub position: [f32; 3],
    /// The raw frame: the rows are the x, y and z axis in the coordinates of the MLOD file. See
    /// [`Proxy::engine_frame`].
    pub frame: [[f32; 3]; 3],
    /// The distance from the anchor to the corner in the +y direction of [`Proxy::frame`].
    pub size: f32,
    /// The two smaller angles of the triangle differ by less than 1 degree. Then the y and z axis
    /// depend on the order of the corners, or on rounding.
    ///
    /// The flag does not cover two equal largest angles. Then [`Proxy::position`] depends on the
    /// order of the corners.
    pub ambiguous: bool,
}

impl Proxy {
    /// The frame as the engine uses it, which is also the frame in a binarized model.
    ///
    /// The rows are the local x, y and z axis of the proxy in the space of the model. Thus they
    /// are the columns of the matrix that places the proxy.
    #[must_use]
    pub fn engine_frame(&self) -> [[f32; 3]; 3] {
        engine_from_raw(self.frame.map(|row| row.map(f64::from))).map(narrow)
    }

    /// The placement of the proxy: its position, its raw frame and its size, as
    /// [`LOD::align_proxy`] takes them.
    ///
    /// [`LOD::align_proxy`] with this placement keeps the position, the frame and the size of the
    /// proxy. It can change the shape of the triangle, because a placement always gives a right
    /// angle. If the proxy is [`Proxy::ambiguous`], the frame can be wrong.
    #[must_use]
    pub fn placement(&self) -> ProxyPlacement {
        ProxyPlacement {
            position: self.position,
            frame: self.frame,
            size: self.size,
        }
    }

    /// The rows of the 3×4 matrix that places the proxy: the columns are the axes of
    /// [`Proxy::engine_frame`] and [`Proxy::position`].
    fn transform(&self) -> [[f32; 4]; 3] {
        let [right, up, forward] = self.engine_frame();
        let at = self.position;
        [
            [right[0], up[0], forward[0], at[0]],
            [right[1], up[1], forward[1], at[1]],
            [right[2], up[2], forward[2], at[2]],
        ]
    }
}

/// The engine frame of a raw frame, `M * frame` with `M = [[-1,0,0],[0,0,1],[0,1,0]]`. `M` is its
/// own inverse, so the function also gives the raw frame of an engine frame.
pub(crate) fn engine_from_raw(frame: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let [x, y, z] = frame;
    [x.map(|value| -value), z, y]
}

/// The frame of a proxy triangle: the order of its corners (anchor, +y, +z), the raw frame, and
/// whether the two smaller angles differ by less than 1 degree. [`None`] for a triangle without
/// area.
pub(crate) fn frame_of(triangle: [[f64; 3]; 3]) -> Option<([usize; 3], [[f64; 3]; 3], bool)> {
    let [first, second, third] = triangle;
    let area = length(cross(sub(second, first), sub(third, first)));
    if !(area.is_finite() && area > 0.0) {
        return None;
    }
    let angle = |at: [f64; 3], p: [f64; 3], q: [f64; 3]| {
        let (u, v) = (sub(p, at), sub(q, at));
        length(cross(u, v)).atan2(dot(u, v)).to_degrees()
    };
    let mut corners = [
        (angle(first, second, third), 0, first),
        (angle(second, third, first), 1, second),
        (angle(third, first, second), 2, third),
    ];
    // The sort is stable: equal angles keep the order of the face.
    corners.sort_by(|left, right| right.0.total_cmp(&left.0));
    let [
        (_, anchor_at, anchor),
        (middle, y_at, to_y),
        (smallest, z_at, to_z),
    ] = corners;
    let y = unit(sub(to_y, anchor));
    let x = unit(cross(y, unit(sub(to_z, anchor))));
    let z = cross(x, y);
    let frame = [x, y, z];
    // Rounding can make the two edges of a very thin triangle parallel as unit vectors, although
    // its area is not zero.
    frame
        .iter()
        .flatten()
        .all(|value| value.is_finite())
        .then_some(([anchor_at, y_at, z_at], frame, middle - smallest < 1.0))
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: [f64; 3]) -> [f64; 3] {
    let length = length(a);
    a.map(|value| value / length)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "f32 is the precision of the file"
)]
pub(super) fn narrow_value(value: f64) -> f32 {
    value as f32
}

fn narrow(vector: [f64; 3]) -> [f32; 3] {
    vector.map(narrow_value)
}

/// The face of the selection `tagg` and the point indices of its corners, if the selection has
/// the shape of a proxy: one face, a triangle, and the three points of that face. Else the reason
/// why it does not. The area and the coordinates of the triangle do not count.
pub(crate) fn triangle_of(
    lod: &LOD,
    tagg: &Tagg,
    counts: LodCounts,
) -> Result<(usize, [usize; 3]), String> {
    let weights = match TagData::decode(tagg, counts) {
        Ok(TagData::Weights(weights)) => weights,
        Ok(_) => return Err("the tag is not a selection".to_string()),
        Err(error) => return Err(error.to_string()),
    };
    let mut faces = weights.face_indices();
    let (Some(face), None) = (faces.next(), faces.next()) else {
        return Err("the selection must have one face".to_string());
    };
    let corners = lod.faces.get(face).map(|face| face.vertices.as_slice());
    let Some([a, b, c]) = corners else {
        return Err("the face must be a triangle".to_string());
    };
    let indices = [a, b, c].map(|vertex| vertex.point_index as usize);
    let mut sorted = indices;
    sorted.sort_unstable();
    // Four points are enough to see that the selection has too many. A face that uses a point
    // twice never agrees, because the selected points are all different.
    let selected: Vec<usize> = weights.point_indices().take(4).collect();
    if selected != sorted {
        return Err(THREE_POINTS.to_string());
    }
    Ok((face, indices))
}

const THREE_POINTS: &str = "the selection must have the three points of its face";

/// The face of the selection `tagg` and its proxy, or the reason why it is not one.
fn read(lod: &LOD, tagg: &Tagg, path: &str, counts: LodCounts) -> Result<(usize, Proxy), String> {
    let (face, indices) = triangle_of(lod, tagg, counts)?;
    let mut triangle = [[0.0f32; 3]; 3];
    for (corner, index) in triangle.iter_mut().zip(indices) {
        *corner = lod
            .points
            .get(index)
            .ok_or_else(|| THREE_POINTS.to_string())?
            .coords
            .into();
    }
    if !triangle.iter().flatten().all(|value| value.is_finite()) {
        return Err("the coordinates must be finite".to_string());
    }
    let no_area = || "the triangle has no area".to_string();
    let (order, frame, ambiguous) =
        frame_of(triangle.map(|corner| corner.map(f64::from))).ok_or_else(no_area)?;
    let [anchor, to_y, _] = order;
    let (Some(&position), Some(&to_y)) = (triangle.get(anchor), triangle.get(to_y)) else {
        return Err(no_area());
    };
    let size = narrow_value(length(sub(to_y.map(f64::from), position.map(f64::from))));
    // Finite corners can be farther apart than the largest `f32`.
    if !size.is_finite() {
        return Err("the triangle is too large".to_string());
    }
    let model = without_number(path);
    let index = path
        .strip_prefix(model)
        .and_then(|rest| rest.strip_prefix('.'))
        // A number that is too large for `u32` gives no index.
        .and_then(|number| number.parse().ok());
    Ok((
        face,
        Proxy {
            selection: tagg.name.clone(),
            model: model.to_string(),
            index,
            position,
            frame: frame.map(narrow),
            size,
            ambiguous,
        },
    ))
}

/// The place, the direction and the size of a proxy, for [`LOD::add_proxy`] and
/// [`LOD::align_proxy`].
///
/// The proxy gets a triangle of three points: `position`, `position + size * y` and
/// `position + 2 * size * z`, where `y` and `z` are rows of the raw frame.
///
/// The coordinates of a file are `f32`, so far from the origin the step of `f32` limits a small
/// triangle. With the size 0.001 at 50 m from the origin, the error is up to 0.4 % of the size.
/// Use [`ProxyPlacement::with_size`] with a larger size if the direction must be more exact. A
/// placement is an error if the rounding changes the triangle so much that the reader cannot
/// tell its anchor and its axes.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ProxyPlacement {
    /// The anchor of the proxy.
    pub position: [f32; 3],
    /// The raw frame: the rows are the x, y and z axis in the coordinates of the MLOD file, see
    /// [`Proxy::frame`].
    pub frame: [[f32; 3]; 3],
    /// The distance from the anchor to the point in the +y direction of the raw frame.
    pub size: f32,
}

/// The largest difference of a frame from a rotation, for each dot product of two rows.
const FRAME_TOLERANCE: f64 = 1e-4;

/// The corners of the triangle of a proxy and its normal, as a file holds them.
pub(super) struct ProxyTriangle {
    /// The anchor, the point in the +y direction and the point in the +z direction.
    pub corners: [(f32, f32, f32); 3],
    /// The x axis of the raw frame.
    pub normal: (f32, f32, f32),
}

impl ProxyPlacement {
    /// A placement with a raw frame, see [`Proxy::frame`]. The size is 0.001.
    #[must_use]
    pub fn raw(position: [f32; 3], frame: [[f32; 3]; 3]) -> Self {
        ProxyPlacement {
            position,
            frame,
            size: 0.001,
        }
    }

    /// A placement with a frame as the engine uses it, see [`Proxy::engine_frame`]. The size is
    /// 0.001.
    #[must_use]
    pub fn engine(position: [f32; 3], frame: [[f32; 3]; 3]) -> Self {
        let raw = engine_from_raw(frame.map(|row| row.map(f64::from))).map(narrow);
        ProxyPlacement::raw(position, raw)
    }

    /// A placement at `position` with the identity as engine frame: the axes of the proxy are the
    /// axes of the model. The size is 0.001.
    #[must_use]
    pub fn at(position: [f32; 3]) -> Self {
        ProxyPlacement::engine(
            position,
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        )
    }

    /// The same placement with this size.
    #[must_use]
    pub fn with_size(self, size: f32) -> Self {
        ProxyPlacement { size, ..self }
    }

    /// A placement whose proxy looks along `forward` and whose y axis is as near to `up` as
    /// possible.
    ///
    /// The z axis of the frame is the unit of `forward`. Its y axis is the unit of the part of
    /// `up` that is square to `forward`, and its x axis is `y × z`. The axes are x to the right,
    /// y up and z forward, as in the model. The size is 0.001.
    ///
    /// The directions are normalized in `f64`. Thus a very short and a very long direction give
    /// the same axes.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` when a direction is not finite or has no length,
    /// and when the angle between the two directions is below 0.1 degree or above 179.9 degrees.
    /// Then the y axis is not clear.
    pub fn facing(position: [f32; 3], forward: [f32; 3], up: [f32; 3]) -> Result<Self, Error> {
        let direction = |vector: [f32; 3], what: &str| {
            let values = vector.map(f64::from);
            let fault = |reason: &str| {
                Error::new(
                    ErrorKind::InvalidInput,
                    format!("the {what} direction {reason}"),
                )
            };
            if !values.iter().all(|value| value.is_finite()) {
                return Err(fault("is not finite"));
            }
            let length = length(values);
            if !(length.is_finite() && length > 0.0) {
                return Err(fault("has no length"));
            }
            Ok(values.map(|value| value / length))
        };
        let z = direction(forward, "forward")?;
        let up = direction(up, "up")?;
        let angle = dot(z, up).clamp(-1.0, 1.0).acos().to_degrees();
        if !(0.1..=179.9).contains(&angle) {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                format!(
                    "the angle between the forward and the up direction is {angle} degrees; it \
                     must be from 0.1 to 179.9"
                ),
            ));
        }
        let square = dot(up, z);
        let mut perpendicular = [0.0; 3];
        for ((value, &up), &z) in perpendicular.iter_mut().zip(&up).zip(&z) {
            *value = up - square * z;
        }
        let y = unit(perpendicular);
        let x = cross(y, z);
        Ok(ProxyPlacement::engine(position, [x, y, z].map(narrow)))
    }

    /// The triangle of the placement, or the reason why there is none.
    pub(super) fn triangle(&self) -> Result<ProxyTriangle, &'static str> {
        let frame = self.frame.map(|row| row.map(f64::from));
        let [x, y, z] = frame;
        // The comparisons are false for NaN.
        let orthonormal = frame.iter().enumerate().all(|(i, &a)| {
            frame.iter().enumerate().all(|(j, &b)| {
                let want = if i == j { 1.0 } else { 0.0 };
                (dot(a, b) - want).abs() <= FRAME_TOLERANCE
            })
        });
        if !(orthonormal && dot(cross(x, y), z) > 0.0) {
            return Err("the frame is not a rotation");
        }
        let position = self.position.map(f64::from);
        let size = f64::from(self.size);
        if !(size.is_finite() && size > 0.0) {
            return Err("the size must be a finite number above 0");
        }
        let at = |axis: [f64; 3], length: f64| {
            [0, 1, 2].map(|i| {
                let value = position.get(i).copied().unwrap_or_default();
                narrow_value(value + length * axis.get(i).copied().unwrap_or_default())
            })
        };
        let corners = [self.position, at(y, size), at(z, 2.0 * size)];
        if !corners.iter().flatten().all(|value| value.is_finite()) {
            return Err("the coordinates of the triangle are not finite");
        }
        // The reader must find the same anchor and the same axes in the rounded corners, and the
        // axes must not depend on the order of the corners.
        match frame_of(corners.map(|corner| corner.map(f64::from))) {
            Some(([0, 1, 2], _, false)) => Ok(ProxyTriangle {
                corners: corners.map(Into::into),
                normal: self.frame[0].into(),
            }),
            _ => Err("the rounding of f32 changes the shape of the triangle; use a larger size"),
        }
    }
}

/// The name, the path and the matrix of a `proxy:` selection.
type PlacedProxy<'a> = (&'a str, &'a str, Option<[[f32; 4]; 3]>);

impl LOD {
    /// The name, the path and the matrix of each `proxy:` selection, in file order. The matrix is as in
    /// `OdolProxy::transform`; [`None`] for a selection that is off or is not a well-formed proxy.
    pub(crate) fn proxy_transforms(&self) -> Vec<PlacedProxy<'_>> {
        let counts = self.counts();
        self.taggs
            .iter()
            .filter(|tagg| tagg.is_selection())
            .filter_map(|tagg| proxy_path(&tagg.name).map(|path| (tagg, path)))
            .map(|(tagg, path)| {
                let proxy = (tagg.active != 0)
                    .then(|| read(self, tagg, path, counts).ok())
                    .flatten()
                    .map(|(_, proxy)| proxy);
                (
                    tagg.name.as_str(),
                    path,
                    proxy.map(|proxy| proxy.transform()),
                )
            })
            .collect()
    }

    /// The proxies of this LOD, in file order.
    ///
    /// A selection that is not a well-formed proxy is not in the list, and [`LOD::proxy`] tells
    /// why. Two selections with the same name are two proxies.
    #[must_use]
    pub fn proxies(&self) -> Vec<Proxy> {
        let counts = self.counts();
        self.taggs
            .iter()
            .filter(|tagg| tagg.active != 0)
            .filter_map(|tagg| {
                let path = proxy_path(&tagg.name)?;
                // The list has the well-formed proxies only.
                read(self, tagg, path, counts).ok().map(|(_, proxy)| proxy)
            })
            .collect()
    }

    /// The index of the tag and the index of the face of each well-formed proxy, in file order.
    ///
    /// Two selections can name the same face: then each of them is in the list.
    pub(crate) fn proxies_with_selections(&self) -> Vec<(usize, usize)> {
        let counts = self.counts();
        self.taggs
            .iter()
            .enumerate()
            .filter(|(_, tagg)| tagg.active != 0)
            .filter_map(|(index, tagg)| {
                let path = proxy_path(&tagg.name)?;
                let (face, _) = read(self, tagg, path, counts).ok()?;
                Some((index, face))
            })
            .collect()
    }

    /// The proxy of the first active selection with exactly this name.
    ///
    /// A well-formed proxy is a selection `proxy:<path>` with exactly one face. The face is a
    /// triangle with an area above zero and finite coordinates. The points of the selection are
    /// the three points of that face. [`Proxy::size`] is finite as an `f32`.
    ///
    /// # Errors
    ///
    /// Returns an error of kind `InvalidInput` if `selection` does not start with `proxy:` or if
    /// the LOD has no such selection. Returns an error of kind `InvalidData` if the selection is
    /// not a well-formed proxy. The message names the LOD, the selection and the reason.
    pub fn proxy(&self, selection: &str) -> Result<Proxy, Error> {
        let context = || format!("LOD {}: proxy \"{}\"", self.name(), printable(selection));
        let found = proxy_path(selection).and_then(|path| {
            self.taggs
                .iter()
                .find(|tagg| tagg.active != 0 && tagg.name == selection)
                .map(|tagg| (path, tagg))
        });
        let Some((path, tagg)) = found else {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                format!("{}: there is no such proxy selection", context()),
            ));
        };
        read(self, tagg, path, self.counts())
            .map(|(_, proxy)| proxy)
            .map_err(|reason| invalid(format!("{}: {reason}", context())))
    }
}
