//! Pictures of models, drawn on the processor (feature `render`).
//!
//! [`render()`] draws a [`Scene`] (triangles, their surfaces and the height of the ground) into an
//! image. [`model_scene`] builds the scene from the bytes of an ODOL or MLOD model; it gets the textures, the
//! materials and the proxy models from an [`Assets`] of the caller. [`render()`] and [`model_scene`] read no files
//! themselves. The same scene gives the same bytes on every machine.
//!
//! [`render_plan`] draws the floor plan of a model (see [`crate::plan`]) into an image.
//!
//! With the feature `index`, the module also has what a program needs to draw an object of an install:
//! `LookupAssets` reads the files of the game and the mods, `entry_scene_options` gives the options of an entry
//! of the catalogue, and `PictureCache` keeps the pictures. Many threads and programs can use one folder of pictures.
//!
//! # Coordinates and views
//!
//! The axes are those of the game: x to the right, y up, z forward (left-handed).
//!
//! | [`View`] | Looks along | Page right | Page up |
//! |---|---|---|---|
//! | `Front` | +z | +x | +y |
//! | `Side` | +x | -z | +y |
//! | `Top` | -y | +x | +z |
//! | `Angled` | 45 degrees round, 30 degrees down | +x and -z | +y |
//!
//! [`RenderOptions::with_turn`] turns the camera around the vertical axis, clockwise seen from above, as the heading
//! of an object in the game. All views turn together. `Front` then looks along these axes:
//!
//! | Turn | `Front` looks along | Face that it shows | Page right |
//! |---|---|---|---|
//! | 0 | +z | -z | +x |
//! | 90 | +x | -x | -z |
//! | 180 | -z | +z | -x |
//! | 270 | -x | +x | +z |
//!
//! So `Front` at 90 degrees is the picture of `Side` without a turn. `Side` looks 90 degrees further than `Front`.
//! `Top` still looks down, and the direction of `Front` is up on its page. `Angled` can have any turn. `Front`,
//! `Side`, `Top` and the sheet need a multiple of 90 degrees, because only then an axis of the model goes along the page.
//!
//! The model does not turn: the numbers of the grid, the names of the axes, the marker of the axes and the sizes
//! stay those of the model. The name of an axis is at the end of the page where its values grow.
//!
//! Without a view, the picture is a sheet of four: front and side above, top and angled below.
//! Front, side and top have one scale, a grid in metres and the numbers of the grid. The angled
//! view has its own scale, the sizes of the model and a marker of the axes. Front and side draw
//! the ground line over the model.
//!
//! A label is complete and inside its view, or it is left out. A view that is too small has no
//! labels.
//!
//! [`RenderOptions::without_decorations`] gives a picture of the model alone, for example for a
//! thumbnail: no grid, labels, marker of the axes, ground line or separators, and no room for them.
//! Each view fills its cell up to the usual margin, and the ground does not take part in the framing.
//!
//! [`RenderOptions::with_theme`] with [`Theme::Dark`] gives a black page with white labels. Use it for a model with
//! white or very light parts, which are hard to see on the light page.
//!
//! # Surfaces
//!
//! Both sides of a triangle are drawn. A sample with less than half opacity is not drawn; there
//! is no other blending. A sample that is drawn is opaque. A pixel is the mean of its 2 x 2 samples,
//! where the colours have the weights of their alpha values. Thus on a background that is not opaque
//! ([`RenderOptions::with_background`]), an edge pixel has a part of the alpha and the colour of the
//! object, without a rim of the colour of the background. A pixel without any alpha has the background
//! as given. Textures are bilinear and repeat; v points down. A [`Surface::Layered`]
//! mixes up to four colour layers with a mask; its alpha values are not used, and each of its textures
//! uses the mipmap that fits the size of its texels in the picture. Of two triangles at
//! the same depth, the first one in the scene shows. The normals of a triangle are turned to
//! the viewer together. A triangle with a position or a uv that is
//! not finite is left out. A normal of zero or one that is not finite gives the face normal.
//!
//! # Light and tone
//!
//! The light comes from one fixed direction of the page, so it turns with the camera: a sample has 0.45 of its colour without it and all of it facing
//! the light. Then one fixed tone curve lifts each colour channel of the sample: `v' = (v + sqrt(v)) / 2`,
//! with `v` from 0 to 1. The curve keeps black and white, and lifts dark colours, so that rocks are not
//! nearly black. The background, the grid, the ground line and the labels are not changed. The curve applies to each
//! sample before the samples of a pixel are averaged.
//!
//! # Limits
//!
//! The sides of a picture are [`MIN_SIDE`] to [`MAX_SIDE`] pixels, and a scene has at most
//! [`MAX_TRIANGLES`] triangles. A scene that covers the picture so often that the drawing would
//! take minutes is an error. The triangles can cover at most 2^31 samples together (4 samples for each
//! pixel). The samples can read at most 2^32 maps: a sample of a [`Surface::Layered`] reads each of its
//! maps, a sample of another surface reads once. At these limits, a drawing takes about one to one and a half
//! minutes on a current processor.
//!
//! [`model_scene`] has limits for the triangles, the bytes of the textures and the number of files
//! (the fields of [`SceneOptions`]). At all limits, a scene and its drawing take about 2 to 2.5 GiB of memory.
//! The triangles take about 500 MiB, and the parts of the proxy models can take as much again. The textures
//! take 512 MiB, and the mipmaps of the layer textures a third more. The headers that `LookupAssets` keeps
//! take at most 256 MiB.
//!
//! # Example
//!
//! ```
//! use dayzmake_core::render::{RenderOptions, Scene, Surface, Triangle, View, render};
//!
//! # fn main() -> std::io::Result<()> {
//! let triangle = Triangle::new(
//!     [[0.0, 0.0, 0.0], [0.0, 2.0, 0.0], [1.0, 0.0, 0.0]],
//!     [[0.0, 0.0, -1.0]; 3],
//!     [[0.0, 1.0], [0.0, 0.0], [1.0, 1.0]],
//!     0,
//! );
//! let mut scene = Scene::new(vec![triangle], vec![Surface::Colour([200, 40, 40, 255])]);
//! scene.ground = Some(0.0);
//! let picture = render(&scene, &RenderOptions::new(256, 256, Some(View::Front)))?;
//! assert_eq!(picture.dimensions(), (256, 256));
//! # Ok(())
//! # }
//! ```
//!
//! # Example of a thumbnail
//!
//! ```
//! use dayzmake_core::render::{RenderOptions, Scene, Surface, Triangle, View, render};
//!
//! # fn main() -> std::io::Result<()> {
//! let triangle = Triangle::new(
//!     [[0.0, 0.0, 0.0], [0.0, 2.0, 0.0], [1.0, 0.0, 0.0]],
//!     [[0.0, 0.0, -1.0]; 3],
//!     [[0.0; 2]; 3],
//!     0,
//! );
//! let scene = Scene::new(vec![triangle], vec![Surface::Colour([200, 40, 40, 255])]);
//! let options = RenderOptions::new(128, 128, Some(View::Angled))
//!     .without_decorations()
//!     .with_background([0, 0, 0, 0]);
//! let thumbnail = render(&scene, &options)?;
//! assert_eq!(thumbnail.get_pixel(0, 0).0, [0, 0, 0, 0]);
//! # Ok(())
//! # }
//! ```
//!
//! # Example with the files of the game
//!
//! With the feature `index`, [`LookupAssets`] reads the files of an install and its mods,
//! [`entry_scene_options`] gives the options of an entry of the catalogue and [`PictureCache`] keeps the
//! pictures.
//!
//! ```no_run
//! # #[cfg(feature = "index")]
//! # fn main() -> std::io::Result<()> {
//! use std::io::Cursor;
//! use std::path::PathBuf;
//!
//! use dayzmake_core::image::ImageFormat;
//! use dayzmake_core::index::cache::{InputStamp, stamps};
//! use dayzmake_core::index::catalogue::{Catalogue, CatalogueEntry};
//! use dayzmake_core::index::config::ConfigLayer;
//! use dayzmake_core::index::files::FileLookup;
//! use dayzmake_core::render::{
//!     Assets, Drawing, LookupAssets, PictureCache, PictureKey, RenderOptions, entry_scene_options,
//!     model_scene, render,
//! };
//! use dayzmake_core::warning::Warnings;
//!
//! // `pbos` are the PBOs of the install. Take `inputs`, their `stamps`, before you list the files for `lookup`
//! // and read the config: else a PBO that changes in between gives an old picture with a new stamp.
//! fn picture(
//!     lookup: &FileLookup,
//!     game: PathBuf,
//!     pbos: &[PathBuf],
//!     inputs: &[InputStamp],
//!     catalogue: &Catalogue,
//!     config: &ConfigLayer,
//!     entry: &CatalogueEntry,
//! ) -> std::io::Result<PathBuf> {
//!     let options = entry_scene_options(catalogue, config, entry);
//!     let size = RenderOptions::new(1024, 1024, None);
//!     let mut warnings = Warnings::new();
//!     // the key names all that decides the picture, also the stamps of the files that can be read
//!     let object = format!("{} {options:?}", entry.model);
//!     let key = PictureKey::new(object, size, inputs.to_vec());
//!     let cache = PictureCache::new(PathBuf::from("/var/tmp/pictures"), "my tool 1.0");
//!     let (path, _drawing) = cache.get_or_draw(&key, false, &mut warnings, |warnings| {
//!         let mut assets = LookupAssets::new(lookup, [("vanilla".to_owned(), game)]);
//!         let model = assets
//!             .read(&entry.model)
//!             .ok_or_else(|| std::io::Error::other("the model is not there"))??;
//!         let scene = model_scene(&model, &mut assets, &options, warnings)?;
//!         let mut png = Cursor::new(Vec::new());
//!         render(&scene, &size)?
//!             .write_to(&mut png, ImageFormat::Png)
//!             .map_err(std::io::Error::other)?;
//!         let mut drawing = Drawing::new(png.into_inner(), scene.empty_slots);
//!         // a picture of files that changed during the drawing is not stored
//!         drawing.keep = stamps(pbos)? == inputs;
//!         Ok(drawing)
//!     })?;
//!     Ok(path)
//! }
//! # Ok(())
//! # }
//! # #[cfg(not(feature = "index"))]
//! # fn main() {}
//! ```

use std::io::Error;
use std::sync::Arc;

use image::{Rgba, RgbaImage};

use crate::rvmat::UvTransform;

#[cfg(feature = "index")]
mod cache;
#[cfg(feature = "index")]
mod catalogue;
mod glyphs;
mod plan;
mod raster;
mod scene;
mod sheet;
#[cfg(feature = "index")]
mod size;
mod turn;

#[cfg(feature = "index")]
pub(crate) use cache::{Budget, DRAWING_FORMAT, WARNINGS, hex};
#[cfg(feature = "index")]
pub use cache::{Drawing, PictureCache, PictureKey};
#[cfg(feature = "index")]
pub use catalogue::{LookupAssets, entry_scene_options};
pub use plan::render_plan;
pub use scene::{Assets, SceneOptions, model_scene};
pub use turn::Turn;

/// The smallest side of a picture, in pixels.
pub const MIN_SIDE: u32 = 64;
/// The largest side of a picture, in pixels.
pub const MAX_SIDE: u32 = 4096;
/// The largest number of triangles of a scene.
pub const MAX_TRIANGLES: usize = 4_000_000;

/// One triangle of a [`Scene`], in the coordinates of the author: x to the right, y up, z forward.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Triangle {
    /// The corners, in metres.
    pub positions: [[f32; 3]; 3],
    /// The normals of the corners.
    pub normals: [[f32; 3]; 3],
    /// The texture coordinates of the corners (UV set 0).
    pub uvs: [[f32; 2]; 3],
    /// The texture coordinates of the corners in UV set 1. Only a [`Surface::Layered`] reads them.
    pub second_uvs: [[f32; 2]; 3],
    /// The index into [`Scene::surfaces`].
    pub surface: usize,
}

impl Triangle {
    /// A triangle from its parts.
    #[must_use]
    pub fn new(
        positions: [[f32; 3]; 3],
        normals: [[f32; 3]; 3],
        uvs: [[f32; 2]; 3],
        surface: usize,
    ) -> Self {
        Self {
            positions,
            normals,
            uvs,
            second_uvs: uvs,
            surface,
        }
    }

    /// The same triangle with these coordinates in UV set 1. Without them, set 1 is set 0.
    #[must_use]
    pub fn with_second_uvs(mut self, second_uvs: [[f32; 2]; 3]) -> Self {
        self.second_uvs = second_uvs;
        self
    }
}

/// What a triangle looks like.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum Surface {
    /// One colour, as RGBA.
    Colour([u8; 4]),
    /// A colour map.
    Texture(Arc<RgbaImage>),
    /// Colour layers that a mask selects.
    Layered(Box<Layered>),
}

/// Colour layers that a mask selects, as a `Multi` material has them.
///
/// The first layer is where the mask is black. The red channel of the mask blends to the second layer, then
/// the green channel to the third and the blue channel to the fourth. A layer that is [`None`] is left out;
/// if the first layer is [`None`], the first layer that is there takes its place. Without a mask only that
/// layer shows, and without any layer the surface is grey. The alpha values are not used.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Layered {
    /// The four layers.
    pub layers: [Option<TextureMap>; 4],
    /// The mask.
    pub mask: Option<TextureMap>,
}

impl Layered {
    /// The layers and the mask.
    #[must_use]
    pub fn new(layers: [Option<TextureMap>; 4], mask: Option<TextureMap>) -> Self {
        Self { layers, mask }
    }
}

/// An image of a [`Layered`] surface and how the triangles read it.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TextureMap {
    /// The image.
    pub image: LayerImage,
    /// The UV set of the triangles that the image uses.
    pub uv_set: UvSet,
    /// The transform from the UV set to the image.
    pub transform: UvTransform,
}

impl TextureMap {
    /// An image with its UV set and transform.
    #[must_use]
    pub fn new(image: LayerImage, uv_set: UvSet, transform: UvTransform) -> Self {
        Self {
            image,
            uv_set,
            transform,
        }
    }
}

/// The picture of a [`TextureMap`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum LayerImage {
    /// One colour, as RGBA.
    Colour([u8; 4]),
    /// A texture. The renderer makes the smaller mipmaps that it needs.
    Texture(Arc<RgbaImage>),
}

/// A UV set of a [`Triangle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum UvSet {
    /// [`Triangle::uvs`].
    First,
    /// [`Triangle::second_uvs`].
    Second,
}

/// The things to draw.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct Scene {
    /// The triangles.
    pub triangles: Vec<Triangle>,
    /// The surfaces that the triangles name.
    pub surfaces: Vec<Surface>,
    /// The height (y) of the ground line.
    pub ground: Option<f32>,
    /// How many proxies [`model_scene`] left out because they are in [`SceneOptions::skip_proxies`]: the empty
    /// attachment slots of an object. The renderer does not read it.
    pub empty_slots: usize,
    /// The keys of the proxy models that [`model_scene`] left out as slots or seats.
    pub(crate) skipped: std::collections::BTreeSet<String>,
}

impl Scene {
    /// A scene without a ground line.
    #[must_use]
    pub fn new(triangles: Vec<Triangle>, surfaces: Vec<Surface>) -> Self {
        Self {
            triangles,
            surfaces,
            ground: None,
            empty_slots: 0,
            skipped: std::collections::BTreeSet::new(),
        }
    }
}

/// A direction to look at a model, for a camera without a [`Turn`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum View {
    /// Along +z.
    Front,
    /// Along +x.
    Side,
    /// Along -y.
    Top,
    /// From between front and side, from above.
    Angled,
}

/// The colours of the page and of the decorations (see [`RenderOptions::decorations`]). The colours of the model
/// are the same in each theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Theme {
    /// A light page with dark labels. A white model is hard to see on it.
    #[default]
    Light,
    /// A black page with white labels. A black model is hard to see on it.
    Dark,
}

/// The options of [`render()`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RenderOptions {
    /// The width of the picture.
    pub width: u32,
    /// The height of the picture.
    pub height: u32,
    /// The view. `None` draws the sheet of four views.
    pub view: Option<View>,
    /// Whether the picture has the grid, the labels, the marker of the axes, the ground line and the
    /// separators of the sheet, and room for them. The default is `true`. Without them, each view uses its whole
    /// cell, and [`Scene::ground`] does not take part in the framing.
    pub decorations: bool,
    /// The colours of the grid, the labels, the marker of the axes, the ground line and the separators. The
    /// default is [`Theme::Light`]. [`RenderOptions::with_theme`] sets the background of the theme too; this
    /// field alone does not.
    pub theme: Theme,
    /// The colour behind the model, as RGBA with straight alpha. The default is the page colour of
    /// [`Theme::Light`] (236, 238, 242), opaque.
    /// [`render_plan`] draws the default colour of the theme as the ground colour of the plan.
    pub background: [u8; 4],
    /// The turn of the camera around the vertical axis. The default is 0. Only [`View::Angled`] can have a turn
    /// that is not a multiple of 90 degrees.
    pub turn: Turn,
}

impl RenderOptions {
    /// Options for a picture of the given size.
    #[must_use]
    pub fn new(width: u32, height: u32, view: Option<View>) -> Self {
        Self {
            width,
            height,
            view,
            decorations: true,
            theme: Theme::Light,
            background: sheet::colours(Theme::Light).page,
            turn: Turn::default(),
        }
    }

    /// The same options for a picture of the model alone: see [`RenderOptions::decorations`].
    #[must_use]
    pub fn without_decorations(mut self) -> Self {
        self.decorations = false;
        self
    }

    /// The same options with this theme: its colours for the decorations, and its page colour as the
    /// [background](RenderOptions::background). For another background, call [`RenderOptions::with_background`]
    /// after it.
    #[must_use]
    pub fn with_theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self.background = sheet::colours(theme).page;
        self
    }

    /// The same options with this colour behind the model: see [`RenderOptions::background`].
    #[must_use]
    pub fn with_background(mut self, background: [u8; 4]) -> Self {
        self.background = background;
        self
    }

    /// The same options with this turn of the camera: see [`RenderOptions::turn`].
    #[must_use]
    pub fn with_turn(mut self, turn: Turn) -> Self {
        self.turn = turn;
        self
    }

    /// Checks the options without a scene. [`render()`] does this too; a caller can do it before it reads a model.
    ///
    /// # Errors
    ///
    /// Returns an error when a side of the picture is outside [`MIN_SIDE`] to [`MAX_SIDE`], and when the turn is
    /// not a multiple of 90 degrees for another view than [`View::Angled`] or for the sheet.
    pub fn check(&self) -> Result<(), Error> {
        for side in [self.width, self.height] {
            if !(MIN_SIDE..=MAX_SIDE).contains(&side) {
                return Err(error!(
                    "A side of {side} pixels: the sides of a picture are {MIN_SIDE} to {MAX_SIDE}."
                ));
            }
        }
        if self.view != Some(View::Angled) && !self.turn.is_quarter() {
            return Err(error!(
                "A turn of {} degrees: only the angled view can have a turn that is not a multiple of 90.",
                self.turn.degrees()
            ));
        }
        Ok(())
    }
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self::new(1024, 1024, None)
    }
}

/// Draws a scene. See the [module](self) for the views and the rules.
///
/// # Errors
///
/// Returns the errors of [`RenderOptions::check`], and an error when the
/// scene has more than [`MAX_TRIANGLES`] triangles, a triangle names a surface that the scene
/// does not have, a texture is empty, or the scene covers the picture too many times to draw.
pub fn render(scene: &Scene, options: &RenderOptions) -> Result<RgbaImage, Error> {
    render_in_bands(scene, options, BAND_ROWS)
}

/// Rows of pixels that are drawn at one time: at most 16 MiB of samples.
const BAND_ROWS: u32 = 128;
/// The largest number of samples that the triangles of a picture may cover together.
const MAX_WORK: f64 = 2_147_483_648.0;
/// The largest number of map reads that these samples may take together: a sample of a [`Surface::Layered`]
/// reads each of its maps, a sample of another surface reads once.
const MAX_READS: f64 = 4_294_967_296.0;

fn check(scene: &Scene, options: &RenderOptions) -> Result<(), Error> {
    options.check()?;
    let count = scene.triangles.len();
    if count > MAX_TRIANGLES {
        return Err(error!(
            "The scene has {count} triangles; the limit is {MAX_TRIANGLES}."
        ));
    }
    let empty = |texture: &RgbaImage| texture.width() == 0 || texture.height() == 0;
    for surface in &scene.surfaces {
        let has_empty = match surface {
            Surface::Colour(_) => false,
            Surface::Texture(texture) => empty(texture),
            Surface::Layered(layered) => layered
                .layers
                .iter()
                .chain([&layered.mask])
                .flatten()
                .any(|map| matches!(&map.image, LayerImage::Texture(image) if empty(image))),
        };
        if has_empty {
            return Err(error!("A texture of the scene has no pixels."));
        }
    }
    if let Some(triangle) = scene
        .triangles
        .iter()
        .find(|t| t.surface >= scene.surfaces.len())
    {
        return Err(error!(
            "A triangle names the surface {}; the scene has {}.",
            triangle.surface,
            scene.surfaces.len()
        ));
    }
    Ok(())
}

/// The reads of a map that one sample of the surface takes, at least 1.
fn texture_reads(surface: &Surface) -> f64 {
    let Surface::Layered(layered) = surface else {
        return 1.0;
    };
    let maps = layered.layers.iter().chain([&layered.mask]).flatten();
    f64::from(u32::try_from(maps.count()).unwrap_or(u32::MAX).max(1))
}

/// The work of a picture of the scene, without drawing it: the number of reads of maps and of rows of samples.
///
/// # Errors
///
/// As [`render()`].
#[cfg(feature = "index")]
pub(crate) fn work(scene: &Scene, options: &RenderOptions) -> Result<f64, Error> {
    check(scene, options)?;
    work_of(scene, &sheet::panels(scene, options))
}

/// The work of the panels of a picture, or an error when it is above the limits.
fn work_of(scene: &Scene, panels: &[sheet::Panel]) -> Result<f64, Error> {
    let triangles = || scene.triangles.iter().filter(|t| raster::drawable(t));
    let reads: Vec<f64> = scene.surfaces.iter().map(texture_reads).collect();
    let (mut work, mut map_reads) = (0.0, 0.0);
    for panel in panels {
        for triangle in triangles() {
            let (samples, rows) = raster::cost(&panel.frame, panel.plot(), triangle);
            work += samples + rows;
            map_reads += samples * reads.get(triangle.surface).copied().unwrap_or(1.0) + rows;
            if map_reads > MAX_READS {
                return Err(error!(
                    "The layered surfaces of the scene cover the picture too many times: more than \
                     {MAX_READS} reads of their maps (the work limit). Use a smaller picture."
                ));
            }
            if work > MAX_WORK {
                return Err(error!(
                    "The triangles of the scene cover the picture too many times: more than \
                     {MAX_WORK} samples (the work limit). Use a smaller picture."
                ));
            }
        }
    }
    Ok(map_reads)
}

fn render_in_bands(
    scene: &Scene,
    options: &RenderOptions,
    band_rows: u32,
) -> Result<RgbaImage, Error> {
    check(scene, options)?;
    let panels = sheet::panels(scene, options);
    work_of(scene, &panels)?;

    let mut mipmaps = raster::Mipmaps::default();
    let paints: Vec<raster::Paint<'_>> = scene
        .surfaces
        .iter()
        .map(|surface| raster::Paint::new(surface, &mut mipmaps))
        .collect();
    let mut picture = sheet::page(options);
    for panel in &panels {
        let plot = panel.plot();
        let background = panel.background();
        let band_rows = band_rows.max(1);
        // The rows of each triangle, so that a band skips the others at once.
        let rows: Vec<(u32, u32)> = scene
            .triangles
            .iter()
            .map(|t| raster::rows(&panel.frame, plot, t))
            .collect();
        for top in (0..plot.height).step_by(usize::try_from(band_rows).unwrap_or(usize::MAX)) {
            let height = band_rows.min(plot.height - top);
            let mut band = raster::Band::new(plot, top, height, &background);
            for (triangle, &(first, end)) in scene.triangles.iter().zip(&rows) {
                if first < top + height
                    && end > top
                    && let Some(paint) = paints.get(triangle.surface)
                {
                    band.draw(&panel.frame, plot.height, triangle, paint);
                }
            }
            band.resolve(plot, &mut picture);
        }
        panel.annotate(&mut picture);
    }
    if options.view.is_none() && options.decorations {
        sheet::separators(&mut picture, options.theme);
    }
    Ok(picture)
}

/// Sets a pixel; a position outside the picture does nothing.
fn put(picture: &mut RgbaImage, x: i64, y: i64, colour: Rgba<u8>) {
    if let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y))
        && let Some(pixel) = picture.get_pixel_mut_checked(x, y)
    {
        *pixel = colour;
    }
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};

    use std::sync::Arc;

    use super::{
        LayerImage, Layered, RenderOptions, Scene, Surface, TextureMap, Triangle, Turn, UvSet,
        UvTransform, View, glyphs, render, render_in_bands,
    };

    fn scene(size: f32) -> Scene {
        let triangle = |z: f32, surface| {
            Triangle::new(
                [
                    [0.0, 0.0, z],
                    [size * 0.3, size, z * 2.0],
                    [size, size * 0.1, -z],
                ],
                [[0.3, 0.2, -1.0], [-0.5, 0.1, -1.0], [0.0, -0.4, -1.0]],
                [[0.0, 0.0], [3.0, 0.5], [0.5, 4.0]],
                surface,
            )
        };
        let texture = RgbaImage::from_fn(4, 4, |x, y| {
            Rgba([if (x + y) % 2 == 0 { 220 } else { 30 }, 90, 160, 255])
        });
        let map = |image: &RgbaImage| {
            Some(TextureMap::new(
                LayerImage::Texture(Arc::new(image.clone())),
                UvSet::First,
                UvTransform::new([3.0, 0.5, 0.0], [0.0, 2.0, 0.0], [0.0; 3], [0.2, 0.1, 0.0]),
            ))
        };
        let layers = [map(&texture), None, map(&texture), None];
        let layered = Layered::new(layers, map(&texture));
        let mut scene = Scene::new(
            vec![triangle(0.5, 0), triangle(-0.4, 1), triangle(0.1, 2)],
            vec![
                Surface::Texture(Arc::new(texture)),
                Surface::Colour([40, 180, 70, 255]),
                Surface::Layered(Box::new(layered)),
            ],
        );
        scene.ground = Some(0.0);
        scene
    }

    #[test]
    fn bands_do_not_change_a_pixel() {
        let scene = scene(2.0);
        let options = [None, Some(View::Angled), Some(View::Top)].map(|view| {
            let options = RenderOptions::new(301, 257, view);
            [
                options,
                options
                    .without_decorations()
                    .with_background([20, 40, 60, 128]),
            ]
        });
        for options in options.into_iter().flatten() {
            let whole = render_in_bands(&scene, &options, u32::MAX).expect("draws");
            for rows in [1, 7, 128] {
                let banded = render_in_bands(&scene, &options, rows).expect("draws");
                assert!(banded == whole, "{options:?}: {rows} rows");
            }
        }
    }

    /// Whether the dark pixels of the text are somewhere in the picture.
    fn prints(picture: &RgbaImage, text: &str, scale: u32) -> bool {
        let ink = Rgba([40, 44, 52, 255]);
        let width = glyphs::width(text, scale);
        let height = glyphs::HEIGHT * scale;
        let mut wanted = RgbaImage::new(width, height);
        glyphs::draw(&mut wanted, (0, 0), text, scale, ink);
        (0..=picture.height() - height).any(|top| {
            (0..=picture.width() - width).any(|left| {
                wanted
                    .enumerate_pixels()
                    .all(|(x, y, p)| (*p == ink) == (*picture.get_pixel(left + x, top + y) == ink))
            })
        })
    }

    #[test]
    fn the_grid_step_is_printed() {
        for (size, step) in [(100.0, "10m"), (4.0, "0.5m"), (0.05, "0.01m")] {
            let options = RenderOptions::new(512, 512, Some(View::Front));
            let picture = render(&scene(size), &options).expect("draws");
            assert!(prints(&picture, step, 2), "{step}");
        }
    }

    fn boxed(lo: [f32; 3], hi: [f32; 3]) -> Scene {
        let triangle = |a, b, c| Triangle::new([a, b, c], [[0.0; 3]; 3], [[0.0; 2]; 3], 0);
        Scene::new(
            vec![
                triangle(lo, [hi[0], lo[1], lo[2]], [hi[0], hi[1], hi[2]]),
                triangle(lo, [lo[0], hi[1], lo[2]], [lo[0], lo[1], hi[2]]),
            ],
            vec![Surface::Colour([200, 30, 30, 255])],
        )
    }

    #[test]
    fn a_wide_number_of_the_vertical_axis_is_complete() {
        let scene = boxed([0.0, 1000.0, 0.0], [0.05, 1000.05, 0.05]);
        for (side, view, scale) in [(512, Some(View::Front), 2), (512, None, 1)] {
            let options = RenderOptions::new(side, side, view);
            let picture = render(&scene, &options).expect("draws");
            assert!(prints(&picture, "1000.02", scale), "{options:?}");
        }
    }

    #[test]
    fn the_sizes_of_the_angled_view_are_wrapped_where_they_do_not_fit() {
        let scene = boxed([-1.0, 0.0, -2.0], [1.4, 1.5, 2.0]);
        for (side, view) in [(100, Some(View::Angled)), (200, None), (512, None)] {
            let options = RenderOptions::new(side, side, view);
            let picture = render(&scene, &options).expect("draws");
            for part in ["x 2.4m", "y 1.5m", "z 4m"] {
                assert!(prints(&picture, part, 1), "{options:?}: {part}");
            }
        }
    }

    #[test]
    fn the_numbers_of_the_horizontal_axis_are_printed_with_small_glyphs() {
        // Only the horizontal axis has values near 11.
        let scene = boxed([10.0, 0.0, 0.0], [12.0, 1.0, 1.0]);
        for (side, view) in [(128, Some(View::Front)), (200, None), (512, None)] {
            let options = RenderOptions::new(side, side, view);
            let picture = render(&scene, &options).expect("draws");
            assert!(prints(&picture, "12", 1), "{options:?}");
        }
    }

    #[test]
    fn a_turned_view_has_the_coordinates_of_the_model() {
        // x is near 11 and z is near -31, so each number belongs to one axis.
        let scene = boxed([10.0, 0.0, -32.0], [12.0, 1.0, -30.0]);
        for (view, degrees, numbers) in [
            (View::Front, 180.0, ["11", "0.4"]),
            (View::Front, 270.0, ["-31", "0.4"]),
            (View::Side, 180.0, ["-31", "0.4"]),
            (View::Top, 90.0, ["11", "-31"]),
            (View::Top, 180.0, ["11", "-31"]),
        ] {
            let turn = Turn::from_degrees(degrees).expect("finite");
            let options = RenderOptions::new(512, 512, Some(view)).with_turn(turn);
            let picture = render(&scene, &options).expect("draws");
            for number in numbers {
                assert!(prints(&picture, number, 2), "{options:?}: {number}");
            }
        }
    }

    #[test]
    fn a_turned_view_names_its_axes_and_keeps_the_sizes() {
        let scene = boxed([-1.0, 0.0, -2.0], [1.4, 1.5, 2.0]);
        let named = |view, degrees, names: &[&str]| {
            let turn = Turn::from_degrees(degrees).expect("finite");
            let options = RenderOptions::new(512, 512, Some(view)).with_turn(turn);
            let picture = render(&scene, &options).expect("draws");
            for name in names {
                assert!(prints(&picture, name, 2), "{options:?}: {name}");
            }
        };
        for degrees in [0.0, 90.0, 180.0, 270.0] {
            named(View::Top, degrees, &["+x", "+z"]);
        }
        named(View::Front, 90.0, &["+z", "+y"]);
        named(View::Side, 90.0, &["+x", "+y"]);
        for degrees in [0.0, 45.0, 90.0, 133.0, 180.0, 225.0, 270.0, 315.0] {
            let texts = ["+x", "+y", "+z", "x 2.4m", "y 1.5m", "z 4m"];
            named(View::Angled, degrees, &texts);
        }
    }

    #[test]
    fn a_tiny_model_has_the_grid_of_one_metre() {
        let scene = boxed([0.0; 3], [1e-7; 3]);
        let options = RenderOptions::new(512, 512, Some(View::Front));
        let picture = render(&scene, &options).expect("draws");
        assert!(prints(&picture, "0.1m", 2));
    }
}
