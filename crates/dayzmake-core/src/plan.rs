//! The floor plan of a model: the view from above, with x to the right and z up.
//!
//! A [`Plan`] has layers in metres, in the axes of the model file, counted from the zero of the author:
//!
//! - the floors: the Roadway LOD up to 2 m over the floor of the storey of the cut, darker when higher, and no
//!   lower than 0.5 m under that floor,
//! - the edges: all sides of the triangles of the collision mesh,
//! - the walls: the collision mesh cut at [`PlanOptions::cut`]. The heights and the cut are rounded to 0.1 mm. A wall
//!   whose top is at the cut is in the plan. A wall whose bottom is at the cut is not,
//! - the rectangle around the body, the zero, and the marks of doors and openings.
//!
//! [`Plan::to_svg`] writes it as an SVG picture with 12 px for 1 m, so that all plans have one scale. The picture has
//! its own style, with light and dark colours. The same input gives the same bytes on every machine. The order of the
//! triangles does not change them. With the feature `render`, `render::render_plan` draws the same plan as a picture
//! of pixels.
//!
//! The rules of the drawing come from the contact sheet of the buildings in Náves.
//!
//! # Example
//!
//! ```
//! use dayzmake_core::building::{Mesh, Meshes};
//! use dayzmake_core::plan::{Mark, MarkKind, Plan, PlanOptions};
//!
//! let wall = Mesh::new(
//!     vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 3.0, 0.0]],
//!     vec![[0, 1, 2]],
//!     Vec::new(),
//! );
//! let door = Mark::new((2.0, 0.0), (0.0, -1.0), 1.0, 0.1, MarkKind::Door);
//! let plan = Plan::new(&Meshes::new(wall, None, 0.0), None, &[door], &PlanOptions::default())?;
//! assert!(plan.to_svg().starts_with("<svg "));
//! # Ok::<(), std::io::Error>(())
//! ```
//!
//! # The usual way
//!
//! [`Plan::of_building`] makes the plan of a model from its meshes, with the marks and the rectangle of a building:
//!
//! ```no_run
//! use dayzmake_core::building::Meshes;
//! use dayzmake_core::plan::{Plan, PlanOptions};
//!
//! let bytes = std::fs::read("house.p3d")?;
//! let meshes = Meshes::read(&bytes)?.ok_or_else(|| std::io::Error::other("no Geometry LOD"))?;
//! let (plan, shape) = Plan::of_building(&meshes, &PlanOptions::default().with_cut(1.2))?;
//! if shape.is_none() {
//!     // no building: the plan has no doors and no rectangle
//! }
//! std::fs::write("house.svg", plan.to_svg())?;
//! # Ok::<(), std::io::Error>(())
//! ```
//!
//! [`Plan::new`] takes a rectangle and marks of your own. For the marks of a building, use [`marks_of`] on its
//! [shape](crate::building::building_shape), with the cut of the options.
//!
//! # The storeys of a model
//!
//! One cut shows one storey. [`PlanOptions::storey_cuts`] gives the heights of the cuts of a model, one for each
//! storey: 1.2 m over the floor of that storey. Make one plan for each of them with
//! [`PlanOptions::with_cut`](PlanOptions::with_cut):
//!
//! ```no_run
//! use dayzmake_core::building::Meshes;
//! use dayzmake_core::plan::PlanOptions;
//!
//! let bytes = std::fs::read("house.p3d")?;
//! let meshes = Meshes::read(&bytes)?.ok_or_else(|| std::io::Error::other("no Geometry LOD"))?;
//! let options = PlanOptions::default();
//! let cuts = options.storey_cuts(&meshes, None);
//! for (at, cut) in cuts.into_iter().enumerate() {
//!     let storey = options.clone().with_cut(cut);
//!     let (plan, _) = dayzmake_core::plan::Plan::of_building(&meshes, &storey)?;
//!     std::fs::write(format!("house-{}.svg", at + 1), plan.to_svg())?;
//! }
//! # Ok::<(), std::io::Error>(())
//! ```

pub(crate) mod style;

use std::cmp::Ordering;
use std::fmt::Write as _;
use std::io::Error;

use crate::building::{
    BuildingShape, EntranceKind, LEVEL_NORMAL, MAX_COORDINATE_M, Mesh, Meshes, Point, Rect,
    building_shape, proxy_triangles, sane,
};

/// Floors up to this height over the floor of the storey are drawn.
const MAX_FLOOR_M: f64 = 2.0;
/// Floors under this height below the floor of the storey are not drawn: the ground of a model often lies a little
/// under the floor of its lowest storey.
const MIN_FLOOR_M: f64 = -0.5;
/// The walls of a storey are cut this far over the floor of that storey.
const CUT_OVER_FLOOR_M: f64 = 1.2;
/// Two floors are of one storey when the higher one is less than this over the lower one: one stands between them.
const STOREY_GAP_M: f64 = 1.8;
/// A part of the floors with a smaller area from above is no floor of a storey: a step, a rail, a sill.
const MIN_FLOOR_M2: f64 = 1.0;
/// Two heights of floors that differ less than this are one floor.
const SAME_FLOOR_M: f64 = 0.05;
/// Most storeys of one model. Each storey is one plan in a sheet, so this bounds the work and the files.
pub const MAX_STOREYS: usize = 20;
/// Rounding of the heights of a model that is centred by itself.
const FLOOR_SLACK_M: f64 = 0.001;
/// A floor at or over such a height is one shade darker.
const FLOOR_STEPS_M: [f64; 4] = [0.4, 0.8, 1.2, 1.6];
/// Length of the arrow of a way in, and of its head, and half the width of the head.
const ARROW_M: f64 = 1.6;
const HEAD_M: (f64, f64) = (0.8, 0.45);
/// Free ground around a drawing, for the arrows and the heights of the sills.
const MARGIN_M: f64 = 2.5;
/// Half the length of the tick at each end of the bar of an inner door: it is longer than a wall is thick.
const TICK_M: f64 = 0.35;
/// Half the size of the cross at the zero.
pub(crate) const ZERO_ARM_M: f64 = 0.5;
/// Half the width of one character of a height, and half its height, at the size of the text.
const CHAR_M: f64 = 0.3;
const LINE_M: f64 = 0.6;
/// More sides of triangles and marks than this are no building.
const MAX_LINES: usize = 2_000_000;

/// What a [`Mark`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MarkKind {
    /// A door to outside: a bar, a filled arrow and the height of the sill.
    Door,
    /// An opening without a door: a broken bar, a hollow arrow and the height of the sill.
    Opening,
    /// A door between two rooms: a thin bar with a tick across the wall at each end.
    InnerDoor,
}

/// A door or an opening to draw on a [`Plan`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Mark {
    /// The middle.
    pub at: Point,
    /// The direction out of the building; for an inner door, the direction across the leaf. Its length does not
    /// count, but it must not be zero.
    pub dir: Point,
    /// The width. It must be above zero.
    pub width: f64,
    /// Height of the lower edge over the zero.
    pub sill: f64,
    /// What it is.
    pub kind: MarkKind,
}

impl Mark {
    /// A mark with this middle, direction, width, height of the sill and kind.
    #[must_use]
    pub fn new(at: Point, dir: Point, width: f64, sill: f64, kind: MarkKind) -> Self {
        Self {
            at,
            dir,
            width,
            sill,
            kind,
        }
    }
}

/// The marks of a building shape: all entrances, at any height, then the inner doors that the cut goes through.
///
/// A door that [`Plan::new`] refuses, such as one without width, is left out. No door of a real building is such a
/// door.
#[must_use]
pub fn marks_of(shape: &BuildingShape, cut: f64) -> Vec<Mark> {
    let ways = shape.entrances.iter().map(|e| {
        let kind = match e.kind {
            EntranceKind::Door => MarkKind::Door,
            EntranceKind::Opening => MarkKind::Opening,
        };
        Mark::new(e.at, e.dir, e.width, e.sill, kind)
    });
    let inner = shape
        .inner_doors
        .iter()
        .filter(|d| d.sill < cut && cut < d.top)
        .map(|d| Mark::new(d.at, d.dir, d.width, d.sill, MarkKind::InnerDoor));
    ways.chain(inner).filter(drawable).collect()
}

/// What a [`Plan`] shows. The default is a cut at 1.2 m and all layers.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each layer has its own switch"
)]
pub struct PlanOptions {
    /// The height over the zero at which the walls are cut. The default 1.2 m shows the lowest storey of a model
    /// whose floor is at the zero. [`PlanOptions::storey_cuts`] gives the cut of each storey of a model. The floors
    /// are those of the storey that the cut shows: up to 2 m over the floor 1.2 m under the cut.
    pub cut: f64,
    /// Whether the floors are drawn.
    pub floors: bool,
    /// Whether the edges of the collision mesh are drawn.
    pub edges: bool,
    /// Whether the cut walls are drawn.
    pub walls: bool,
    /// Whether the rectangle is drawn.
    pub rect: bool,
    /// Whether the zero is drawn.
    pub zero: bool,
    /// Whether the marks are drawn.
    pub marks: bool,
}

impl Default for PlanOptions {
    fn default() -> Self {
        Self {
            cut: CUT_OVER_FLOOR_M,
            floors: true,
            edges: true,
            walls: true,
            rect: true,
            zero: true,
            marks: true,
        }
    }
}

impl PlanOptions {
    /// Cuts the walls at this height over the zero.
    #[must_use]
    pub fn with_cut(mut self, cut: f64) -> Self {
        self.cut = cut;
        self
    }

    /// Draws no floors.
    #[must_use]
    pub fn without_floors(mut self) -> Self {
        self.floors = false;
        self
    }

    /// Draws no edges.
    #[must_use]
    pub fn without_edges(mut self) -> Self {
        self.edges = false;
        self
    }

    /// Draws no cut walls.
    #[must_use]
    pub fn without_walls(mut self) -> Self {
        self.walls = false;
        self
    }

    /// Draws no rectangle.
    #[must_use]
    pub fn without_rect(mut self) -> Self {
        self.rect = false;
        self
    }

    /// Draws no zero.
    #[must_use]
    pub fn without_zero(mut self) -> Self {
        self.zero = false;
        self
    }

    /// Draws no marks.
    #[must_use]
    pub fn without_marks(mut self) -> Self {
        self.marks = false;
        self
    }

    /// The heights at which to cut the walls to show each storey of a model, the lowest storey first.
    ///
    /// The cut of a storey is [1.2 m](PlanOptions::cut) over the floor of that storey. So the walls of a house
    /// whose floors are at 0.1 m, 1.6 m and 2.5 m are cut at 1.3 m and at 3.7 m: the platform at 1.6 m is part of
    /// the ground storey.
    ///
    /// The floors of a model are the level triangles of its Roadway LOD with at least 1 m² seen from above. Two
    /// floors are of one storey when the higher one is less than 1.8 m over the lower one, because one stands
    /// between them. A staircase and a sill give no storey of their own. Use [`Plan::new`] with a cut over a floor
    /// to draw that storey: the floors of a storey are drawn up to 2 m over its floor.
    ///
    /// `shape` gives the lowest floor inside the model, for a model whose Roadway LOD has no floor that counts. A
    /// model without a floor at all has one cut: [`PlanOptions::cut`], which is 1.2 m.
    ///
    /// The answer has at most [`MAX_STOREYS`] cuts, from the lowest floor up, so that a hostile model cannot ask
    /// for a plan of each of its heights. The same model gives the same cuts on every machine.
    #[must_use]
    pub fn storey_cuts(&self, meshes: &Meshes, shape: Option<&BuildingShape>) -> Vec<f64> {
        let mut floors = floor_heights(meshes);
        if floors.is_empty() {
            floors.extend(shape.and_then(|shape| shape.floor));
        }
        let mut cuts: Vec<f64> = Vec::new();
        let mut base: Option<f64> = None;
        for floor in floors {
            if base.is_some_and(|base| floor - base < STOREY_GAP_M) {
                continue;
            }
            if cuts.len() >= MAX_STOREYS {
                break;
            }
            base = Some(floor);
            cuts.push(centimetres(floor + CUT_OVER_FLOOR_M));
        }
        if cuts.is_empty() {
            return vec![self.cut];
        }
        cuts
    }
}

/// A line of the plan.
pub(crate) type Line = [Point; 2];

/// A triangle of a floor, counter-clockwise. A higher `level` (0 to 4) is darker and lies on top.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Floor {
    pub(crate) level: u8,
    pub(crate) corners: [Point; 3],
}

/// The arrow of a way in: the shaft and the three corners of the head, the tip first.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Arrow {
    pub(crate) shaft: Line,
    pub(crate) head: [Point; 3],
}

/// A [`Mark`] as it is drawn.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Sign {
    pub(crate) kind: MarkKind,
    pub(crate) bar: Line,
    /// Across the two ends of the bar of an inner door.
    pub(crate) ticks: Option<[Line; 2]>,
    pub(crate) arrow: Option<Arrow>,
    /// The middle of the height of the sill, and its text.
    pub(crate) label: Option<(Point, String)>,
}

/// The floor plan of a model: the layers that the options ask for, in metres, on whole centimetres.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Plan {
    low: Point,
    high: Point,
    /// By level, each triangle once.
    pub(crate) floors: Vec<Floor>,
    /// Sorted, each line once; so are the walls.
    pub(crate) edges: Vec<Line>,
    pub(crate) walls: Vec<Line>,
    pub(crate) rect: Option<[Point; 4]>,
    pub(crate) zero: bool,
    /// In the order of the marks.
    pub(crate) signs: Vec<Sign>,
}

impl Plan {
    /// The plan of these meshes, with this rectangle and these marks.
    ///
    /// Indices that point past a mesh are passed over. A vertex that no triangle has does not count. A triangle of a
    /// `proxy:` selection only marks where the attached model stands: it is no wall and no floor.
    ///
    /// # Errors
    /// The cut is not a number. A coordinate, the lift, or a value of the rectangle or of a mark is not a number or
    /// is more than 1000 m out; a width is not above zero; a direction of a mark is zero. The meshes and the marks have
    /// more than 2,000,000 lines (three for each triangle). The `proxy:` selections of a mesh need more work than
    /// the limit of the shape of a model.
    pub fn new(
        meshes: &Meshes,
        rect: Option<&Rect>,
        marks: &[Mark],
        options: &PlanOptions,
    ) -> Result<Self, Error> {
        if !options.cut.is_finite() {
            return Err(error!("the height of the cut is not a number"));
        }
        let triangles = |mesh: &Mesh| mesh.triangles.len();
        let lines = triangles(&meshes.collision)
            .saturating_add(meshes.roadway.as_ref().map_or(0, triangles))
            .saturating_mul(3)
            .saturating_add(marks.len());
        if lines > MAX_LINES {
            return Err(error!(
                "the plan has too many lines: {lines}, the limit is {MAX_LINES}"
            ));
        }
        let lift = f64::from(meshes.lift);
        let roadway = meshes.roadway.as_ref();
        let all_sane = sane(&meshes.collision.positions)
            && roadway.is_none_or(|m| sane(&m.positions))
            && near(lift);
        if !all_sane {
            return Err(error!(
                "a vertex or the lift is not a number or lies more than {MAX_COORDINATE_M} m out"
            ));
        }
        let corners = rect.map(rect_corners).transpose()?;
        let signs = marks.iter().map(sign).collect::<Result<Vec<_>, _>>()?;
        // The triangles of a `proxy:` selection only mark where the model that stands there is.
        let excluded = proxy_triangles(&meshes.collision)?;
        let floor_excluded = roadway.map(proxy_triangles).transpose()?;

        let (mut edges, mut walls) = (Vec::new(), Vec::new());
        // of the zero and of all that is drawn
        let (mut low, mut high): (Point, Point) = ((0.0, 0.0), (0.0, 0.0));
        let mut cover = |(x, z): Point| {
            low = (low.0.min(x), low.1.min(z));
            high = (high.0.max(x), high.1.max(z));
        };
        for triangle in faces(&meshes.collision, lift, &excluded) {
            for [x, _, z] in triangle {
                cover((x, z));
            }
            let [a, b, c] = triangle;
            for ([ax, _, az], [bx, _, bz]) in [(a, b), (b, c), (c, a)] {
                if options.edges {
                    add_line(&mut edges, (ax, az), (bx, bz));
                }
            }
            if options.walls
                && let Some([from, to]) = cut(triangle, options.cut)
            {
                add_line(&mut walls, from, to);
            }
        }
        // also when they are off: they belong to the bounds
        let mut floors: Vec<Floor> = Vec::new();
        if let (Some(mesh), Some(excluded)) = (roadway, floor_excluded.as_deref()) {
            // the storey of this cut stands on the floor 1.2 m under it
            let base = options.cut - CUT_OVER_FLOOR_M;
            floors.extend(faces(mesh, lift, excluded).filter_map(|face| floor(face, base)));
        }

        floors
            .iter()
            .flat_map(|f| f.corners)
            .chain(corners.into_iter().flatten())
            .chain(signs.iter().flat_map(|s| s.bar))
            .chain(signs.iter().filter_map(|s| s.ticks).flatten().flatten())
            .chain(marks.iter().map(|m| m.at))
            .for_each(cover);
        (low, high) = (
            (low.0 - MARGIN_M, low.1 - MARGIN_M),
            (high.0 + MARGIN_M, high.1 + MARGIN_M),
        );
        // a height at the outer edge is wider than the margin
        for ((x, z), text) in signs.iter().filter_map(|s| s.label.as_ref()) {
            let half = CHAR_M * text.chars().fold(0.0, |n, _| n + 1.0);
            low = (low.0.min(x - half), low.1.min(z - LINE_M));
            high = (high.0.max(x + half), high.1.max(z + LINE_M));
        }
        // whole centimetres, never smaller
        let low = (
            (low.0 * 100.0).floor() / 100.0,
            (low.1 * 100.0).floor() / 100.0,
        );
        let high = (
            (high.0 * 100.0).ceil() / 100.0,
            (high.1 * 100.0).ceil() / 100.0,
        );

        if !options.floors {
            floors.clear();
        }
        floors.sort_by(|a, b| {
            let corners = a.corners.iter().zip(&b.corners);
            let first = corners.map(|(a, b)| order(*a, *b)).find(|o| o.is_ne());
            a.level.cmp(&b.level).then(first.unwrap_or(Ordering::Equal))
        });
        floors.dedup();
        Ok(Self {
            low,
            high,
            floors,
            edges: each_once(edges),
            walls: each_once(walls),
            rect: corners.filter(|_| options.rect).map(|c| c.map(snapped)),
            zero: options.zero,
            signs: if options.marks { signs } else { Vec::new() },
        })
    }

    /// The plan of these meshes with what [`building_shape`] finds in them: the marks of [`marks_of`] at the cut of
    /// the options, and the rectangle. It also gives the shape. A model that is no building has the plan without marks
    /// and rectangle, and [`None`].
    ///
    /// # Errors
    /// The errors of [`building_shape`] and of [`Plan::new`].
    pub fn of_building(
        meshes: &Meshes,
        options: &PlanOptions,
    ) -> Result<(Self, Option<BuildingShape>), Error> {
        let shape = building_shape(meshes)?;
        let marks = shape
            .as_ref()
            .map_or_else(Vec::new, |shape| marks_of(shape, options.cut));
        let rect = shape.as_ref().map(|shape| &shape.rect);
        let plan = Self::new(meshes, rect, &marks, options)?;
        Ok((plan, shape))
    }

    /// The lower and the upper corner (x, z) of the drawing: 2.5 m around the model, the floors, the rectangle, the
    /// marks and the zero, and more where the height of a sill needs it. The layers that are off do not change it.
    #[must_use]
    pub fn bounds(&self) -> (Point, Point) {
        (self.low, self.high)
    }

    /// The plan as an SVG picture. Its units are centimetres, its y is -z, and 1 m is 12 px.
    #[must_use]
    pub fn to_svg(&self) -> String {
        let (west, north) = (cm(self.low.0), cm(-self.high.1));
        let (width, depth) = (self.high.0 - self.low.0, self.high.1 - self.low.1);
        let mut out = String::new();
        push(
            &mut out,
            format_args!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" class=\"plan\" viewBox=\"{west} {north} {} {}\" \
                 width=\"{:.2}\" height=\"{:.2}\" role=\"img\" aria-label=\"Plan from above\">\n<style>\n{}\
                 </style>\n<rect class=\"ground\" x=\"{west}\" y=\"{north}\" width=\"{0}\" height=\"{1}\"/>\n",
                cm(width),
                cm(depth),
                width * 12.0,
                depth * 12.0,
                style::css(),
            ),
        );
        for level in self.floors.chunk_by(|a, b| a.level == b.level) {
            let class = level.first().map_or(0, |f| f.level);
            push(
                &mut out,
                format_args!("<path class=\"floor l{class}\" d=\""),
            );
            for floor in level {
                let [a, b, c] = floor.corners.map(place);
                push(&mut out, format_args!("M{a}L{b}L{c}Z"));
            }
            out.push_str("\"/>\n");
        }
        for (class, lines) in [("edges", &self.edges), ("walls", &self.walls)] {
            if lines.is_empty() {
                continue;
            }
            push(&mut out, format_args!("<path class=\"{class}\" d=\""));
            for line in lines {
                let [a, b] = line.map(place);
                push(&mut out, format_args!("M{a}L{b}"));
            }
            out.push_str("\"/>\n");
        }
        if let Some(rect) = self.rect {
            push(
                &mut out,
                format_args!(
                    "<path class=\"rect\" d=\"M{}Z\"/>\n",
                    rect.map(place).join("L")
                ),
            );
        }
        if self.zero {
            let arm = cm(ZERO_ARM_M);
            push(
                &mut out,
                format_args!("<path class=\"zero\" d=\"M-{arm} 0H{arm}M0 -{arm}V{arm}\"/>\n"),
            );
        }
        for sign in &self.signs {
            write_sign(&mut out, sign);
        }
        out.push_str("</svg>\n");
        out
    }
}

fn write_sign(out: &mut String, sign: &Sign) {
    let class = match sign.kind {
        MarkKind::Door => "door",
        MarkKind::Opening => "opening",
        MarkKind::InnerDoor => "inner",
    };
    let [from, to] = sign.bar.map(place);
    push(
        out,
        format_args!("<g class=\"{class}\"><path class=\"bar\" d=\"M{from}L{to}\"/>"),
    );
    if let Some(ticks) = sign.ticks {
        let [[a, b], [c, d]] = ticks.map(|tick| tick.map(place));
        push(
            out,
            format_args!("<path class=\"tick\" d=\"M{a}L{b}M{c}L{d}\"/>"),
        );
    }
    if let Some(arrow) = &sign.arrow {
        let [start, neck] = arrow.shaft.map(place);
        let [tip, left, right] = arrow.head.map(place);
        push(
            out,
            format_args!("<path class=\"arrow\" d=\"M{start}L{neck}M{tip}L{left}L{right}Z\"/>"),
        );
    }
    if let Some(((x, z), text)) = &sign.label {
        // the baseline is a third of the size under the middle
        push(
            out,
            format_args!(
                "<text x=\"{}\" y=\"{}\" dy=\".35em\">{text}</text>",
                cm(*x),
                cm(-z)
            ),
        );
    }
    out.push_str("</g>\n");
}

/// Appends to `out`.
fn push(out: &mut String, text: std::fmt::Arguments) {
    // writing into a String never fails
    let _ = out.write_fmt(text);
}

/// Metres as whole centimetres, the unit inside the picture.
fn cm(metres: f64) -> String {
    // adding zero turns -0 into 0
    format!("{:.0}", (metres * 100.0).round() + 0.0)
}

/// A place on the ground as the picture has it: x to the right, z up.
fn place((x, z): Point) -> String {
    format!("{} {}", cm(x), cm(-z))
}

/// On whole centimetres, so that what is drawn alike is equal.
fn snapped((x, z): Point) -> Point {
    let cm = |v: f64| (v * 100.0).round() / 100.0 + 0.0;
    (cm(x), cm(z))
}

fn order(a: Point, b: Point) -> Ordering {
    a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
}

/// Adds the line, its ends in order; nothing when it has no length.
fn add_line(lines: &mut Vec<Line>, a: Point, b: Point) {
    let (a, b) = (snapped(a), snapped(b));
    match order(a, b) {
        Ordering::Less => lines.push([a, b]),
        Ordering::Greater => lines.push([b, a]),
        Ordering::Equal => {}
    }
}

fn each_once(mut lines: Vec<Line>) -> Vec<Line> {
    lines.sort_unstable_by(|[a, b], [c, d]| order(*a, *c).then(order(*b, *d)));
    lines.dedup();
    lines
}

/// The triangles of a mesh over the zero of the author, without those of a `proxy:` selection: a proxy triangle
/// only marks where the attached model stands. Those with an index past the mesh are passed over.
fn faces<'a>(
    mesh: &'a Mesh,
    lift: f64,
    excluded: &'a [bool],
) -> impl Iterator<Item = [[f64; 3]; 3]> + 'a {
    let corner = move |index: u32| {
        let [x, y, z] = *mesh.positions.get(usize::try_from(index).ok()?)?;
        Some([f64::from(x), f64::from(y) + lift, f64::from(z)])
    };
    let counted = |(_, excluded): &(&[u32; 3], &bool)| !**excluded;
    mesh.triangles
        .iter()
        .zip(excluded)
        .filter(counted)
        .map(|(triangle, _)| triangle)
        .filter_map(move |[a, b, c]| Some([corner(*a)?, corner(*b)?, corner(*c)?]))
}

/// A height on a tenth of a millimetre, so that the rounding of the lift does not decide what is cut.
fn tenth_mm(height: f64) -> f64 {
    (height * 10_000.0).round() / 10_000.0
}

/// Where the triangle is cut by the plane at `height`. A corner at the height counts as over it.
fn cut([a, b, c]: [[f64; 3]; 3], height: f64) -> Option<Line> {
    let height = tenth_mm(height);
    let mut ends = [(a, b), (b, c), (c, a)].into_iter().filter_map(|(p, q)| {
        let ([px, py, pz], [qx, qy, qz]) = (p, q);
        let (py, qy) = (tenth_mm(py), tenth_mm(qy));
        ((py < height) != (qy < height)).then(|| {
            let t = (height - py) / (qy - py);
            (px + t * (qx - px), pz + t * (qz - pz))
        })
    });
    Some([ends.next()?, ends.next()?])
}

/// The triangle as a floor of the storey over `base`; None when it is too high or too low over that floor, or has
/// no area from above. A floor over a higher base is one shade darker.
fn floor(triangle: [[f64; 3]; 3], base: f64) -> Option<Floor> {
    let height = triangle
        .iter()
        .fold(f64::NEG_INFINITY, |high, [_, y, _]| high.max(*y));
    let over = height - base;
    if over > MAX_FLOOR_M + FLOOR_SLACK_M || over < MIN_FLOOR_M - FLOOR_SLACK_M {
        return None;
    }
    let level = FLOOR_STEPS_M
        .iter()
        .zip(1..)
        .fold(0, |level, (step, next)| {
            if over >= step - FLOOR_SLACK_M {
                next
            } else {
                level
            }
        });
    let mut corners = triangle.map(|[x, _, z]| snapped((x, z)));
    let [a, b, c] = corners;
    let twice = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    // on whole centimetres, the smallest area is half a square centimetre
    if twice.abs() < 0.000_05 {
        return None;
    }
    // counter-clockwise all, so that two over each other do not make a hole; from the first corner on
    if twice < 0.0 {
        corners.swap(1, 2);
    }
    let first = corners
        .iter()
        .enumerate()
        .min_by(|a, b| order(*a.1, *b.1))
        .map_or(0, |(i, _)| i);
    corners.rotate_left(first);
    Some(Floor { level, corners })
}

/// The heights of the floors of a model over the zero, ascending and each height once: the level triangles of its
/// Roadway LOD with at least [`MIN_FLOOR_M2`] seen from above. A triangle with an index past the mesh is passed
/// over, and so is one of a `proxy:` selection.
fn floor_heights(meshes: &Meshes) -> Vec<f64> {
    let Some(mesh) = meshes.roadway.as_ref() else {
        return Vec::new();
    };
    let lift = f64::from(meshes.lift);
    // A hostile model can need more work for its `proxy:` selections than a shape may. The heights are then taken
    // from all its triangles, which can only make the cuts of the storeys coarser.
    let excluded = proxy_triangles(mesh).unwrap_or_else(|_| vec![false; mesh.triangles.len()]);
    let corner = |index: u32| {
        let [x, y, z] = *mesh.positions.get(usize::try_from(index).ok()?)?;
        Some([f64::from(x), f64::from(y) + lift, f64::from(z)])
    };
    let mut heights: Vec<f64> = Vec::new();
    for (triangle, excluded) in mesh.triangles.iter().zip(&excluded) {
        if *excluded {
            continue;
        }
        let [a, b, c] = *triangle;
        let (Some(a), Some(b), Some(c)) = (corner(a), corner(b), corner(c)) else {
            continue;
        };
        if !level([a, b, c]) || !roomy([a, b, c]) {
            continue;
        }
        heights.push((a[1] + b[1] + c[1]) / 3.0);
    }
    heights.sort_by(f64::total_cmp);
    heights.dedup_by(|a, b| (*a - *b).abs() < SAME_FLOOR_M);
    heights
}

/// Whether the triangle is level enough for a floor: its normal points more up or down than to the side.
fn level([a, b, c]: [[f64; 3]; 3]) -> bool {
    let (ux, uy, uz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
    let (vx, vy, vz) = (c[0] - a[0], c[1] - a[1], c[2] - a[2]);
    let normal = [uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx];
    let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    length > 0.0 && normal[1].abs() > LEVEL_NORMAL * length
}

/// Whether the triangle has at least [`MIN_FLOOR_M2`] seen from above.
fn roomy([[ax, _, az], [bx, _, bz], [cx, _, cz]]: [[f64; 3]; 3]) -> bool {
    let twice = (bx - ax) * (cz - az) - (bz - az) * (cx - ax);
    twice.abs() / 2.0 >= MIN_FLOOR_M2
}

/// Metres on whole centimetres, so that the cuts of one model are the same numbers everywhere.
fn centimetres(metres: f64) -> f64 {
    (metres * 100.0).round() / 100.0 + 0.0
}

/// Whether a value is a number within [`MAX_COORDINATE_M`] of zero.
fn near(v: f64) -> bool {
    v.abs() <= MAX_COORDINATE_M
}

fn rect_corners(rect: &Rect) -> Result<[Point; 4], Error> {
    let all = [
        rect.centre.0,
        rect.centre.1,
        rect.along.0,
        rect.along.1,
        rect.half.0,
        rect.half.1,
    ];
    let corners = rect.corners();
    if all.iter().all(|v| v.is_finite()) && corners.iter().all(|(x, z)| near(*x) && near(*z)) {
        Ok(corners)
    } else {
        Err(error!(
            "the rectangle is not a number or lies more than {MAX_COORDINATE_M} m out"
        ))
    }
}

/// `dir` with the length 1; [`None`] when it is zero or has a value that is not a number. It is not `hypot`, whose
/// last bit can differ between platforms.
fn unit((dx, dz): Point) -> Option<Point> {
    // so that the squares of a long or a short direction stay numbers
    let largest = dx.abs().max(dz.abs());
    let (dx, dz) = (dx / largest, dz / largest);
    let length = (dx * dx + dz * dz).sqrt();
    // zero and infinity give no number
    length.is_finite().then(|| (dx / length, dz / length))
}

/// Whether a mark can be drawn: its values are numbers in range, its width is above zero and it has a direction.
fn drawable(mark: &Mark) -> bool {
    let (x, z) = mark.at;
    near(x)
        && near(z)
        && near(mark.sill)
        && mark.width > 0.0
        && near(mark.width)
        && unit(mark.dir).is_some()
}

/// The lines and the text of a mark.
fn sign(mark: &Mark) -> Result<Sign, Error> {
    let Some((dx, dz)) = unit(mark.dir).filter(|_| drawable(mark)) else {
        return Err(error!(
            "a mark has a value that is not a number or too large, a width that is not above zero or no direction"
        ));
    };
    let (x, z) = mark.at;
    let at = |out: f64, side: f64| (x + dx * out - dz * side, z + dz * out + dx * side);
    let half = mark.width / 2.0;
    let outside = mark.kind != MarkKind::InnerDoor;
    let neck = ARROW_M - HEAD_M.0;
    // the text is wider than high
    let beyond = ARROW_M + 0.7 + 0.7 * dx.abs();
    Ok(Sign {
        kind: mark.kind,
        bar: [snapped(at(0.0, -half)), snapped(at(0.0, half))],
        ticks: (!outside)
            .then(|| [-half, half].map(|side| [at(-TICK_M, side), at(TICK_M, side)].map(snapped))),
        arrow: outside.then(|| Arrow {
            shaft: [snapped(at(0.0, 0.0)), snapped(at(neck, 0.0))],
            head: [at(ARROW_M, 0.0), at(neck, HEAD_M.1), at(neck, -HEAD_M.1)].map(snapped),
        }),
        label: outside.then(|| {
            let sill = (mark.sill * 100.0).round() / 100.0 + 0.0;
            (snapped(at(beyond, 0.0)), format!("{sill:.2}"))
        }),
    })
}
