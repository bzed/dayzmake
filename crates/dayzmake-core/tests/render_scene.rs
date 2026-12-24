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
    // an animation with the source `user` has a value of its own, under the key of `controller_key`
    let knobs = Knobs {
        named_hides: Some(&[("Wall", "user", 1)]),
        ..Knobs::default()
    };
    let bytes = build_mesh_with(knobs, &mesh, &geometry());
    let drawn = |key: &str, files: &mut Files| {
        let mut options = SceneOptions::default();
        options.start_values = Some(BTreeMap::from([(key.to_owned(), 1.0)]));
        scene_with(&bytes, files, &options).0.triangles.len()
    };
    assert_eq!(drawn("user", &mut files), 3);
    assert_eq!(drawn("user/wall", &mut files), 2);
}

/// A proxy that turns x to z, scales nothing and moves by (10, 20, 30), as the file stores it: the axes x, y
/// and z, then the position.
const TURNED: [f32; 12] = [
    0.0, 0.0, 1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 10.0, 20.0, 30.0,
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
    assert_eq!(scene.empty_slots, 1);
    // each place of a slot counts, but not one that the start state hides
    let (scene, _) = scene_with(&parent(IDENTITY, [0.0; 3], 2), &mut files, &options);
    assert_eq!(scene.empty_slots, 3);
    options.hidden = BTreeSet::from(["proxy:\\dz\\proxy\\thing.001".to_owned()]);
    let (scene, _) = scene_with(&parent(IDENTITY, [0.0; 3], 0), &mut files, &options);
    assert_eq!(scene.empty_slots, 0);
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
    // the triangle of the proxy has no area, so it gives no place
    assert_eq!(names(&warnings), ["render-missing-proxy"]);
    assert!(!files.reads.iter().any(|path| path == CHILD));
    let mut options = SceneOptions::default();
    options.textures = textures(&[("camo", "dz\\stage_co.paa")]);
    let (painted, _) = scene_with(&mlod(), &mut files, &options);
    assert_eq!(colours(&painted), [BLUE, GREEN, GREEN]);
}

/// The MLOD and the ODOL that `binarize.exe` made from it (`tests/fixtures/bi/README.md`) give one picture: their
/// three turned proxies are at the same places (#183).
#[test]
fn the_proxies_of_an_mlod_are_drawn_where_the_binarized_model_has_them() {
    let drawn = |bytes: &[u8]| {
        let mut files = Files::default();
        for name in ["a", "b", "c"] {
            files = files.with(&format!("t22\\{name}.p3d"), child([0.0; 3]));
        }
        let (scene, warnings) = scene(bytes, &mut files);
        assert!(
            !names(&warnings).contains(&"render-missing-proxy"),
            "{warnings:?}"
        );
        let mut corners: Vec<[i32; 3]> = scene
            .triangles
            .iter()
            .flat_map(|triangle| triangle.positions)
            // in steps of 1 cm, with an odd offset so that rounding does not split equal values
            .map(|position| position.map(centimetres))
            .collect();
        corners.sort_unstable();
        // binarize.exe can cut a quad along the other diagonal, so a corner is in more or fewer triangles
        corners.dedup();
        corners
    };
    let mlod = drawn(include_bytes!(
        "../../../tests/fixtures/bi/binarize/proxy/t22/model.p3d"
    ));
    let odol = drawn(include_bytes!(
        "../../../tests/fixtures/bi/binarize/proxy/model.expected.p3d"
    ));
    assert_eq!(mlod, odol);
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the models are some metres large"
)]
fn centimetres(metres: f32) -> i32 {
    (metres * 100.0 + 0.137).round() as i32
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

#[test]
fn the_later_of_two_overlapping_sections_wins() {
    let mesh = Mesh {
        sections: &[(0, 24, 0, -1), (8, 16, 1, -1)],
        ..base()
    };
    let (drawn, _) = scene(&model(&mesh), &mut Files::default().textures());
    assert_eq!(colours(&drawn), [RED, GREEN, RED]);
}

/// Sections that all cover all faces cost one walk over the triangles, not one for each section.
#[test]
fn many_overlapping_sections_end_soon() {
    let face: &[u16] = &[0, 1, 2];
    let faces = vec![face; 1_000_000];
    let sections = vec![(0, 8_000_000, -1, -1); 65_000];
    let mesh = Mesh {
        faces: &faces,
        sections: &sections,
        ..base()
    };
    let (drawn, _) = scene(&model(&mesh), &mut Files::default());
    assert_eq!(drawn.triangles.len(), 1_000_000);
}

/// A long texture name is not compared or copied for each triangle.
#[test]
fn a_long_texture_name_ends_soon() {
    let face: &[u16] = &[0, 1, 2];
    let faces = vec![face; 200_000];
    let long = format!("dz\\{}_co.paa", "x".repeat(60_000));
    let mesh = Mesh {
        faces: &faces,
        sections: &[(0, 1_600_000, 0, -1)],
        textures: Some(&[&long]),
        ..base()
    };
    let mut files = Files::default();
    let (drawn, warnings) = scene(&model(&mesh), &mut files);
    assert_eq!(colour(&drawn, 0), GREY);
    assert_eq!(names(&warnings), ["render-missing-texture"]);
    assert!(warnings[0].message.len() < 1000);
    assert!(files.reads.is_empty());
}

// Proxies of proxies.

/// A model of one triangle of its own and `copies + 1` proxies of `next`, each moved by 10 m in x.
fn link(next: Option<&str>, copies: usize) -> Vec<u8> {
    const POSITIONS: [[f32; 3]; 6] = [
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
        [90.0, 90.0, 90.0],
        [90.0, 91.0, 90.0],
        [91.0, 90.0, 90.0],
    ];
    let mut matrix = IDENTITY;
    matrix[9] = 10.0;
    let mesh = Mesh {
        positions: &POSITIONS,
        faces: if next.is_some() {
            &[&[0, 1, 2], &[3, 4, 5]]
        } else {
            &[&[0, 1, 2]]
        },
        selections: &[("proxy:x.001", &[3, 4, 5])],
        selection_faces: &[("proxy:x.001", &[1])],
        proxy: next.map(|_| (matrix, 0)),
        proxy_model: next,
        extra_proxies: copies,
        properties: Some(&[]),
        ..Mesh::default()
    };
    build_lods_with(Knobs::default(), &[(1.0, mesh)])
}

#[test]
fn proxies_are_followed_to_a_depth_of_four() {
    for (length, warned) in [(4, false), (5, true)] {
        let path = |at: usize| format!("dz\\proxy\\p{at}.p3d");
        let mut files = Files::default();
        for at in 1..=length {
            let next = path(at + 1);
            let next = (at < length).then_some(next.as_str());
            files = files.with(&path(at), link(next, 0));
        }
        let (drawn, warnings) = scene(&link(Some(&path(1)), 0), &mut files);
        assert_eq!(drawn.triangles.len(), 5, "{length}");
        let expected: &[&str] = if warned {
            &["render-missing-proxy"]
        } else {
            &[]
        };
        assert_eq!(names(&warnings), expected, "{length}");
    }
}

#[test]
fn one_thousand_proxies_are_drawn() {
    for (copies, warned) in [(999, 0), (1000, 1)] {
        let mut files = Files::default().with(CHILD, child([0.0; 3]));
        let (drawn, warnings) = scene(&link(Some(CHILD), copies), &mut files);
        assert_eq!(drawn.triangles.len(), 1001, "{copies}");
        assert_eq!(warnings.len(), warned, "{copies}: {warnings:?}");
    }
}

#[test]
fn the_class_of_the_model_does_not_change_its_proxies() {
    // the child: a textured triangle in the selection `camo`, and one that the source `hide` hides
    let mesh = Mesh {
        positions: &POSITIONS,
        faces: FACES,
        sections: &[(0, 24, 0, -1)],
        selections: &[("camo", &[0, 1, 2]), ("Bone_B", &[3, 4, 5])],
        selection_faces: &[("camo", &[0]), ("Bone_B", &[1])],
        properties: Some(&[]),
        ..Mesh::default()
    };
    let child = model(&mesh);
    let mut files = Files::default().textures().with(CHILD, child);
    let mut options = SceneOptions::default();
    options.textures = textures(&[("camo", STAGE)]);
    options.hidden = BTreeSet::from(["camo".to_owned()]);
    options.start_values = Some(BTreeMap::from([("hide".to_owned(), 1.0)]));
    let (drawn, _) = scene_with(&parent(IDENTITY, [0.0; 3], 0), &mut files, &options);
    assert_eq!(drawn.triangles.len(), 4);
    assert_eq!(colours(&drawn)[1..], [RED, RED, RED]);
}

#[test]
fn a_hide_animation_hides_a_proxy() {
    const POSITIONS: [[f32; 3]; 6] = [
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
        [90.0, 90.0, 90.0],
        [90.0, 91.0, 90.0],
        [91.0, 90.0, 90.0],
    ];
    let proxy = "proxy:\\dz\\proxy\\thing.001";
    let mesh = Mesh {
        positions: &POSITIONS,
        faces: &[&[0, 1, 2], &[3, 4, 5]],
        selections: &[(proxy, &[3, 4, 5]), ("Bone_B", &[3, 4, 5])],
        selection_faces: &[(proxy, &[1]), ("Bone_B", &[1])],
        proxy: Some((IDENTITY, 0)),
        properties: Some(&[]),
        ..Mesh::default()
    };
    let bytes = build_lods_with(Knobs::default(), &[(1.0, mesh)]);
    for (value, triangles) in [(0.0, 2), (1.0, 1)] {
        let mut files = Files::default().with(CHILD, child([0.0; 3]));
        let mut options = SceneOptions::default();
        options.start_values = Some(BTreeMap::from([("hide".to_owned(), value)]));
        let (drawn, _) = scene_with(&bytes, &mut files, &options);
        assert_eq!(drawn.triangles.len(), triangles, "{value}");
    }
}

#[test]
fn the_normals_and_uvs_of_a_model_are_kept_and_a_proxy_turns_its_normals() {
    let mesh = Mesh {
        positions: &POSITIONS[..3],
        normals: &[[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        uvs: &[[0.0, 0.0], [0.25, 1.0], [1.0, 0.5]],
        faces: &[&[0, 1, 2]],
        ..Mesh::default()
    };
    let bytes = build_lods(&[(1.0, mesh)]);
    let close = |got: &[f32], want: &[f32]| {
        got.iter()
            .zip(want)
            .all(|(got, want)| (got - want).abs() < 1e-3)
    };
    let (drawn, _) = scene(&bytes, &mut Files::default());
    let own = drawn.triangles[0];
    assert!(
        close(own.normals.as_flattened(), mesh.normals.as_flattened()),
        "{own:?}"
    );
    assert!(
        close(own.uvs.as_flattened(), mesh.uvs.as_flattened()),
        "{own:?}"
    );
    let mut files = Files::default().with(CHILD, bytes);
    let (drawn, _) = scene(&parent(TURNED, [0.0; 3], 0), &mut files);
    // x turns to z and z to -x; the move of the proxy does not move a normal
    let turned = [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]];
    let placed = drawn.triangles[1];
    assert!(
        close(placed.normals.as_flattened(), turned.as_flattened()),
        "{placed:?}"
    );
}

#[test]
fn a_class_material_of_an_mlod_selection_is_used() {
    let mut lod = LOD::new(1.0);
    for coords in [(0.0, 0.0, 0.0), (0.0, 1.0, 0.0), (1.0, 1.0, 0.0)] {
        let mut point = Point::new();
        point.coords = coords;
        lod.points.push(point);
    }
    lod.face_normals.push((0.0, 0.0, -1.0));
    lod.faces = vec![face(&[0, 1, 2], "")];
    let mut camo = vec![1; lod.points.len()];
    camo.push(1);
    lod.taggs.push(Tagg::new(1, "Camo", camo));
    let mut mlod = P3D::new(257);
    mlod.lods.push(lod);
    let mut bytes = Vec::new();
    mlod.write(&mut bytes).expect("writes");
    let mut files = Files::default().textures().with(
        "a\\m.rvmat",
        b"class Stage1 { texture = \"dz\\stage_co.paa\"; };".to_vec(),
    );
    let mut options = SceneOptions::default();
    options.materials = textures(&[("camo", "a\\m.rvmat")]);
    let (drawn, _) = scene_with(&bytes, &mut files, &options);
    assert_eq!(colours(&drawn), [BLUE]);
}

#[test]
fn one_file_with_two_spellings_warns_once() {
    let child = model(&Mesh {
        sections: &[(0, 24, 0, -1)],
        textures: Some(&["/dz/GONE_co.paa"]),
        ..base()
    });
    let textures = ["DZ\\Gone_co.paa"];
    let mesh = Mesh {
        positions: &POSITIONS,
        faces: &[&[0, 1, 2], &[3, 4, 5]],
        sections: &[(0, 8, 0, -1)],
        selections: &[("proxy:x.001", &[3, 4, 5])],
        selection_faces: &[("proxy:x.001", &[1])],
        proxy: Some((IDENTITY, 0)),
        textures: Some(&textures),
        properties: Some(&[]),
        ..Mesh::default()
    };
    let mut files = Files::default().with(CHILD, child);
    let (drawn, warnings) = scene(&model(&mesh), &mut files);
    assert_eq!(colours(&drawn), [GREY; 4]);
    assert_eq!(names(&warnings), ["render-missing-texture"]);
}

/// A DXT1 texture of 1024 px whose largest mipmap does not decompress; the mipmap of 512 px is good if
/// `good`, else damaged too.
fn damaged_paa(good: bool) -> Vec<u8> {
    let mut bytes = 0xff01_u16.to_le_bytes().to_vec();
    bytes.extend(0_u16.to_le_bytes()); // no palette
    let mut mipmap = |width: u16, data: &[u8]| {
        bytes.extend(width.to_le_bytes());
        bytes.extend((width & 0x7FFF).to_le_bytes());
        bytes.extend(&u32::try_from(data.len()).expect("small").to_le_bytes()[..3]);
        bytes.extend(data);
    };
    mipmap(1024 | 0x8000, &[1, 2, 3]);
    if good {
        mipmap(512, &vec![0; 512 * 512 / 2]);
    } else {
        mipmap(512 | 0x8000, &[1, 2, 3]);
    }
    bytes.extend(0_u16.to_le_bytes());
    bytes
}

#[test]
fn only_the_mipmap_that_is_used_is_decompressed() {
    let mut files = Files::default().textures().with(TEX_A, damaged_paa(true));
    let (drawn, warnings) = scene(&model(&base()), &mut files);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(colour(&drawn, 0), [0, 0, 0, 255]);
    // over the budget nothing of the texture is decompressed
    let mut files = Files::default().textures().with(TEX_A, damaged_paa(false));
    let mut options = SceneOptions::default();
    options.max_texture_bytes = 0;
    let (_, warnings) = scene_with(&model(&base()), &mut files, &options);
    assert_eq!(names(&warnings), ["render-texture-budget"]);
}

/// The paint of a vehicle of the game (`Truck_01`): the section has the colour, the four layers are one grey
/// placeholder and the mask is a constant.
const TRUCK_PAINT: &str = "#(argb,8,8,3)color(0.192,0.439,0.643,1.0,co)";
const TRUCK_LAYER: &str = "#(argb,8,8,3)color(0.25,0.25,0.25,1.0,co)";
const TRUCK_MASK: &str = "#(argb,8,8,3)color(0,0.75,0,1,mask)";

fn stages_of<'a>(layers: [&'a str; 4], mask: &'a str) -> [(&'a str, u32); 5] {
    let [a, b, c, d] = layers;
    [(a, 0), (b, 0), (c, 0), (d, 0), (mask, 1)]
}

fn third_colour(stages: &[(&str, u32)], texture: Option<&str>) -> Option<[u8; 4]> {
    let bytes = layered_model(&[multi(stages)], texture);
    let (drawn, _) = scene(&bytes, &mut layer_files());
    match &drawn.surfaces[drawn.triangles[2].surface] {
        Surface::Colour(colour) => Some(*colour),
        _ => None,
    }
}

#[test]
fn layers_of_one_placeholder_leave_the_colour_to_the_section() {
    let paint = Some([49, 112, 164, 255]);
    let truck = stages_of([TRUCK_LAYER; 4], TRUCK_MASK);
    assert_eq!(third_colour(&truck, Some(TRUCK_PAINT)), paint);
    // Sedan_02: the layers differ and are the paint, the section is the placeholder
    let sedan = stages_of(
        [
            "#(argb,8,8,3)color(0.0,0.0,0.0,1.0,co)",
            TRUCK_LAYER,
            "#(argb,8,8,3)color(0.3590,0.0065,0.0186,1.0,co)",
            "#(argb,8,8,3)color(0.3590,0.0065,0.0186,1.0,co)",
        ],
        MASK,
    );
    assert_eq!(third_colour(&sedan, Some(TRUCK_LAYER)), None);
    // one colour in all layers, but a mask file: the layers count
    let masked = stages_of([TRUCK_LAYER; 4], MASK);
    assert_eq!(third_colour(&masked, Some(TRUCK_PAINT)), None);
    // one layer that differs
    let mut other = truck;
    other[3].0 = TRUCK_PAINT;
    assert_eq!(third_colour(&other, Some(TRUCK_PAINT)), None);
}

#[test]
fn the_colour_of_the_section_shows_when_no_layer_loads() {
    let gone = stages_of(["dz\\gone_co.paa"; 4], TRUCK_MASK);
    assert_eq!(
        third_colour(&gone, Some(TRUCK_PAINT)),
        Some([49, 112, 164, 255])
    );
    assert_eq!(third_colour(&gone, None), Some(GREY));
}

#[test]
fn a_colour_map_is_no_colour_for_a_shader_of_lighting() {
    for shader in [5, 18, 19, 22, 23, 24, 25, 102, 110, 129] {
        let stages = [("", 0), (STAGE, 0)];
        let spec = MaterialSpec {
            pixel_shader: shader,
            ..multi(&stages)
        };
        let (drawn, _) = scene(&layered_model(&[spec], None), &mut layer_files());
        assert_eq!(colour(&drawn, 2), GREY, "shader {shader}");
    }
}

#[test]
fn each_face_of_an_mlod_has_its_own_second_uvs() {
    let mut lod = LOD::new(1.0);
    for coords in [
        (0.0, 0.0, 0.0),
        (0.0, 1.0, 0.0),
        (1.0, 1.0, 0.0),
        (1.0, 0.0, 0.0),
    ] {
        let mut point = Point::new();
        point.coords = coords;
        lod.points.push(point);
    }
    lod.face_normals.push((0.0, 0.0, -1.0));
    // a quad before a triangle: the second face starts at the corner 4
    lod.faces = vec![face(&[0, 1, 2, 3], ""), face(&[0, 1, 2], "")];
    let mut data = 1_u32.to_le_bytes().to_vec();
    for corner in 0_u8..7 {
        data.extend(f32::from(corner).to_le_bytes());
        data.extend((10.0 + f32::from(corner)).to_le_bytes());
    }
    lod.taggs.push(Tagg::new(1, "#UVSet#", data));
    let mut mlod = P3D::new(257);
    mlod.lods.push(lod);
    let mut bytes = Vec::new();
    mlod.write(&mut bytes).expect("writes");
    let (drawn, _) = scene(&bytes, &mut Files::default());
    let of = |corner: u8| [f32::from(corner), 10.0 + f32::from(corner)];
    let second: Vec<_> = drawn
        .triangles
        .iter()
        .map(|triangle| triangle.second_uvs)
        .collect();
    assert_eq!(
        second,
        [
            [of(0), of(1), of(2)],
            [of(0), of(2), of(3)],
            [of(4), of(5), of(6)]
        ]
    );
}

/// A seat is empty like a slot, but it is not one of the empty slots.
#[test]
fn a_seat_is_skipped_and_not_counted() {
    let mut files = Files::default().with(CHILD, child([0.0; 3]));
    let mut options = SceneOptions::default();
    options.skip_proxies = BTreeSet::from([CHILD.to_owned()]);
    options.skip_seats = BTreeSet::from([CHILD.to_owned()]);
    let (scene, _) = scene_with(&parent(IDENTITY, [0.0; 3], 2), &mut files, &options);
    assert_eq!(scene.triangles.len(), 1);
    assert_eq!(scene.empty_slots, 0);
}

/// A turn by 180 degrees about y, as the game turns a class: x and z change their sign, the triangles keep
/// their order.
#[test]
fn a_reversed_scene_is_turned_about_y() {
    let mut files = Files::default().with(CHILD, child([1.0, 0.0, 0.0]));
    let bytes = parent(TURNED, [0.0, 100.0, 0.0], 0);
    let (straight, _) = scene(&bytes, &mut files);
    let mut options = SceneOptions::default();
    options.reversed = true;
    let (turned, _) = scene_with(&bytes, &mut files, &options);
    assert_eq!(turned.triangles.len(), straight.triangles.len());
    for (turned, straight) in turned.triangles.iter().zip(&straight.triangles) {
        for (found, given) in turned
            .positions
            .iter()
            .chain(&turned.normals)
            .zip(straight.positions.iter().chain(&straight.normals))
        {
            assert_eq!(*found, [0.0 - given[0], given[1], 0.0 - given[2]]);
        }
        assert_eq!(turned.uvs, straight.uvs);
    }
}

/// Options with a limit of `files` files for one scene.
fn at_most(files: usize) -> SceneOptions {
    let mut options = SceneOptions::default();
    options.max_files = files;
    options
}

#[test]
fn a_scene_asks_for_at_most_max_files_files() {
    let mut files = Files::default().textures();
    let (drawn, warnings) = scene_with(&model(&base()), &mut files, &at_most(2));
    assert_eq!(files.reads, [TEX_A, TEX_B]);
    assert_eq!(colours(&drawn), [RED, GREEN, GREY]);
    assert_eq!(names(&warnings), ["render-file-limit"]);
    // at the limit nothing is left out
    let mut files = Files::default().textures();
    let (_, warnings) = scene_with(&model(&base()), &mut files, &at_most(3));
    assert_eq!(files.reads.len(), 3);
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn a_file_that_does_not_load_counts_for_the_file_limit() {
    let mut files = Files::default();
    let (_, warnings) = scene_with(&model(&base()), &mut files, &at_most(1));
    assert_eq!(files.reads, [TEX_A]);
    assert_eq!(
        names(&warnings),
        ["render-missing-texture", "render-file-limit"]
    );
}

#[test]
fn a_proxy_model_counts_for_the_file_limit() {
    let mut files = Files::default().with(CHILD, child([0.0; 3]));
    let bytes = parent(IDENTITY, [0.0; 3], 0);
    let (drawn, warnings) = scene_with(&bytes, &mut files, &at_most(0));
    assert!(files.reads.is_empty(), "{:?}", files.reads);
    assert_eq!(drawn.triangles.len(), 1);
    assert_eq!(names(&warnings), ["render-file-limit"]);
}

#[test]
fn a_scene_asks_for_4096_files_without_a_limit_of_the_caller() {
    assert_eq!(SceneOptions::default().max_files, 4096);
    let mut lod = LOD::new(1.0);
    for coords in [(0.0, 0.0, 0.0), (0.0, 1.0, 0.0), (1.0, 0.0, 0.0)] {
        let mut point = Point::new();
        point.coords = coords;
        lod.points.push(point);
    }
    lod.face_normals.push((0.0, 0.0, -1.0));
    lod.faces = (0..4100)
        .map(|at| face(&[0, 1, 2], &format!("dz\\many\\{at}_co.paa")))
        .collect();
    let mut mlod = P3D::new(257);
    mlod.lods.push(lod);
    let mut bytes = Vec::new();
    mlod.write(&mut bytes).expect("writes");
    let mut files = Files::default();
    let (drawn, warnings) = scene(&bytes, &mut files);
    assert_eq!(files.reads.len(), 4096);
    assert_eq!(drawn.triangles.len(), 4100);
    let limits = names(&warnings)
        .into_iter()
        .filter(|name| *name == "render-file-limit")
        .count();
    assert_eq!(limits, 1);
}

#[test]
fn a_texture_of_a_section_and_of_a_layer_is_loaded_once() {
    let stages = stages_of([TEX_A, LAYERS[1], LAYERS[2], LAYERS[3]], MASK);
    let bytes = layered_model(&[multi(&stages)], None);
    let mut files = layer_files();
    scene(&bytes, &mut files);
    let reads = files.reads.iter().filter(|path| *path == TEX_A).count();
    assert_eq!(reads, 1, "{:?}", files.reads);
    // and it warns once when it is not there
    let mut files = layer_files();
    files.files.remove(TEX_A);
    let (_, warnings) = scene(&bytes, &mut files);
    assert_eq!(names(&warnings), ["render-missing-texture"]);
}
