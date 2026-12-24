//! The layout of a picture: the cells of the sheet, the framing of each view, the grid, the
//! ground line and the labels.

use std::f64::consts::FRAC_1_SQRT_2;

use image::{Rgba, RgbaImage};

use super::raster::{Camera, Frame, Plot, Vector, dot, drawable, floor_i64, wide};
use super::{RenderOptions, Scene, Theme, Turn, View, glyphs};

/// The colours of a theme, all opaque.
#[derive(Clone, Copy, Debug)]
pub(super) struct Colours {
    /// The default background.
    pub(super) page: [u8; 4],
    grid: [u8; 4],
    /// The grid lines through zero, and the separators of the sheet.
    axis: [u8; 4],
    text: [u8; 4],
    ground: [u8; 4],
}

const LIGHT: Colours = Colours {
    page: [236, 238, 242, 255],
    grid: [202, 206, 214, 255],
    axis: [140, 148, 162, 255],
    text: [40, 44, 52, 255],
    ground: [160, 82, 20, 255],
};
/// The grid is dim, so that it does not draw the eye away from the model.
const DARK: Colours = Colours {
    page: [0, 0, 0, 255],
    grid: [58, 62, 70, 255],
    axis: [150, 156, 168, 255],
    text: [255, 255, 255, 255],
    ground: [224, 128, 48, 255],
};

pub(super) const fn colours(theme: Theme) -> Colours {
    match theme {
        Theme::Light => LIGHT,
        Theme::Dark => DARK,
    }
}

/// The part of a plot that the model may fill.
const FILL: f64 = 0.92;
/// A model that is smaller than this in every direction is framed like a model of 1 m.
const TINY: f64 = 1e-6;
/// The pixels that stay free at each border of a cell.
const INSET: u32 = 2;
const COS_30: f64 = 0.866_025_403_784_438_6;

fn camera(view: View, turn: Turn) -> Camera {
    let (right, up, forward) = match view {
        View::Front => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        View::Side => ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
        View::Top => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
        // 45 degrees round and 30 degrees down.
        View::Angled => {
            let s = FRAC_1_SQRT_2;
            (
                [s, 0.0, -s],
                [0.5 * s, COS_30, 0.5 * s],
                [COS_30 * s, -0.5, COS_30 * s],
            )
        }
    };
    Camera {
        right: turn.apply(right),
        up: turn.apply(up),
        forward: turn.apply(forward),
    }
}

/// The name of the axis of the model along `direction`, and 1 when its values grow in that direction, else -1.
/// Only for a direction along an axis.
fn axis_along(direction: Vector) -> (&'static str, f64) {
    let [x, y, z] = direction;
    let (name, value) = if x.abs() > 0.5 {
        ("+x", x)
    } else if y.abs() > 0.5 {
        ("+y", y)
    } else {
        ("+z", z)
    };
    (name, if value < 0.0 { -1.0 } else { 1.0 })
}

/// The range of values on one axis.
#[derive(Clone, Copy, Debug)]
struct Range {
    low: f64,
    high: f64,
}

impl Range {
    const EMPTY: Self = Self {
        low: f64::INFINITY,
        high: f64::NEG_INFINITY,
    };

    fn add(&mut self, value: f64) {
        self.low = self.low.min(value);
        self.high = self.high.max(value);
    }

    fn length(self) -> f64 {
        (self.high - self.low).max(0.0)
    }

    fn middle(self) -> f64 {
        if self.low <= self.high {
            f64::midpoint(self.low, self.high)
        } else {
            0.0
        }
    }
}

/// The ranges of the model along the axes of a camera: right, up, forward.
fn ranges(scene: &Scene, camera: Camera) -> [Range; 3] {
    let mut ranges = [Range::EMPTY; 3];
    let axes = [camera.right, camera.up, camera.forward];
    for triangle in scene.triangles.iter().filter(|t| drawable(t)) {
        for &corner in &triangle.positions {
            let corner = wide(corner);
            for (range, axis) in ranges.iter_mut().zip(axes) {
                range.add(dot(corner, axis));
            }
        }
    }
    ranges
}

/// The step of the grid for a model whose largest side is `largest`: 1, 2 or 5 times a power of
/// ten, so that about 5 to 12 lines cross it. Returns the step and the decimals to print.
pub(super) fn grid_step(largest: f64) -> (f64, usize) {
    let largest = if largest.is_finite() && largest > 0.0 {
        largest
    } else {
        1.0
    };
    let mut power = 1.0_f64;
    let mut exponent = 0_i32;
    // `f32` sizes need fewer than 100 steps.
    for _ in 0..400 {
        if power * 10.0 <= largest * 1.000_1 {
            power *= 10.0;
            exponent += 1;
        } else if power > largest * 1.000_1 {
            power /= 10.0;
            exponent -= 1;
        } else {
            break;
        }
    }
    let mantissa = largest / power;
    // A power of ten where it gives 5 to 12 parts, else 2 or 5 times the one below.
    let (step, exponent) = if mantissa >= 4.999_5 {
        (power, exponent)
    } else if mantissa <= 1.2 {
        (power / 10.0, exponent - 1)
    } else if mantissa <= 2.4 {
        (power / 5.0, exponent - 1)
    } else {
        (power / 2.0, exponent - 1)
    };
    (step, usize::try_from(-exponent).unwrap_or(0).min(12))
}

/// A length in metres for a label.
fn metres(value: f64, decimals: usize) -> String {
    // No "-0".
    let value = if value == 0.0 { 0.0 } else { value };
    format!("{value:.decimals$}")
}

/// The extent of one side, for the header of the angled view.
fn extent(length: f64) -> String {
    let decimals = if length >= 100.0 {
        0
    } else if length >= 1.0 {
        2
    } else {
        3
    };
    let mut text = metres(length, decimals);
    if text.contains('.') {
        text.truncate(text.trim_end_matches('0').trim_end_matches('.').len());
    }
    text
}

/// The size of the glyphs in a cell.
fn glyph_scale(outer: Plot) -> u32 {
    (outer.width.min(outer.height) / 256).clamp(1, 6)
}

/// The height of a line of text.
fn line_height(text: u32) -> u32 {
    (glyphs::HEIGHT + 3) * text
}

/// The sizes of the model as lines that fit in the width of a cell; no line at all when one size
/// alone is too wide.
fn header(sizes: Vector, outer: Plot) -> Vec<String> {
    let text = glyph_scale(outer);
    let room = outer.width.saturating_sub(2 * INSET);
    let mut lines: Vec<String> = Vec::new();
    for (axis, size) in ["x", "y", "z"].into_iter().zip(sizes) {
        let part = format!("{axis} {}m", extent(size));
        if glyphs::width(&part, text) > room {
            return Vec::new();
        }
        let joined = lines.last().map(|line| format!("{line}  {part}"));
        match (joined, lines.last_mut()) {
            (Some(joined), Some(last)) if glyphs::width(&joined, text) <= room => *last = joined,
            _ => lines.push(part),
        }
    }
    lines
}

/// One axis of a [`Marker`]: its name, the end of its line and the top left corner of its name.
type MarkerAxis = (&'static str, (i64, i64), (i64, i64));

/// The marker of the axes in the angled view. All positions are relative to its origin, y down.
struct Marker {
    axes: [MarkerAxis; 3],
    /// How far the marker reaches to the left of its origin, above it and below it.
    left: i64,
    above: i64,
    below: i64,
}

impl Marker {
    fn new(camera: Camera, scale: u32) -> Self {
        let line = i64::from(line_height(scale));
        let gap = i64::from(2 * scale);
        let height = i64::from(glyphs::HEIGHT * scale);
        let end = |axis: Vector| {
            #[expect(clippy::cast_precision_loss, reason = "a marker of some pixels")]
            let reach = (2 * line) as f64;
            (
                floor_i64(dot(axis, camera.right) * reach),
                -floor_i64(dot(axis, camera.up) * reach),
            )
        };
        let half = |name| i64::from(glyphs::width(name, scale) / 2);
        // +y goes straight up, with its name above it.
        let up = end([0.0, 1.0, 0.0]);
        let up_name = (up.0 - half("+y"), up.1 - line + gap);
        let level = |name, axis| {
            let end = end(axis);
            let above = if end.1 < 0 { line } else { 0 };
            // The name is beside the end, so that it is clear of the line of +y.
            let side = if end.0 < 0 { -1 } else { 1 };
            let left = end.0 + side * (half(name) + gap) - half(name);
            let mut top = end.1 - above + gap;
            let width = i64::from(glyphs::width(name, scale));
            let room = i64::from(scale);
            let beside_up = left < up_name.0 + width + room && up_name.0 < left + width + room;
            if beside_up && top < up_name.1 + height + room {
                // An axis that points away from the viewer ends below the name of +y.
                top = end.1 - height / 2;
            }
            (name, end, (left, top))
        };
        let axes = [
            level("+x", [1.0, 0.0, 0.0]),
            ("+y", up, up_name),
            level("+z", [0.0, 0.0, 1.0]),
        ];
        let (mut left, mut above, mut below) = (0, 0, 0);
        for (_, end, name) in axes {
            left = left.max(-end.0).max(-name.0);
            above = above.max(-end.1).max(-name.1);
            below = below.max(end.1).max(name.1 + height);
        }
        Self {
            axes,
            left,
            above,
            below,
        }
    }

    /// The rows that the marker needs.
    fn height(&self) -> u32 {
        u32::try_from(self.above + self.below).unwrap_or(u32::MAX)
    }
}

/// The margins that the numbers of the grid need.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Margins {
    left: u32,
    right: u32,
}

/// The cell of one view: the plot and the margins for the labels.
#[derive(Clone, Debug)]
struct Cell {
    view: View,
    outer: Plot,
    plot: Plot,
    /// The size of the glyphs; 0 in a cell that is too small for labels.
    text: u32,
    /// The lines of the sizes above the angled view.
    header: Vec<String>,
}

impl Cell {
    /// A cell without decorations: the plot is the whole cell.
    fn plain(view: View, outer: Plot) -> Self {
        Self {
            view,
            outer,
            plot: outer,
            text: 0,
            header: Vec::new(),
        }
    }

    /// `needed` are the margins for the numbers of the grid, 0 while they are not known.
    fn new(view: View, turn: Turn, outer: Plot, needed: Margins, sizes: Vector) -> Self {
        let text = glyph_scale(outer);
        let line = line_height(text);
        let mut header = if view == View::Angled {
            header(sizes, outer)
        } else {
            Vec::new()
        };
        // Room for the labels of the vertical axis; in the angled view for the axis marker.
        let (usual, bottom) = if view == View::Angled {
            // Some turns need more room, because an axis points down on the page.
            let marker = Marker::new(camera(view, turn), text).height();
            (0, (4 * line).max(marker.saturating_add(2 * INSET)))
        } else {
            (
                glyphs::width("-00.00", text) + 2 * text + INSET,
                line + INSET,
            )
        };
        let fits = |size: u32, margins: u32| size.saturating_sub(margins) >= 4 * line;
        let lines = u32::try_from(header.len()).unwrap_or(u32::MAX).max(1);
        let mut top = lines.saturating_mul(line);
        if !fits(outer.height, top.saturating_add(bottom)) {
            // The header is left out as a whole.
            header.clear();
            top = line;
        }
        if !fits(outer.width, usual) || !fits(outer.height, top + bottom) {
            return Self {
                view,
                outer,
                plot: outer,
                text: 0,
                header,
            };
        }
        let mut left = if needed.left == 0 { usual } else { needed.left };
        let mut right = needed.right;
        if !fits(outer.width, left.saturating_add(right)) {
            // Numbers that are too wide are left out.
            (left, right) = (usual, 0);
        }
        let plot = Plot {
            x: outer.x + left,
            y: outer.y + top,
            width: outer.width - left - right,
            height: outer.height - top - bottom,
        };
        Self {
            view,
            outer,
            plot,
            text,
            header,
        }
    }
}

/// One view, ready to draw.
pub(super) struct Panel {
    cell: Cell,
    pub(super) frame: Frame,
    ground: Option<f64>,
    step: (f64, usize),
    decorations: bool,
    background: [u8; 4],
    colours: Colours,
}

/// The views of a picture and the parts of the picture that they get.
fn cells(options: &RenderOptions) -> Vec<(View, Plot)> {
    let (width, height) = (options.width, options.height);
    if let Some(view) = options.view {
        let outer = Plot {
            x: 0,
            y: 0,
            width,
            height,
        };
        vec![(view, outer)]
    } else {
        let (w, h) = (width / 2, height / 2);
        let cell = |view, x: u32, y: u32| {
            let outer = Plot {
                x: x * w,
                y: y * h,
                width: if x == 0 { w } else { width - w },
                height: if y == 0 { h } else { height - h },
            };
            (view, outer)
        };
        vec![
            cell(View::Front, 0, 0),
            cell(View::Side, 1, 0),
            cell(View::Top, 0, 1),
            cell(View::Angled, 1, 1),
        ]
    }
}

/// What a cell has to show.
struct Framed {
    cell: Cell,
    /// The ranges across and up the page, with the ground.
    shown: [Range; 2],
    depth: Range,
    ground: Option<f64>,
}

/// The views of a picture with their framing.
pub(super) fn panels(scene: &Scene, options: &RenderOptions) -> Vec<Panel> {
    // The ranges of each view, once: each round of the margins uses them again.
    let front = ranges(scene, camera(View::Front, Turn::default()));
    let turned = options.turn != Turn::default();
    let views: Vec<[Range; 3]> = cells(options)
        .iter()
        .map(|&(view, _)| match view {
            View::Front if !turned => front,
            _ => ranges(scene, camera(view, options.turn)),
        })
        .collect();
    // The front view without a turn has the model axes, so its ranges give the sizes of the model.
    let sizes = front.map(Range::length);
    let mut margins = vec![Margins::default(); cells(options).len()];
    let mut panels = framed_panels(scene, options, &views, sizes, &margins);
    // The margins change the scale, and the scale can change the numbers of the grid. The
    // margins only grow, so a few rounds are sufficient.
    for _ in 0..4 {
        let needed: Vec<Margins> = margins
            .iter()
            .zip(&panels)
            .map(|(old, panel)| {
                let new = panel.margins();
                Margins {
                    left: old.left.max(new.left),
                    right: old.right.max(new.right),
                }
            })
            .collect();
        if needed == margins {
            break;
        }
        margins = needed;
        panels = framed_panels(scene, options, &views, sizes, &margins);
    }
    panels
}

fn framed_panels(
    scene: &Scene,
    options: &RenderOptions,
    views: &[[Range; 3]],
    sizes: Vector,
    margins: &[Margins],
) -> Vec<Panel> {
    let cells = cells(options)
        .into_iter()
        .zip(margins)
        .map(|((view, outer), &needed)| {
            if options.decorations {
                Cell::new(view, options.turn, outer, needed, sizes)
            } else {
                Cell::plain(view, outer)
            }
        });

    // Without decorations there is no ground line, and the ground does not count for the framing.
    let ground = scene
        .ground
        .filter(|g| options.decorations && g.is_finite())
        .map(f64::from);
    // The largest side of the model (with the ground) gives the grid step.
    let mut largest = 0.0_f64;
    let mut framed: Vec<Framed> = Vec::new();
    for (cell, ranges) in cells.zip(views) {
        let ground = ground.filter(|_| matches!(cell.view, View::Front | View::Side));
        let mut shown = [ranges[0], ranges[1]];
        if let Some(ground) = ground {
            shown[1].add(ground);
        }
        if cell.view != View::Angled {
            largest = largest.max(shown[0].length()).max(shown[1].length());
        }
        framed.push(Framed {
            cell,
            shown,
            depth: ranges[2],
            ground,
        });
    }

    let fit = |cell: &Cell, shown: &[Range; 2]| {
        let along = [
            (shown[0].length(), cell.plot.width),
            (shown[1].length(), cell.plot.height),
        ];
        along
            .iter()
            .filter(|(length, _)| *length >= TINY)
            .map(|&(length, pixels)| FILL * f64::from(pixels) / length)
            .fold(f64::INFINITY, f64::min)
    };
    // Front, side and top share one scale; the angled view has its own.
    let shared = framed
        .iter()
        .filter(|framed| framed.cell.view != View::Angled)
        .map(|framed| fit(&framed.cell, &framed.shown))
        .fold(f64::INFINITY, f64::min);
    let step = grid_step(if largest < TINY { 1.0 } else { largest });

    framed
        .into_iter()
        .map(|framed| {
            let Framed {
                cell,
                shown,
                depth,
                ground,
            } = framed;
            let scale = if cell.view == View::Angled {
                fit(&cell, &shown)
            } else {
                shared
            };
            // A model without a size is framed like a model of 1 m.
            let scale = if scale.is_finite() {
                scale
            } else {
                FILL * f64::from(cell.plot.width.min(cell.plot.height))
            };
            Panel {
                frame: Frame {
                    camera: camera(cell.view, options.turn),
                    scale,
                    centre: (
                        f64::from(cell.plot.width) / 2.0,
                        f64::from(cell.plot.height) / 2.0,
                    ),
                    middle: [shown[0].middle(), shown[1].middle(), depth.middle()],
                },
                cell,
                ground,
                step,
                decorations: options.decorations,
                background: options.background,
                colours: colours(options.theme),
            }
        })
        .collect()
}

/// The grid lines that cross one direction of a plot.
struct Lines {
    /// The pixel of each line, from the start of the plot, and its value on the page axis.
    at: Vec<(u32, f64)>,
}

impl Lines {
    /// `middle` is the value in the middle of `pixels`; values grow with the pixels when
    /// `direction` is 1 and fall when it is -1.
    fn new(middle: f64, centre: f64, scale: f64, direction: f64, step: f64, pixels: u32) -> Self {
        let half = f64::from(pixels) / 2.0 / scale;
        let first = ((middle - half) / step).floor();
        let mut at = Vec::new();
        // There is never more than one line for each pixel.
        for index in 0..pixels.saturating_add(3) {
            let value = (first + f64::from(index)) * step;
            let pixel = floor_i64(centre + direction * (value - middle) * scale);
            if value > middle + half + step {
                break;
            }
            if let Ok(pixel) = u32::try_from(pixel)
                && pixel < pixels
            {
                at.push((pixel, value));
            }
        }
        Self { at }
    }

    /// The colour of the line at a pixel: `axis` for the line through zero, `grid` for the others.
    fn colours(&self, pixels: u32, axis: [u8; 4], grid: [u8; 4]) -> Vec<Option<[u8; 4]>> {
        let mut colours = vec![None; usize::try_from(pixels).unwrap_or(0)];
        for &(pixel, value) in &self.at {
            let slot = usize::try_from(pixel)
                .ok()
                .and_then(|pixel| colours.get_mut(pixel));
            if let Some(slot) = slot {
                *slot = Some(if value == 0.0 { axis } else { grid });
            }
        }
        colours
    }
}

impl Panel {
    pub(super) fn plot(&self) -> Plot {
        self.cell.plot
    }

    /// The grid lines across the width and across the height.
    fn grid(&self) -> Option<(Lines, Lines)> {
        if !self.decorations || self.cell.view == View::Angled {
            return None;
        }
        let Frame {
            scale,
            centre,
            middle,
            ..
        } = self.frame;
        let plot = self.cell.plot;
        let step = self.step.0;
        Some((
            Lines::new(middle[0], centre.0, scale, 1.0, step, plot.width),
            Lines::new(middle[1], centre.1, scale, -1.0, step, plot.height),
        ))
    }

    /// The colour behind the model for each pixel of the plot.
    pub(super) fn background(&self) -> impl Fn(u32, u32) -> [u8; 4] + use<> {
        let plot = self.cell.plot;
        let page = self.background;
        let Colours { axis, grid, .. } = self.colours;
        let (columns, rows) = self.grid().map_or_else(Default::default, |(x, y)| {
            (
                x.colours(plot.width, axis, grid),
                y.colours(plot.height, axis, grid),
            )
        });
        move |x, y| {
            let of = |lines: &[Option<[u8; 4]>], at: u32| {
                usize::try_from(at)
                    .ok()
                    .and_then(|at| lines.get(at).copied().flatten())
            };
            match (of(&columns, x), of(&rows, y)) {
                (Some(a), Some(b)) => {
                    if a == axis {
                        a
                    } else {
                        b
                    }
                }
                (Some(line), None) | (None, Some(line)) => line,
                (None, None) => page,
            }
        }
    }

    /// Draws what lies over the model: the ground line and the labels.
    pub(super) fn annotate(&self, picture: &mut RgbaImage) {
        self.ground_line(picture);
        // A cell without decorations has no text, too.
        if self.cell.text == 0 {
            return;
        }
        if self.cell.view == View::Angled {
            self.angled_labels(picture);
        } else {
            self.axis_labels(picture);
        }
    }

    fn ground_line(&self, picture: &mut RgbaImage) {
        let Some(ground) = self.ground else {
            return;
        };
        let plot = self.cell.plot;
        let row =
            floor_i64(self.frame.centre.1 - (ground - self.frame.middle[1]) * self.frame.scale)
                .clamp(0, i64::from(plot.height) - 1);
        let thickness = i64::from(self.cell.text) + 1;
        let colour = Rgba(self.colours.ground);
        for y in row..row + thickness {
            for x in plot.x..plot.x + plot.width {
                super::put(picture, i64::from(x), i64::from(plot.y) + y, colour);
            }
        }
    }

    /// The margins that the numbers of the grid of this view need.
    fn margins(&self) -> Margins {
        let text = self.cell.text;
        let Some((columns, rows)) = self.grid().filter(|_| text > 0) else {
            return Margins::default();
        };
        let widest = |lines: &Lines, sign: f64| {
            lines
                .at
                .iter()
                .map(|&(_, value)| glyphs::width(&metres(sign * value, self.step.1), text))
                .max()
                .unwrap_or(0)
        };
        // An axis can go to the left and print the values with the other sign, so keep room for a minus.
        let minus = glyphs::width("-", text) + text;
        Margins {
            left: widest(&rows, axis_along(self.frame.camera.up).1) + 2 * text + INSET,
            right: u32::midpoint(widest(&columns, 1.0), minus) + INSET,
        }
    }

    /// The grid step, the numbers of the lines and the names of the axes. The first label has
    /// the first claim on a place.
    fn axis_labels(&self, picture: &mut RgbaImage) {
        let Some((columns, rows)) = self.grid() else {
            return;
        };
        let (scale, decimals) = (self.cell.text, self.step.1);
        let (plot, outer) = (self.cell.plot, self.cell.outer);
        let (x0, y0) = (i64::from(plot.x), i64::from(plot.y));
        let bottom = y0 + i64::from(plot.height);
        let height = i64::from(glyphs::HEIGHT * scale);
        let gap = i64::from(2 * scale);
        let mut labels = Labels::new(picture, outer, scale, self.colours);

        let step = format!("{}m", metres(self.step.0, decimals));
        labels.place((x0, i64::from(outer.y) + gap), &step);

        // The page can go against an axis: on the side view without a turn, it goes towards -z.
        let (horizontal, sign) = axis_along(self.frame.camera.right);
        let (vertical, up_sign) = axis_along(self.frame.camera.up);
        // The name of an axis stands at the end where its values grow.
        let name = i64::from(glyphs::width(horizontal, scale));
        let right = x0 + i64::from(plot.width) - name - gap;
        let end = if sign < 0.0 { x0 + gap } else { right };
        labels.place((end, bottom - height - gap), horizontal);
        let top = if up_sign > 0.0 {
            y0 + gap
        } else if sign < 0.0 {
            // Both names belong into the bottom left corner: one above the other.
            bottom - 2 * (height + gap)
        } else {
            bottom - height - gap
        };
        labels.place((x0 + gap, top), vertical);

        // Label every line, or every second one and so on where the labels would touch.
        let spacing = floor_i64(self.step.0 * self.frame.scale).max(1);
        let every = |size: i64| {
            // At least one empty glyph between two labels.
            usize::try_from((size + 3 * gap + spacing - 1) / spacing)
                .unwrap_or(1)
                .max(1)
        };
        let number = |value: f64| value / self.step.0;
        let skip = every(height);
        for &(pixel, value) in &rows.at {
            if is_multiple(number(value), skip) {
                let label = metres(up_sign * value, decimals);
                let left = x0 - gap - i64::from(glyphs::width(&label, scale));
                labels.place((left, y0 + i64::from(pixel) - height / 2), &label);
            }
        }
        let widest = columns
            .at
            .iter()
            .map(|&(_, value)| glyphs::width(&metres(sign * value, decimals), scale))
            .max()
            .unwrap_or(0);
        let skip = every(i64::from(widest));
        for &(pixel, value) in &columns.at {
            if is_multiple(number(value), skip) {
                let label = metres(sign * value, decimals);
                let half = i64::from(glyphs::width(&label, scale) / 2);
                labels.place((x0 + i64::from(pixel) - half, bottom + gap), &label);
            }
        }
    }

    /// The sizes of the model and a marker with the directions of the axes.
    fn angled_labels(&self, picture: &mut RgbaImage) {
        let scale = self.cell.text;
        let outer = self.cell.outer;
        let line = i64::from(line_height(scale));
        let gap = i64::from(2 * scale);
        let inset = i64::from(INSET);
        let mut labels = Labels::new(picture, outer, scale, self.colours);
        let mut top = i64::from(outer.y) + gap;
        for text in &self.cell.header {
            labels.place((i64::from(outer.x) + inset, top), text);
            top += line;
        }

        let marker = Marker::new(self.frame.camera, scale);
        let reach = f64::from(2 * line_height(scale));
        // The usual place is that of the marker without a turn; an axis can need more room.
        let usual =
            floor_i64(reach * FRAC_1_SQRT_2) + 1 + gap + i64::from(glyphs::width("+x", scale));
        let bottom = i64::from(outer.y + outer.height);
        let origin = (
            i64::from(outer.x) + inset + marker.left.max(usual),
            bottom - line.max(marker.below + inset),
        );
        let marker = marker.axes.map(|(name, end, at)| {
            let from_origin = |(x, y): (i64, i64)| (origin.0 + x, origin.1 + y);
            (name, from_origin(end), from_origin(at))
        });
        // The marker is drawn as a whole or not at all.
        if marker.iter().all(|&(name, _, at)| labels.fits(at, name)) {
            for (name, end, at) in marker {
                stroke(labels.picture, origin, end, scale, labels.colour);
                labels.place(at, name);
            }
        }
    }
}

/// The labels of one cell. A label is drawn completely inside its cell and clear of the other
/// labels, or not at all.
struct Labels<'a> {
    picture: &'a mut RgbaImage,
    cell: Plot,
    scale: u32,
    colour: Rgba<u8>,
    /// The boxes `[left, top, right, bottom]` of the labels, the last two exclusive.
    placed: Vec<[i64; 4]>,
}

impl<'a> Labels<'a> {
    fn new(picture: &'a mut RgbaImage, cell: Plot, scale: u32, colours: Colours) -> Self {
        Self {
            picture,
            cell,
            scale,
            colour: Rgba(colours.text),
            placed: Vec::new(),
        }
    }

    fn area(&self, (x, y): (i64, i64), text: &str) -> [i64; 4] {
        [
            x,
            y,
            x + i64::from(glyphs::width(text, self.scale)),
            y + i64::from(glyphs::HEIGHT * self.scale),
        ]
    }

    /// Whether the text at this position is inside the cell and clear of the other labels.
    fn fits(&self, at: (i64, i64), text: &str) -> bool {
        let [left, top, right, bottom] = self.area(at, text);
        let (cell, inset) = (self.cell, i64::from(INSET));
        let gap = i64::from(self.scale);
        left >= i64::from(cell.x) + inset
            && top >= i64::from(cell.y) + inset
            && right <= i64::from(cell.x + cell.width) - inset
            && bottom <= i64::from(cell.y + cell.height) - inset
            && self.placed.iter().all(|other| {
                right + gap <= other[0]
                    || other[2] + gap <= left
                    || bottom + gap <= other[1]
                    || other[3] + gap <= top
            })
    }

    fn place(&mut self, at: (i64, i64), text: &str) {
        if self.fits(at, text) {
            self.placed.push(self.area(at, text));
            glyphs::draw(self.picture, at, text, self.scale, self.colour);
        }
    }
}

/// Whether the line with the number `value` (in steps) gets a label when every `skip`th does.
fn is_multiple(value: f64, skip: usize) -> bool {
    u32::try_from(skip).is_ok_and(|skip| floor_i64(value + 0.5).rem_euclid(i64::from(skip)) == 0)
}

/// A straight line of `width` pixels.
fn stroke(picture: &mut RgbaImage, from: (i64, i64), to: (i64, i64), width: u32, colour: Rgba<u8>) {
    let steps = (to.0 - from.0).abs().max((to.1 - from.1).abs()).max(1);
    for step in 0..=steps {
        let x = from.0 + (to.0 - from.0) * step / steps;
        let y = from.1 + (to.1 - from.1) * step / steps;
        for dy in 0..i64::from(width) {
            for dx in 0..i64::from(width) {
                super::put(picture, x + dx, y + dy, colour);
            }
        }
    }
}

/// The lines between the cells of the sheet.
pub(super) fn separators(picture: &mut RgbaImage, theme: Theme) {
    let (width, height) = picture.dimensions();
    let colour = Rgba(colours(theme).axis);
    for x in 0..width {
        super::put(picture, i64::from(x), i64::from(height / 2), colour);
    }
    for y in 0..height {
        super::put(picture, i64::from(width / 2), i64::from(y), colour);
    }
}

/// The page behind everything.
pub(super) fn page(options: &RenderOptions) -> RgbaImage {
    RgbaImage::from_pixel(options.width, options.height, Rgba(options.background))
}

#[cfg(test)]
mod tests {
    use super::super::{Turn, View, glyphs};
    use super::{Marker, camera, grid_step, line_height};

    #[test]
    fn the_names_of_the_marker_never_touch() {
        for degrees in 0..720 {
            let turn = Turn::from_degrees(f64::from(degrees) / 2.0).expect("finite");
            for scale in 1..=6 {
                let marker = Marker::new(camera(View::Angled, turn), scale);
                let names = marker.axes.map(|(name, _, at)| (name, at));
                let width = i64::from(glyphs::width("+x", scale));
                let height = i64::from(glyphs::HEIGHT * scale);
                let gap = i64::from(scale);
                for (at, (name, a)) in names.iter().enumerate() {
                    for (other, b) in names.iter().skip(at + 1) {
                        let apart =
                            (a.0 - b.0).abs() >= width + gap || (a.1 - b.1).abs() >= height + gap;
                        assert!(
                            apart,
                            "{turn:?}, scale {scale}: {name} {a:?}, {other} {b:?}"
                        );
                    }
                }
                // The room below the plot without a turn is four lines.
                assert!(marker.height() <= 5 * line_height(scale), "{turn:?}");
            }
        }
    }

    #[test]
    fn steps_give_a_readable_grid_for_every_size() {
        for (largest, step) in [(100.0, 10.0), (4.0, 0.5), (f64::from(0.05_f32), 0.01)] {
            assert!(
                (grid_step(largest).0 / step - 1.0).abs() < 1e-9,
                "{largest}"
            );
        }
        let mut largest = 1e-6;
        while largest < 1e39 {
            let parts = largest / grid_step(largest).0;
            assert!((4.79..=12.01).contains(&parts), "{largest}: {parts}");
            largest *= 1.013;
        }
        assert_eq!(grid_step(0.05).1, 2);
        assert_eq!(grid_step(4.0).1, 1);
        assert_eq!(grid_step(100.0).1, 0);
    }
}
