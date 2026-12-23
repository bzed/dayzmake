//! The points of a model that can be extreme after a turn: the corners of its convex hull.
//!
//! The box of points after any matrix is the box of the corners of their convex hull. A shape keeps these
//! corners, so the box of a turned or mirrored model is that of its vertices.
//!
//! The hull is computed with exact integer arithmetic, so no rounding can break it and no tolerance can drop
//! a corner. Each coordinate is first rounded to a step of 2⁻¹⁶ m. A point that is not kept is at most
//! √3 × 2⁻¹⁶ m (27 µm) outside the hull of the kept points, so a matrix that scales by `s` makes the box
//! at most `s` times this too small.
//!
//! No crate was used: `chull` panics on NaN and is not maintained, `quickhull` 0.1.0 is a first release with
//! assertions and a tolerance of its own, `parry3d` adds many dependencies and has assertions in its hull
//! code, and `qhull` is a C library.
#![expect(
    clippy::many_single_char_names,
    reason = "the names of the coordinates of points and vectors"
)]

use std::cmp::Ordering;

/// Steps of the rounded coordinates in one metre: 2¹⁶.
const STEPS_PER_METRE: f64 = 65536.0;
/// Most metres from the zero of a coordinate that is rounded. With the step this gives integers of at most
/// 2³⁰, so no product of the hull overflows an `i128`.
const MAX_COORDINATE: f32 = 16384.0;
/// The same in steps.
const LARGEST: f64 = 1_073_741_824.0;
/// Adding this to a number of at most 2⁵¹ and taking it away again rounds the number to an integer, without
/// a library call.
const ROUNDER: f64 = 6_755_399_441_055_744.0;
/// Most distance between a point and the hull of the kept points: the point and a kept point are each rounded
/// by at most half a step in each axis. It is √3 steps.
#[cfg(test)]
const MAX_DISTANCE: f64 = 1.732_050_8 / STEPS_PER_METRE;

/// What is left for the hulls of one model.
pub(crate) struct Budget {
    /// Points that can still be kept.
    pub(crate) points: usize,
    /// Tests of a point against a plane that can still be made.
    pub(crate) work: usize,
}

/// The points of `points` that can be extreme after a matrix, in an order that depends only on the points.
/// All `points` are finite. It takes the kept points from `budget`.
///
/// [`None`] when more points than `budget` allows are needed, when the work limit is reached, and when a
/// coordinate is farther than [`MAX_COORDINATE`] from the zero. The caller then uses the corners of the box.
pub(crate) fn extreme_points(points: &[[f32; 3]], budget: &mut Budget) -> Option<Vec<[f32; 3]>> {
    if !points
        .iter()
        .all(|point| point.iter().all(|value| value.abs() <= MAX_COORDINATE))
    {
        return None;
    }
    let steps: Vec<Point> = points
        .iter()
        .map(|point| point.map(|value| (f64::from(value) * STEPS_PER_METRE + ROUNDER) - ROUNDER))
        .collect();
    // A hull that is being built can have some points more than the last one; `limit` bounds them, too.
    let found = corners(&steps, budget.points, &mut budget.work)?;
    budget.points = budget.points.checked_sub(found.len())?;
    let mut kept: Vec<[f32; 3]> = found
        .into_iter()
        .filter_map(|at| points.get(at).copied())
        .collect();
    // the same order for each order of `points`
    kept.sort_by(|a, b| {
        a.iter()
            .zip(b)
            .map(|(a, b)| a.total_cmp(b))
            .find(|order| order.is_ne())
            .unwrap_or(Ordering::Equal)
    });
    Some(kept)
}

/// A rounded point: integers, which a float holds exactly.
type Point = [f64; 3];
/// The same as integers, for exact arithmetic.
type Int = [i64; 3];

#[expect(
    clippy::cast_possible_truncation,
    reason = "the value is an integer of at most 2^30"
)]
fn int(point: Point) -> Int {
    point.map(|value| value as i64)
}

// The integers are at most 2^30, so a difference is at most 2^31, a component of a cross product at most 2^63
// and a dot product of it with a point at most 3 * 2^93.
fn difference([a, b, c]: Int, [d, e, f]: Int) -> Int {
    [a - d, b - e, c - f]
}

fn cross([a, b, c]: Int, [d, e, f]: Int) -> [i128; 3] {
    let product = |x: i64, y: i64| i128::from(x) * i128::from(y);
    [
        product(b, f) - product(c, e),
        product(c, d) - product(a, f),
        product(a, e) - product(b, d),
    ]
}

fn dot([a, b, c]: [i128; 3], [d, e, f]: Int) -> i128 {
    a * i128::from(d) + b * i128::from(e) + c * i128::from(f)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "the fast test allows for the rounding"
)]
fn to_float(value: i128) -> f64 {
    value as f64
}

/// The order of the coordinates of two points.
fn order(a: &Point, b: &Point) -> Ordering {
    let [x, y, z] = *a;
    let [u, v, w] = *b;
    x.total_cmp(&u).then(y.total_cmp(&v)).then(z.total_cmp(&w))
}

/// The index of the point for which `size` is the largest, if that is more than 0. `near` is `size` with
/// floats: it finds the point, and `size` has the last word.
fn farthest(
    points: &[Point],
    near: impl Fn(Point) -> f64,
    size: impl Fn(Int) -> i128,
) -> Option<usize> {
    let (_, at) = points
        .iter()
        .zip(0..)
        .map(|(point, at): (&Point, usize)| (near(*point), at))
        .max_by(|(a, _), (b, _)| a.total_cmp(b))?;
    if size(int(*points.get(at)?)) > 0 {
        return Some(at);
    }
    // the floats cannot tell the points from each other
    points
        .iter()
        .zip(0..)
        .map(|(point, at): (&Point, usize)| (size(int(*point)), at))
        .max()
        .filter(|(size, _)| *size > 0)
        .map(|(_, at)| at)
}

/// The indices of the corners of the hull of `points`, ascending. Of equal points only one is a corner.
fn corners(points: &[Point], limit: usize, work: &mut usize) -> Option<Vec<usize>> {
    *work = work.checked_sub(points.len().checked_mul(3)?)?;
    let found = match Solid::of(points) {
        Ok(solid) => return solid.complete(limit, work)?.corners(limit),
        Err(flat) => flat,
    };
    (found.len() <= limit).then_some(found)
}

/// The corners of points that are all in the plane with the normal `normal`: the hull in the two axes that
/// the normal is the least along.
fn flat_corners(points: &[Point], normal: [i128; 3]) -> Vec<usize> {
    let [x, y, z] = normal.map(i128::unsigned_abs);
    let flat = |point: &Point| {
        let [a, b, c] = int(*point);
        if x >= y && x >= z {
            (b, c)
        } else if y >= z {
            (a, c)
        } else {
            (a, b)
        }
    };
    let mut sorted: Vec<((i64, i64), usize)> = points.iter().map(flat).zip(0..).collect();
    sorted.sort_unstable();
    sorted.dedup_by_key(|(at, _)| *at);
    // Andrew's monotone chain: one pass for each side, without the points on the edges
    let turns_left = |a: (i64, i64), b: (i64, i64), c: (i64, i64)| {
        i128::from(b.0 - a.0) * i128::from(c.1 - a.1)
            > i128::from(b.1 - a.1) * i128::from(c.0 - a.0)
    };
    let mut found = Vec::new();
    for _ in 0..2 {
        let mut side: Vec<((i64, i64), usize)> = Vec::new();
        for &next in &sorted {
            while let [.., a, b] = side.as_slice()
                && !turns_left(a.0, b.0, next.0)
            {
                side.pop();
            }
            side.push(next);
        }
        found.extend(side.into_iter().map(|(_, at)| at));
        sorted.reverse();
    }
    found.sort_unstable();
    found.dedup();
    found
}

/// The plane of a face, as floats for the fast test.
#[derive(Clone, Copy)]
struct Plane {
    normal: [f64; 3],
    level: f64,
    /// The most that rounding changes [`Plane::height`].
    error: f64,
}

impl Plane {
    fn new(normal: [i128; 3], origin: Point) -> Self {
        let normal = normal.map(to_float);
        let [a, b, c] = normal;
        let [x, y, z] = origin;
        // no coordinate is farther than 2^30 from the zero, and no rounding of the sums is larger than this
        let error = (a.abs() + b.abs() + c.abs()) * LARGEST * (8.0 * f64::EPSILON);
        Self {
            normal,
            level: a * x + b * y + c * z,
            error,
        }
    }

    /// The height of `point` above the plane, times the length of the normal.
    #[inline]
    fn height(&self, [x, y, z]: Point) -> f64 {
        let [a, b, c] = self.normal;
        a * x + b * y + c * z - self.level
    }
}

/// A triangle of the hull, seen counterclockwise from outside.
struct Face {
    corners: [usize; 3],
    /// The exact normal and `normal · corner`: a point above the face has a larger value.
    normal: [i128; 3],
    level: i128,
    /// The points above this face that no other face holds.
    outside: Vec<usize>,
    /// The height and the index of a far point of `outside`.
    far: (f64, usize),
    /// The faces across the edges from the first to the second corner, from the second to the third and from
    /// the third to the first.
    neighbours: [usize; 3],
    /// False when the face is not part of the hull any more.
    alive: bool,
}

/// The hull while it grows (quickhull). The floats decide a test when rounding cannot change the answer and
/// exact integers decide the rest, so the faces that see a point are always one region with one edge loop.
struct Solid<'a> {
    points: &'a [Point],
    faces: Vec<Face>,
    /// The plane of each face, close together for the tests.
    planes: Vec<Plane>,
}

/// Whether `point` is above the face of `plane`.
#[inline]
fn sees(plane: &Plane, face: &Face, point: Point, height: f64) -> bool {
    height > plane.error || (height >= -plane.error && dot(face.normal, int(point)) > face.level)
}

impl<'a> Solid<'a> {
    /// The first tetrahedron of `points`. For points in one plane or on one line, the error has the corners of
    /// their hull.
    fn of(points: &'a [Point]) -> Result<Self, Vec<usize>> {
        // the first and the last point in the order of the coordinates are corners
        let ordered = || points.iter().zip(0..);
        let by_order = |(a, _): &(&Point, usize), (b, _): &(&Point, usize)| order(a, b);
        let (Some((a, first)), Some((b, last))) =
            (ordered().min_by(by_order), ordered().max_by(by_order))
        else {
            return Err(Vec::new());
        };
        if order(a, b).is_eq() {
            return Err(vec![first]);
        }
        let (a, b) = (*a, *b);
        let (origin, along) = (int(a), difference(int(b), int(a)));
        let [u, v, w] = std::array::from_fn(|axis| {
            b.get(axis).copied().unwrap_or(0.0) - a.get(axis).copied().unwrap_or(0.0)
        });
        let Some(third) = farthest(
            points,
            |[x, y, z]| {
                let [p, q, r] = a;
                let (x, y, z) = (x - p, y - q, z - r);
                (v * z - w * y).abs() + (w * x - u * z).abs() + (u * y - v * x).abs()
            },
            |point| {
                cross(along, difference(point, origin))
                    .iter()
                    .map(|value| value.abs())
                    .sum()
            },
        ) else {
            // all on one line
            return Err(vec![first.min(last), first.max(last)]);
        };
        let normal = cross(
            along,
            difference(points.get(third).map_or(origin, |p| int(*p)), origin),
        );
        let plane = Plane::new(normal, a);
        let level = dot(normal, origin);
        let Some(fourth) = farthest(
            points,
            |point| plane.height(point).abs(),
            |point| (dot(normal, point) - level).abs(),
        ) else {
            // all in one plane
            return Err(flat_corners(points, normal));
        };
        // the four points are in the set, so this does not fail
        Self::new(points, [first, last, third, fourth]).ok_or_else(Vec::new)
    }

    /// The corners of the faces, ascending.
    fn corners(&self, limit: usize) -> Option<Vec<usize>> {
        let mut found: Vec<usize> = self
            .faces
            .iter()
            .filter(|face| face.alive)
            .flat_map(|face| face.corners)
            .collect();
        found.sort_unstable();
        found.dedup();
        (found.len() <= limit).then_some(found)
    }

    /// The tetrahedron of the four points `start`, which are not in one plane.
    fn new(points: &'a [Point], start: [usize; 4]) -> Option<Self> {
        let mut solid = Self {
            points,
            faces: Vec::new(),
            planes: Vec::new(),
        };
        let at = |index: usize| points.get(index).map(|point| int(*point));
        let [a, b, c, d] = start;
        for (corners, inner) in [
            ([a, b, c], d),
            ([a, d, b], c),
            ([b, d, c], a),
            ([a, c, d], b),
        ] {
            let [p, q, r] = corners;
            // the fourth point is below each face
            let first = at(p)?;
            let normal = cross(difference(at(q)?, first), difference(at(r)?, first));
            let corners = if dot(normal, at(inner)?) > dot(normal, first) {
                [p, r, q]
            } else {
                corners
            };
            solid.face(corners)?;
        }
        // each edge of a face is in one other face, the other way round
        let corners: Vec<[usize; 3]> = solid.faces.iter().map(|face| face.corners).collect();
        for face in &mut solid.faces {
            let [a, b, c] = face.corners;
            for (neighbour, (from, to)) in face.neighbours.iter_mut().zip([(a, b), (b, c), (c, a)])
            {
                *neighbour = corners
                    .iter()
                    .position(|&[p, q, r]| [(p, q), (q, r), (r, p)].contains(&(to, from)))?;
            }
        }
        Some(solid)
    }

    /// Adds the face of `corners`.
    fn face(&mut self, corners: [usize; 3]) -> Option<()> {
        let [a, b, c] = corners;
        let origin = *self.points.get(a)?;
        let first = int(origin);
        let normal = cross(
            difference(int(*self.points.get(b)?), first),
            difference(int(*self.points.get(c)?), first),
        );
        self.planes.push(Plane::new(normal, origin));
        self.faces.push(Face {
            corners,
            normal,
            level: dot(normal, first),
            outside: Vec::new(),
            far: (0.0, 0),
            neighbours: [0; 3],
            alive: true,
        });
        Some(())
    }

    /// Removes the face `at` and returns the points above it.
    fn remove(&mut self, at: usize) -> Vec<usize> {
        let Some(face) = self.faces.get_mut(at) else {
            return Vec::new();
        };
        face.alive = false;
        std::mem::take(&mut face.outside)
    }

    fn above(&self, face: usize, point: usize) -> Option<bool> {
        let point = *self.points.get(point)?;
        let plane = self.planes.get(face)?;
        Some(sees(
            plane,
            self.faces.get(face)?,
            point,
            plane.height(point),
        ))
    }

    /// Gives each of `points` to the first of the faces from `from` on that it is above. A point above none of
    /// them is inside.
    fn assign(
        &mut self,
        points: impl Iterator<Item = usize>,
        from: usize,
        work: &mut usize,
    ) -> Option<()> {
        let planes = self.planes.get(from..)?;
        let faces = self.faces.get_mut(from..)?;
        let mut left = *work;
        for at in points {
            let point = *self.points.get(at)?;
            for (plane, face) in planes.iter().zip(faces.iter_mut()) {
                let Some(rest) = left.checked_sub(1) else {
                    *work = 0;
                    return None;
                };
                left = rest;
                let height = plane.height(point);
                if height >= -plane.error && sees(plane, face, point, height) {
                    // a far point; which one does not change the result, so the floats are enough
                    if face.outside.is_empty() || height > face.far.0 {
                        face.far = (height, at);
                    }
                    face.outside.push(at);
                    break;
                }
            }
        }
        *work = left;
        Some(())
    }

    /// Adds points until none is outside.
    fn complete(mut self, limit: usize, work: &mut usize) -> Option<Self> {
        self.assign(0..self.points.len(), 0, work)?;
        let mut added = 4_usize;
        let mut next = 0;
        while let Some(face) = self.faces.get(next) {
            if !face.alive || face.outside.is_empty() {
                next += 1;
                continue;
            }
            if added >= limit {
                return None;
            }
            added += 1;
            let eye = face.far.1;
            self.add(next, eye, work)?;
        }
        Some(self)
    }

    /// Replaces the faces that see the point `eye`, which the face `start` does, by the faces from it to the
    /// edges around them.
    fn add(&mut self, start: usize, eye: usize, work: &mut usize) -> Option<()> {
        // a face that sees the point is taken out at once, so it is not looked at again
        let mut seen = vec![start];
        let mut orphans = self.remove(start);
        // the edges around the faces that see the point, each with the face on the other side
        let mut horizon = Vec::new();
        let mut at = 0;
        while let Some(&face) = seen.get(at) {
            at += 1;
            let found = self.faces.get(face)?;
            let [a, b, c] = found.corners;
            let neighbours = found.neighbours;
            for (neighbour, (from, to)) in neighbours.into_iter().zip([(a, b), (b, c), (c, a)]) {
                if !self.faces.get(neighbour)?.alive {
                    continue;
                }
                *work = work.checked_sub(1)?;
                if self.above(neighbour, eye)? {
                    seen.push(neighbour);
                    orphans.append(&mut self.remove(neighbour));
                } else {
                    horizon.push((from, to, neighbour));
                }
            }
        }
        let from = self.faces.len();
        // the new face of the edge from each corner of the horizon
        let mut starts: Vec<(usize, usize)> =
            horizon.iter().map(|&(a, ..)| a).zip(from..).collect();
        starts.sort_unstable();
        let start_of = |corner: usize| {
            let found = starts.binary_search_by_key(&corner, |&(a, _)| a).ok()?;
            starts.get(found).map(|&(_, face)| face)
        };
        for (&(a, b, outer), new) in horizon.iter().zip(from..) {
            self.face([a, b, eye])?;
            let next = start_of(b)?;
            let face = self.faces.get_mut(new)?;
            let [across, after, _] = &mut face.neighbours;
            (*across, *after) = (outer, next);
            let face = self.faces.get_mut(outer)?;
            let [p, q, r] = face.corners;
            let edge = [(p, q), (q, r), (r, p)]
                .iter()
                .position(|&edge| edge == (b, a))?;
            *face.neighbours.get_mut(edge)? = new;
        }
        for new in from..self.faces.len() {
            let after = self.faces.get(new)?.neighbours.get(1).copied()?;
            *self.faces.get_mut(after)?.neighbours.get_mut(2)? = new;
        }
        orphans.retain(|&point| point != eye);
        self.assign(orphans.into_iter(), from, work)
    }
}

#[cfg(test)]
mod tests {
    use rand_chacha::ChaCha8Rng;
    use rand_core::{Rng, SeedableRng};

    use super::*;

    fn unlimited() -> Budget {
        Budget {
            points: usize::MAX,
            work: usize::MAX,
        }
    }

    /// A number from -1 to 1.
    fn number(rng: &mut ChaCha8Rng) -> f32 {
        f32::from(u16::try_from(rng.next_u32() >> 16).unwrap()) / 32767.5 - 1.0
    }

    /// The largest and the smallest value of `row · point` for each row.
    fn extent(points: &[[f32; 3]], rows: &[[f32; 3]; 3]) -> Vec<(f64, f64)> {
        rows.iter()
            .map(|row| {
                points
                    .iter()
                    .map(|point| {
                        row.iter()
                            .zip(point)
                            .map(|(a, b)| f64::from(*a) * f64::from(*b))
                            .sum::<f64>()
                    })
                    .fold((f64::MAX, f64::MIN), |(low, high), value| {
                        (low.min(value), high.max(value))
                    })
            })
            .collect()
    }

    /// Asserts that the boxes of `kept` and of `all` are equal within the documented distance, for random
    /// matrices: turns, uneven scales, shears and mirrors.
    #[track_caller]
    fn assert_same_boxes(all: &[[f32; 3]], kept: &[[f32; 3]], rng: &mut ChaCha8Rng) {
        for _ in 0..50 {
            let rows: [[f32; 3]; 3] =
                std::array::from_fn(|_| std::array::from_fn(|_| 4.0 * number(rng)));
            for ((row, all), kept) in rows.iter().zip(extent(all, &rows)).zip(extent(kept, &rows)) {
                let norm = row
                    .iter()
                    .map(|v| f64::from(*v).powi(2))
                    .sum::<f64>()
                    .sqrt();
                let tolerance = norm * MAX_DISTANCE + 1e-9;
                assert!((all.0 - kept.0).abs() <= tolerance, "{all:?} {kept:?}");
                assert!((all.1 - kept.1).abs() <= tolerance, "{all:?} {kept:?}");
            }
        }
    }

    fn kept(points: &[[f32; 3]]) -> Vec<[f32; 3]> {
        extreme_points(points, &mut unlimited()).unwrap()
    }

    /// Clouds in a box, on a sphere, on a plane, on a line, on a coarse grid (many coplanar points) and very
    /// small ones (many points that round to the same integers).
    #[test]
    fn the_box_of_the_kept_points_is_that_of_all_points() {
        let mut rng = ChaCha8Rng::seed_from_u64(160);
        for case in 0..600 {
            let count = 1 + rng.next_u32() % if case % 10 == 0 { 2000 } else { 40 };
            let tilt: [f32; 3] = std::array::from_fn(|_| number(&mut rng));
            let points: Vec<[f32; 3]> = (0..count)
                .map(|_| {
                    let [x, y, z]: [f32; 3] = std::array::from_fn(|_| number(&mut rng));
                    match case % 6 {
                        0 => [10.0 * x, 3.0 * y, z],
                        1 => {
                            let length = (x * x + y * y + z * z).sqrt().max(1e-3);
                            [x / length, y / length, z / length]
                        }
                        2 => [x, y, x * tilt[0] + y * tilt[1]],
                        3 => [x * tilt[0], x * tilt[1], x * tilt[2]],
                        4 => [x, y, z].map(|v| (v * 2.0).round()),
                        _ => [x, y, z].map(|v| v * 1e-4),
                    }
                })
                .collect();
            let kept = kept(&points);
            assert!(kept.iter().all(|point| points.contains(point)));
            assert_same_boxes(&points, &kept, &mut rng);
        }
    }

    #[test]
    fn a_cube_of_many_points_keeps_its_eight_corners() {
        let steps = [-1.0, -0.5, 0.0, 0.5, 1.0];
        let points: Vec<[f32; 3]> = steps
            .iter()
            .flat_map(|x| steps.iter().map(move |y| (*x, *y)))
            .flat_map(|(x, y)| steps.iter().map(move |z| [x, y, *z]))
            .collect();
        let kept = kept(&points);
        assert_eq!(kept.len(), 8, "{kept:?}");
        assert!(kept.iter().flatten().all(|v| (v.abs() - 1.0).abs() < 1e-6));
    }

    #[test]
    fn degenerate_sets_keep_their_ends() {
        assert_eq!(kept(&[]), Vec::<[f32; 3]>::new());
        assert_eq!(kept(&[[1.0, 2.0, 3.0]]), [[1.0, 2.0, 3.0]]);
        // one point many times
        assert_eq!(kept(&[[1.0, 2.0, 3.0]; 100]), [[1.0, 2.0, 3.0]]);
        // a line
        let line: Vec<[f32; 3]> = (0..100_u8).map(|at| [f32::from(at), 0.0, 0.0]).collect();
        assert_eq!(kept(&line), [[0.0; 3], [99.0, 0.0, 0.0]]);
        // a square with points inside and on its edges
        let square: Vec<[f32; 3]> = (0..25_u8)
            .map(|at| [f32::from(at % 5), 7.0, f32::from(at / 5)])
            .collect();
        assert_eq!(kept(&square).len(), 4);
    }

    #[test]
    fn the_result_does_not_depend_on_the_order_of_the_points() {
        let mut rng = ChaCha8Rng::seed_from_u64(7);
        let mut points: Vec<[f32; 3]> = (0..500)
            .map(|_| std::array::from_fn(|_| number(&mut rng)))
            .collect();
        let first = kept(&points);
        points.reverse();
        assert_eq!(kept(&points), first);
    }

    #[test]
    fn past_a_limit_there_are_no_points() {
        let mut rng = ChaCha8Rng::seed_from_u64(3);
        let points: Vec<[f32; 3]> = (0..200)
            .map(|_| {
                let [x, y, z]: [f32; 3] = std::array::from_fn(|_| number(&mut rng));
                let length = (x * x + y * y + z * z).sqrt().max(1e-3);
                [x / length, y / length, z / length]
            })
            .collect();
        let needed = kept(&points).len();
        assert!(needed > 150);
        let mut budget = Budget {
            points: needed - 1,
            work: usize::MAX,
        };
        assert_eq!(extreme_points(&points, &mut budget), None);
        assert_eq!(budget.points, needed - 1);
        let mut budget = Budget {
            points: usize::MAX,
            work: 100,
        };
        assert_eq!(extreme_points(&points, &mut budget), None);
        // the limit is reached while the points are assigned: all of it is used
        let mut budget = Budget {
            points: usize::MAX,
            work: 700,
        };
        assert_eq!(extreme_points(&points, &mut budget), None);
        assert_eq!(budget.work, 0);
        let mut budget = Budget {
            points: needed * 2,
            work: usize::MAX,
        };
        assert!(extreme_points(&points, &mut budget).is_some());
        assert_eq!(budget.points, needed);
        // too far from the zero for the integers, and the largest numbers
        assert_eq!(extreme_points(&[[2e4, 0.0, 0.0]], &mut unlimited()), None);
        assert_eq!(
            extreme_points(&[[f32::MAX, f32::MIN, 0.0]], &mut unlimited()),
            None
        );
        // the farthest coordinates that are rounded do not overflow
        let far = 16384.0;
        let corners: Vec<[f32; 3]> = (0..8_u8)
            .map(|at| std::array::from_fn(|axis| if at >> axis & 1 == 0 { -far } else { far }))
            .collect();
        assert_eq!(kept(&corners).len(), 8);
    }
}
