//! The rasteriser: orthographic projection, edge functions, a depth buffer and 2 x 2 samples
//! for each pixel. A picture is drawn in horizontal bands, so that the sample buffers stay small.
//!
//! All arithmetic uses `+ - * /` and `sqrt` only, so the pictures are the same bytes on every
//! machine.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use image::{Rgba, RgbaImage};

use super::{LayerImage, Layered, Surface, TextureMap, Triangle, UvSet};

/// Samples in each direction of a pixel.
const SAMPLES: u32 = 2;
/// The part of the light that every surface gets.
const AMBIENT: f64 = 0.45;
/// The part of the light that depends on the direction of the surface.
const DIFFUSE: f64 = 0.55;
/// The direction to the light, in view axes: right, up, towards the viewer.
const LIGHT: [f64; 3] = [0.25, 0.5, 0.83];

pub(super) type Vector = [f64; 3];

pub(super) fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn subtract(a: Vector, b: Vector) -> Vector {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The vector with length 1, or `None` for a zero or non-finite vector.
fn unit(v: Vector) -> Option<Vector> {
    let length = dot(v, v).sqrt();
    (length > 0.0 && length.is_finite()).then(|| [v[0] / length, v[1] / length, v[2] / length])
}

pub(super) fn wide(v: [f32; 3]) -> Vector {
    v.map(f64::from)
}

/// The largest whole number that is not larger than `x`; 0 for NaN. Saturates.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the value is whole; out-of-range values saturate"
)]
pub(super) fn floor_i64(x: f64) -> i64 {
    x.floor() as i64
}

/// `x` rounded to a colour channel.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to 0..=255 first"
)]
fn channel(x: f64) -> u8 {
    (x + 0.5).clamp(0.0, 255.0) as u8
}

/// A triangle with a finite position and uv. Other triangles are not drawn.
pub(super) fn drawable(triangle: &Triangle) -> bool {
    triangle.positions.iter().flatten().all(|v| v.is_finite())
        && triangle.uvs.iter().flatten().all(|v| v.is_finite())
}

/// An orthographic camera.
#[derive(Clone, Copy, Debug)]
pub(super) struct Camera {
    /// The direction to the right in the picture.
    pub(super) right: Vector,
    /// The direction up in the picture.
    pub(super) up: Vector,
    /// The direction into the picture.
    pub(super) forward: Vector,
}

/// Where the camera puts the model: pixel = `centre + (model - middle) * scale`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Frame {
    pub(super) camera: Camera,
    /// Pixels for one metre.
    pub(super) scale: f64,
    /// The middle of the plot, in pixels from its top left corner.
    pub(super) centre: (f64, f64),
    /// The point of the model that is in the middle: right, up, depth.
    pub(super) middle: Vector,
}

impl Frame {
    /// The position of a point in samples from the top left corner of the plot, and its depth.
    fn project(&self, p: [f32; 3]) -> Vector {
        let p = wide(p);
        let samples = f64::from(SAMPLES);
        let u = dot(p, self.camera.right) - self.middle[0];
        let v = dot(p, self.camera.up) - self.middle[1];
        [
            (self.centre.0 + u * self.scale) * samples,
            (self.centre.1 - v * self.scale) * samples,
            dot(p, self.camera.forward) - self.middle[2],
        ]
    }

    /// The normal in view axes (right, up, towards the viewer), with length 1.
    fn view_normal(&self, normal: Vector) -> Option<Vector> {
        unit(normal).map(|n| {
            [
                dot(n, self.camera.right),
                dot(n, self.camera.up),
                -dot(n, self.camera.forward),
            ]
        })
    }
}

/// The part of the picture that a view is drawn into.
#[derive(Clone, Copy, Debug)]
pub(super) struct Plot {
    pub(super) x: u32,
    pub(super) y: u32,
    pub(super) width: u32,
    pub(super) height: u32,
}

/// The edge functions of a projected triangle. A sample is inside when all three are >= 0.
struct Edges {
    a: [f64; 3],
    b: [f64; 3],
    c: [f64; 3],
    /// Twice the area, positive.
    area: f64,
}

impl Edges {
    /// `None` for a triangle without an area.
    fn new(corners: &[Vector; 3]) -> Option<Self> {
        let [first, second, third] = *corners;
        let area = (second[0] - first[0]) * (third[1] - first[1])
            - (second[1] - first[1]) * (third[0] - first[0]);
        if !(area.abs() > 1e-9 && area.is_finite()) {
            return None;
        }
        // Edge i is opposite corner i, so its value is the weight of that corner.
        let mut edges = Self {
            a: [0.0; 3],
            b: [0.0; 3],
            c: [0.0; 3],
            area: area.abs(),
        };
        let sides = [(second, third), (third, first), (first, second)];
        let slots = edges.a.iter_mut().zip(&mut edges.b).zip(&mut edges.c);
        for (((in_x, in_y), constant), (from, to)) in slots.zip(sides) {
            // Both triangles of a shared edge compute it from the same end, so that their values
            // are exactly opposite and no sample falls between them.
            let swapped = (from[0], from[1]) > (to[0], to[1]);
            let (from, to) = if swapped { (to, from) } else { (from, to) };
            let sign = if swapped == (area < 0.0) { 1.0 } else { -1.0 };
            *in_x = sign * (from[1] - to[1]);
            *in_y = sign * (to[0] - from[0]);
            *constant = sign * ((to[1] - from[1]) * from[0] - (to[0] - from[0]) * from[1]);
        }
        Some(edges)
    }

    fn at(&self, x: f64, y: f64) -> [f64; 3] {
        // The same order of operations as in `span`.
        let value = |a: f64, b: f64, c: f64| a * x + (b * y + c);
        [
            value(self.a[0], self.b[0], self.c[0]),
            value(self.a[1], self.b[1], self.c[1]),
            value(self.a[2], self.b[2], self.c[2]),
        ]
    }

    /// The range of samples of a row that can be inside, clipped to `0..width`.
    fn span(&self, y: f64, width: i64) -> (i64, i64) {
        let mut low = 0.0_f64;
        #[expect(clippy::cast_precision_loss, reason = "a row has at most 8192 samples")]
        let mut high = width as f64;
        for ((&a, &b), &c) in self.a.iter().zip(&self.b).zip(&self.c) {
            if a > 0.0 {
                low = low.max(-(b * y + c) / a);
            } else if a < 0.0 {
                high = high.min(-(b * y + c) / a);
            } else if b * y + c < 0.0 {
                return (0, 0);
            }
        }
        // One sample more on each side; every sample is tested again.
        (
            floor_i64(low - 1.5).max(0),
            floor_i64(high + 1.5).clamp(0, width),
        )
    }
}

/// The rows of samples `(first, end)` that a projected triangle covers, clipped to the plot.
fn sample_rows(corners: &[Vector; 3], height: i64) -> (i64, i64) {
    let ys = corners.map(|c| c[1]);
    let low = ys[0].min(ys[1]).min(ys[2]);
    let high = ys[0].max(ys[1]).max(ys[2]);
    (
        floor_i64(low - 0.5).clamp(0, height),
        floor_i64(high + 0.5).saturating_add(1).clamp(0, height),
    )
}

/// The rows of pixels `(first, end)` of the plot that the triangle covers; `(0, 0)` for a
/// triangle that is not drawn.
pub(super) fn rows(frame: &Frame, plot: Plot, triangle: &Triangle) -> (u32, u32) {
    if !drawable(triangle) {
        return (0, 0);
    }
    let corners = triangle.positions.map(|p| frame.project(p));
    let (first, end) = sample_rows(&corners, i64::from(plot.height * SAMPLES));
    let pixel = |sample: i64| u32::try_from(sample).unwrap_or(0) / SAMPLES;
    (pixel(first), pixel(end + i64::from(SAMPLES) - 1))
}

/// The cost of drawing the triangle: the number of samples (about) that it covers, and the fixed cost of its
/// rows in samples.
pub(super) fn cost(frame: &Frame, plot: Plot, triangle: &Triangle) -> (f64, f64) {
    let corners = triangle.positions.map(|p| frame.project(p));
    let Some(edges) = Edges::new(&corners) else {
        return (0.0, 0.0);
    };
    let samples = f64::from(SAMPLES);
    let extent = |axis: usize, size: u32| {
        let values = corners.map(|c| c.get(axis).copied().unwrap_or(0.0));
        let limit = f64::from(size) * samples;
        let low = values[0].min(values[1]).min(values[2]).clamp(0.0, limit);
        let high = values[0].max(values[1]).max(values[2]).clamp(0.0, limit);
        high - low
    };
    let (width, height) = (extent(0, plot.width), extent(1, plot.height));
    // Each row of samples has a fixed cost too.
    ((edges.area / 2.0).min(width * height), 4.0 * height)
}

/// How the light falls on a triangle.
enum Shade {
    /// The same everywhere.
    Flat(f64),
    /// From the normals of the corners (view axes), with the face normal for a sum of zero.
    Smooth([Vector; 3], Vector),
}

fn light_of(normal: Vector, light: Vector) -> f64 {
    AMBIENT + DIFFUSE * dot(normal, light).max(0.0)
}

/// The shade of a triangle. Normals that point away from the viewer are turned, all three of a
/// triangle or none: a decision for each sample would light the outline of a round body from the
/// wrong side.
fn shade_of(frame: &Frame, triangle: &Triangle, light: Vector) -> Shade {
    let [first, second, third] = triangle.positions.map(wide);
    let mut face = frame
        .view_normal(cross(subtract(second, first), subtract(third, first)))
        .unwrap_or([0.0, 0.0, 1.0]);
    // The face normal that points to the viewer.
    if face[2] < 0.0 {
        face = face.map(|c| -c);
    }
    let given = triangle.normals.map(|n| frame.view_normal(wide(n)));
    let sum = given.iter().flatten().fold([0.0; 3], |sum, n| {
        [sum[0] + n[0], sum[1] + n[1], sum[2] + n[2]]
    });
    let turn = if dot(sum, face) < 0.0 { -1.0 } else { 1.0 };
    let normals = given.map(|n| n.map_or(face, |n| n.map(|c| turn * c)));
    let bits = normals.map(|n| n.map(f64::to_bits));
    if bits[0] == bits[1] && bits[1] == bits[2] {
        Shade::Flat(light_of(normals[0], light))
    } else {
        Shade::Smooth(normals, face)
    }
}

/// The tone curve of the pixels of the model: `v' = (v + sqrt(v)) / 2` for a value `v` of 0 to 1. It lifts dark
/// colours, which the exposure of the game shows lighter; black and white stay. `value` is 0 to 255.
fn tone(value: f64) -> f64 {
    let v = (value / 255.0).clamp(0.0, 1.0);
    f64::midpoint(v, v.sqrt()) * 255.0
}

/// The two texels on one axis and the weight of the second.
fn place(along: f64, size: u32) -> (u32, u32, f64) {
    let at = (along - along.floor()) * f64::from(size) - 0.5;
    // `at` is in -0.5..size - 0.5, so no division is necessary to repeat the texture.
    let floor = at.floor();
    let first = u32::try_from(floor_i64(at)).unwrap_or(size.saturating_sub(1));
    let first = first.min(size.saturating_sub(1));
    let second = if first + 1 < size { first + 1 } else { 0 };
    (first, second, at - floor)
}

/// The four texels round `(u, v)` with their weights: bilinear, repeated, v downwards.
fn texels(texture: &RgbaImage, uv: [f64; 2]) -> [(u32, u32, f64); 4] {
    let (x0, x1, fx) = place(uv[0], texture.width());
    let (y0, y1, fy) = place(uv[1], texture.height());
    [
        (x0, y0, (1.0 - fx) * (1.0 - fy)),
        (x1, y0, fx * (1.0 - fy)),
        (x0, y1, (1.0 - fx) * fy),
        (x1, y1, fx * fy),
    ]
}

/// The colour of a texture at `(u, v)`. `None` where the texture is less than half opaque.
fn sample(texture: &RgbaImage, uv: [f64; 2]) -> Option<Vector> {
    let mut colour = [0.0; 3];
    let mut alpha = 0.0;
    for (column, row, weight) in texels(texture, uv) {
        let texel = texture.get_pixel_checked(column, row)?.0.map(f64::from);
        // Weigh the colours with their alpha: clear texels give no dark rim.
        let weight = weight * texel[3];
        alpha += weight;
        for (total, value) in colour.iter_mut().zip(texel) {
            *total += weight * value;
        }
    }
    (alpha >= 127.5).then(|| colour.map(|c| c / alpha))
}

/// The colour of a texture at `(u, v)`, without its alpha values.
fn sample_solid(texture: &RgbaImage, uv: [f64; 2]) -> Vector {
    let mut colour = [0.0; 3];
    for (column, row, weight) in texels(texture, uv) {
        let Some(texel) = texture.get_pixel_checked(column, row) else {
            continue;
        };
        for (total, &value) in colour.iter_mut().zip(&texel.0) {
            *total += weight * f64::from(value);
        }
    }
    colour
}

/// A mipmap half as wide and half as high: each texel is the rounded mean of up to four.
fn half(image: &RgbaImage) -> RgbaImage {
    let (width, height) = image.dimensions();
    RgbaImage::from_fn((width / 2).max(1), (height / 2).max(1), |x, y| {
        let mut sum = [2_u16; 4];
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let column = (2 * x + dx).min(width.saturating_sub(1));
            let row = (2 * y + dy).min(height.saturating_sub(1));
            if let Some(texel) = image.get_pixel_checked(column, row) {
                for (total, &value) in sum.iter_mut().zip(&texel.0) {
                    *total += u16::from(value);
                }
            }
        }
        Rgba(sum.map(|total| u8::try_from(total / 4).unwrap_or(u8::MAX)))
    })
}

/// The smaller mipmaps of the layer textures of a scene, one chain for each texture.
#[derive(Default)]
pub(super) struct Mipmaps(BTreeMap<usize, Rc<Vec<RgbaImage>>>);

impl Mipmaps {
    fn of(&mut self, image: &Arc<RgbaImage>) -> Rc<Vec<RgbaImage>> {
        // the scene owns the images while this cache lives, so the address names the image
        let key = Arc::as_ptr(image).addr();
        Rc::clone(self.0.entry(key).or_insert_with(|| {
            let mut chain: Vec<RgbaImage> = Vec::new();
            loop {
                let last = chain.last().unwrap_or(image);
                if last.width() <= 1 && last.height() <= 1 {
                    break;
                }
                let next = half(last);
                chain.push(next);
            }
            Rc::new(chain)
        }))
    }
}

/// How the samples of one surface get their colour.
pub(super) enum Paint<'a> {
    Colour([u8; 4]),
    Texture(&'a RgbaImage),
    Layers(Box<Layers<'a>>),
}

impl<'a> Paint<'a> {
    pub(super) fn new(surface: &'a Surface, mipmaps: &mut Mipmaps) -> Self {
        match surface {
            Surface::Colour(colour) => Paint::Colour(*colour),
            Surface::Texture(texture) => Paint::Texture(texture),
            Surface::Layered(layered) => Paint::Layers(Box::new(Layers::new(layered, mipmaps))),
        }
    }
}

/// The maps of a [`Layered`] surface.
pub(super) struct Layers<'a> {
    layers: [Option<Map<'a>>; 4],
    mask: Option<Map<'a>>,
}

struct Map<'a> {
    map: &'a TextureMap,
    /// The smaller mipmaps of a texture.
    smaller: Option<Rc<Vec<RgbaImage>>>,
}

impl<'a> Layers<'a> {
    fn new(layered: &'a Layered, mipmaps: &mut Mipmaps) -> Self {
        let mut map = |map: &'a TextureMap| Map {
            map,
            smaller: match &map.image {
                LayerImage::Colour(_) => None,
                LayerImage::Texture(image) => Some(mipmaps.of(image)),
            },
        };
        Self {
            layers: layered
                .layers
                .each_ref()
                .map(|layer| layer.as_ref().map(&mut map)),
            mask: layered.mask.as_ref().map(map),
        }
    }
}

/// A [`Map`] on one triangle.
struct Placed<'a> {
    source: Source<'a>,
    /// The texture coordinates of the corners, after the transform.
    uvs: [[f64; 2]; 3],
}

enum Source<'a> {
    Colour(Vector),
    Texture(&'a RgbaImage),
}

impl<'a> Placed<'a> {
    fn new(map: &'a Map<'_>, triangle: &Triangle, edges: &Edges) -> Self {
        let uvs = match map.map.uv_set {
            UvSet::First => triangle.uvs,
            UvSet::Second => triangle.second_uvs,
        };
        let transform = map.map.transform;
        let [a, b] = [transform.aside, transform.up].map(|v| [f64::from(v[0]), f64::from(v[1])]);
        let offset = [f64::from(transform.pos[0]), f64::from(transform.pos[1])];
        let uvs = uvs.map(|uv| {
            let [u, v] = uv.map(f64::from);
            [
                a[0] * u + b[0] * v + offset[0],
                a[1] * u + b[1] * v + offset[1],
            ]
        });
        // Take a whole number from the uvs: large values then keep their fractions.
        let base = uvs[0].map(f64::floor);
        let uvs = uvs.map(|uv| [uv[0] - base[0], uv[1] - base[1]]);
        let source = match (&map.map.image, &map.smaller) {
            (LayerImage::Colour(colour), _) => {
                Source::Colour([colour[0], colour[1], colour[2]].map(f64::from))
            }
            (LayerImage::Texture(image), smaller) => {
                let smaller = smaller.as_deref().map_or(&[][..], Vec::as_slice);
                Source::Texture(mipmap(image, smaller, &uvs, edges))
            }
        };
        Self { source, uvs }
    }

    fn colour(&self, weights: [f64; 3]) -> Vector {
        match self.source {
            Source::Colour(colour) => colour,
            Source::Texture(texture) => {
                let [first, second, third] = self.uvs;
                sample_solid(
                    texture,
                    [
                        dot(weights, [first[0], second[0], third[0]]),
                        dot(weights, [first[1], second[1], third[1]]),
                    ],
                )
            }
        }
    }
}

/// The mipmap whose texels are at most about one and a half samples apart.
fn mipmap<'a>(
    image: &'a RgbaImage,
    smaller: &'a [RgbaImage],
    uvs: &[[f64; 2]; 3],
    edges: &Edges,
) -> &'a RgbaImage {
    let size = [f64::from(image.width()), f64::from(image.height())];
    // The squared number of texels for one sample to the right and one sample down.
    let step = |slope: [f64; 3]| {
        let along = |axis: usize| {
            let values = uvs.map(|uv| uv.get(axis).copied().unwrap_or(0.0));
            dot(slope, values) / edges.area * size.get(axis).copied().unwrap_or(0.0)
        };
        let (u, v) = (along(0), along(1));
        u * u + v * v
    };
    let mut spread = step(edges.a).max(step(edges.b));
    let mut chosen = image;
    for next in smaller {
        // false for a value that is not a number, too
        if spread <= 2.0 || spread.is_nan() {
            break;
        }
        chosen = next;
        spread /= 4.0;
    }
    chosen
}

/// The layers of one triangle.
struct PlacedLayers<'a> {
    layers: [Option<Placed<'a>>; 4],
    mask: Option<Placed<'a>>,
}

impl<'a> PlacedLayers<'a> {
    fn new(layers: &'a Layers<'_>, triangle: &Triangle, edges: &Edges) -> Self {
        let placed = |map: &'a Map<'_>| Placed::new(map, triangle, edges);
        Self {
            layers: layers
                .layers
                .each_ref()
                .map(|layer| layer.as_ref().map(placed)),
            mask: layers.mask.as_ref().map(placed),
        }
    }

    fn colour(&self, weights: [f64; 3]) -> Vector {
        let mut layers = self.layers.iter();
        let Some(first) = layers.find_map(Option::as_ref) else {
            return [128.0; 3];
        };
        let mut colour = first.colour(weights);
        let Some(mask) = &self.mask else {
            return colour;
        };
        let mask = mask.colour(weights);
        for (layer, share) in self.layers.iter().skip(1).zip(mask) {
            if let Some(layer) = layer
                && share > 0.0
            {
                let other = layer.colour(weights);
                let share = share / 255.0;
                for (channel, other) in colour.iter_mut().zip(other) {
                    *channel += (other - *channel) * share;
                }
            }
        }
        colour
    }
}

/// The samples of one band of rows of a plot.
pub(super) struct Band {
    /// Samples in a row.
    width: i64,
    /// The first and the end row of samples of the band, in the plot.
    first: i64,
    end: i64,
    /// RGBA with straight alpha.
    colour: Vec<[u8; 4]>,
    depth: Vec<f32>,
}

impl Band {
    /// A band of `rows` rows of pixels from row `top` of the plot, with the colour
    /// `background(x, y)` for the pixel of the plot.
    pub(super) fn new(
        plot: Plot,
        top: u32,
        rows: u32,
        background: impl Fn(u32, u32) -> [u8; 4],
    ) -> Self {
        let width = plot.width * SAMPLES;
        let pixels = (0..rows * SAMPLES).flat_map(|y| {
            let row = top + y / SAMPLES;
            (0..width).map(move |x| (x / SAMPLES, row))
        });
        let colour: Vec<[u8; 4]> = pixels.map(|(x, y)| background(x, y)).collect();
        Self {
            width: i64::from(width),
            first: i64::from(top * SAMPLES),
            end: i64::from((top + rows) * SAMPLES),
            depth: vec![f32::INFINITY; colour.len()],
            colour,
        }
    }

    /// Draws one triangle. Of two samples with the same depth, the one drawn first stays.
    pub(super) fn draw(
        &mut self,
        frame: &Frame,
        plot_rows: u32,
        triangle: &Triangle,
        paint: &Paint<'_>,
    ) {
        let corners = triangle.positions.map(|p| frame.project(p));
        let (first, end) = sample_rows(&corners, i64::from(plot_rows * SAMPLES));
        let (first, end) = (first.max(self.first), end.min(self.end));
        if first >= end {
            return;
        }
        let Some(edges) = Edges::new(&corners) else {
            return;
        };
        let inverse = 1.0 / edges.area;
        let light = unit(LIGHT).unwrap_or([0.0, 0.0, 1.0]);
        let shade = shade_of(frame, triangle, light);
        // Take a whole number from the uvs: large values then keep their fractions.
        let base = triangle.uvs[0].map(|v| f64::from(v).floor());
        let uvs = triangle
            .uvs
            .map(|uv| [f64::from(uv[0]) - base[0], f64::from(uv[1]) - base[1]]);
        let width = self.width;
        let layers = match paint {
            Paint::Layers(layers) => Some(PlacedLayers::new(layers, triangle, &edges)),
            _ => None,
        };

        for row in first..end {
            #[expect(clippy::cast_precision_loss, reason = "rows are at most 8192")]
            let y = row as f64 + 0.5;
            let (from, to) = edges.span(y, width);
            let (Ok(start), Ok(length)) = (
                usize::try_from((row - self.first) * width + from),
                usize::try_from(to - from),
            ) else {
                continue;
            };
            let range = start..start + length;
            let (Some(colours), Some(depths)) = (
                self.colour.get_mut(range.clone()),
                self.depth.get_mut(range),
            ) else {
                continue;
            };
            for (column, (colour, depth)) in (from..to).zip(colours.iter_mut().zip(depths)) {
                #[expect(clippy::cast_precision_loss, reason = "rows are at most 8192")]
                let x = column as f64 + 0.5;
                let values = edges.at(x, y);
                if values[0] < 0.0 || values[1] < 0.0 || values[2] < 0.0 {
                    continue;
                }
                let weights = values.map(|v| v * inverse);
                let mix = |of: [f64; 3]| dot(weights, of);
                #[expect(clippy::cast_possible_truncation, reason = "depth keeps f32 precision")]
                let near = mix([corners[0][2], corners[1][2], corners[2][2]]) as f32;
                if near >= *depth {
                    continue;
                }
                let texel = match paint {
                    Paint::Colour(rgba) => {
                        (rgba[3] >= 128).then(|| [rgba[0], rgba[1], rgba[2]].map(f64::from))
                    }
                    Paint::Texture(texture) => sample(
                        texture,
                        [
                            mix([uvs[0][0], uvs[1][0], uvs[2][0]]),
                            mix([uvs[0][1], uvs[1][1], uvs[2][1]]),
                        ],
                    ),
                    Paint::Layers(_) => layers.as_ref().map(|layers| layers.colour(weights)),
                };
                let Some(texel) = texel else {
                    continue;
                };
                let lit = match &shade {
                    Shade::Flat(lit) => *lit,
                    Shade::Smooth([first, second, third], face) => {
                        let normal = [
                            mix([first[0], second[0], third[0]]),
                            mix([first[1], second[1], third[1]]),
                            mix([first[2], second[2], third[2]]),
                        ];
                        light_of(unit(normal).unwrap_or(*face), light)
                    }
                };
                let drawn = texel.map(|c| channel(tone(c * lit)));
                *colour = [drawn[0], drawn[1], drawn[2], 255];
                *depth = near;
            }
        }
    }

    /// Writes the mean of the samples of each pixel into the picture, see [`mean`].
    pub(super) fn resolve(&self, plot: Plot, picture: &mut RgbaImage) {
        let Ok(width) = usize::try_from(self.width) else {
            return;
        };
        if width == 0 {
            return;
        }
        let pairs = self.colour.chunks_exact(width * 2);
        let first = u32::try_from(self.first).unwrap_or(0) / SAMPLES;
        for (y, pair) in (plot.y + first..).zip(pairs) {
            let (upper, lower) = pair.split_at(width);
            let samples = upper
                .as_chunks::<2>()
                .0
                .iter()
                .zip(lower.as_chunks::<2>().0);
            for (x, (a, b)) in (plot.x..).zip(samples) {
                let [first, second] = *a;
                let [third, fourth] = *b;
                if let Some(pixel) = picture.get_pixel_mut_checked(x, y) {
                    *pixel = Rgba(mean([first, second, third, fourth]));
                }
            }
        }
    }
}

/// The pixel of four samples: the colours have the weights of their alpha values, so that a clear sample gives no
/// rim. Without any alpha the samples are all background, and the pixel is the first one.
fn mean(samples: [[u8; 4]; 4]) -> [u8; 4] {
    let alpha: u32 = samples.iter().map(|sample| u32::from(sample[3])).sum();
    if alpha == 0 {
        return samples[0];
    }
    let small = |value: u32| u8::try_from(value).unwrap_or(u8::MAX);
    let [r, g, b] = [0, 1, 2].map(|axis| {
        let sum: u32 = samples
            .iter()
            .map(|sample| {
                let [r, g, b, a] = sample.map(u32::from);
                [r, g, b].get(axis).copied().unwrap_or(0) * a
            })
            .sum();
        small((sum + alpha / 2) / alpha)
    });
    [r, g, b, small((alpha + 2) / 4)]
}
