//! Tests of the scenes that are built from models.
#![cfg(feature = "render")]
#![expect(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::assert_is_empty,
    reason = "tests; a failure is the point"
)]

#[cfg(test)]
#[path = "support/odol_builder.rs"]
mod odol_builder;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Error;

use dayzmake_core::image::{DynamicImage, Rgba, RgbaImage};
use dayzmake_core::measure::{Bounds, ModelShape, measure};
use dayzmake_core::p3d::{Face, LOD, P3D, Point, Tagg, Vertex};
use dayzmake_core::paa::{Paa, PaaFormat};
use dayzmake_core::render::{
    Assets, LayerImage, Layered, MAX_TRIANGLES, RenderOptions, Scene, SceneOptions, Surface,
    TextureMap, UvSet, model_scene, render,
};
use dayzmake_core::warning::{Warning, Warnings};
use odol_builder::{
    HideAnimation, IDENTITY_UV, Knobs, MaterialSpec, Mesh, build_lods, build_lods_with,
    build_mesh_with,
};

const GREY: [u8; 4] = [128, 128, 128, 255];
const TEX_A: &str = "dz\\tex_a_co.paa";
const TEX_B: &str = "dz\\tex_b_co.paa";
const STAGE: &str = "dz\\stage_co.paa";
const CHILD: &str = "dz\\proxy\\thing.p3d";
const RED: [u8; 4] = [200, 0, 0, 255];
const GREEN: [u8; 4] = [0, 200, 0, 255];
const BLUE: [u8; 4] = [0, 0, 200, 255];

/// Files in memory; it notes each read.
#[derive(Default)]
struct Files {
    files: BTreeMap<String, Vec<u8>>,
    reads: Vec<String>,
}

impl Files {
    fn with(mut self, path: &str, bytes: Vec<u8>) -> Self {
        self.files.insert(path.to_owned(), bytes);
        self
    }

    fn textures(self) -> Self {
        self.with(TEX_A, paa(RED, 8))
            .with(TEX_B, paa(GREEN, 8))
            .with(STAGE, paa(BLUE, 8))
    }
}

impl Assets for Files {
    fn read(&mut self, path: &str) -> Option<Result<Vec<u8>, Error>> {
        self.reads.push(path.to_owned());
        self.files.get(path).map(|bytes| Ok(bytes.clone()))
    }
}

/// A square texture of one colour.
fn paa(colour: [u8; 4], side: u32) -> Vec<u8> {
    encoded(colour, side, PaaFormat::Rgba)
}

fn encoded(colour: [u8; 4], side: u32, format: PaaFormat) -> Vec<u8> {
    let image = DynamicImage::ImageRgba8(RgbaImage::from_pixel(side, side, Rgba(colour)));
    let paa = Paa::from_dynamic_image(&image, format).expect("converts");
    let mut bytes = Vec::new();
    paa.write(&mut bytes).expect("writes");
    bytes
}

/// Three triangles side by side, each a face; the face `n` begins at x = 2 n and is 1 m wide and high.
const POSITIONS: [[f32; 3]; 9] = [
    [0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [1.0, 0.0, 0.0],
    [2.0, 0.0, 0.0],
    [2.0, 1.0, 0.0],
    [3.0, 0.0, 0.0],
    [4.0, 0.0, 0.0],
    [4.0, 1.0, 0.0],
    [5.0, 0.0, 0.0],
];
const FACES: &[&[u16]] = &[&[0, 1, 2], &[3, 4, 5], &[6, 7, 8]];
/// A section for each face, in face units of 8 bytes: texture a, texture b, no texture.
const SECTIONS: &[(u32, u32, i16, i32)] = &[(0, 8, 0, 0), (8, 16, 1, 0), (16, 24, -1, 0)];

fn base() -> Mesh<'static> {
    Mesh {
        positions: &POSITIONS,
        faces: FACES,
        sections: SECTIONS,
        selections: &[("Camo", &[0, 1, 2])],
        selection_faces: &[("Camo", &[0])],
        properties: Some(&[]),
        ..Mesh::default()
    }
}

fn geometry() -> Mesh<'static> {
    Mesh {
        positions: &POSITIONS,
        faces: &[&[0, 1, 2]],
        ..Mesh::default()
    }
}

fn model(mesh: &Mesh<'_>) -> Vec<u8> {
    build_mesh_with(Knobs::default(), mesh, &geometry())
}

fn scene_with(bytes: &[u8], files: &mut Files, options: &SceneOptions) -> (Scene, Vec<Warning>) {
    let mut warnings = Warnings::new();
    let scene = model_scene(bytes, files, options, &mut warnings).expect("a scene");
    (scene, warnings.into_warnings())
}

fn scene(bytes: &[u8], files: &mut Files) -> (Scene, Vec<Warning>) {
    scene_with(bytes, files, &SceneOptions::default())
}

/// The colour of the surface of a triangle: a colour, or the first pixel of the texture.
fn colour(scene: &Scene, triangle: usize) -> [u8; 4] {
    match &scene.surfaces[scene.triangles[triangle].surface] {
        Surface::Colour(colour) => *colour,
        Surface::Texture(texture) => texture.get_pixel(0, 0).0,
        _ => panic!("another surface"),
    }
}

fn colours(scene: &Scene) -> Vec<[u8; 4]> {
    (0..scene.triangles.len())
        .map(|triangle| colour(scene, triangle))
        .collect()
}

fn bounds(scene: &Scene) -> Bounds {
    scene
        .triangles
        .iter()
        .flat_map(|triangle| triangle.positions)
        .map(|point| Bounds::new(point, point))
        .reduce(Bounds::union)
        .expect("triangles")
}

fn names(warnings: &[Warning]) -> Vec<&str> {
    warnings.iter().filter_map(|warning| warning.name).collect()
}

fn textures(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(selection, path)| ((*selection).to_owned(), (*path).to_owned()))
        .collect()
}

#[test]
fn sections_use_their_colour_texture() {
    let mut files = Files::default().textures();
    let (scene, warnings) = scene(&model(&base()), &mut files);
    assert_eq!(colours(&scene), [RED, GREEN, BLUE]);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(scene.ground, Some(0.0));
    assert_eq!(scene.triangles[1].positions[1], [2.0, 1.0, 0.0]);
}

#[test]
fn a_section_without_a_texture_uses_the_material() {
    // the third section has the embedded material of the model: its first stage
    let mut files = Files::default().textures();
    let (with_material, _) = scene(&model(&base()), &mut files);
    assert_eq!(colour(&with_material, 2), BLUE);
    // no material at all: grey
    let mesh = Mesh {
        sections: &[(0, 24, -1, -1)],
        ..base()
    };
    let (grey, warnings) = scene(&model(&mesh), &mut files);
    assert_eq!(colours(&grey), [GREY; 3]);
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn a_class_material_is_read_from_its_file() {
    let rvmat = b"class Stage1 { texture = \"/A/Other_co.paa\"; };".to_vec();
    let mut files = Files::default()
        .textures()
        .with("a\\m.rvmat", rvmat)
        .with("a\\other_co.paa", paa(GREEN, 8));
    let mesh = Mesh {
        sections: &[(0, 24, -1, 0)],
        ..base()
    };
    let mut options = SceneOptions::default();
    options.materials = textures(&[("camo", "\\A/M.rvmat")]);
    let (scene, warnings) = scene_with(&model(&mesh), &mut files, &options);
    assert_eq!(colours(&scene), [GREEN, BLUE, BLUE]);
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn a_procedural_texture_is_its_colour() {
    let mut files = Files::default().textures();
    let mut options = SceneOptions::default();
    options.textures = textures(&[("camo", "#(argb,8,8,3)color(1,0,0.5,1,CO)")]);
    let (painted, _) = scene_with(&model(&base()), &mut files, &options);
    assert_eq!(colour(&painted, 0), [255, 0, 128, 255]);
    options.textures = textures(&[("camo", "#(ai,64,64,1)fresnel(1.3,7)")]);
    let (other, warnings) = scene_with(&model(&base()), &mut files, &options);
    assert_eq!(colour(&other, 0), GREY);
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn a_class_texture_replaces_that_of_its_selection() {
    let mut files = Files::default()
        .textures()
        .with("a\\b_co.paa", paa([9, 9, 9, 255], 8));
    let mut options = SceneOptions::default();
    options.textures = textures(&[("CAMO", "A/B_co.paa")]);
    let (painted, _) = scene_with(&model(&base()), &mut files, &options);
    assert_eq!(colours(&painted), [[9, 9, 9, 255], GREEN, BLUE]);
    // an empty string keeps that of the model
    options.textures = textures(&[("camo", "")]);
    let (kept, _) = scene_with(&model(&base()), &mut files, &options);
    assert_eq!(colours(&kept), [RED, GREEN, BLUE]);
}

#[test]
fn a_hidden_selection_is_not_drawn() {
    let mut files = Files::default().textures();
    let mut options = SceneOptions::default();
    options.hidden = BTreeSet::from(["camo".to_owned()]);
    let (scene, _) = scene_with(&model(&base()), &mut files, &options);
    assert_eq!(colours(&scene), [GREEN, BLUE]);
}

#[test]
fn a_start_state_hides_parts() {
    // the bone `bone_b` owns the selection of the same name, and the source is `hide`
    let mesh = Mesh {
        selections: &[("Bone_B", &[3, 4, 5])],
        selection_faces: &[("Bone_B", &[1])],
        ..base()
    };
    let bytes = model(&mesh);
    let mut files = Files::default().textures();
    let drawn = |start: Option<&[(&str, f32)]>, files: &mut Files| {
        let mut options = SceneOptions::default();
        options.start_values = start.map(|start| {
            start
                .iter()
                .map(|(source, value)| ((*source).to_owned(), *value))
                .collect()
        });
        scene_with(&bytes, files, &options).0.triangles.len()
    };
    assert_eq!(drawn(None, &mut files), 3);
    assert_eq!(drawn(Some(&[]), &mut files), 3);
    assert_eq!(drawn(Some(&[("hide", 1.0)]), &mut files), 2);
    // a source that is not in the map is 0, which hides when the hide value is 0
    let knobs = Knobs {
        hide: Some(HideAnimation {
            hide_value: 0.0,
            ..HideAnimation::default()
        }),
        ..Knobs::default()
    };
    let bytes = build_mesh_with(knobs, &mesh, &geometry());
    let mut options = SceneOptions::default();
    assert_eq!(
        scene_with(&bytes, &mut files, &options).0.triangles.len(),
        3
    );
    options.start_values = Some(BTreeMap::new());
    assert_eq!(
        scene_with(&bytes, &mut files, &options).0.triangles.len(),
        2
    );
}

/// A matrix that turns x to z, scales nothing and moves by (10, 20, 30).
const TURNED: [f32; 12] = [
    0.0, 0.0, -1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 10.0, 20.0, 30.0,
];
const IDENTITY: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];

/// A visual LOD with a triangle of its own and a proxy triangle far away.
fn parent(matrix: [f32; 12], centre: [f32; 3], extra_proxies: usize) -> Vec<u8> {
    const POSITIONS: [[f32; 3]; 6] = [
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
        [90.0, 90.0, 90.0],
        [90.0, 91.0, 90.0],
        [91.0, 90.0, 90.0],
    ];
    let mesh = Mesh {
        positions: &POSITIONS,
        faces: &[&[0, 1, 2], &[3, 4, 5]],
        selections: &[("proxy:\\dz\\proxy\\thing.001", &[3, 4, 5])],
        selection_faces: &[("proxy:\\dz\\proxy\\thing.001", &[1])],
        proxy: Some((matrix, 0)),
        extra_proxies,
        properties: Some(&[]),
        ..Mesh::default()
    };
    let knobs = Knobs {
        centre: Some(centre),
        ..Knobs::default()
    };
    build_lods_with(knobs, &[(1.0, mesh)])
}

/// A model of one triangle with the centre `centre`.
fn child(centre: [f32; 3]) -> Vec<u8> {
    const POSITIONS: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [0.0, 2.0, 0.0], [3.0, 0.0, 0.0]];
    let mesh = Mesh {
        positions: &POSITIONS,
        faces: &[&[0, 1, 2]],
        ..Mesh::default()
    };
    let knobs = Knobs {
        centre: Some(centre),
        ..Knobs::default()
    };
    build_lods_with(knobs, &[(1.0, mesh)])
}

#[test]
fn the_centre_is_added() {
    let mut files = Files::default();
    let (scene, _) = scene(&child([1.0, 2.0, 3.0]), &mut files);
    assert_eq!(scene.triangles[0].positions[0], [1.0, 2.0, 3.0]);
    assert_eq!(scene.triangles[0].positions[2], [4.0, 2.0, 3.0]);
}

#[test]
fn a_fixed_proxy_is_drawn_at_its_transform() {
    let mut files = Files::default().with(CHILD, child([1.0, 0.0, 0.0]));
    let (scene, warnings) = scene(&parent(TURNED, [0.0, 100.0, 0.0], 0), &mut files);
    // the marker triangle of the proxy is not drawn
    assert_eq!(scene.triangles.len(), 2);
    assert!(names(&warnings).is_empty(), "{warnings:?}");
    // (v + centre of the child) turned, moved, plus the centre of the parent
    assert_eq!(scene.triangles[1].positions[0], [10.0, 120.0, 31.0]);
    assert_eq!(scene.triangles[1].positions[1], [10.0, 122.0, 31.0]);
    assert_eq!(scene.triangles[1].positions[2], [10.0, 120.0, 34.0]);
}

#[test]
fn a_model_that_many_proxies_use_is_read_once() {
    let mut files = Files::default().with(CHILD, child([0.0; 3]));
    let (scene, _) = scene(&parent(IDENTITY, [0.0; 3], 199), &mut files);
    assert_eq!(scene.triangles.len(), 201);
    assert_eq!(files.reads, [CHILD]);
}

#[test]
fn a_slot_proxy_is_skipped() {
    let mut files = Files::default().with(CHILD, child([0.0; 3]));
    let mut options = SceneOptions::default();
    options.skip_proxies = BTreeSet::from([CHILD.to_owned()]);
    let (scene, warnings) = scene_with(&parent(IDENTITY, [0.0; 3], 0), &mut files, &options);
    assert_eq!(scene.triangles.len(), 1);
    assert!(files.reads.is_empty());
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn a_hidden_proxy_is_not_drawn() {
    let mut files = Files::default().with(CHILD, child([0.0; 3]));
    let mut options = SceneOptions::default();
    options.hidden = BTreeSet::from(["proxy:\\dz\\proxy\\thing.001".to_owned()]);
    let (scene, _) = scene_with(&parent(IDENTITY, [0.0; 3], 0), &mut files, &options);
    assert_eq!(scene.triangles.len(), 1);
}

#[test]
fn a_proxy_loop_ends() {
    // the proxy model is the parent again, which names it
    let bytes = parent(IDENTITY, [0.0; 3], 0);
    let mut files = Files::default().with(CHILD, bytes.clone());
    let (scene, _) = scene(&bytes, &mut files);
    // the model and its proxy once
    assert_eq!(scene.triangles.len(), 2);
    assert_eq!(files.reads, [CHILD]);
    // with the path of the model, the loop ends at the model
    let mut options = SceneOptions::default();
    options.model_path = "DZ/Proxy/Thing".to_owned();
    let (scene, _) = scene_with(&bytes, &mut files, &options);
    assert_eq!(scene.triangles.len(), 1);
}

#[test]
fn an_mlod_proxy_model_that_is_used_twice_warns_once() {
    let child = mlod_with("proxy:\\dz\\proxy\\other.001");
    let mut files = Files::default().textures().with(CHILD, child);
    let (_, warnings) = scene(&parent(IDENTITY, [0.0; 3], 1), &mut files);
    assert_eq!(names(&warnings), ["render-missing-proxy"]);
}

#[test]
fn a_missing_proxy_warns() {
    let mut files = Files::default();
    let (missing, warnings) = scene(&parent(IDENTITY, [0.0; 3], 3), &mut files);
    assert_eq!(missing.triangles.len(), 1);
    assert_eq!(names(&warnings), ["render-missing-proxy"]);
    assert!(
        warnings[0].message.contains(CHILD),
        "{}",
        warnings[0].message
    );
    let mut files = Files::default().with(CHILD, b"ODOL\x01".to_vec());
    let (damaged, warnings) = scene(&parent(IDENTITY, [0.0; 3], 3), &mut files);
    assert_eq!(damaged.triangles.len(), 1);
    assert_eq!(names(&warnings), ["render-missing-proxy"]);
}

#[test]
fn a_missing_texture_is_grey_with_one_warning() {
    let mesh = Mesh {
        sections: &[(0, 8, 0, 0), (8, 16, 0, 0), (16, 24, 1, 0)],
        ..base()
    };
    let mut files = Files::default().with(TEX_B, b"not a texture".to_vec());
    let (scene, warnings) = scene(&model(&mesh), &mut files);
    assert_eq!(colours(&scene), [GREY; 3]);
    assert_eq!(names(&warnings), ["render-missing-texture"; 2]);
    assert!(
        warnings[0].message.contains(TEX_A),
        "{}",
        warnings[0].message
    );
    assert!(
        warnings[1].message.contains(TEX_B),
        "{}",
        warnings[1].message
    );
    assert_eq!(files.reads, [TEX_A, TEX_B]);
}

#[test]
fn a_warning_escapes_the_name_and_names_the_model() {
    let mut files = Files::default();
    let mut options = SceneOptions::default();
    options.model_path = "dz\\house.p3d".to_owned();
    options.textures = textures(&[("camo", "a\x1b_co.paa")]);
    let (_, warnings) = scene_with(&model(&base()), &mut files, &options);
    let message = &warnings[0].message;
    assert!(!message.contains('\x1b'), "{message:?}");
    assert!(message.contains("dz\\house.p3d"), "{message}");
}

#[test]
fn the_texture_budget_is_a_warning_and_grey() {
    let mut files = Files::default().textures();
    let mut options = SceneOptions::default();
    // one texture of 8 x 8 px fits, the next ones do not
    options.max_texture_bytes = 256;
    let (scene, warnings) = scene_with(&model(&base()), &mut files, &options);
    assert_eq!(colours(&scene), [RED, GREY, GREY]);
    assert_eq!(names(&warnings), ["render-texture-budget"]);
}

#[test]
fn the_smallest_mipmap_of_at_least_512_px_is_loaded() {
    let mut files = Files::default()
        .textures()
        .with(TEX_A, encoded(RED, 2048, PaaFormat::Dxt1));
    let (scene, _) = scene(&model(&base()), &mut files);
    let Surface::Texture(texture) = &scene.surfaces[scene.triangles[0].surface] else {
        panic!("no texture");
    };
    assert_eq!(texture.dimensions(), (512, 512));
}

#[test]
fn more_triangles_than_the_limit_are_an_error() {
    let mut files = Files::default().with(CHILD, child([0.0; 3]));
    let mut options = SceneOptions::default();
    options.max_triangles = 3;
    let error = model_scene(
        &parent(IDENTITY, [0.0; 3], 9),
        &mut files,
        &options,
        &mut Warnings::new(),
    )
    .expect_err("too many");
    assert!(error.to_string().contains("limit is 3"), "{error}");
    assert_eq!(SceneOptions::default().max_triangles, MAX_TRIANGLES);
}

/// The scene shows the triangles that `measure` counts.
#[test]
fn the_scene_has_the_box_of_the_measurement() {
    const POSITIONS: [[f32; 3]; 7] = [
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        [0.0, 3.0, 0.0],
        [9.0, 9.0, 9.0],
        [-1.0, 0.5, 0.0],
        [-5.0, 0.0, 0.0],
        [8.0, 0.0, 0.0],
    ];
    let mesh = Mesh {
        positions: &POSITIONS,
        faces: &[&[0, 1, 4], &[2, 2, 2], &[3, 3, 3]],
        selections: &[("Bone_B", &[2, 3]), ("Proxy:\\dz\\proxy\\thing.001", &[3])],
        proxy: Some((IDENTITY, 1)),
        properties: Some(&[]),
        ..Mesh::default()
    };
    let knobs = Knobs {
        centre: Some([1.0, 2.0, 3.0]),
        ..Knobs::default()
    };
    let bytes = build_lods_with(knobs, &[(1.0, mesh)]);
    let shape = ModelShape::read(&bytes).unwrap();
    for hide in [0.0_f32, 1.0] {
        let visual = measure(&shape, &|_| hide).visual.expect("a box");
        let centre = [1.0, 2.0, 3.0];
        let moved = |point: [f32; 3]| [0, 1, 2].map(|axis| point[axis] + centre[axis]);
        let expected = Bounds::new(moved(visual.min), moved(visual.max));
        let mut options = SceneOptions::default();
        options.start_values = Some(BTreeMap::from([("hide".to_owned(), hide)]));
        let (scene, _) = scene_with(&bytes, &mut Files::default(), &options);
        assert_eq!(bounds(&scene), expected, "hide {hide}");
    }
}

fn face(points: &[u32], texture: &str) -> Face {
    let mut face = Face::new();
    for point in points {
        let mut vertex = Vertex::new();
        vertex.point_index = *point;
        vertex.uv = (0.25, 0.5);
        face.vertices.push(vertex);
    }
    texture.clone_into(&mut face.texture);
    face
}

/// An MLOD model: a triangle and a quad with texture a and texture b, and a proxy triangle.
fn mlod() -> Vec<u8> {
    mlod_with("proxy:\\dz\\proxy\\thing.001")
}

fn mlod_with(proxy_name: &str) -> Vec<u8> {
    let mut lod = LOD::new(1.0);
    for coords in [
        (0.0, 0.0, 0.0),
        (0.0, 1.0, 0.0),
        (1.0, 1.0, 0.0),
        (1.0, 0.0, 0.0),
        (50.0, 0.0, 0.0),
    ] {
        let mut point = Point::new();
        point.coords = coords;
        lod.points.push(point);
    }
    lod.face_normals.push((0.0, 0.0, -1.0));
    lod.faces = vec![
        face(&[0, 1, 2], "dz\\tex_a_co.paa"),
        face(&[0, 1, 2, 3], "DZ\\TEX_B_CO.PAA"),
        face(&[4, 4, 4], ""),
    ];
    let mut proxy = vec![0; lod.points.len()];
    proxy.extend([0, 0, 1]);
    lod.taggs.push(Tagg::new(1, proxy_name, proxy));
    let mut camo = vec![0; lod.points.len()];
    camo.extend([1, 0, 0]);
    lod.taggs.push(Tagg::new(1, "Camo", camo));
    let mut model = P3D::new(257);
    model.lods.push(lod);
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("writes");
    bytes
}

#[test]
fn an_mlod_is_drawn() {
    let mut files = Files::default().textures().with(CHILD, child([0.0; 3]));
    let (drawn, warnings) = scene(&mlod(), &mut files);
    assert_eq!(colours(&drawn), [RED, GREEN, GREEN]);
    assert_eq!(
        drawn.triangles[2].positions,
        [[0.0; 3], [1.0, 1.0, 0.0], [1.0, 0.0, 0.0]]
    );
    assert_eq!(drawn.triangles[0].normals[0], [0.0, 0.0, -1.0]);
    assert_eq!(drawn.triangles[0].uvs[0], [0.25, 0.5]);
    // the proxy has no transform
    assert_eq!(names(&warnings), ["render-missing-proxy"]);
    assert!(!files.reads.iter().any(|path| path == CHILD));
    let mut options = SceneOptions::default();
    options.textures = textures(&[("camo", "dz\\stage_co.paa")]);
    let (painted, _) = scene_with(&mlod(), &mut files, &options);
    assert_eq!(colours(&painted), [BLUE, GREEN, GREEN]);
}

#[test]
fn a_model_without_a_visual_lod_is_an_error() {
    let bytes = build_lods(&[(1.0e13, geometry())]);
    let error = model_scene(
        &bytes,
        &mut Files::default(),
        &SceneOptions::default(),
        &mut Warnings::new(),
    )
    .expect_err("no visual LOD");
    assert!(error.to_string().contains("visual LOD"), "{error}");
}

#[test]
fn bytes_that_are_no_model_are_an_error() {
    let result = model_scene(
        b"junk",
        &mut Files::default(),
        &SceneOptions::default(),
        &mut Warnings::new(),
    );
    assert!(result.is_err());
}

#[test]
fn a_scene_from_a_model_renders() {
    let mut files = Files::default().textures();
    let (scene, _) = scene(&model(&base()), &mut files);
    let picture = render(&scene, &RenderOptions::default()).expect("draws");
    assert_eq!(picture.dimensions(), (1024, 1024));
}

// Layered materials.

const BROWN: [u8; 4] = [120, 80, 40, 255];
const MASK: &str = "dz\\mask.paa";
const LAYERS: [&str; 4] = [
    "dz\\l0_co.paa",
    "dz\\l1_co.paa",
    "dz\\l2_co.paa",
    "dz\\l3_co.paa",
];
const LAYER_COLOURS: [[u8; 4]; 4] = [RED, GREEN, BLUE, BROWN];
const MULTI_SHADER: i32 = 103;
const SUPER_SHADER: i32 = 102;

fn layer_files() -> Files {
    let mut files = Files::default().textures().with(MASK, paa(RED, 8));
    for (path, colour) in LAYERS.iter().zip(LAYER_COLOURS) {
        files = files.with(path, paa(colour, 8));
    }
    files
}

/// Stage 0 to 3 are the layers with the transform 0, stage 4 is the mask with the transform 1.
const MULTI_STAGES: [(&str, u32); 5] = [
    (LAYERS[0], 0),
    (LAYERS[1], 0),
    (LAYERS[2], 0),
    (LAYERS[3], 0),
    (MASK, 1),
];

/// `u' = 2 u + 0.25` with UV set 0, and UV set 1 as it is.
const TRANSFORMS: [(u32, [f32; 12]); 2] = [
    (
        1,
        [2.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 1.0, 0.25, 0.0, 0.0],
    ),
    (5, IDENTITY_UV),
];

fn multi<'a>(stages: &'a [(&'a str, u32)]) -> MaterialSpec<'a> {
    MaterialSpec {
        name: "dz\\multi.rvmat",
        pixel_shader: MULTI_SHADER,
        stages,
        transforms: &TRANSFORMS,
    }
}

const SECOND: [[f32; 2]; 9] = [[0.5, 0.75]; 9];

/// The base model whose third section has this material and this texture (-1: none).
fn layered_model(materials: &[MaterialSpec<'_>], texture: Option<&str>) -> Vec<u8> {
    let textures = [TEX_A, texture.unwrap_or(TEX_B)];
    let sections: [(u32, u32, i16, i32); 3] = [
        (0, 8, 0, -1),
        (8, 16, 0, -1),
        (16, 24, if texture.is_some() { 1 } else { -1 }, 0),
    ];
    model(&Mesh {
        sections: &sections,
        second_uvs: Some(&SECOND),
        materials: Some(materials),
        textures: Some(&textures),
        ..base()
    })
}

/// The layered surface of the last triangle.
fn layered(scene: &Scene) -> &Layered {
    match &scene.surfaces[scene.triangles.last().expect("triangles").surface] {
        Surface::Layered(layered) => layered,
        other => panic!("not layered: {other:?}"),
    }
}

/// The colour, UV set and transform of a map: its `aside` and `pos`.
type Seen = ([u8; 4], UvSet, [f32; 3], [f32; 3]);

fn map(map: Option<&TextureMap>) -> Option<Seen> {
    map.map(|map| {
        let colour = match &map.image {
            LayerImage::Colour(colour) => *colour,
            LayerImage::Texture(texture) => texture.get_pixel(0, 0).0,
            _ => panic!("another image"),
        };
        (colour, map.uv_set, map.transform.aside, map.transform.pos)
    })
}

fn layer_colours(layered: &Layered) -> Vec<Option<[u8; 4]>> {
    layered
        .layers
        .iter()
        .map(|layer| map(layer.as_ref()).map(|layer| layer.0))
        .collect()
}

#[test]
fn a_multi_material_gives_layers_and_a_mask() {
    let mut files = layer_files();
    let (scene, warnings) = scene(&layered_model(&[multi(&MULTI_STAGES)], None), &mut files);
    assert!(warnings.is_empty(), "{warnings:?}");
    let surface = layered(&scene);
    assert_eq!(layer_colours(surface), LAYER_COLOURS.map(Some));
    let transformed = (UvSet::First, [2.0, 0.0, 0.0], [0.25, 0.0, 0.0]);
    let layer = map(surface.layers[1].as_ref()).expect("a layer");
    assert_eq!((layer.1, layer.2, layer.3), transformed);
    let mask = map(surface.mask.as_ref()).expect("a mask");
    assert_eq!(mask, (RED, UvSet::Second, [1.0, 0.0, 0.0], [0.0, 0.0, 0.0]));
    let uvs = scene.triangles[2].second_uvs;
    assert!(
        (uvs[0][0] - 0.5).abs() < 1e-3 && (uvs[0][1] - 0.75).abs() < 1e-3,
        "{uvs:?}"
    );
}

#[test]
fn a_placeholder_texture_does_not_hide_the_layers_but_a_file_does() {
    let mut files = layer_files();
    let placeholder = "#(argb,8,8,3)color(0.2,0.2,0.2,1,CO)";
    let bytes = layered_model(&[multi(&MULTI_STAGES)], Some(placeholder));
    let (drawn, _) = scene(&bytes, &mut files);
    assert_eq!(layer_colours(layered(&drawn)), LAYER_COLOURS.map(Some));
    let bytes = layered_model(&[multi(&MULTI_STAGES)], Some(STAGE));
    let (drawn, _) = scene(&bytes, &mut files);
    assert_eq!(colour(&drawn, 2), BLUE);
}

#[test]
fn a_missing_layer_or_mask_is_left_out_with_a_warning() {
    let mut stages = MULTI_STAGES;
    stages[1].0 = "dz\\gone_co.paa";
    stages[4].0 = "dz\\gone_mask.paa";
    let mut files = layer_files();
    let (drawn, warnings) = scene(&layered_model(&[multi(&stages)], None), &mut files);
    assert_eq!(names(&warnings), ["render-missing-texture"; 2]);
    let surface = layered(&drawn);
    assert_eq!(
        layer_colours(surface),
        [Some(RED), None, Some(BLUE), Some(BROWN)]
    );
    assert!(surface.mask.is_none());
    // no layer at all: grey
    let gone = [("dz\\gone_co.paa", 0)];
    let (drawn, _) = scene(&layered_model(&[multi(&gone)], None), &mut files);
    assert_eq!(colour(&drawn, 2), GREY);
}

#[test]
fn the_layers_share_the_texture_budget() {
    let mut options = SceneOptions::default();
    // the model texture and two layers of 8 x 8 px fit
    options.max_texture_bytes = 3 * 256;
    let bytes = layered_model(&[multi(&MULTI_STAGES)], None);
    let (drawn, warnings) = scene_with(&bytes, &mut layer_files(), &options);
    assert_eq!(names(&warnings), ["render-texture-budget"]);
    assert_eq!(
        layer_colours(layered(&drawn)),
        [Some(RED), Some(GREEN), None, None]
    );
}

#[test]
fn an_embedded_material_without_stages_is_read_from_its_file() {
    let rvmat = format!(
        r#"PixelShaderID = "Multi";
class TexGen4 {{ uvSource = "tex1"; }};
class Stage0 {{ texture = "{}"; }};
class Stage1 {{ texture = "{}"; }};
class Stage4 {{ texture = "{MASK}"; texGen = "4"; }};
"#,
        LAYERS[0], LAYERS[1]
    );
    let mut files = layer_files().with("dz\\multi.rvmat", rvmat.into_bytes());
    let empty = MaterialSpec {
        stages: &[],
        pixel_shader: 0,
        ..multi(&[])
    };
    let (drawn, warnings) = scene(&layered_model(&[empty], None), &mut files);
    assert!(warnings.is_empty(), "{warnings:?}");
    let surface = layered(&drawn);
    assert_eq!(layer_colours(surface), [Some(RED), Some(GREEN), None, None]);
    assert_eq!(map(surface.mask.as_ref()).expect("a mask").1, UvSet::Second);
}

#[test]
fn a_normal_map_is_never_used_as_colour() {
    let textures = [
        ("dz\\a_nohq.paa", SUPER_SHADER),
        ("dz\\stage_co.paa", SUPER_SHADER),
        ("dz\\a_nohq.paa", 1),
        ("dz\\a_as.paa", 1),
        ("dz\\a_mc.paa", 1),
        ("dz\\a_smdi.paa", 1),
        ("dz\\a_dt.paa", 1),
        ("#(argb,8,8,3)color(0.5,0.5,1,1,NOHQ)", 1),
        ("#(ai,64,64,1)fresnel(1.3,7)", 1),
    ];
    for (texture, shader) in textures {
        let stages = [("", 0), (texture, 0)];
        let spec = MaterialSpec {
            pixel_shader: shader,
            ..multi(&stages)
        };
        let mut files = layer_files()
            .with("dz\\a_nohq.paa", paa(BLUE, 8))
            .with("dz\\a_as.paa", paa(BLUE, 8))
            .with("dz\\a_mc.paa", paa(BLUE, 8))
            .with("dz\\a_smdi.paa", paa(BLUE, 8))
            .with("dz\\a_dt.paa", paa(BLUE, 8));
        let (drawn, warnings) = scene(&layered_model(&[spec], None), &mut files);
        assert_eq!(colour(&drawn, 2), GREY, "{texture} {shader}");
        assert!(warnings.is_empty(), "{warnings:?}");
    }
    // a colour map that is not first in the list
    let stages = [("dz\\a_nohq.paa", 0), ("dz\\stage_co.paa", 0)];
    let spec = MaterialSpec {
        pixel_shader: 1,
        ..multi(&stages)
    };
    let (drawn, _) = scene(&layered_model(&[spec], None), &mut layer_files());
    assert_eq!(colour(&drawn, 2), BLUE);
}

#[test]
fn a_class_material_gives_no_normal_map_as_colour() {
    let cases = [
        "PixelShaderID = \"Super\"; class Stage1 { texture = \"dz\\stage_co.paa\"; };",
        "class Stage1 { texture = \"dz\\a_nohq.paa\"; };",
    ];
    for text in cases {
        let mut files = layer_files()
            .with("a\\m.rvmat", text.as_bytes().to_vec())
            .with("dz\\a_nohq.paa", paa(BLUE, 8));
        let mut options = SceneOptions::default();
        options.materials = textures(&[("camo", "a\\m.rvmat")]);
        let mesh = Mesh {
            sections: &[(0, 24, -1, -1)],
            ..base()
        };
        let (drawn, _) = scene_with(&model(&mesh), &mut files, &options);
        assert_eq!(colour(&drawn, 0), GREY, "{text}");
    }
}

#[test]
fn an_mlod_has_its_second_uv_set() {
    let mut lod = LOD::new(1.0);
    for coords in [(0.0, 0.0, 0.0), (0.0, 1.0, 0.0), (1.0, 1.0, 0.0)] {
        let mut point = Point::new();
        point.coords = coords;
        lod.points.push(point);
    }
    lod.face_normals.push((0.0, 0.0, -1.0));
    lod.faces = vec![face(&[0, 1, 2], "")];
    for (set, value) in [(0_u32, 0.25_f32), (1, 0.75)] {
        let mut data = set.to_le_bytes().to_vec();
        for _ in 0..3 {
            data.extend(value.to_le_bytes());
            data.extend(0.5_f32.to_le_bytes());
        }
        lod.taggs.push(Tagg::new(1, "#UVSet#", data));
    }
    let mut mlod = P3D::new(257);
    mlod.lods.push(lod);
    let mut bytes = Vec::new();
    mlod.write(&mut bytes).expect("writes");
    let (drawn, _) = scene(&bytes, &mut Files::default());
    assert_eq!(drawn.triangles[0].second_uvs, [[0.75, 0.5]; 3]);
}
