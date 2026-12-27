//! Points, rectangles and convex hulls in the plane.
//!
//! Lengths are metres; a point is (x, z) of a model. Nothing here panics: input that is not finite, or beyond
//! [`LIMIT`], gives nothing.

use std::cmp::Ordering;

/// A point or a direction in the plane: (x, z) of a model.
pub type Point = (f64, f64);

/// Coordinates further from zero than this are refused, so that no product of two of them overflows.
const LIMIT: f64 = 1e9;

/// A point this close to the line between its neighbours is no corner of a hull.
const TOLERANCE: f64 = 1e-9;

/// A turned rectangle; `along` is the unit vector of the long side.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Rect {
    /// The middle.
    pub centre: Point,
    /// Unit vector of the long side. A vector without a direction counts as east.
    pub along: Point,
    /// Half the length along `along`, and half the width. A half side below zero counts as zero.
    pub half: (f64, f64),
}

impl Rect {
    /// The rectangle around `centre`: `along` is the direction of the long side, `half` the half length and the
    /// half width.
    #[must_use]
    pub fn new(centre: Point, along: Point, half: (f64, f64)) -> Self {
        Self {
            centre,
            along,
            half,
        }
    }

    /// The unit vectors of the two sides: `along`, and a quarter turn counter-clockwise from it.
    fn axes(&self) -> [Point; 2] {
        let length = libm::hypot(self.along.0, self.along.1);
        let (e, n) = if length > 0.0 && length.is_finite() {
            (self.along.0 / length, self.along.1 / length)
        } else {
            (1.0, 0.0)
        };
        [(e, n), (-n, e)]
    }

    /// The half sides, none below zero.
    fn halves(&self) -> (f64, f64) {
        (self.half.0.max(0.0), self.half.1.max(0.0))
    }

    /// The four corners, counter-clockwise.
    #[must_use]
    pub fn corners(&self) -> [Point; 4] {
        self.corners_on(self.axes())
    }

    fn corners_on(&self, [along, side]: [Point; 2]) -> [Point; 4] {
        let (l, w) = self.halves();
        [(-l, -w), (l, -w), (l, w), (-l, w)].map(|(x, y)| {
            (
                self.centre.0 + x * along.0 + y * side.0,
                self.centre.1 + x * along.1 + y * side.1,
            )
        })
    }
}

fn in_range(v: f64) -> bool {
    v.abs() <= LIMIT
}

/// The dot product.
#[must_use]
pub(super) fn dot(a: Point, b: Point) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

/// The convex hull, counter-clockwise from the westmost (then southmost) corner, no point twice; empty
/// when there are fewer than 3 corners or a coordinate is not finite or beyond [`LIMIT`].
///
/// A point within a nanometre of the side between its neighbours is no corner; no point is further than
/// that outside the hull. The order of the input does not change the result.
#[must_use]
pub(super) fn hull(points: &[Point]) -> Vec<Point> {
    if !points.iter().all(|p| in_range(p.0) && in_range(p.1)) {
        return Vec::new();
    }
    // Adding zero turns -0.0 into 0.0, which `total_cmp` would else sort apart.
    let mut sorted: Vec<Point> = points.iter().map(|p| (p.0 + 0.0, p.1 + 0.0)).collect();
    sorted.sort_unstable_by(compare);
    sorted.dedup_by(|a, b| compare(a, b).is_eq());

    // Andrew's monotone chain: the lower side from west to east, then the upper side back.
    let mut ring = chain(sorted.iter());
    let mut upper = chain(sorted.iter().rev());
    // Each side ends where the other one starts.
    ring.pop();
    upper.pop();
    ring.append(&mut upper);

    let mut corners = without_flat_corners(&ring);
    let west = corners
        .iter()
        .enumerate()
        .min_by(|a, b| compare(a.1, b.1))
        .map_or(0, |(i, _)| i);
    corners.rotate_left(west);
    if corners.len() < 3 {
        corners.clear();
    }
    corners
}

/// West to east, then south to north.
fn compare(a: &Point, b: &Point) -> Ordering {
    a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
}

/// One side of the hull: the points of `sorted` where the way turns counter-clockwise. The test is exact
/// enough to keep every corner; [`without_flat_corners`] then takes out the ones that are hardly any.
fn chain<'a>(sorted: impl Iterator<Item = &'a Point>) -> Vec<Point> {
    let mut side: Vec<Point> = Vec::new();
    for &p in sorted {
        while let [.., from, last] = side[..] {
            let turn = (last.0 - from.0) * (p.1 - from.1) - (last.1 - from.1) * (p.0 - from.0);
            if turn > 0.0 {
                break;
            }
            side.pop();
        }
        side.push(p);
    }
    side
}

/// The corners of the closed `ring` without those within [`TOLERANCE`] of the outline that stays.
///
/// Douglas and Peucker's way: a run between two kept corners is replaced by its chord only when every
/// point of it is near the chord, so that small errors do not add up.
fn without_flat_corners(ring: &[Point]) -> Vec<Point> {
    // Two corners far apart to start with: the furthest from any corner, and the furthest from that one.
    let furthest = |from: Point| {
        let far = |p: &Point| libm::hypot(p.0 - from.0, p.1 - from.1);
        ring.iter()
            .enumerate()
            .max_by(|a, b| far(a.1).total_cmp(&far(b.1)))
    };
    let Some((start, &first)) = ring.first().and_then(|&p| furthest(p)) else {
        return Vec::new();
    };
    let Some((_, &second)) = furthest(first) else {
        return Vec::new();
    };

    // The ring once around from `first`, closed.
    let mut around = ring.to_vec();
    around.rotate_left(start);
    around.push(first);
    let opposite = around.iter().position(|&p| compare(&p, &second).is_eq());
    let Some(opposite) = opposite else {
        return Vec::new();
    };

    let mut kept = vec![false; around.len()];
    let mut runs = vec![(0, opposite), (opposite, around.len() - 1)];
    while let Some((from, to)) = runs.pop() {
        for end in [from, to] {
            if let Some(k) = kept.get_mut(end) {
                *k = true;
            }
        }
        let (Some(&a), Some(&b), Some(run)) =
            (around.get(from), around.get(to), around.get(from + 1..to))
        else {
            continue;
        };
        let worst = run
            .iter()
            .enumerate()
            .map(|(i, &p)| (from + 1 + i, segment_distance(p, a, b)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, off)) = worst
            && off > TOLERANCE
        {
            runs.extend([(from, i), (i, to)]);
        }
    }

    // The last one is `first` again.
    around.pop();
    around
        .into_iter()
        .zip(kept)
        .filter_map(|(p, keep)| keep.then_some(p))
        .collect()
}

/// Distance of `p` from the line piece from `a` to `b`.
#[must_use]
pub(super) fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let way = (b.0 - a.0, b.1 - a.1);
    let to = (p.0 - a.0, p.1 - a.1);
    let length = dot(way, way);
    let at = if length > 0.0 {
        (dot(to, way) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    libm::hypot(to.0 - at * way.0, to.1 - at * way.1)
}

/// The rectangle of the smallest area around all points; None when they have no area (see [`hull`]).
///
/// `along` points east (`along.0 > 0`, or north for a side that runs north and south). A square has two
/// such sides: it gets the one within 45 degrees of east, north-east for a square standing on a corner.
/// The order of the input does not change the result.
#[must_use]
pub(super) fn smallest_rect(points: &[Point]) -> Option<Rect> {
    let corners = hull(points);
    let first = *corners.first()?;
    // One side of the smallest rectangle lies on a side of the hull: try them all.
    let mut best: Option<(f64, Rect)> = None;
    for (from, to) in corners.iter().zip(corners.iter().cycle().skip(1)) {
        let length = libm::hypot(to.0 - from.0, to.1 - from.1);
        if length <= 0.0 {
            continue;
        }
        let u = ((to.0 - from.0) / length, (to.1 - from.1) / length);
        let v = (-u.1, u.0);
        // Measured from a corner of the hull, to keep the precision of points far from zero.
        let (mut low, mut high) = ((0.0_f64, 0.0_f64), (0.0_f64, 0.0_f64));
        for p in &corners {
            let d = (p.0 - first.0, p.1 - first.1);
            let at = (dot(d, u), dot(d, v));
            low = (low.0.min(at.0), low.1.min(at.1));
            high = (high.0.max(at.0), high.1.max(at.1));
        }
        let area = (high.0 - low.0) * (high.1 - low.1);
        if best.is_some_and(|(least, _)| area >= least) {
            continue;
        }
        let middle = (f64::midpoint(low.0, high.0), f64::midpoint(low.1, high.1));
        let rect = Rect {
            centre: (
                first.0 + middle.0 * u.0 + middle.1 * v.0,
                first.1 + middle.0 * u.1 + middle.1 * v.1,
            ),
            along: u,
            half: ((high.0 - low.0) / 2.0, (high.1 - low.1) / 2.0),
        };
        best = Some((area, rect));
    }
    best.map(|(_, rect)| long_side_east(rect))
}

/// Puts the long side into `half.0` and turns `along` the way [`smallest_rect`] promises.
fn long_side_east(rect: Rect) -> Rect {
    let (mut e, mut n) = rect.along;
    let (mut long, mut short) = rect.half;
    let square = (long - short).abs() <= TOLERANCE;
    if !square && short > long {
        (e, n) = (-n, e);
        (long, short) = (short, long);
    }
    if e < -TOLERANCE || (e <= TOLERANCE && n < 0.0) {
        (e, n) = (-e, -n);
    }
    // Now within a quarter turn either way of east; a square may be turned by one more.
    if square {
        if n > e + TOLERANCE {
            (e, n) = (n, -e);
        } else if n <= -e + TOLERANCE {
            (e, n) = (-n, e);
        }
    }
    Rect {
        along: (e + 0.0, n + 0.0),
        half: (long, short),
        ..rect
    }
}
