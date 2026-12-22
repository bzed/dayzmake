//! The layout of a picture: the cells of the sheet, the framing of each view, the grid, the
//! ground line and the labels.

use std::f64::consts::FRAC_1_SQRT_2;

use image::{Rgba, RgbaImage};

use super::raster::{Camera, Frame, Plot, Vector, dot, drawable, floor_i64, wide};
use super::{RenderOptions, Scene, View, glyphs};

const PAGE: [u8; 3] = [236, 238, 242];
const GRID: [u8; 3] = [202, 206, 214];
const AXIS: [u8; 3] = [140, 148, 162];
const TEXT: Rgba<u8> = Rgba([40, 44, 52, 255]);
const GROUND: Rgba<u8> = Rgba([160, 82, 20, 255]);
/// The part of a plot that the model may fill.
const FILL: f64 = 0.92;
/// A model that is smaller than this in every direction is framed like a model of 1 m.
const TINY: f64 = 1e-6;
const COS_30: f64 = 0.866_025_403_784_438_6;

fn camera(view: View) -> Camera {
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
    Camera { right, up, forward }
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

/// The cell of one view: the plot and the margins for the labels.
#[derive(Clone, Copy, Debug)]
struct Cell {
    view: View,
    outer: Plot,
    plot: Plot,
    /// The size of the glyphs; 0 in a cell that is too small for labels.
    text: u32,
}

impl Cell {
    fn new(view: View, outer: Plot) -> Self {
        let side = outer.width.min(outer.height);
        let text = (side / 256).clamp(1, 6);
        let line = (glyphs::HEIGHT + 3) * text;
        // Room for the labels of the vertical axis; in the angled view for the axis marker.
        let (left, bottom) = if view == View::Angled {
            (0, 4 * line)
        } else {
            (glyphs::width("-00.00", text) + 2 * text, line)
        };
        let (width, height) = (
            outer.width.saturating_sub(left),
            outer.height.saturating_sub(line + bottom),
        );
        if width < 4 * line || height < 4 * line {
            return Self {
                view,
                outer,
                plot: outer,
                text: 0,
            };
        }
        let plot = Plot {
            x: outer.x + left,
            y: outer.y + line,
            width,
            height,
        };
        Self {
            view,
            outer,
            plot,
            text,
        }
    }
}

/// One view, ready to draw.
pub(super) struct Panel {
    cell: Cell,
    pub(super) frame: Frame,
    /// The sizes of the model along x, y and z.
    sizes: Vector,
    ground: Option<f64>,
    step: (f64, usize),
}

/// The cells of a picture: one view, or the sheet of four.
fn cells(options: &RenderOptions) -> Vec<Cell> {
    let (width, height) = (options.width, options.height);
    if let Some(view) = options.view {
        let outer = Plot {
            x: 0,
            y: 0,
            width,
            height,
        };
        vec![Cell::new(view, outer)]
    } else {
        let (w, h) = (width / 2, height / 2);
        let cell = |view, x: u32, y: u32| {
            let outer = Plot {
                x: x * w,
                y: y * h,
                width: if x == 0 { w } else { width - w },
                height: if y == 0 { h } else { height - h },
            };
            Cell::new(view, outer)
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
    let cells = cells(options);

    let ground = scene.ground.filter(|g| g.is_finite()).map(f64::from);
    // The largest side of the model (with the ground) gives the grid step.
    let mut largest = 0.0_f64;
    let mut framed: Vec<Framed> = Vec::new();
    for cell in cells {
        let ranges = ranges(scene, camera(cell.view));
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
        let sides = [
            (shown[0].length(), cell.plot.width),
            (shown[1].length(), cell.plot.height),
        ];
        sides
            .iter()
            .filter(|(length, _)| *length >= TINY)
            .map(|&(length, pixels)| FILL * f64::from(pixels) / length)
            .fold(f64::INFINITY, f64::min)
    };
    let metre = |cell: &Cell| FILL * f64::from(cell.plot.width.min(cell.plot.height));
    // Front, side and top share one scale; the angled view has its own.
    let shared = framed
        .iter()
        .filter(|framed| framed.cell.view != View::Angled)
        .map(|framed| fit(&framed.cell, &framed.shown))
        .fold(f64::INFINITY, f64::min);
    let step = grid_step(largest);
    // The sizes are along the model axes, not along the axes of a camera.
    let identity = Camera {
        right: [1.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        forward: [0.0, 0.0, 1.0],
    };
    let sizes = self::ranges(scene, identity).map(Range::length);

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
            Panel {
                cell,
                frame: Frame {
                    camera: camera(cell.view),
                    scale: if scale.is_finite() {
                        scale
                    } else {
                        metre(&cell)
                    },
                    centre: (
                        f64::from(cell.plot.width) / 2.0,
                        f64::from(cell.plot.height) / 2.0,
                    ),
                    middle: [shown[0].middle(), shown[1].middle(), depth.middle()],
                },
                sizes,
                ground,
                step,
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
        // A picture never has more lines than this.
        for index in 0..100_u32 {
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

    /// The colour of the line at a pixel.
    fn colours(&self, pixels: u32) -> Vec<Option<[u8; 3]>> {
        let mut colours = vec![None; usize::try_from(pixels).unwrap_or(0)];
        for &(pixel, value) in &self.at {
            let slot = usize::try_from(pixel)
                .ok()
                .and_then(|pixel| colours.get_mut(pixel));
            if let Some(slot) = slot {
                *slot = Some(if value == 0.0 { AXIS } else { GRID });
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
        if self.cell.view == View::Angled {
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
    pub(super) fn background(&self) -> impl Fn(u32, u32) -> [u8; 3] + use<> {
        let plot = self.cell.plot;
        let (columns, rows) = self.grid().map_or_else(Default::default, |(x, y)| {
            (x.colours(plot.width), y.colours(plot.height))
        });
        move |x, y| {
            let of = |lines: &[Option<[u8; 3]>], at: u32| {
                usize::try_from(at)
                    .ok()
                    .and_then(|at| lines.get(at).copied().flatten())
            };
            match (of(&columns, x), of(&rows, y)) {
                (Some(a), Some(b)) => {
                    if a == AXIS {
                        a
                    } else {
                        b
                    }
                }
                (Some(line), None) | (None, Some(line)) => line,
                (None, None) => PAGE,
            }
        }
    }

    /// Draws what lies over the model: the ground line and the labels.
    pub(super) fn annotate(&self, picture: &mut RgbaImage) {
        self.ground_line(picture);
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
        for y in row..row + thickness {
            for x in plot.x..plot.x + plot.width {
                super::put(picture, i64::from(x), i64::from(plot.y) + y, GROUND);
            }
        }
    }

    /// The grid step, the numbers of the lines and the names of the axes.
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
        let mut text = |at, label: &str| glyphs::draw(picture, at, label, scale, TEXT);

        let step = format!("{}m", metres(self.step.0, decimals));
        text((x0, i64::from(outer.y) + gap), &step);

        // On the side view the page goes towards -z.
        let (horizontal, vertical, sign) = match self.cell.view {
            View::Side => ("+z", "+y", -1.0),
            View::Top => ("+x", "+z", 1.0),
            _ => ("+x", "+y", 1.0),
        };
        // Label every line, or every second one and so on where the labels would touch.
        let spacing = floor_i64(self.step.0 * self.frame.scale).max(1);
        let every = |size: i64| {
            // At least one empty glyph between two labels.
            usize::try_from((size + 3 * gap + spacing - 1) / spacing)
                .unwrap_or(1)
                .max(1)
        };
        let labels: Vec<(u32, String)> = columns
            .at
            .iter()
            .map(|&(pixel, value)| (pixel, metres(sign * value, decimals)))
            .collect();
        let widest = labels
            .iter()
            .map(|(_, label)| glyphs::width(label, scale))
            .max()
            .unwrap_or(0);
        let number = |value: f64| value / self.step.0;
        let skip = every(i64::from(widest));
        for ((pixel, label), &(_, value)) in labels.iter().zip(&columns.at) {
            if !is_multiple(number(value), skip) {
                continue;
            }
            let half = i64::from(glyphs::width(label, scale) / 2);
            text((x0 + i64::from(*pixel) - half, bottom + gap), label);
        }
        let skip = every(height);
        for &(pixel, value) in &rows.at {
            if !is_multiple(number(value), skip) {
                continue;
            }
            let label = metres(value, decimals);
            let left = x0 - gap - i64::from(glyphs::width(&label, scale));
            text((left, y0 + i64::from(pixel) - height / 2), &label);
        }

        // The name of an axis stands at the end where its values grow.
        let name = i64::from(glyphs::width(horizontal, scale));
        let right = x0 + i64::from(plot.width) - name - gap;
        let end = if sign < 0.0 { x0 + gap } else { right };
        text((end, bottom - height - gap), horizontal);
        text((x0 + gap, y0 + gap), vertical);
    }

    /// The sizes of the model and a marker with the directions of the axes.
    fn angled_labels(&self, picture: &mut RgbaImage) {
        let scale = self.cell.text;
        let outer = self.cell.outer;
        let line = i64::from((glyphs::HEIGHT + 3) * scale);
        let gap = i64::from(2 * scale);
        let [x, y, z] = self.sizes;
        let header = format!("x {}m  y {}m  z {}m", extent(x), extent(y), extent(z));
        glyphs::draw(
            picture,
            (i64::from(outer.x) + gap, i64::from(outer.y) + gap),
            &header,
            scale,
            TEXT,
        );

        let length = 2 * line;
        let origin = (
            i64::from(outer.x) + length + gap,
            i64::from(outer.y + outer.height) - 2 * line,
        );
        let camera = self.frame.camera;
        let axes = [
            ("+x", [1.0, 0.0, 0.0]),
            ("+y", [0.0, 1.0, 0.0]),
            ("+z", [0.0, 0.0, 1.0]),
        ];
        for (name, axis) in axes {
            #[expect(clippy::cast_precision_loss, reason = "a marker of some pixels")]
            let reach = length as f64;
            let end = (
                origin.0 + floor_i64(dot(axis, camera.right) * reach),
                origin.1 - floor_i64(dot(axis, camera.up) * reach),
            );
            stroke(picture, origin, end, scale);
            let half = i64::from(glyphs::width(name, scale) / 2);
            let above = if end.1 < origin.1 { line } else { 0 };
            let beside = (end.0 - origin.0).signum() * (half + gap);
            glyphs::draw(
                picture,
                (end.0 + beside - half, end.1 - above + gap),
                name,
                scale,
                TEXT,
            );
        }
    }
}

/// Whether the line with the number `value` (in steps) gets a label when every `skip`th does.
fn is_multiple(value: f64, skip: usize) -> bool {
    u32::try_from(skip).is_ok_and(|skip| floor_i64(value + 0.5).rem_euclid(i64::from(skip)) == 0)
}

/// A straight line of `width` pixels.
fn stroke(picture: &mut RgbaImage, from: (i64, i64), to: (i64, i64), width: u32) {
    let steps = (to.0 - from.0).abs().max((to.1 - from.1).abs()).max(1);
    for step in 0..=steps {
        let x = from.0 + (to.0 - from.0) * step / steps;
        let y = from.1 + (to.1 - from.1) * step / steps;
        for dy in 0..i64::from(width) {
            for dx in 0..i64::from(width) {
                super::put(picture, x + dx, y + dy, TEXT);
            }
        }
    }
}

/// The lines between the cells of the sheet.
pub(super) fn separators(picture: &mut RgbaImage) {
    let (width, height) = picture.dimensions();
    let colour = Rgba([AXIS[0], AXIS[1], AXIS[2], 255]);
    for x in 0..width {
        super::put(picture, i64::from(x), i64::from(height / 2), colour);
    }
    for y in 0..height {
        super::put(picture, i64::from(width / 2), i64::from(y), colour);
    }
}

/// The page behind everything.
pub(super) fn page(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_pixel(width, height, Rgba([PAGE[0], PAGE[1], PAGE[2], 255]))
}

#[cfg(test)]
mod tests {
    use super::grid_step;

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
