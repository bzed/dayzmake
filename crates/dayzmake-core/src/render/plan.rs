//! A [`Plan`] as a picture: the layers, forms and colours of [`Plan::to_svg`], drawn on the processor.
//!
//! The picture is first drawn with 2 x 2 samples for each pixel, one byte for each sample that names a colour. All
//! arithmetic uses `+ - * /` and `sqrt` only, so the pictures are the same bytes on every machine.

use std::io::Error;

use image::{Rgba, RgbaImage};

use super::raster::floor_i64;
use super::{RenderOptions, Theme, glyphs, sheet};
use crate::building::Point;
use crate::plan::style::{
    ARROW_PX, BAR_PX, Colours, DARK, EDGE_PX, INNER_BAR_PX, LIGHT, OPENING_DASH, RECT_DASH,
    RECT_PX, Rgb, TICK_PX, WALL_PX, ZERO_PX,
};
use crate::plan::{Line, MarkKind, Plan, Sign, ZERO_ARM_M};

/// Samples in each direction of a pixel.
const SAMPLES: u32 = 2;
/// The length of the bar of the scale.
const BAR_M: f64 = 10.0;
/// The work that one picture may take: a sample counts 1, a row of samples [`ROW_WORK`] and a shape
/// [`SHAPE_WORK`].
const MAX_WORK: u64 = 1 << 31;
const ROW_WORK: u64 = 16;
const SHAPE_WORK: u64 = 64;
/// Up to this side of a picture, a line has the width in pixels that the SVG gives it; a larger picture has wider
/// lines.
const LINE_SIDE: f64 = 512.0;
/// Narrower lines would break between the samples.
const MIN_LINE: f64 = 1.0;

/// The index of a colour in the palette. The floors are [`FLOOR`] and the four after it, and the edges over these
/// floors are [`EDGED_FLOOR`] and the four after it.
const GROUND: u8 = 0;
const EDGES: u8 = 1;
const INK: u8 = 2;
const RECT: u8 = 3;
const DOOR: u8 = 4;
const OPENING: u8 = 5;
const FLOOR: u8 = 6;
const EDGED_FLOOR: u8 = 11;
/// The floors of [`Plan`] have the levels 0 to this.
const TOP_LEVEL: u8 = 4;

/// A colour of the style, opaque.
fn opaque(colour: Rgb) -> [u8; 4] {
    let [_, r, g, b] = colour.to_be_bytes();
    [r, g, b, 255]
}

/// The colours by their index, with `ground`, the colour behind the plan, first. `edge_part` is the width of an
/// edge in the SVG over the width that it is drawn with: a wider line is that much fainter. An edge is mixed with
/// what lies under it, the ground or a floor.
fn palette(colours: &Colours, ground: [u8; 4], edge_part: f64) -> Vec<[u8; 4]> {
    // on a page that is not opaque, the alpha makes the edge faint
    let behind = if ground[3] == u8::MAX {
        ground
    } else {
        [ground[0], ground[1], ground[2], 0]
    };
    let mut palette = vec![ground];
    palette.push(mix(behind, opaque(colours.edges), edge_part));
    let lines = [colours.ink, colours.rect, colours.door, colours.opening];
    palette.extend(lines.into_iter().chain(colours.floors).map(opaque));
    let edges = opaque(colours.edges);
    palette.extend(
        colours
            .floors
            .map(|floor| mix(opaque(floor), edges, edge_part)),
    );
    palette
}

/// `part` of `over` and the rest of `under`, where the colours have the weights of their alpha values.
fn mix(under: [u8; 4], over: [u8; 4], part: f64) -> [u8; 4] {
    let (top, bottom) = (
        part * f64::from(over[3]),
        (1.0 - part) * f64::from(under[3]),
    );
    let alpha = top + bottom;
    let channel = |over: u8, under: u8| {
        let value = (f64::from(over) * top + f64::from(under) * bottom) / alpha;
        byte(u32::try_from(floor_i64(value + 0.5)).unwrap_or(0))
    };
    [
        channel(over[0], under[0]),
        channel(over[1], under[1]),
        channel(over[2], under[2]),
        byte(u32::try_from(floor_i64(alpha + 0.5)).unwrap_or(0)),
    ]
}

/// The samples of the picture, and the places of the plan on it.
struct Canvas {
    samples: Vec<u8>,
    width: u32,
    height: u32,
    /// Pixels for one metre.
    scale: f64,
    /// The pixel of the point (0, 0) of the plan.
    origin: (f64, f64),
    work: u64,
}

impl Canvas {
    fn pixel(&self, (x, z): Point) -> Point {
        (
            self.origin.0 + x * self.scale,
            self.origin.1 - z * self.scale,
        )
    }

    /// Fills a convex shape whose corners are pixels of the picture. Of two shapes that share a side, one gets each
    /// sample on it.
    fn fill(&mut self, corners: &[Point], colour: u8) -> Result<(), Error> {
        let samples = f64::from(SAMPLES);
        let (width, height) = (self.width * SAMPLES, self.height * SAMPLES);
        let (top, bottom) = corners
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), c| {
                (low.min(c.1 * samples), high.max(c.1 * samples))
            });
        // the rows whose middles are inside
        let first = clamped(top + 0.5, height);
        let end = clamped(bottom + 0.5, height);
        self.spend(SHAPE_WORK + ROW_WORK * u64::from(end.saturating_sub(first)))?;
        for row in first..end {
            let y = f64::from(row) + 0.5;
            let (mut left, mut right) = (f64::INFINITY, f64::NEG_INFINITY);
            for (&from, &to) in corners.iter().zip(corners.iter().cycle().skip(1)) {
                // from the upper end, so that two shapes compute a shared side alike
                let (a, b) = if (from.1, from.0) <= (to.1, to.0) {
                    (from, to)
                } else {
                    (to, from)
                };
                let (ax, ay) = (a.0 * samples, a.1 * samples);
                let (bx, by) = (b.0 * samples, b.1 * samples);
                if (ay <= y) == (by <= y) {
                    continue;
                }
                let x = ax + (bx - ax) * (y - ay) / (by - ay);
                left = left.min(x);
                right = right.max(x);
            }
            let start = clamped(left + 0.5, width);
            let stop = clamped(right + 0.5, width);
            if start >= stop {
                continue;
            }
            self.spend(u64::from(stop - start))?;
            let line = u64::from(row) * u64::from(width);
            let range = usize::try_from(line + u64::from(start))
                .ok()
                .zip(usize::try_from(line + u64::from(stop)).ok());
            if let Some(part) = range.and_then(|(a, b)| self.samples.get_mut(a..b)) {
                if colour == EDGES {
                    for sample in part {
                        *sample = edged(*sample);
                    }
                } else {
                    part.fill(colour);
                }
            }
        }
        Ok(())
    }

    fn spend(&mut self, work: u64) -> Result<(), Error> {
        self.work = self.work.saturating_add(work);
        if self.work > MAX_WORK {
            return Err(error!(
                "the plan has too much to draw at {} x {} pixels",
                self.width, self.height
            ));
        }
        Ok(())
    }

    /// A line of `width` pixels between two pixels. With `cap`, it goes half a width past each end.
    fn stroke(
        &mut self,
        from: Point,
        to: Point,
        width: f64,
        cap: bool,
        colour: u8,
    ) -> Result<(), Error> {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let length = (dx * dx + dy * dy).sqrt();
        if !(length > 0.0 && length.is_finite()) {
            return Ok(());
        }
        let half = width / 2.0;
        let (ax, ay) = (dx / length * half, dy / length * half);
        let (cx, cy) = if cap { (ax, ay) } else { (0.0, 0.0) };
        let (from, to) = ((from.0 - cx, from.1 - cy), (to.0 + cx, to.1 + cy));
        self.fill(
            &[
                (from.0 - ay, from.1 + ax),
                (to.0 - ay, to.1 + ax),
                (to.0 + ay, to.1 - ax),
                (from.0 + ay, from.1 - ax),
            ],
            colour,
        )
    }

    /// Lines in metres.
    fn lines(&mut self, lines: &[Line], width: f64, cap: bool, colour: u8) -> Result<(), Error> {
        for &[a, b] in lines {
            let (a, b) = (self.pixel(a), self.pixel(b));
            self.stroke(a, b, width, cap, colour)?;
        }
        Ok(())
    }

    /// A broken line along these pixels: `on` pixels drawn, `off` pixels free, on and on round the corners.
    fn dashes(
        &mut self,
        corners: &[Point],
        (on, off): (f64, f64),
        width: f64,
        colour: u8,
    ) -> Result<(), Error> {
        let period = on + off;
        // the way along the line before this side
        let mut before = 0.0;
        for (&from, &to) in corners.iter().zip(corners.iter().skip(1)) {
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let length = (dx * dx + dy * dy).sqrt();
            if !(length > 0.0 && length.is_finite()) {
                continue;
            }
            let at = |d: f64| (from.0 + dx * d / length, from.1 + dy * d / length);
            // The dashes are counted, and each step costs work, so that the loop ends.
            let mut dash = u32::try_from(floor_i64(before / period)).unwrap_or(u32::MAX);
            while f64::from(dash) * period < before + length {
                self.spend(SHAPE_WORK)?;
                let start = f64::from(dash) * period - before;
                let (start, end) = (start.max(0.0), (start + on).min(length));
                if end > start {
                    self.stroke(at(start), at(end), width, false, colour)?;
                }
                let Some(next) = dash.checked_add(1) else {
                    break;
                };
                dash = next;
            }
            before += length;
        }
        Ok(())
    }

    /// The bar, ticks and arrow of a mark; `line` gives the pixels of a width of the SVG.
    fn sign(&mut self, sign: &Sign, line: impl Fn(f64) -> f64) -> Result<(), Error> {
        let colour = match sign.kind {
            MarkKind::Door => DOOR,
            MarkKind::Opening => OPENING,
            MarkKind::InnerDoor => INK,
        };
        let [from, to] = sign.bar.map(|p| self.pixel(p));
        match sign.kind {
            MarkKind::Door => self.stroke(from, to, line(BAR_PX), false, colour)?,
            MarkKind::Opening => {
                let (on, off) = OPENING_DASH;
                self.dashes(&[from, to], (line(on), line(off)), line(BAR_PX), colour)?;
            }
            MarkKind::InnerDoor => self.stroke(from, to, line(INNER_BAR_PX), false, colour)?,
        }
        if let Some(ticks) = sign.ticks {
            self.lines(&ticks, line(TICK_PX), false, colour)?;
        }
        let Some(arrow) = &sign.arrow else {
            return Ok(());
        };
        let width = line(ARROW_PX);
        self.lines(&[arrow.shaft], width, false, colour)?;
        let head = arrow.head.map(|p| self.pixel(p));
        // the outline is half outside and half inside the head
        self.fill(&grown(head, width / 2.0), colour)?;
        if sign.kind == MarkKind::Opening {
            self.fill(&grown(head, -width / 2.0), GROUND)?;
        }
        Ok(())
    }

    /// The mean of the samples of each pixel, where the colours have the weights of their alpha values.
    fn image(&self, palette: &[[u8; 4]]) -> RgbaImage {
        let colour = |x: u32, y: u32| {
            let at = u64::from(y) * u64::from(self.width * SAMPLES) + u64::from(x);
            let index = usize::try_from(at)
                .ok()
                .and_then(|at| self.samples.get(at))
                .map_or(0, |&i| usize::from(i));
            palette.get(index).copied().unwrap_or_default()
        };
        RgbaImage::from_fn(self.width, self.height, |x, y| {
            let samples = [(0, 0), (1, 0), (0, 1), (1, 1)]
                .map(|(dx, dy)| colour(x * SAMPLES + dx, y * SAMPLES + dy));
            let [first, rest @ ..] = samples;
            if rest.iter().all(|&s| s == first) {
                return Rgba(first);
            }
            let alpha: u32 = samples.iter().map(|s| u32::from(s[3])).sum();
            let mut mean = [0; 4];
            for (channel, value) in mean.iter_mut().enumerate().take(3) {
                let sum: u32 = samples
                    .iter()
                    .map(|s| u32::from(s[3]) * u32::from(s.get(channel).copied().unwrap_or(0)))
                    .sum();
                *value = byte((sum + alpha / 2).checked_div(alpha).unwrap_or(0));
            }
            mean[3] = byte((alpha + 2) / 4);
            Rgba(mean)
        })
    }
}

/// The index of a sample with an edge over it. The edges are drawn after the floors and before all else.
fn edged(under: u8) -> u8 {
    match under {
        GROUND => EDGES,
        FLOOR..EDGED_FLOOR => under + (EDGED_FLOOR - FLOOR),
        _ => under,
    }
}

fn byte(value: u32) -> u8 {
    u8::try_from(value).unwrap_or(u8::MAX)
}

/// `at` as a number of rows or columns from 0 to `limit`: `floor(at)`. The callers pass an edge plus 0.5, which
/// gives the first sample whose middle is inside an upper or left edge, and the first one whose middle is outside
/// a lower or right edge.
fn clamped(at: f64, limit: u32) -> u32 {
    u32::try_from(floor_i64(at).clamp(0, i64::from(limit))).unwrap_or(0)
}

/// The triangle with all sides moved out by `by` pixels, or in when `by` is negative; all corners in the middle when
/// nothing is left.
fn grown(corners: [Point; 3], by: f64) -> [Point; 3] {
    let [first, second, third] = corners;
    let distance = |from: Point, to: Point| {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        (dx * dx + dy * dy).sqrt()
    };
    let opposite = [
        distance(second, third),
        distance(third, first),
        distance(first, second),
    ];
    let around: f64 = opposite.iter().sum();
    let twice = ((second.0 - first.0) * (third.1 - first.1)
        - (second.1 - first.1) * (third.0 - first.0))
        .abs();
    if !(around > 0.0 && twice > 0.0) {
        return corners;
    }
    // the centre and the radius of the circle inside the triangle
    let centre = corners
        .iter()
        .zip(opposite)
        .fold((0.0, 0.0), |sum, (p, side)| {
            (sum.0 + p.0 * side / around, sum.1 + p.1 * side / around)
        });
    let radius = twice / around;
    let factor = ((radius + by) / radius).max(0.0);
    corners.map(|p| {
        (
            centre.0 + (p.0 - centre.0) * factor,
            centre.1 + (p.1 - centre.1) * factor,
        )
    })
}

/// Draws a text with its middle at `at`, with a rim of the colour of the ground; nothing when it does not fit.
fn label(
    picture: &mut RgbaImage,
    at: Point,
    text: &str,
    scale: u32,
    colour: [u8; 4],
    rim: [u8; 4],
) {
    let width = i64::from(glyphs::width(text, scale));
    let height = i64::from(glyphs::HEIGHT * scale);
    let (x, y) = (floor_i64(at.0) - width / 2, floor_i64(at.1) - height / 2);
    let out = i64::from(scale.div_ceil(2));
    let fits = x >= out
        && y >= out
        && x + width + out <= i64::from(picture.width())
        && y + height + out <= i64::from(picture.height());
    if !fits {
        return;
    }
    for (dx, dy) in [
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ] {
        glyphs::draw(
            picture,
            (x + dx * out, y + dy * out),
            text,
            scale,
            Rgba(rim),
        );
    }
    glyphs::draw(picture, (x, y), text, scale, Rgba(colour));
}

/// Draws the floor plan of a model, with north (+z) up and east (+x) to the right.
///
/// The picture shows the layers of the plan in the forms and colours of [`Plan::to_svg`]. The whole of
/// [`Plan::bounds`] fits into the picture, with one scale for both directions, in the middle. Lines are wider in a
/// larger picture. Lines are at least 1 px wide; an edge that is wider than in the SVG is that much fainter.
///
/// The heights of the sills are written after all marks, so they lie on top of them. The height of a sill that does
/// not fit into the picture is left out.
///
/// Of the [options](RenderOptions), these count:
///
/// - The width and the height.
/// - The theme: its colours of the plan.
/// - The background: the colour behind the plan. When it is the page colour of the theme, as it is after
///   [`RenderOptions::new`] and [`RenderOptions::with_theme`], the plan has the ground colour of the SVG instead.
/// - The decorations: a bar of 10 m in the bottom left corner. The scale is small enough for the bar.
///
/// The same plan and options give the same bytes on every machine.
///
/// # Errors
/// The options have a view or a turn: a plan is a view from above. The errors of [`RenderOptions::check`]. The
/// lines and floors cover the picture so often that the drawing would take too long.
///
/// # Example
///
/// ```
/// use dayzmake_core::building::{Mesh, Meshes};
/// use dayzmake_core::plan::{Plan, PlanOptions};
/// use dayzmake_core::render::{RenderOptions, render_plan};
///
/// let wall = Mesh::new(
///     vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 3.0, 0.0]],
///     vec![[0, 1, 2]],
///     Vec::new(),
/// );
/// let plan = Plan::new(&Meshes::new(wall, None, 0.0), None, &[], &PlanOptions::default())?;
/// let picture = render_plan(&plan, &RenderOptions::new(256, 256, None))?;
/// assert_eq!(picture.dimensions(), (256, 256));
/// # Ok::<(), std::io::Error>(())
/// ```
pub fn render_plan(plan: &Plan, options: &RenderOptions) -> Result<RgbaImage, Error> {
    if options.view.is_some() || options.turn != super::Turn::default() {
        return Err(error!(
            "a floor plan is the view from above: it has no view and no turn"
        ));
    }
    options.check()?;
    let colours = match options.theme {
        Theme::Light => &LIGHT,
        Theme::Dark => &DARK,
    };
    let ground = if options.background == sheet::colours(options.theme).page {
        opaque(colours.ground)
    } else {
        options.background
    };
    let (width, height) = (f64::from(options.width), f64::from(options.height));
    let side = width.min(height);
    let grow = (side / LINE_SIDE).max(1.0);
    let line = |svg: f64| (svg * grow).max(MIN_LINE);
    let palette = palette(colours, ground, EDGE_PX * grow / line(EDGE_PX));
    let text = (options.width.min(options.height) / 256).clamp(1, 6);
    let pad = f64::from(4 * text);
    let tick = f64::from(3 * text);
    // the room under the plan for the bar, its ticks and its text
    let strip = if options.decorations {
        f64::from((glyphs::HEIGHT + 2) * text) + tick + 2.0 * pad
    } else {
        0.0
    };
    let (low, high) = plan.bounds();
    let mut scale = (width / (high.0 - low.0)).min((height - strip) / (high.1 - low.1));
    if options.decorations {
        scale = scale.min((width - 2.0 * pad) / BAR_M);
    }
    let mut canvas = Canvas {
        samples: vec![GROUND; samples(options)?],
        width: options.width,
        height: options.height,
        scale,
        origin: (
            width / 2.0 - f64::midpoint(low.0, high.0) * scale,
            (height - strip) / 2.0 + f64::midpoint(low.1, high.1) * scale,
        ),
        work: 0,
    };

    for (floor, level) in plan.floors.iter().map(|f| (f, f.level.min(TOP_LEVEL))) {
        let corners = floor.corners.map(|p| canvas.pixel(p));
        canvas.fill(&corners, FLOOR + level)?;
    }
    canvas.lines(&plan.edges, line(EDGE_PX), false, EDGES)?;
    canvas.lines(&plan.walls, line(WALL_PX), true, INK)?;
    if let Some(rect) = plan.rect {
        let [a, b, c, d] = rect.map(|p| canvas.pixel(p));
        let (on, off) = RECT_DASH;
        canvas.dashes(&[a, b, c, d, a], (line(on), line(off)), line(RECT_PX), RECT)?;
    }
    if plan.zero {
        let arm = ZERO_ARM_M;
        let cross = [[(-arm, 0.0), (arm, 0.0)], [(0.0, -arm), (0.0, arm)]];
        canvas.lines(&cross, line(ZERO_PX), false, INK)?;
    }
    for sign in &plan.signs {
        canvas.sign(sign, line)?;
    }
    let bar_row = height - pad - tick / 2.0;
    if options.decorations {
        let (from, to) = ((pad, bar_row), (pad + BAR_M * scale, bar_row));
        canvas.stroke(from, to, line(ZERO_PX), false, INK)?;
        for x in [from.0, to.0] {
            let end = ((x, bar_row - tick / 2.0), (x, bar_row + tick / 2.0));
            canvas.stroke(end.0, end.1, line(ZERO_PX), false, INK)?;
        }
    }

    let mut picture = canvas.image(&palette);
    sills(&mut picture, plan, &canvas, &palette);
    if options.decorations
        && let Some(&ink) = palette.get(usize::from(INK))
    {
        let words = "10m";
        let half = f64::from(glyphs::width(words, text)) / 2.0;
        let middle = bar_row - tick / 2.0 - f64::from(glyphs::HEIGHT * text);
        label(&mut picture, (pad + half, middle), words, text, ink, ground);
    }
    Ok(picture)
}

/// Writes the heights of the sills on the picture.
fn sills(picture: &mut RgbaImage, plan: &Plan, canvas: &Canvas, palette: &[[u8; 4]]) {
    // the text of the plan is about 1 m high
    let size = u32::try_from(floor_i64(canvas.scale / 10.0).clamp(1, 8)).unwrap_or(1);
    let ground = palette.first().copied().unwrap_or_default();
    for sign in &plan.signs {
        let colour = match sign.kind {
            MarkKind::Door => DOOR,
            MarkKind::Opening => OPENING,
            MarkKind::InnerDoor => INK,
        };
        if let Some((at, words)) = &sign.label
            && let Some(&colour) = palette.get(usize::from(colour))
        {
            label(picture, canvas.pixel(*at), words, size, colour, ground);
        }
    }
}

/// The number of samples of the picture.
fn samples(options: &RenderOptions) -> Result<usize, Error> {
    let count = u64::from(options.width) * u64::from(options.height) * u64::from(SAMPLES * SAMPLES);
    usize::try_from(count).map_err(|_| error!("the picture is too large"))
}
