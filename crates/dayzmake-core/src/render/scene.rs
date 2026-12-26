//! Scenes from models: the triangles of the first visual LOD with their textures, and the fixed proxies.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Error};
use std::rc::Rc;
use std::sync::Arc;

use image::RgbaImage;

use super::{LayerImage, Layered, MAX_TRIANGLES, Scene, Surface, TextureMap, Triangle, UvSet};
use crate::error::printable;
use crate::measure::{
    Affine, IDENTITY, MAX_PROXIES, MAX_PROXY_DEPTH, MAX_SELECTION_WORK, Selected, ShapeProxy,
    apply, compose, hidden_of, is_hidden, mlod_proxy_markers, mlod_selection_faces, model_key,
    path_key, reversed_point, shape_hide, visual_lod, without_number,
};
use crate::odol::{MeshLods, Odol, OdolLod, OdolMaterial, OdolMesh, ReadOptions};
use crate::p3d::{LOD, P3D};
use crate::paa::Paa;
use crate::rvmat::{Rvmat, UvTransform, procedural_colour};
use crate::warning::{Warning, WarningSink};

/// Most bytes of the decoded textures of a scene.
const MAX_TEXTURE_BYTES: u64 = 512 * 1024 * 1024;
/// The smallest mipmap of a texture that is at least this wide is loaded.
const MIPMAP_WIDTH: u16 = 512;
/// The longest path of a texture or material that is looked for. No game path is as long.
const MAX_PATH_BYTES: usize = 1024;
/// The colour of a surface without a texture.
const GREY: [u8; 4] = [128, 128, 128, 255];
/// The most different files that a scene looks for, unless [`SceneOptions::max_files`] says otherwise.
const MAX_FILES: usize = 4096;
/// The warning of a texture or material that is missing or does not read.
pub(super) const MISSING_TEXTURE: &str = "render-missing-texture";
/// The warning of a proxy model that is not drawn.
pub(super) const MISSING_PROXY: &str = "render-missing-proxy";
/// The warning of textures that are over the budget.
pub(super) const TEXTURE_BUDGET: &str = "render-texture-budget";
/// The warning of files that are over the limit of their number.
pub(super) const FILE_LIMIT: &str = "render-file-limit";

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
    /// The values of the hide animations, by the keys of
    /// [`ShapeHide::controller`](crate::measure::ShapeHide::controller)
    /// ([`controller_key`](crate::measure::controller_key)). Give `CatalogueEntry::start_values` of
    /// `index::catalogue` as it is. A key that is not in the map has the value 0. [`None`] draws the whole model:
    /// no hide animation hides a part.
    ///
    /// Give [`None`] for a class whose start state hides all parts (`CatalogueEntry::all_parts_hidden`). With its
    /// start values, the scene has no triangle.
    ///
    /// The proxy models always have the value 0 for each key.
    pub start_values: Option<BTreeMap<String, f32>>,
    /// Selections that are not drawn, on top of the hide animations. The names are lower-case. A proxy whose
    /// selection is hidden is not drawn. The set applies to the model, not to its proxies.
    pub hidden: BTreeSet<String>,
    /// The textures of the class (`hiddenSelectionsTextures`), by the lower-case name of the selection. An
    /// empty path keeps the texture of the model. The map applies to the model, not to its proxies.
    pub textures: BTreeMap<String, String>,
    /// The materials of the class (`hiddenSelectionsMaterials`), by the lower-case name of the selection. An
    /// empty path keeps the material of the model. A material matters only for triangles without a texture file.
    pub materials: BTreeMap<String, String>,
    /// The keys of the proxy models that are attachment slots, as `index::catalogue::slot_proxies` gives them:
    /// lower-case, `\`-separated, with `.p3d`. Such a proxy is not drawn, at any depth, and counts into
    /// [`Scene::empty_slots`](super::Scene::empty_slots).
    pub skip_proxies: BTreeSet<String>,
    /// The keys of the proxy models that are seats, as `index::catalogue::seat_proxies` gives them. Such a proxy
    /// is not drawn and does not count, also when [`SceneOptions::skip_proxies`] has it too.
    pub skip_seats: BTreeSet<String>,
    /// The game turns the object by 180 degrees about the vertical axis through the zero of the author, as it
    /// does with a class that has `reversed` (`CatalogueEntry::reversed` of `index::catalogue`): x and z of the
    /// whole scene change their sign (see [`reversed_point`](crate::measure::reversed_point)).
    pub reversed: bool,
    /// The game path of the model. A warning names it, and a proxy that names it again is not drawn. It can be
    /// empty.
    pub model_path: String,
    /// Most triangles of the scene; at most [`MAX_TRIANGLES`], which is the default.
    pub max_triangles: usize,
    /// Most bytes of decoded textures; the default is 512 MiB. [`render`](super::render) makes smaller mipmaps of
    /// the textures of layers, which are not counted: about one third on top, and at most the same again for
    /// textures that are one texel wide.
    pub max_texture_bytes: u64,
    /// The most files that the scene asks [`Assets`] for: models of proxies, materials and textures. A file
    /// that does not load counts too. After it the scene asks for no more files.
    pub max_files: usize,
}

impl Default for SceneOptions {
    fn default() -> Self {
        Self {
            start_values: None,
            hidden: BTreeSet::new(),
            textures: BTreeMap::new(),
            materials: BTreeMap::new(),
            skip_proxies: BTreeSet::new(),
            skip_seats: BTreeSet::new(),
            reversed: false,
            model_path: String::new(),
            max_triangles: MAX_TRIANGLES,
            max_texture_bytes: MAX_TEXTURE_BYTES,
            max_files: MAX_FILES,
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
/// Each section has its colour texture. A section whose texture is a file shows that file. The other sections
/// (no texture, or a procedural colour in its place) take their look from the material:
///
/// - A `Multi` material gives [`Surface::Layered`]: stages 0 to 3 are the colours, stage 4 is the mask. Each has
///   its own UV set and transform. A layer or a mask that does not load is left out. The section keeps its own
///   procedural colour if no layer loads, or if all layers are one procedural colour and the mask is procedural
///   too: vehicle paint is like this.
/// - Any other material: a section with a procedural `color` texture has that colour. A section without a
///   texture has the first stage that is a colour map (suffix `_co` or `_ca`); a normal map or another map of
///   the lighting is never a colour. For `Super`, `NormalMap…`, and `Skin` shaders no stage is a colour.
///
/// Without a colour the section is grey. Another procedural texture is grey. The material is the embedded one
/// of the model; its `.rvmat` file is read if it has no stages, and for the materials of the class. A texture
/// is loaded once, at the smallest mipmap that is at least 512 px wide; [`render`](super::render) makes the
/// smaller mipmaps of the layers itself.
///
/// The proxies are placed to a depth of 4, and the walk looks at not more than 1000 proxies. A proxy that
/// contains itself ends there. A proxy of an MLOD model has its place from its triangle (see
/// [`Proxy`](crate::p3d::Proxy)).
///
/// # Warnings
///
/// - `render-missing-texture`: a texture or material is not found or does not read. The part is grey. One
///   warning for each file. A path of more than 1024 bytes is not looked for; one warning tells about the
///   first such path.
/// - `render-missing-proxy`: a proxy model is not drawn. One warning for each model. Also, one warning for an
///   MLOD model that has a `proxy:` selection which is off or is not a well-formed proxy.
/// - `render-file-limit`: the scene needs more files than [`SceneOptions::max_files`]. Once; the other
///   proxy models are not drawn and the other textures are grey.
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
        images: BTreeMap::new(),
        layered: BTreeMap::new(),
        models: BTreeMap::new(),
        texture_bytes: 0,
        over_budget: false,
        long_path: false,
        proxies_left: MAX_PROXIES,
        cut: false,
        without_transform: BTreeSet::new(),
        asked: BTreeSet::new(),
        over_files: false,
    };
    builder.scene.ground = Some(0.0);
    let name = match options.model_path.as_str() {
        "" => "the model".to_owned(),
        path => printable(path),
    };
    let mut part = builder.part(model, &name, Some(options))?;
    let mut ancestors = Vec::new();
    if !options.model_path.is_empty() {
        ancestors.push(model_key(&options.model_path));
    }
    let origin = part.center;
    builder.add_model(std::mem::take(&mut part.triangles), origin)?;
    builder.proxies(&part, &IDENTITY, origin, 1, &mut ancestors)?;
    let mut scene = builder.scene;
    if options.reversed {
        // a turn, so the order of the corners stays
        for triangle in &mut scene.triangles {
            triangle.positions = triangle.positions.map(reversed_point);
            triangle.normals = triangle.normals.map(reversed_point);
        }
    }
    Ok(scene)
}

/// `triangle` where `place` puts it, moved by `origin`.
fn placed(triangle: &Triangle, place: &Affine, origin: [f32; 3]) -> Triangle {
    let linear = place.map(|[a, b, c, _]| [a, b, c, 0.0]);
    let mut placed = *triangle;
    for position in &mut placed.positions {
        let moved = apply(place, *position);
        *position = [0, 1, 2].map(|axis| sum(moved, origin, axis));
    }
    for normal in &mut placed.normals {
        *normal = apply(&linear, *normal);
    }
    placed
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
    /// The placing matrix; [`None`] for a damaged proxy of an MLOD model.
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

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags, each for a warning that is raised once"
)]
struct Builder<'a> {
    assets: &'a mut dyn Assets,
    options: &'a SceneOptions,
    warnings: &'a mut dyn WarningSink,
    scene: Scene,
    /// The surface of each texture file.
    textures: BTreeMap<String, usize>,
    /// The surface of each colour.
    colours: BTreeMap<[u8; 4], usize>,
    /// Each material file; [`None`] for one that does not read.
    materials: BTreeMap<String, Option<Rc<Info>>>,
    /// The layer textures by key; [`None`] for one that is not used.
    images: BTreeMap<String, Option<Arc<RgbaImage>>>,
    layered: BTreeMap<LayerKey, Option<usize>>,
    /// The proxy models; [`None`] for one that does not read.
    models: BTreeMap<String, Option<Rc<Part>>>,
    texture_bytes: u64,
    over_budget: bool,
    long_path: bool,
    proxies_left: usize,
    cut: bool,
    /// The MLOD models that are named for damaged proxies.
    without_transform: BTreeSet<String>,
    /// The files that the scene asked for, at most [`SceneOptions::max_files`].
    asked: BTreeSet<String>,
    over_files: bool,
}

impl Builder<'_> {
    fn warn(&mut self, name: &'static str, message: String) {
        self.warnings.warn(Warning::new(Some(name), message));
    }

    /// An error when the scene has no room for `count` triangles more.
    fn room_for(&self, count: usize) -> Result<(), Error> {
        let limit = self.options.max_triangles.min(MAX_TRIANGLES);
        if count > limit.saturating_sub(self.scene.triangles.len()) {
            return Err(error!(
                "The scene has too many triangles; the limit is {limit}."
            ));
        }
        Ok(())
    }

    /// Makes the triangles of the model of the caller the first ones of the scene, moved by `origin`. They are
    /// moved in place, so the scene does not hold them twice.
    fn add_model(&mut self, mut triangles: Vec<Triangle>, origin: [f32; 3]) -> Result<(), Error> {
        self.room_for(triangles.len())?;
        for triangle in &mut triangles {
            *triangle = placed(triangle, &IDENTITY, origin);
        }
        self.scene.triangles = triangles;
        Ok(())
    }

    /// Adds the triangles of `part`, which `place` puts into the space of the model, moved by `origin`.
    fn add(&mut self, part: &Part, place: &Affine, origin: [f32; 3]) -> Result<(), Error> {
        self.room_for(part.triangles.len())?;
        let moved = part
            .triangles
            .iter()
            .map(|triangle| placed(triangle, place, origin));
        self.scene.triangles.extend(moved);
        Ok(())
    }

    /// Adds the proxies of `part`, the same walk as for `CatalogueEntry::whole` of `index::catalogue`.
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
            if proxy.hidden {
                continue;
            }
            if self.options.skip_seats.contains(&proxy.model) {
                self.scene.skipped.insert(proxy.model.clone());
                continue;
            }
            if self.options.skip_proxies.contains(&proxy.model) {
                self.scene.skipped.insert(proxy.model.clone());
                self.scene.empty_slots = self.scene.empty_slots.saturating_add(1);
                continue;
            }
            if ancestors.contains(&proxy.model) {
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
                "A proxy of \"{}\" is not drawn: its selection is off or is not a well-formed proxy triangle.",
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
        if !self.may_read(key) {
            self.models.insert(key.to_owned(), None);
            return None;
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

        // the surface of each look, made when a triangle first uses it
        let mut surfaces: Vec<Option<usize>> = vec![None; looks.table.len()];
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
            let at = looks.of.get(index).copied().unwrap_or(0);
            let surface = if let Some(surface) = surfaces.get(at).copied().flatten() {
                surface
            } else {
                let look = looks.table.get(at).copied().unwrap_or(NO_LOOK);
                let surface = self.surface(look, Some(lod), name);
                if let Some(slot) = surfaces.get_mut(at) {
                    *slot = Some(surface);
                }
                surface
            };
            let triangle = Triangle::new(
                [first, second, third],
                vertices.map(|v| mesh.normals.get(v).copied().unwrap_or_default()),
                vertices.map(|v| mesh.uvs.get(v).copied().unwrap_or_default()),
                surface,
            );
            part.triangles.push(if mesh.second_uvs.is_empty() {
                triangle
            } else {
                triangle.with_second_uvs(
                    vertices.map(|v| mesh.second_uvs.get(v).copied().unwrap_or_default()),
                )
            });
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
                .proxy_transforms()
                .into_iter()
                .map(|(selection, path, transform)| PartProxy {
                    model: model_key(without_number(path)),
                    transform,
                    hidden: class.is_some_and(|class| names(&class.hidden, selection)),
                })
                .collect(),
            center: [0.0; 3],
            name: name.to_owned(),
        };
        let second_uvs = mlod_second_uvs(lod);
        // the index of the first vertex of each face, counted over all faces
        let first_corner: Vec<usize> = lod
            .faces
            .iter()
            .scan(0_usize, |next, face| {
                let first = *next;
                *next = next.saturating_add(face.vertices.len());
                Some(first)
            })
            .collect();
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
                let triangle = Triangle::new(
                    [first, second, third],
                    corners.map(|vertex| {
                        usize::try_from(vertex.normal_index)
                            .ok()
                            .and_then(|normal| lod.face_normals.get(normal))
                            .map_or([0.0; 3], |normal| <[f32; 3]>::from(*normal))
                    }),
                    corners.map(|vertex| <[f32; 2]>::from(vertex.uv)),
                    surface,
                );
                part.triangles.push(match &second_uvs {
                    Some(uvs) => {
                        let start = first_corner.get(index).copied().unwrap_or(usize::MAX);
                        triangle.with_second_uvs(split.map(|at| {
                            start
                                .checked_add(at)
                                .and_then(|corner| uvs.get(corner))
                                .copied()
                                .unwrap_or_default()
                        }))
                    }
                    None => triangle,
                });
            }
        }
        Ok(part)
    }

    /// The surface of a triangle with the look `look`.
    ///
    /// A texture file of the section is its colour. A section without one, or with a procedural colour in its
    /// place, takes the layers of a `Multi` material, unless the colour of the section is the paint (see
    /// [`Info::layers_are_placeholders`]) or no layer loads. Else it has the procedural colour, or the colour map
    /// of its material, or it is grey.
    fn surface(&mut self, look: Look<'_>, lod: Option<&OdolLod>, model: &str) -> usize {
        if !look.texture.is_empty() && !look.texture.starts_with('#') {
            return self.texture(look.texture, model);
        }
        let material = self.material(look.material, lod, model);
        if let Some(material) = &material
            && material.shader == Shader::Multi
        {
            let painted = !look.texture.is_empty() && material.layers_are_placeholders();
            if !painted && let Some(surface) = self.layered(material, model) {
                return surface;
            }
            if look.texture.is_empty() {
                return self.colour(GREY);
            }
        }
        if !look.texture.is_empty() {
            return self.texture(look.texture, model);
        }
        match material.as_deref().and_then(Info::colour_map) {
            Some(texture) => self.texture(texture, model),
            None => self.colour(GREY),
        }
    }

    /// The material of a look: the embedded one, or the file that it names if it has no stages.
    fn material(
        &mut self,
        material: Material<'_>,
        lod: Option<&OdolLod>,
        model: &str,
    ) -> Option<Rc<Info>> {
        match material {
            Material::None => None,
            Material::Embedded(index) => {
                let embedded = lod.and_then(|lod| lod.materials.get(index))?;
                if embedded.stages.iter().all(|stage| stage.texture.is_empty())
                    && !embedded.name.is_empty()
                {
                    self.material_file(&embedded.name, model)
                } else {
                    Some(Rc::new(Info::embedded(embedded)))
                }
            }
            Material::File(path) => self.material_file(path, model),
        }
    }

    /// The material file at `path`; [`None`] with a warning if it does not read.
    fn material_file(&mut self, path: &str, model: &str) -> Option<Rc<Info>> {
        if self.too_long("material", path, model) {
            return None;
        }
        let key = path_key(path);
        if let Some(material) = self.materials.get(&key) {
            return material.clone();
        }
        if !self.may_read(&key) {
            self.materials.insert(key, None);
            return None;
        }
        let material = match self.assets.read(&key) {
            None => Err("it is not found".to_owned()),
            Some(Err(error)) => Err(error.to_string()),
            Some(Ok(bytes)) => Rvmat::read(&mut Cursor::new(bytes))
                .map(|rvmat| Rc::new(Info::file(&rvmat)))
                .map_err(|error| error.to_string()),
        };
        let material = match material {
            Ok(material) => Some(material),
            Err(reason) => {
                self.missing("material", &key, model, &reason);
                None
            }
        };
        self.materials.insert(key, material.clone());
        material
    }

    /// The layered surface of a `Multi` material: stages 0 to 3 are the colours, stage 4 is the mask. A layer
    /// or a mask that does not load is left out; [`None`] without any layer.
    fn layered(&mut self, material: &Info, model: &str) -> Option<usize> {
        let wanted: [Option<&Stage>; 5] = [0, 1, 2, 3, 4].map(|number| material.stage(number));
        let key: LayerKey = wanted.map(|stage| {
            stage.map(|stage| {
                (
                    path_key(&stage.texture),
                    stage.uv_set == UvSet::Second,
                    stage.transform.bits(),
                )
            })
        });
        if let Some(surface) = self.layered.get(&key) {
            return *surface;
        }
        let [first, second, third, fourth, mask] = wanted.map(|stage| {
            let stage = stage?;
            let image = self.layer_image(&stage.texture, model)?;
            Some(TextureMap::new(image, stage.uv_set, stage.transform))
        });
        let layers = [first, second, third, fourth];
        let surface = layers.iter().any(Option::is_some).then(|| {
            let layered = Layered::new(layers, mask);
            self.scene
                .surfaces
                .push(Surface::Layered(Box::new(layered)));
            self.scene.surfaces.len() - 1
        });
        self.layered.insert(key, surface);
        surface
    }

    /// The image of a layer; [`None`] for an unknown procedural texture, and for a texture that does not load
    /// or is over the budget.
    fn layer_image(&mut self, path: &str, model: &str) -> Option<LayerImage> {
        if self.too_long("texture", path, model) {
            return None;
        }
        if path.starts_with('#') {
            return procedural_colour(path).map(|colour| LayerImage::Colour(bytes_of(colour)));
        }
        self.image(&path_key(path), model).map(LayerImage::Texture)
    }

    /// The image of the texture `key`, loaded once; [`None`] when it does not load or is over a limit.
    fn image(&mut self, key: &str, model: &str) -> Option<Arc<RgbaImage>> {
        if let Some(image) = self.images.get(key) {
            return image.clone();
        }
        let image = match self.load(key) {
            Ok(image) => image.map(Arc::new),
            Err(reason) => {
                self.missing("texture", key, model, &reason);
                None
            }
        };
        self.images.insert(key.to_owned(), image.clone());
        image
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

    /// Whether `path` is too long to be looked for, with one warning for the first such path.
    fn too_long(&mut self, what: &str, path: &str, model: &str) -> bool {
        let too_long = path.len() > MAX_PATH_BYTES;
        if too_long && !self.long_path {
            self.long_path = true;
            let start: String = path.chars().take(80).collect();
            let reason = format!("its name is longer than {MAX_PATH_BYTES} bytes");
            self.missing(what, &start, model, &reason);
        }
        too_long
    }

    fn texture(&mut self, path: &str, model: &str) -> usize {
        if self.too_long("texture", path, model) {
            return self.colour(GREY);
        }
        if path.starts_with('#') {
            return self.colour(procedural_colour(path).map_or(GREY, bytes_of));
        }
        let key = path_key(path);
        if let Some(surface) = self.textures.get(&key) {
            return *surface;
        }
        let surface = if let Some(image) = self.image(&key, model) {
            self.scene.surfaces.push(Surface::Texture(image));
            self.scene.surfaces.len() - 1
        } else {
            self.colour(GREY)
        };
        self.textures.insert(key, surface);
        surface
    }

    /// Whether the file `key` can be asked for: it is one of the first [`SceneOptions::max_files`] files of the
    /// scene. One warning for the first file that is not.
    fn may_read(&mut self, key: &str) -> bool {
        if self.asked.contains(key) {
            return true;
        }
        if self.asked.len() < self.options.max_files {
            self.asked.insert(key.to_owned());
            return true;
        }
        if !self.over_files {
            self.over_files = true;
            let message = format!(
                "The scene needs more than {} files. It does not read \"{}\" and the files after it: their \
                 proxy models are not drawn, and their textures are grey.",
                self.options.max_files,
                printable(key)
            );
            self.warn(FILE_LIMIT, message);
        }
        false
    }

    /// The image of the texture `key`; [`None`] when it is over the budget or the file limit.
    fn load(&mut self, key: &str) -> Result<Option<RgbaImage>, String> {
        if !self.may_read(key) {
            return Ok(None);
        }
        let bytes = self
            .assets
            .read(key)
            .ok_or_else(|| "it is not found".to_owned())?
            .map_err(|error| error.to_string())?;
        let mut input = Cursor::new(bytes);
        // the headers first: only the mipmap that is used is decompressed, and only if it fits
        let sizes = Paa::mipmap_dimensions(&mut input).map_err(|error| error.to_string())?;
        // the mipmaps are largest first
        let (index, (width, height)) = sizes
            .into_iter()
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
        let image = Paa::read_one(&mut input, index)
            .and_then(|paa| paa.mipmap_image(0))
            .map_err(|error| error.to_string())?;
        self.texture_bytes += size;
        Ok(Some(image.into_rgba8()))
    }
}

/// The textures that a [`Layered`] surface uses: path, whether it uses UV set 1 and the transform.
type LayerKey = [Option<(String, bool, [u32; 12])>; 5];

/// What the scene needs to know about a pixel shader.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shader {
    /// Stages 0 to 3 are colours and stage 4 selects them.
    Multi,
    /// No stage is a colour: the colour comes from the texture of the model.
    NoColour,
    /// Another shader, or none: a stage with the name of a colour map is one.
    Other,
}

/// A stage of a material with a texture.
struct Stage {
    /// The `N` of `StageN`.
    number: usize,
    texture: String,
    uv_set: UvSet,
    transform: UvTransform,
}

/// A material, embedded in a model or read from its file.
struct Info {
    shader: Shader,
    /// The stages that have a texture.
    stages: Vec<Stage>,
}

impl Info {
    fn embedded(material: &OdolMaterial) -> Self {
        // the ids of the game files; 103 is Multi, 102 Super
        let shader = match material.pixel_shader {
            103 => Shader::Multi,
            5 | 18 | 19 | 22..=25 | 102 | 110 | 129 => Shader::NoColour,
            _ => Shader::Other,
        };
        let stages = material
            .stages
            .iter()
            .enumerate()
            // a longer name is not looked for, so it is not copied either
            .filter(|(_, stage)| !stage.texture.is_empty() && stage.texture.len() <= MAX_PATH_BYTES)
            .map(|(number, stage)| Stage {
                number,
                texture: stage.texture.clone(),
                // 5 is the UV source `tex1`
                uv_set: uv_set(stage.uv_source == 5),
                transform: finite(stage.transform),
            })
            .collect();
        Self { shader, stages }
    }

    fn file(rvmat: &Rvmat) -> Self {
        let name = rvmat.pixel_shader.to_ascii_lowercase();
        let shader = if name == "multi" {
            Shader::Multi
        } else if ["super", "normalmap", "skin"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
        {
            Shader::NoColour
        } else {
            Shader::Other
        };
        let stages = rvmat
            .stages
            .iter()
            .filter(|stage| !stage.texture.is_empty())
            .filter_map(|stage| {
                Some(Stage {
                    number: stage.name.get("Stage".len()..)?.parse().ok()?,
                    texture: stage.texture.clone(),
                    uv_set: uv_set(stage.uv_source.eq_ignore_ascii_case("tex1")),
                    transform: finite(stage.transform),
                })
            })
            .collect();
        Self { shader, stages }
    }

    fn stage(&self, number: usize) -> Option<&Stage> {
        self.stages.iter().find(|stage| stage.number == number)
    }

    /// Whether the layers of this `Multi` material only hold the place of the colour of the section: all layers
    /// are the same procedural colour and the mask is procedural too. Vehicle paint of the game is like this.
    fn layers_are_placeholders(&self) -> bool {
        if !self
            .stage(4)
            .is_some_and(|mask| mask.texture.starts_with('#'))
        {
            return false;
        }
        let colour = |stage: &Stage| procedural_colour(&stage.texture).map(bytes_of);
        let mut layers = (0..4).filter_map(|number| self.stage(number));
        let Some(first) = layers.next().and_then(colour) else {
            return false;
        };
        layers.all(|layer| colour(layer) == Some(first))
    }

    /// The first stage that is a colour map by the meaning of the stage for the shader and by its name. A
    /// normal map or another map of the lighting is never a colour.
    fn colour_map(&self) -> Option<&str> {
        if self.shader == Shader::NoColour {
            return None;
        }
        self.stages
            .iter()
            .map(|stage| stage.texture.as_str())
            .find(|texture| is_colour_map(texture))
    }
}

/// Whether the name of a texture says that it is a colour: the suffix `_co` or `_ca`, or the tag `CO` or
/// `CA` of a procedural texture.
fn is_colour_map(texture: &str) -> bool {
    let name = texture.trim().to_ascii_lowercase();
    if name.starts_with('#') {
        [",co)", ",ca)"].iter().any(|tag| name.ends_with(tag))
    } else {
        ["_co.paa", "_ca.paa"].iter().any(|end| name.ends_with(end))
    }
}

fn uv_set(second: bool) -> UvSet {
    if second { UvSet::Second } else { UvSet::First }
}

/// The transform, or the identity if one of its values is not finite.
fn finite(transform: UvTransform) -> UvTransform {
    if transform
        .bits()
        .iter()
        .all(|bits| f32::from_bits(*bits).is_finite())
    {
        transform
    } else {
        UvTransform::IDENTITY
    }
}

/// The UV coordinates of the `#UVSet#` tagg of set 1: one for each vertex of each face, in the order of the
/// faces. [`None`] if the LOD has no such set; a set that is too short gives fewer values.
fn mlod_second_uvs(lod: &LOD) -> Option<Vec<[f32; 2]>> {
    let data = lod
        .taggs
        .iter()
        .filter(|tagg| tagg.name == "#UVSet#")
        .find_map(|tagg| {
            tagg.data
                .split_first_chunk::<4>()
                .filter(|(set, _)| u32::from_le_bytes(**set) == 1)
                .map(|(_, data)| data)
        })?;
    let values = data.as_chunks::<8>().0;
    Some(
        values
            .iter()
            .map(|[a, b, c, d, e, f, g, h]| {
                [
                    f32::from_le_bytes([*a, *b, *c, *d]),
                    f32::from_le_bytes([*e, *f, *g, *h]),
                ]
            })
            .collect(),
    )
}

/// Whether `set` names `selection`, in any case.
fn names(set: &BTreeSet<String>, selection: &str) -> bool {
    set.iter().any(|name| name.eq_ignore_ascii_case(selection))
}

/// Which hides of `model` hide. The model of the caller has the start values of `class`; a proxy model has
/// the value 0 for each key.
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
    hidden_of(&hides, &|key| {
        start
            .and_then(|start| start.get(key))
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
    looks: &mut Looks<'a>,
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
        // the look of the class for each look that the selection covers
        let mut replaced: BTreeMap<usize, usize> = BTreeMap::new();
        for triangle in selected.of(selection)? {
            if (texture.is_some() || material.is_some())
                && let Some(at) = looks.of.get_mut(triangle)
            {
                let table = &mut looks.table;
                *at = *replaced.entry(*at).or_insert_with(|| {
                    let mut look = table.get(*at).copied().unwrap_or(NO_LOOK);
                    if let Some(texture) = texture {
                        look.texture = texture;
                    }
                    if let Some(material) = material {
                        look.material = Material::File(material);
                    }
                    table.push(look);
                    table.len() - 1
                });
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

/// The looks of an ODOL LOD: each look once, and for each triangle the index of its look.
struct Looks<'a> {
    table: Vec<Look<'a>>,
    of: Vec<usize>,
}

/// The texture and material of each triangle from its section; of two sections over one triangle, the later
/// one counts.
///
/// Sections can overlap, so the sections are walked from the last one and each triangle is written once: the
/// cost is that of the sections plus that of the triangles.
fn section_looks<'a>(lod: &'a OdolLod, mesh: &OdolMesh) -> Looks<'a> {
    let count = mesh.triangles.len();
    let mut looks = Looks {
        table: vec![NO_LOOK],
        of: vec![0; count],
    };
    // sections with the same texture and material share a look, which is found without a look at the names
    let mut known: BTreeMap<(Option<u32>, Option<u32>), usize> = BTreeMap::new();
    // `free[n]` leads to the first triangle from `n` on that has no section yet
    let mut free: Vec<usize> = (0..=count).collect();
    for section in mesh.sections.iter().rev() {
        let first = usize::try_from(section.first_triangle).unwrap_or(usize::MAX);
        let end =
            first.saturating_add(usize::try_from(section.triangle_count).unwrap_or(usize::MAX));
        let end = end.min(count);
        let mut triangle = next_free(&mut free, first);
        if triangle >= end {
            continue;
        }
        let table = &mut looks.table;
        let look = *known
            .entry((section.texture, section.material))
            .or_insert_with(|| {
                let texture = section
                    .texture
                    .and_then(|index| lod.textures.get(usize::try_from(index).ok()?))
                    .map_or("", String::as_str);
                let material = section
                    .material
                    .and_then(|index| usize::try_from(index).ok())
                    .map_or(Material::None, Material::Embedded);
                table.push(Look { texture, material });
                table.len() - 1
            });
        while triangle < end {
            if let Some(slot) = looks.of.get_mut(triangle) {
                *slot = look;
            }
            if let Some(slot) = free.get_mut(triangle) {
                *slot = triangle + 1;
            }
            triangle = next_free(&mut free, triangle + 1);
        }
    }
    looks
}

/// The first free triangle from `from` on; the last index of `free` if there is none. It shortens the way for
/// the next search.
fn next_free(free: &mut [usize], from: usize) -> usize {
    let mut at = from.min(free.len().saturating_sub(1));
    while let Some(&next) = free.get(at)
        && next != at
    {
        let after = free.get(next).copied().unwrap_or(next);
        if let Some(slot) = free.get_mut(at) {
            *slot = after;
        }
        at = after;
    }
    at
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
