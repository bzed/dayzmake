//! Scenes from models: the triangles of the first visual LOD with their textures, and the fixed proxies.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Error};
use std::rc::Rc;

use image::RgbaImage;

use super::{MAX_TRIANGLES, Scene, Surface, Triangle};
use crate::error::printable;
use crate::measure::{
    Affine, IDENTITY, MAX_PROXIES, MAX_PROXY_DEPTH, MAX_SELECTION_WORK, Selected, ShapeProxy,
    apply, compose, hidden_hides, is_hidden, mlod_proxy_markers, mlod_selection_faces, model_key,
    path_key, proxy_path, shape_hide, visual_lod, without_number,
};
use crate::odol::{MeshLods, Odol, OdolLod, OdolMesh, ReadOptions};
use crate::p3d::{LOD, P3D};
use crate::paa::Paa;
use crate::rvmat::{Rvmat, procedural_colour};
use crate::warning::{Warning, WarningSink};

/// Most bytes of the decoded textures of a scene.
const MAX_TEXTURE_BYTES: u64 = 512 * 1024 * 1024;
/// The smallest mipmap of a texture that is at least this wide is loaded.
const MIPMAP_WIDTH: u16 = 512;
/// The colour of a surface without a texture.
const GREY: [u8; 4] = [128, 128, 128, 255];
/// The warning of a texture or material that is missing or does not read.
const MISSING_TEXTURE: &str = "render-missing-texture";
/// The warning of a proxy model that is not drawn.
const MISSING_PROXY: &str = "render-missing-proxy";
/// The warning of textures that are over the budget.
const TEXTURE_BUDGET: &str = "render-texture-budget";

/// The files that a scene needs besides the model: textures, materials and proxy models.
///
/// The path is a game path in lower case, with `\` as the separator and without a leading separator. A proxy
/// model has the extension `.p3d`. [`model_scene`] asks for each file once.
pub trait Assets {
    /// The whole file at `path`. [`None`]: there is no such file.
    ///
    /// The caller of [`model_scene`] limits the size: the scene reads the bytes that this method gives.
    ///
    /// # Errors
    /// The implementor returns an error when the file is there but cannot be read.
    fn read(&mut self, path: &str) -> Option<Result<Vec<u8>, Error>>;
}

/// The options of [`model_scene`].
///
/// [`SceneOptions::default`] draws the whole model, with its own textures and materials.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct SceneOptions {
    /// The values of the animation sources, by lower-case name, as
    /// `index::catalogue::start_values` gives them. A source that is not in the map has the value 0. [`None`]
    /// draws the whole model: no hide animation hides a part.
    ///
    /// The proxy models always have the value 0 for each source.
    pub start_values: Option<BTreeMap<String, f32>>,
    /// Selections that are not drawn, on top of the hide animations. The names are lower-case. A proxy whose
    /// selection is hidden is not drawn. The set applies to the model, not to its proxies.
    pub hidden: BTreeSet<String>,
    /// The textures of the class (`hiddenSelectionsTextures`), by the lower-case name of the selection. An
    /// empty path keeps the texture of the model. The map applies to the model, not to its proxies.
    pub textures: BTreeMap<String, String>,
    /// The materials of the class (`hiddenSelectionsMaterials`), by the lower-case name of the selection. An
    /// empty path keeps the material of the model. A material matters only for triangles without a texture.
    pub materials: BTreeMap<String, String>,
    /// The keys of the proxy models that are attachment slots, as `index::catalogue::slot_proxies` gives them:
    /// lower-case, `\`-separated, with `.p3d`. Such a proxy is not drawn, at any depth.
    pub skip_proxies: BTreeSet<String>,
    /// The game path of the model. A warning names it, and a proxy that names it again is not drawn. It can be
    /// empty.
    pub model_path: String,
    /// Most triangles of the scene; at most [`MAX_TRIANGLES`], which is the default.
    pub max_triangles: usize,
    /// Most bytes of decoded textures; the default is 512 MiB.
    pub max_texture_bytes: u64,
}

impl Default for SceneOptions {
    fn default() -> Self {
        Self {
            start_values: None,
            hidden: BTreeSet::new(),
            textures: BTreeMap::new(),
            materials: BTreeMap::new(),
            skip_proxies: BTreeSet::new(),
            model_path: String::new(),
            max_triangles: MAX_TRIANGLES,
            max_texture_bytes: MAX_TEXTURE_BYTES,
        }
    }
}

/// The scene of an ODOL or MLOD model: the triangles of its first visual LOD, in the coordinates of the
/// author, and those of its fixed proxies. The ground of the scene is at 0.
///
/// The triangles are those that [`measure`](crate::measure::measure) counts: the hide animations hide their
/// parts and the triangles that only mark a proxy are left out. See [`SceneOptions`] for what the caller can
/// change.
///
/// Each section has its colour texture. A section without one has the first texture of its material, and
/// else is grey. A procedural `color` texture is its colour; every other procedural texture is grey. A
/// texture is loaded once, at the smallest mipmap that is at least 512 px wide.
///
/// The proxies are placed to a depth of 4, and the walk looks at not more than 1000 proxies. A proxy that
/// contains itself ends there. An MLOD model stores no transform for its proxies, so they are not drawn.
///
/// # Warnings
///
/// - `render-missing-texture`: a texture or material is not found or does not read. The part is grey. One
///   warning for each file.
/// - `render-missing-proxy`: a proxy model is not drawn. One warning for each model.
/// - `render-texture-budget`: the textures are over the budget. The other textures are grey.
///
/// # Errors
///
/// Returns an error for bytes that are not a model, a model that does not read, a model without a visual LOD,
/// the errors of [`ModelShape::of_odol`](crate::measure::ModelShape::of_odol) and a scene with more than
/// [`SceneOptions::max_triangles`] triangles.
///
/// # Example
///
/// The bytes of a model and of its files give a picture. This model is an editable (MLOD) model with one
/// triangle.
///
/// ```
/// use std::io::Error;
///
/// use dayzmake_core::p3d::{Face, LOD, P3D, Point, Vertex};
/// use dayzmake_core::render::{Assets, RenderOptions, SceneOptions, model_scene, render};
/// use dayzmake_core::warning::Warnings;
///
/// /// The files of the game; this one has none.
/// struct NoFiles;
///
/// impl Assets for NoFiles {
///     fn read(&mut self, _path: &str) -> Option<Result<Vec<u8>, Error>> {
///         None
///     }
/// }
///
/// # fn main() -> std::io::Result<()> {
/// let mut lod = LOD::new(1.0);
/// lod.face_normals.push((0.0, 0.0, -1.0));
/// let mut face = Face::new();
/// for (index, coords) in [(0.0, 0.0, 0.0), (0.0, 2.0, 0.0), (1.0, 0.0, 0.0)].into_iter().enumerate() {
///     let mut point = Point::new();
///     point.coords = coords;
///     lod.points.push(point);
///     let mut vertex = Vertex::new();
///     vertex.point_index = u32::try_from(index).map_err(Error::other)?;
///     face.vertices.push(vertex);
/// }
/// face.texture = "#(argb,8,8,3)color(0.8,0.2,0.2,1,CO)".to_owned();
/// lod.faces.push(face);
/// let mut model = P3D::new(257);
/// model.lods.push(lod);
/// let mut bytes = Vec::new();
/// model.write(&mut bytes)?;
///
/// let mut warnings = Warnings::new();
/// let scene = model_scene(&bytes, &mut NoFiles, &SceneOptions::default(), &mut warnings)?;
/// let picture = render(&scene, &RenderOptions::default())?;
/// assert_eq!(picture.dimensions(), (1024, 1024));
/// assert!(warnings.warnings().is_empty());
/// # Ok(())
/// # }
/// ```
pub fn model_scene(
    model: &[u8],
    assets: &mut dyn Assets,
    options: &SceneOptions,
    warnings: &mut dyn WarningSink,
) -> Result<Scene, Error> {
    let mut builder = Builder {
        assets,
        options,
        warnings,
        scene: Scene::new(Vec::new(), Vec::new()),
        textures: BTreeMap::new(),
        colours: BTreeMap::new(),
        materials: BTreeMap::new(),
        models: BTreeMap::new(),
        texture_bytes: 0,
        over_budget: false,
        proxies_left: MAX_PROXIES,
        cut: false,
        without_transform: BTreeSet::new(),
    };
    builder.scene.ground = Some(0.0);
    let name = match options.model_path.as_str() {
        "" => "the model".to_owned(),
        path => printable(path),
    };
    let part = builder.part(model, &name, Some(options))?;
    let mut ancestors = Vec::new();
    if !options.model_path.is_empty() {
        ancestors.push(model_key(&options.model_path));
    }
    let origin = part.center;
    builder.add(&part, &IDENTITY, origin)?;
    builder.proxies(&part, &IDENTITY, origin, 1, &mut ancestors)?;
    Ok(builder.scene)
}

/// What a model gives to the scene, in its model space.
struct Part {
    /// The triangles that are drawn.
    triangles: Vec<Triangle>,
    proxies: Vec<PartProxy>,
    /// The bounding centre; zero for MLOD.
    center: [f32; 3],
    /// The name of the model, for warnings.
    name: String,
}

/// A proxy of a [`Part`].
struct PartProxy {
    /// [`model_key`] of the proxy model.
    model: String,
    /// The placing matrix; [`None`] for MLOD.
    transform: Option<Affine>,
    /// A hide animation or the caller hides it.
    hidden: bool,
}

/// The material of a triangle.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Material<'a> {
    None,
    /// A material of the LOD, by index.
    Embedded(usize),
    /// An `.rvmat` file.
    File(&'a str),
}

/// What a triangle looks like, before the files are read.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Look<'a> {
    /// The colour texture; empty for none.
    texture: &'a str,
    material: Material<'a>,
}

const NO_LOOK: Look<'static> = Look {
    texture: "",
    material: Material::None,
};

struct Builder<'a> {
    assets: &'a mut dyn Assets,
    options: &'a SceneOptions,
    warnings: &'a mut dyn WarningSink,
    scene: Scene,
    /// The surface of each texture file.
    textures: BTreeMap<String, usize>,
    /// The surface of each colour.
    colours: BTreeMap<[u8; 4], usize>,
    /// The first texture of each material file.
    materials: BTreeMap<String, String>,
    /// The proxy models; [`None`] for one that does not read.
    models: BTreeMap<String, Option<Rc<Part>>>,
    texture_bytes: u64,
    over_budget: bool,
    proxies_left: usize,
    cut: bool,
    /// The models that are named for proxies without a transform.
    without_transform: BTreeSet<String>,
}

impl Builder<'_> {
    fn warn(&mut self, name: &'static str, message: String) {
        self.warnings.warn(Warning::new(Some(name), message));
    }

    /// Adds the triangles of `part`, which `place` puts into the space of the model, moved by `origin`.
    fn add(&mut self, part: &Part, place: &Affine, origin: [f32; 3]) -> Result<(), Error> {
        let limit = self.options.max_triangles.min(MAX_TRIANGLES);
        if part.triangles.len() > limit.saturating_sub(self.scene.triangles.len()) {
            return Err(error!(
                "The scene has too many triangles; the limit is {limit}."
            ));
        }
        let linear = place.map(|[a, b, c, _]| [a, b, c, 0.0]);
        for triangle in &part.triangles {
            let mut placed = *triangle;
            for position in &mut placed.positions {
                let moved = apply(place, *position);
                *position = [0, 1, 2].map(|axis| sum(moved, origin, axis));
            }
            for normal in &mut placed.normals {
                *normal = apply(&linear, *normal);
            }
            self.scene.triangles.push(placed);
        }
        Ok(())
    }

    /// Adds the proxies of `part`, the same walk as `Catalogue::with_parts`.
    fn proxies(
        &mut self,
        part: &Part,
        place: &Affine,
        origin: [f32; 3],
        depth: usize,
        ancestors: &mut Vec<String>,
    ) -> Result<(), Error> {
        let mut no_transform = false;
        for proxy in &part.proxies {
            let Some(left) = self.proxies_left.checked_sub(1) else {
                self.cut(&part.name);
                break;
            };
            self.proxies_left = left;
            if proxy.hidden
                || self.options.skip_proxies.contains(&proxy.model)
                || ancestors.contains(&proxy.model)
            {
                continue;
            }
            if depth > MAX_PROXY_DEPTH {
                self.cut(&part.name);
                break;
            }
            let Some(transform) = proxy.transform else {
                no_transform = true;
                continue;
            };
            let Some(child) = self.model(&proxy.model, &part.name) else {
                continue;
            };
            let place = compose(place, &transform, child.center);
            self.add(&child, &place, origin)?;
            ancestors.push(proxy.model.clone());
            self.proxies(&child, &place, origin, depth + 1, ancestors)?;
            ancestors.pop();
        }
        if no_transform && self.without_transform.insert(part.name.clone()) {
            let message = format!(
                "The proxies of \"{}\" are not drawn: an MLOD model stores no transform for them.",
                part.name
            );
            self.warn(MISSING_PROXY, message);
        }
        Ok(())
    }

    fn cut(&mut self, name: &str) {
        if !self.cut {
            self.cut = true;
            let message = format!(
                "Not all proxies of \"{name}\" are drawn: the limit is a depth of {MAX_PROXY_DEPTH} and \
                 {MAX_PROXIES} proxies."
            );
            self.warn(MISSING_PROXY, message);
        }
    }

    /// The proxy model with the key `key`, read once; [`None`] with a warning if there is none.
    fn model(&mut self, key: &str, parent: &str) -> Option<Rc<Part>> {
        if let Some(part) = self.models.get(key) {
            return part.clone();
        }
        let name = printable(key);
        let part = match self.assets.read(key) {
            None => Err("it is not found".to_owned()),
            Some(Err(error)) => Err(error.to_string()),
            Some(Ok(bytes)) => self
                .part(&bytes, &name, None)
                .map(Rc::new)
                .map_err(|error| error.to_string()),
        };
        let part = match part {
            Ok(part) => Some(part),
            Err(reason) => {
                let message = format!(
                    "The proxy model \"{name}\" of \"{parent}\" is not drawn: {}",
                    printable(&reason)
                );
                self.warn(MISSING_PROXY, message);
                None
            }
        };
        self.models.insert(key.to_owned(), part.clone());
        part
    }

    /// The part of the model in `bytes`; `class` for the model of the caller, not for a proxy.
    fn part(
        &mut self,
        bytes: &[u8],
        name: &str,
        class: Option<&SceneOptions>,
    ) -> Result<Part, Error> {
        match bytes.get(..4) {
            Some(b"MLOD") => self.mlod(&P3D::read(&mut Cursor::new(bytes))?, name, class),
            Some(b"ODOL") => {
                let listing = Odol::read(&mut Cursor::new(bytes))?;
                let resolution = visual_lod(listing.lods.iter().map(|lod| lod.resolution))
                    .and_then(|index| listing.lods.get(index))
                    .map(|lod| lod.resolution)
                    .ok_or_else(no_visual_lod)?;
                let options = ReadOptions::new().meshes(MeshLods::Resolutions(vec![resolution]));
                let model = Odol::read_with(&mut Cursor::new(bytes), &options)?;
                self.odol(&model, name, class)
            }
            _ => Err(error!("not a model: it is neither ODOL nor MLOD")),
        }
    }

    fn odol(
        &mut self,
        model: &Odol,
        name: &str,
        class: Option<&SceneOptions>,
    ) -> Result<Part, Error> {
        let lod = visual_lod(model.lods.iter().map(|lod| lod.resolution))
            .and_then(|index| model.lods.get(index))
            .ok_or_else(no_visual_lod)?;
        let mesh = lod.mesh.as_ref().ok_or_else(|| {
            let reason = lod.mesh_error.as_deref().unwrap_or("it is not read");
            error!("the mesh of LOD {}: {reason}", lod.name())
        })?;

        let mut hides = crate::measure::Hides::new(model)?;
        let mut work = MAX_SELECTION_WORK;
        let mut selected = Selected::new(mesh, &mut work);
        let groups = hides.groups(&mut selected)?;
        let markers = selected.proxy_markers()?;
        let proxies = hides.proxies(&mut selected, &groups)?;

        let flags = hide_flags(model, class);
        let mut looks = section_looks(lod, mesh);
        let caller_hidden = match class {
            Some(class) => apply_class(&mut looks, mesh, &mut selected, class)?,
            None => vec![false; mesh.triangles.len()],
        };

        let mut part = Part {
            triangles: Vec::new(),
            proxies: Vec::new(),
            center: model.bounding_center,
            name: name.to_owned(),
        };
        let hidden_selections = class
            .map(|class| &class.hidden)
            .filter(|set| !set.is_empty());
        let by_caller = (hidden_selections, caller_hidden.as_slice());
        part.proxies = part_proxies(mesh, &proxies, &flags, by_caller, &mut selected)?;

        let mut surfaces: BTreeMap<Look<'_>, usize> = BTreeMap::new();
        for (index, corners) in mesh.triangles.iter().enumerate() {
            let set = groups
                .get(index)
                .and_then(|group| hides.sets.get(*group))
                .map_or(&[][..], Vec::as_slice);
            if is_hidden(set, &flags)
                || markers.get(index) == Some(&true)
                || caller_hidden.get(index) == Some(&true)
            {
                continue;
            }
            let vertices = corners.map(|corner| usize::try_from(corner).unwrap_or(usize::MAX));
            let [Some(&first), Some(&second), Some(&third)] =
                vertices.map(|vertex| mesh.positions.get(vertex))
            else {
                continue;
            };
            let look = looks.get(index).copied().unwrap_or(NO_LOOK);
            let surface = *surfaces
                .entry(look)
                .or_insert_with(|| self.surface(look, Some(lod), name));
            part.triangles.push(Triangle::new(
                [first, second, third],
                vertices.map(|v| mesh.normals.get(v).copied().unwrap_or_default()),
                vertices.map(|v| mesh.uvs.get(v).copied().unwrap_or_default()),
                surface,
            ));
        }
        Ok(part)
    }

    fn mlod(
        &mut self,
        model: &P3D,
        name: &str,
        class: Option<&SceneOptions>,
    ) -> Result<Part, Error> {
        let lod = visual_lod(model.lods.iter().map(|lod| lod.resolution))
            .and_then(|index| model.lods.get(index))
            .ok_or_else(no_visual_lod)?;
        let markers = mlod_proxy_markers(lod);
        let (looks, caller_hidden) = mlod_looks(lod, class);

        let mut part = Part {
            triangles: Vec::new(),
            proxies: lod
                .selections()
                .into_iter()
                .filter(|selection| class.is_none_or(|class| !names(&class.hidden, selection)))
                .filter_map(proxy_path)
                .map(|path| PartProxy {
                    model: model_key(without_number(path)),
                    transform: None,
                    hidden: false,
                })
                .collect(),
            center: [0.0; 3],
            name: name.to_owned(),
        };
        let mut surfaces: BTreeMap<Look<'_>, usize> = BTreeMap::new();
        for (index, face) in lod.faces.iter().enumerate() {
            if markers.get(index) == Some(&true) || caller_hidden.get(index) == Some(&true) {
                continue;
            }
            let look = looks.get(index).copied().unwrap_or(NO_LOOK);
            let surface = *surfaces
                .entry(look)
                .or_insert_with(|| self.surface(look, None, name));
            // a quad a b c d is the triangles a b c and a c d
            for split in [[0, 1, 2], [0, 2, 3]] {
                let [Some(first), Some(second), Some(third)] =
                    split.map(|at| face.vertices.get(at))
                else {
                    continue;
                };
                let corners = [first, second, third];
                let points = corners.map(|vertex| {
                    usize::try_from(vertex.point_index)
                        .ok()
                        .and_then(|point| lod.points.get(point))
                        .map(|point| <[f32; 3]>::from(point.coords))
                });
                let [Some(first), Some(second), Some(third)] = points else {
                    continue;
                };
                part.triangles.push(Triangle::new(
                    [first, second, third],
                    corners.map(|vertex| {
                        usize::try_from(vertex.normal_index)
                            .ok()
                            .and_then(|normal| lod.face_normals.get(normal))
                            .map_or([0.0; 3], |normal| <[f32; 3]>::from(*normal))
                    }),
                    corners.map(|vertex| <[f32; 2]>::from(vertex.uv)),
                    surface,
                ));
            }
        }
        Ok(part)
    }

    /// The surface of a triangle with the look `look`.
    fn surface(&mut self, look: Look<'_>, lod: Option<&OdolLod>, model: &str) -> usize {
        if !look.texture.is_empty() {
            return self.texture(look.texture, model);
        }
        let texture = match look.material {
            Material::None => String::new(),
            Material::Embedded(index) => lod
                .and_then(|lod| lod.materials.get(index))
                .and_then(|material| material.textures.first())
                .cloned()
                .unwrap_or_default(),
            Material::File(path) => self.material(path, model),
        };
        if texture.is_empty() {
            self.colour(GREY)
        } else {
            self.texture(&texture, model)
        }
    }

    /// The first texture of the material file at `path`; empty if it has none.
    fn material(&mut self, path: &str, model: &str) -> String {
        let key = path_key(path);
        if let Some(texture) = self.materials.get(&key) {
            return texture.clone();
        }
        let texture = match self.assets.read(&key) {
            None => Err("it is not found".to_owned()),
            Some(Err(error)) => Err(error.to_string()),
            Some(Ok(bytes)) => Rvmat::read(&mut Cursor::new(bytes))
                .map(|rvmat| {
                    rvmat
                        .stages
                        .into_iter()
                        .map(|stage| stage.texture)
                        .find(|texture| !texture.is_empty())
                        .unwrap_or_default()
                })
                .map_err(|error| error.to_string()),
        };
        let texture = texture.unwrap_or_else(|reason| {
            self.missing("material", &key, model, &reason);
            String::new()
        });
        self.materials.insert(key, texture.clone());
        texture
    }

    fn missing(&mut self, what: &str, path: &str, model: &str, reason: &str) {
        let message = format!(
            "The {what} \"{}\" of \"{model}\" is not used: {}",
            printable(path),
            printable(reason)
        );
        self.warn(MISSING_TEXTURE, message);
    }

    fn colour(&mut self, colour: [u8; 4]) -> usize {
        let surfaces = &mut self.scene.surfaces;
        *self.colours.entry(colour).or_insert_with(|| {
            surfaces.push(Surface::Colour(colour));
            surfaces.len() - 1
        })
    }

    fn texture(&mut self, path: &str, model: &str) -> usize {
        if path.starts_with('#') {
            return self.colour(procedural_colour(path).map_or(GREY, bytes_of));
        }
        let key = path_key(path);
        if let Some(surface) = self.textures.get(&key) {
            return *surface;
        }
        let surface = match self.load(&key) {
            Ok(Some(image)) => {
                self.scene.surfaces.push(Surface::Texture(image));
                self.scene.surfaces.len() - 1
            }
            Ok(None) => self.colour(GREY),
            Err(reason) => {
                self.missing("texture", &key, model, &reason);
                self.colour(GREY)
            }
        };
        self.textures.insert(key, surface);
        surface
    }

    /// The image of the texture `key`; [`None`] when it is over the budget.
    fn load(&mut self, key: &str) -> Result<Option<RgbaImage>, String> {
        let bytes = self
            .assets
            .read(key)
            .ok_or_else(|| "it is not found".to_owned())?
            .map_err(|error| error.to_string())?;
        let paa = Paa::read(&mut Cursor::new(bytes)).map_err(|error| error.to_string())?;
        // the mipmaps are largest first
        let (index, (width, height)) = paa
            .mipmap_sizes()
            .enumerate()
            .take_while(|(index, (width, _))| *index == 0 || *width >= MIPMAP_WIDTH)
            .last()
            .ok_or_else(|| "it has no mipmap".to_owned())?;
        if width == 0 || height == 0 {
            return Err("it has no pixels".to_owned());
        }
        // checked before the decoding, which allocates these bytes
        let size = u64::from(width) * u64::from(height) * 4;
        let budget = self.options.max_texture_bytes;
        if size > budget.saturating_sub(self.texture_bytes) {
            if !self.over_budget {
                self.over_budget = true;
                let message = format!(
                    "The textures need more than {budget} bytes; \"{}\" and the textures after it that \
                     do not fit are grey.",
                    printable(key)
                );
                self.warn(TEXTURE_BUDGET, message);
            }
            return Ok(None);
        }
        let image = paa.mipmap_image(index).map_err(|error| error.to_string())?;
        self.texture_bytes += size;
        Ok(Some(image.into_rgba8()))
    }
}

/// Whether `set` names `selection`, in any case.
fn names(set: &BTreeSet<String>, selection: &str) -> bool {
    set.iter().any(|name| name.eq_ignore_ascii_case(selection))
}

/// Which hides of `model` hide. The model of the caller has the start values of `class`; a proxy model has
/// the value 0 for each source.
fn hide_flags(model: &Odol, class: Option<&SceneOptions>) -> Vec<bool> {
    let start = match class.map(|class| &class.start_values) {
        // the whole model
        Some(None) => return Vec::new(),
        start => start.and_then(Option::as_ref),
    };
    let hides: Vec<_> = model
        .hides
        .iter()
        .map(|hide| shape_hide(model, hide))
        .collect();
    hidden_hides(&hides, &|source| {
        start
            .and_then(|start| start.get(&source.to_ascii_lowercase()))
            .copied()
            .unwrap_or(0.0)
    })
}

/// The proxies of a mesh, with whether a hide animation or the caller hides each. `by_caller` holds the
/// selections that the caller hides and the triangles that are in them.
fn part_proxies(
    mesh: &OdolMesh,
    found: &[ShapeProxy],
    flags: &[bool],
    (hidden_selections, hidden_triangles): (Option<&BTreeSet<String>>, &[bool]),
    selected: &mut Selected<'_>,
) -> Result<Vec<PartProxy>, Error> {
    // many proxies can name one selection, so each selection is looked at once
    let mut by_selection: BTreeMap<u32, bool> = BTreeMap::new();
    let mut proxies = Vec::with_capacity(mesh.proxies.len());
    for (proxy, found) in mesh.proxies.iter().zip(found) {
        let mut hidden = is_hidden(&found.hides, flags);
        if let Some(set) = hidden_selections {
            hidden |= if let Some(hidden) = by_selection.get(&proxy.selection) {
                *hidden
            } else {
                let selection = usize::try_from(proxy.selection)
                    .ok()
                    .and_then(|index| mesh.selections.get(index));
                let hidden = match selection {
                    Some(selection) => {
                        names(set, &selection.name)
                            || selected
                                .of(selection)?
                                .into_iter()
                                .any(|triangle| hidden_triangles.get(triangle) == Some(&true))
                    }
                    None => false,
                };
                by_selection.insert(proxy.selection, hidden);
                hidden
            };
        }
        proxies.push(PartProxy {
            model: model_key(&proxy.model),
            transform: Some(proxy.transform),
            hidden,
        });
    }
    Ok(proxies)
}

/// Puts the textures and materials of `class` on the triangles of their selections, and gives the triangles
/// that the caller hides.
fn apply_class<'a>(
    looks: &mut [Look<'a>],
    mesh: &OdolMesh,
    selected: &mut Selected<'_>,
    class: &'a SceneOptions,
) -> Result<Vec<bool>, Error> {
    let mut hidden_triangles = vec![false; mesh.triangles.len()];
    for selection in &mesh.selections {
        let key = selection.name.to_ascii_lowercase();
        let texture = lower_entry(&class.textures, &key);
        let material = lower_entry(&class.materials, &key);
        let hidden = names(&class.hidden, &key);
        if texture.is_none() && material.is_none() && !hidden {
            continue;
        }
        for triangle in selected.of(selection)? {
            if let Some(look) = looks.get_mut(triangle) {
                if let Some(texture) = texture {
                    look.texture = texture;
                }
                if let Some(material) = material {
                    look.material = Material::File(material);
                }
            }
            if let Some(flag) = hidden_triangles.get_mut(triangle) {
                *flag |= hidden;
            }
        }
    }
    Ok(hidden_triangles)
}

fn no_visual_lod() -> Error {
    error!("the model has no visual LOD")
}

/// The sum of the values `axis` of `a` and `b`.
fn sum(a: [f32; 3], b: [f32; 3], axis: usize) -> f32 {
    a.get(axis).copied().unwrap_or_default() + b.get(axis).copied().unwrap_or_default()
}

/// A colour of a procedural texture as bytes.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to 0..=255 first"
)]
fn bytes_of(colour: [f32; 4]) -> [u8; 4] {
    colour.map(|value| (value * 255.0 + 0.5).clamp(0.0, 255.0) as u8)
}

/// The path of `map` for the selection with the lower-case name `key`, unless it is empty. The keys of the map
/// match in any case.
fn lower_entry<'a>(map: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    map.get(key)
        .or_else(|| {
            map.iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(key))
                .map(|(_, path)| path)
        })
        .map(String::as_str)
        .filter(|path| !path.is_empty())
}

/// The texture and material of each triangle from its section.
fn section_looks<'a>(lod: &'a OdolLod, mesh: &OdolMesh) -> Vec<Look<'a>> {
    let mut looks = vec![NO_LOOK; mesh.triangles.len()];
    for section in &mesh.sections {
        let texture = section
            .texture
            .and_then(|index| lod.textures.get(usize::try_from(index).ok()?))
            .map_or("", String::as_str);
        let material = section
            .material
            .and_then(|index| usize::try_from(index).ok())
            .map_or(Material::None, Material::Embedded);
        let first = usize::try_from(section.first_triangle).unwrap_or(usize::MAX);
        let count = usize::try_from(section.triangle_count).unwrap_or(usize::MAX);
        for look in looks.iter_mut().skip(first).take(count) {
            *look = Look { texture, material };
        }
    }
    looks
}

/// The looks of the faces of an MLOD LOD, and which faces the caller hides.
fn mlod_looks<'a>(lod: &'a LOD, class: Option<&'a SceneOptions>) -> (Vec<Look<'a>>, Vec<bool>) {
    let mut looks: Vec<Look<'a>> = lod
        .faces
        .iter()
        .map(|face| Look {
            texture: &face.texture,
            material: match face.material.as_str() {
                "" => Material::None,
                path => Material::File(path),
            },
        })
        .collect();
    let mut hidden_faces = vec![false; lod.faces.len()];
    let Some(class) = class else {
        return (looks, hidden_faces);
    };
    for tagg in lod.taggs.iter().filter(|tagg| tagg.is_selection()) {
        let key = tagg.name.to_ascii_lowercase();
        let texture = lower_entry(&class.textures, &key);
        let material = lower_entry(&class.materials, &key);
        let hidden = names(&class.hidden, &key);
        if texture.is_none() && material.is_none() && !hidden {
            continue;
        }
        let Some(faces) = mlod_selection_faces(lod, tagg) else {
            continue;
        };
        for ((look, flag), in_selection) in looks.iter_mut().zip(&mut hidden_faces).zip(faces) {
            if !in_selection {
                continue;
            }
            if let Some(texture) = texture {
                look.texture = texture;
            }
            if let Some(material) = material {
                look.material = Material::File(material);
            }
            *flag |= hidden;
        }
    }
    (looks, hidden_faces)
}
