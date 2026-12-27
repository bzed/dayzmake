//! Outline, foundation and entrances of building models, on synthetic models made of boxes.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "helpers of the tests"
)]

use std::io::Cursor;

use dayzmake_core::building::{
    BuildingShape, Entrance, EntranceKind, InnerDoor, Mesh, Meshes, Selection, building_shape,
};
use dayzmake_core::odol::{MeshLods, Odol, RESOLUTION_GEOMETRY, RESOLUTION_ROADWAY, ReadOptions};
use dayzmake_core::p3d::{Face, LOD, P3D, Point as P3dPoint, Tagg, Vertex};

#[path = "support/odol_builder.rs"]
mod odol_builder;

use odol_builder::{Knobs, build_lods_with};

/// A box from the lower to the upper corner (x, y, z).
#[derive(Clone, Copy)]
struct Block([f32; 3], [f32; 3]);

/// A named selection of a [`SyntheticMesh`].
#[derive(Clone)]
struct SyntheticSelection {
    name: String,
    faces: Vec<u16>,
    vertices: Vec<u16>,
}

/// A LOD to write into a model file.
#[derive(Clone, Default)]
struct SyntheticMesh {
    vertices: Vec<[f32; 3]>,
    faces: Vec<Vec<u16>>,
    selections: Vec<SyntheticSelection>,
}

/// The bytes of a model with these Geometry and Roadway LODs.
fn model_bytes_with_meshes(
    geometry: Option<&SyntheticMesh>,
    roadway: Option<&SyntheticMesh>,
    centre: [f32; 3],
    auto_center: bool,
) -> Vec<u8> {
    let lods: Vec<(f32, &SyntheticMesh)> = [
        (RESOLUTION_GEOMETRY, geometry),
        (RESOLUTION_ROADWAY, roadway),
    ]
    .into_iter()
    .filter_map(|(resolution, mesh)| Some((resolution, mesh?)))
    .collect();
    // what the builder borrows: faces and selections of each LOD
    let faces: Vec<Vec<&[u16]>> = lods
        .iter()
        .map(|(_, m)| m.faces.iter().map(Vec::as_slice).collect())
        .collect();
    let vertices: Vec<Vec<(&str, &[u16])>> = lods
        .iter()
        .map(|(_, m)| {
            let all = m.selections.iter();
            all.map(|s| (s.name.as_str(), s.vertices.as_slice()))
                .collect()
        })
        .collect();
    let selection_faces: Vec<Vec<(&str, &[u16])>> = lods
        .iter()
        .map(|(_, m)| {
            let all = m.selections.iter();
            all.map(|s| (s.name.as_str(), s.faces.as_slice())).collect()
        })
        .collect();
    let built: Vec<(f32, odol_builder::Mesh<'_>)> = lods
        .iter()
        .enumerate()
        .map(|(i, (resolution, mesh))| {
            let lod = odol_builder::Mesh {
                positions: &mesh.vertices,
                faces: &faces[i],
                selections: &vertices[i],
                selection_faces: &selection_faces[i],
                ..odol_builder::Mesh::default()
            };
            (*resolution, lod)
        })
        .collect();
    let knobs = Knobs {
        centre: Some(centre),
        no_auto_center: !auto_center,
        ..Knobs::default()
    };
    build_lods_with(knobs, &built)
}

/// The same LOD as an MLOD one: quads and triangles, and each selection as a tag with its weights.
fn mlod_lod(resolution: f32, mesh: &SyntheticMesh) -> LOD {
    let mut lod = LOD::new(resolution);
    lod.face_normals.push((0.0, 1.0, 0.0));
    for [x, y, z] in &mesh.vertices {
        let mut point = P3dPoint::new();
        point.coords = (*x, *y, *z);
        lod.points.push(point);
    }
    for corners in &mesh.faces {
        let mut face = Face::new();
        for corner in corners {
            let mut vertex = Vertex::new();
            vertex.point_index = u32::from(*corner);
            face.vertices.push(vertex);
        }
        lod.faces.push(face);
    }
    for selection in &mesh.selections {
        let mut weights = vec![0; lod.points.len() + lod.faces.len()];
        for point in &selection.vertices {
            weights[usize::from(*point)] = 1;
        }
        for face in &selection.faces {
            weights[lod.points.len() + usize::from(*face)] = 1;
        }
        lod.taggs
            .push(Tagg::new(1, selection.name.clone(), weights));
    }
    lod
}

/// An MLOD model with these Geometry and Roadway LODs.
fn mlod(geometry: Option<&SyntheticMesh>, roadway: Option<&SyntheticMesh>) -> P3D {
    let mut model = P3D::new(0x101);
    model
        .lods
        .extend(geometry.map(|mesh| mlod_lod(RESOLUTION_GEOMETRY, mesh)));
    model
        .lods
        .extend(roadway.map(|mesh| mlod_lod(RESOLUTION_ROADWAY, mesh)));
    model
}

fn bytes_of(model: &P3D) -> Vec<u8> {
    let mut bytes = Vec::new();
    model.write(&mut bytes).unwrap();
    bytes
}

/// The shape of `meshes`. The work limit must not be reached: see [`is_given_up`] for that.
fn shape_of(meshes: &Meshes) -> Option<BuildingShape> {
    building_shape(meshes).unwrap()
}

fn is_given_up(meshes: &Meshes) -> bool {
    building_shape(meshes).is_err_and(|e| e.to_string().contains("too many large parts"))
}

const FACES: [[u16; 4]; 6] = [
    [0, 1, 3, 2],
    [4, 6, 7, 5],
    [0, 4, 5, 1],
    [2, 3, 7, 6],
    [0, 2, 6, 4],
    [1, 5, 7, 3],
];

/// Adds `block` as eight vertices and six faces; gives the vertices and the faces it added.
fn add_block(mesh: &mut SyntheticMesh, block: Block) -> (Vec<u16>, Vec<u16>) {
    let first = u16::try_from(mesh.vertices.len()).unwrap();
    let first_face = u16::try_from(mesh.faces.len()).unwrap();
    for corner in 0..8_usize {
        mesh.vertices.push(std::array::from_fn(|axis| {
            if corner & (1 << axis) == 0 {
                block.0[axis]
            } else {
                block.1[axis]
            }
        }));
    }
    mesh.faces
        .extend(FACES.map(|face| face.map(|v| v + first).to_vec()));
    (
        (first..first + 8).collect(),
        (first_face..first_face + 6).collect(),
    )
}

/// The collision mesh of `walls` and the named `doors`: every box is a component, a door also has a selection.
fn collision(walls: &[Block], doors: &[(&str, Block)]) -> SyntheticMesh {
    let mut mesh = SyntheticMesh::default();
    let named = walls.iter().map(|b| (None, *b));
    let named = named.chain(doors.iter().map(|(n, b)| (Some(*n), *b)));
    for (i, (door, block)) in named.enumerate() {
        let (vertices, faces) = add_block(&mut mesh, block);
        mesh.selections.push(SyntheticSelection {
            name: format!("Component{:02}", i + 1),
            faces,
            vertices: Vec::new(),
        });
        if let Some(name) = door {
            mesh.selections.push(SyntheticSelection {
                name: name.to_string(),
                faces: Vec::new(),
                vertices,
            });
        }
    }
    mesh
}

/// Level floors: (x from, z from, x to, z to, height).
fn roadway(floors: &[[f32; 5]]) -> Option<SyntheticMesh> {
    let mut mesh = SyntheticMesh::default();
    for [x0, z0, x1, z1, y] in floors {
        let first = u16::try_from(mesh.vertices.len()).unwrap();
        mesh.vertices.extend([
            [*x0, *y, *z0],
            [*x0, *y, *z1],
            [*x1, *y, *z1],
            [*x1, *y, *z0],
        ]);
        mesh.faces.push((first..first + 4).collect());
    }
    (!floors.is_empty()).then_some(mesh)
}

/// The meshes of a model of boxes, read from the bytes of a model file.
fn house(walls: &[Block], doors: &[(&str, Block)], floors: &[[f32; 5]]) -> Meshes {
    let bytes = model_bytes_with_meshes(
        Some(&collision(walls, doors)),
        roadway(floors).as_ref(),
        [0.0; 3],
        false,
    );
    Meshes::read(&bytes).unwrap().unwrap()
}

/// A wall 0.2 m thick from (x0, z0) to (x1, z1), 1 m into the ground and 3 m high.
fn wall(x0: f32, z0: f32, x1: f32, z1: f32) -> Block {
    Block(
        [x0.min(x1) - 0.1, -1.0, z0.min(z1) - 0.1],
        [x0.max(x1) + 0.1, 3.0, z0.max(z1) + 0.1],
    )
}

/// A door 1 m wide and 2 m high in a wall along x, with its middle at (x, z) and its lower edge at `sill`.
fn door(x: f32, z: f32, sill: f32) -> Block {
    Block([x - 0.5, sill, z - 0.05], [x + 0.5, sill + 2.0, z + 0.05])
}

fn roof(x0: f32, z0: f32, x1: f32, z1: f32) -> Block {
    Block([x0, 2.8, z0], [x1, 3.2, z1])
}

/// The walls of a house of 10 m x 6 m around zero, with a gap of 1 m in the middle of the south wall
/// (z = -3) and, if `north`, one in the north wall.
fn walls(north: bool) -> Vec<Block> {
    let mut all = vec![
        wall(-5.0, -3.0, -5.0, 3.0),
        wall(5.0, -3.0, 5.0, 3.0),
        wall(-5.0, -3.0, -0.6, -3.0),
        wall(0.6, -3.0, 5.0, -3.0),
        roof(-5.1, -3.1, 5.1, 3.1),
    ];
    if north {
        all.extend([wall(-5.0, 3.0, -0.6, 3.0), wall(0.6, 3.0, 5.0, 3.0)]);
    } else {
        all.push(wall(-5.0, 3.0, 5.0, 3.0));
    }
    all
}

const FLOOR: [f32; 5] = [-4.9, -2.9, 4.9, 2.9, 0.1];

fn close(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() <= within
}

fn is_at(entrance: &Entrance, at: (f64, f64), dir: (f64, f64), within: f64) -> bool {
    close(entrance.at.0, at.0, within)
        && close(entrance.at.1, at.1, within)
        && close(entrance.dir.0, dir.0, 1e-6)
        && close(entrance.dir.1, dir.1, 1e-6)
}

fn shape(walls: &[Block], doors: &[(&str, Block)], floors: &[[f32; 5]]) -> BuildingShape {
    shape_of(&house(walls, doors, floors)).unwrap()
}

#[test]
fn a_door_faces_out() {
    let shape = shape(&walls(false), &[("Doors1", door(0.0, -3.0, 0.1))], &[FLOOR]);

    let [entrance] = &shape.entrances[..] else {
        panic!("{:?}", shape.entrances);
    };
    assert!(
        is_at(entrance, (0.0, -3.0), (0.0, -1.0), 0.01),
        "{entrance:?}"
    );
    assert_eq!(entrance.kind, EntranceKind::Door);
    assert!(close(entrance.width, 1.0, 0.01), "{entrance:?}");
    assert!(close(entrance.sill, 0.1, 1e-6), "{entrance:?}");
    assert!(!entrance.stairs);
    assert!(shape.enterable);
    assert!(close(shape.floor.unwrap(), 0.1, 1e-6), "{shape:?}");
    // the outline is that of the walls
    assert!(close(shape.rect.half.0, 5.1, 1e-3), "{:?}", shape.rect);
    assert!(close(shape.rect.half.1, 3.1, 1e-3), "{:?}", shape.rect);
    assert_eq!(shape.outline.len(), 4);
}

#[test]
fn two_doors_on_two_sides() {
    let doors = [
        ("door_front", door(0.0, -3.0, 0.1)),
        ("vrata2", door(0.0, 3.0, 0.1)),
    ];
    let shape = shape(&walls(true), &doors, &[FLOOR]);

    assert_eq!(shape.entrances.len(), 2, "{:?}", shape.entrances);
    assert!(is_at(&shape.entrances[0], (0.0, -3.0), (0.0, -1.0), 0.01));
    assert!(is_at(&shape.entrances[1], (0.0, 3.0), (0.0, 1.0), 0.01));
}

#[test]
fn the_leaves_of_a_double_door_are_one_entrance() {
    let mut walls = walls(false);
    walls[2] = wall(-5.0, -3.0, -1.1, -3.0);
    walls[3] = wall(1.1, -3.0, 5.0, -3.0);
    // the game's models have a selection for each leaf, and some also one for both together
    let doors = [
        ("doors1", door(-0.5, -3.0, 0.1)),
        ("doors2", door(0.5, -3.0, 0.1)),
        ("doorstwin1", Block([-1.0, 0.1, -3.05], [1.0, 2.1, -2.95])),
    ];
    let shape = shape(&walls, &doors, &[FLOOR]);

    let [entrance] = &shape.entrances[..] else {
        panic!("{:?}", shape.entrances);
    };
    assert!(
        is_at(entrance, (0.0, -3.0), (0.0, -1.0), 0.01),
        "{entrance:?}"
    );
    assert!(close(entrance.width, 2.0, 0.01), "{entrance:?}");
}

#[test]
fn doors_of_two_storeys_stay_two_entrances() {
    let mut walls = walls(false);
    walls.push(Block([-5.1, 3.0, 2.9], [5.1, 6.0, 3.1]));
    walls.push(Block([-5.1, 3.0, -3.1], [-0.6, 6.0, -2.9]));
    walls.push(Block([0.6, 3.0, -3.1], [5.1, 6.0, -2.9]));
    walls.push(Block([-5.1, 3.0, -3.1], [-4.9, 6.0, 3.1]));
    walls.push(Block([4.9, 3.0, -3.1], [5.1, 6.0, 3.1]));
    let doors = [
        ("doors1", door(0.0, -3.0, 0.1)),
        ("doors2", door(0.0, -3.0, 3.3)),
    ];
    let shape = shape(&walls, &doors, &[FLOOR]);

    assert_eq!(shape.entrances.len(), 2, "{:?}", shape.entrances);
}

#[test]
fn an_inner_door_is_no_entrance() {
    let mut walls = walls(false);
    walls.extend([wall(0.0, -3.0, 0.0, 0.4), wall(0.0, 1.6, 0.0, 3.0)]);
    // the gap in the south wall is closed, the only door is between the two rooms
    walls.push(wall(-0.6, -3.0, 0.6, -3.0));
    let inner = Block([-0.05, 0.1, 0.5], [0.05, 2.1, 1.5]);
    let shape = shape(&walls, &[("doors1", inner)], &[FLOOR]);

    assert_eq!(shape.entrances, []);
    assert!(!shape.enterable);
}

fn is_inner_door(door: &InnerDoor, at: (f64, f64), dir: (f64, f64), width: f64) -> bool {
    close(door.at.0, at.0, 0.01)
        && close(door.at.1, at.1, 0.01)
        && close(door.dir.0, dir.0, 1e-6)
        && close(door.dir.1, dir.1, 1e-6)
        && close(door.width, width, 0.01)
}

/// The walls of the house with its south gap closed, and a wall from south to north with a gap of `gap`
/// around z.
fn two_rooms(gap: (f32, f32)) -> Vec<Block> {
    let mut all = walls(false);
    all.push(wall(-0.6, -3.0, 0.6, -3.0));
    all.extend([
        wall(0.0, -3.0, 0.0, gap.0 - 0.1),
        wall(0.0, gap.1 + 0.1, 0.0, 3.0),
    ]);
    all
}

#[test]
fn an_inner_door_is_listed_and_is_no_entrance() {
    let inner = Block([-0.05, 0.1, 0.5], [0.05, 2.1, 1.5]);
    let shape = shape(&two_rooms((0.5, 1.5)), &[("doors1", inner)], &[FLOOR]);

    assert_eq!(shape.entrances, []);
    let [door] = &shape.inner_doors[..] else {
        panic!("{:?}", shape.inner_doors);
    };
    assert!(is_inner_door(door, (0.0, 1.0), (1.0, 0.0), 1.0), "{door:?}");
    assert!(close(door.sill, 0.1, 0.01), "{door:?}");
    assert!(close(door.top, 2.1, 0.01), "{door:?}");
}

#[test]
fn double_leaves_are_one_inner_door() {
    let doors = [
        ("doors1", Block([-0.05, 0.1, -1.0], [0.05, 2.1, 0.0])),
        ("doors2", Block([-0.05, 0.1, 0.0], [0.05, 2.3, 1.0])),
        ("doorstwin1", Block([-0.05, 0.1, -1.0], [0.05, 2.1, 1.0])),
    ];
    let shape = shape(&two_rooms((-1.0, 1.0)), &doors, &[FLOOR]);

    assert_eq!(shape.entrances, []);
    let [door] = &shape.inner_doors[..] else {
        panic!("{:?}", shape.inner_doors);
    };
    assert!(is_inner_door(door, (0.0, 0.0), (1.0, 0.0), 2.0), "{door:?}");
    // as high as the highest leaf
    assert!(close(door.top, 2.3, 0.01), "{door:?}");
}

#[test]
fn an_outside_door_is_not_listed_twice() {
    let one = [("doors1", door(0.0, -3.0, 0.1))];
    let house = shape(&walls(false), &one, &[FLOOR]);
    assert_eq!(house.entrances.len(), 1);
    assert_eq!(house.inner_doors, []);

    // a double door with a closed bin before one leaf: that leaf alone looks like an inner door
    let mut walls = walls(false);
    walls[2] = wall(-5.0, -3.0, -1.1, -3.0);
    walls[3] = wall(1.1, -3.0, 5.0, -3.0);
    walls.extend([
        wall(0.05, -4.5, 1.5, -4.5),
        wall(0.05, -4.5, 0.05, -3.0),
        wall(1.5, -4.5, 1.5, -3.0),
    ]);
    let doors = [
        ("doors1", door(-0.5, -3.0, 0.1)),
        ("doors2", door(0.5, -3.0, 0.1)),
    ];
    let shape = shape(&walls, &doors, &[FLOOR]);
    assert_eq!(shape.entrances.len(), 1, "{:?}", shape.entrances);
    assert_eq!(shape.inner_doors, []);
}

#[test]
fn a_door_in_no_wall_upstairs_is_listed_with_its_sill() {
    // two storeys, closed; upstairs a door stands alone in the room
    let mut walls = walls(false);
    walls.push(wall(-0.6, -3.0, 0.6, -3.0));
    walls.extend([
        Block([-5.1, 3.0, -3.1], [5.1, 6.0, -2.9]),
        Block([-5.1, 3.0, 2.9], [5.1, 6.0, 3.1]),
        Block([-5.1, 3.0, -3.1], [-4.9, 6.0, 3.1]),
        Block([4.9, 3.0, -3.1], [5.1, 6.0, 3.1]),
    ]);
    let shape = shape(&walls, &[("doors1", door(0.0, 0.0, 3.2))], &[FLOOR]);

    assert_eq!(shape.entrances, []);
    let [door] = &shape.inner_doors[..] else {
        panic!("{:?}", shape.inner_doors);
    };
    assert!(is_inner_door(door, (0.0, 0.0), (0.0, 1.0), 1.0), "{door:?}");
    assert!(close(door.sill, 3.2, 0.01), "{door:?}");
    assert!(close(door.top, 5.2, 0.01), "{door:?}");
}

#[test]
fn a_leaf_with_walls_on_both_sides_is_no_inner_door() {
    // solid blocks on both sides: nothing tells where the two sides of the leaf are
    let mut walls = two_rooms((0.5, 1.5));
    walls.extend([
        Block([-2.0, -1.0, 0.0], [-0.2, 3.0, 2.0]),
        Block([0.2, -1.0, 0.0], [2.0, 3.0, 2.0]),
    ]);
    let inner = Block([-0.05, 0.1, 0.5], [0.05, 2.1, 1.5]);
    let both = shape(&walls, &[("doors1", inner)], &[FLOOR]);
    assert_eq!(
        (&both.entrances[..], &both.inner_doors[..]),
        (&[][..], &[][..])
    );

    // one free side still tells of a door between two places
    walls.pop();
    let one = shape(&walls, &[("doors1", inner)], &[FLOOR]);
    assert_eq!(one.entrances, []);
    assert_eq!(one.inner_doors.len(), 1, "{:?}", one.inner_doors);
}

#[test]
fn a_gate_that_is_outside_on_both_sides_is_no_inner_door() {
    let fence = [
        wall(-5.0, -3.0, -0.6, -3.0),
        wall(0.6, -3.0, 5.0, -3.0),
        wall(-5.0, 3.0, 5.0, 3.0),
    ];
    let shape = shape(&fence, &[("gate1", door(0.0, -3.0, 0.0))], &[]);

    assert_eq!(shape.inner_doors, []);
}

#[test]
fn the_place_does_not_change_an_inner_door() {
    let inner = Block([-0.05, 0.1, 0.5], [0.05, 2.1, 1.5]);
    let model = house(&two_rooms((0.5, 1.5)), &[("doors1", inner)], &[FLOOR]);
    let mut random = Random(7);
    for turn in [7.0, 90.0, 180.0, 233.0] {
        let place = Place {
            mirrored: false,
            turn,
            by: (2.0, -1.0),
        };
        let shape = shape_of(&place.put(&model, 0.0, &mut random)).unwrap();
        let [door] = &shape.inner_doors[..] else {
            panic!("turned {turn}: {:?}", shape.inner_doors);
        };
        let (at, mut dir) = (place.at((0.0, 1.0)), place.dir((1.0, 0.0)));
        // the direction across a leaf has its z, else its x, over zero
        if dir.1 < -1e-6 || (dir.1.abs() <= 1e-6 && dir.0 < 0.0) {
            dir = (-dir.0, -dir.1);
        }
        assert!(
            (door.at.0 - at.0).hypot(door.at.1 - at.1) <= 0.3,
            "turned {turn}: {door:?}"
        );
        assert!(
            door.dir.0 * dir.0 + door.dir.1 * dir.1 > 0.99,
            "turned {turn}: {door:?}"
        );
    }
}

/// A house with a door, an inner door and floors, with one face of its first part as two triangles.
fn house_of_quads_and_triangles() -> (SyntheticMesh, SyntheticMesh) {
    let mut walls = walls(false);
    walls.extend([wall(0.0, -3.0, 0.0, 0.4), wall(0.0, 1.6, 0.0, 3.0)]);
    let doors = [
        ("doors1", door(0.0, -3.0, 0.1)),
        ("doors2", Block([-0.05, 0.1, 0.5], [0.05, 2.1, 1.5])),
    ];
    let mut geometry = collision(&walls, &doors);
    let quad = geometry.faces[0].clone();
    assert_eq!(quad.len(), 4);
    geometry.faces[0] = vec![quad[0], quad[1], quad[2]];
    let second = u16::try_from(geometry.faces.len()).unwrap();
    geometry.faces.push(vec![quad[0], quad[2], quad[3]]);
    assert_eq!(geometry.selections[0].name, "Component01");
    geometry.selections[0].faces.push(second);
    (geometry, roadway(&[FLOOR]).unwrap())
}

#[test]
fn an_mlod_house_has_the_shape_of_its_odol() {
    let (geometry, floors) = house_of_quads_and_triangles();
    let bytes = model_bytes_with_meshes(Some(&geometry), Some(&floors), [0.0; 3], false);
    let odol = shape_of(&Meshes::read(&bytes).unwrap().unwrap()).unwrap();
    assert_eq!((odol.entrances.len(), odol.inner_doors.len()), (1, 1));

    let model = mlod(Some(&geometry), Some(&floors));
    let meshes = Meshes::of_mlod(&model)
        .unwrap()
        .expect("an MLOD with walls");
    assert!(close(f64::from(meshes.lift), 0.0, 0.0));
    assert_eq!(shape_of(&meshes), Some(odol));
    assert_eq!(Meshes::read(&bytes_of(&model)).unwrap(), Some(meshes));
}

#[test]
fn an_mlod_without_a_geometry_lod_is_none() {
    let model = mlod(None, roadway(&[FLOOR]).as_ref());
    assert_eq!(Meshes::of_mlod(&model).unwrap(), None);
    assert_eq!(Meshes::read(&bytes_of(&model)).unwrap(), None);
}

#[test]
fn a_damaged_mlod_selection_is_an_error() {
    let (geometry, floors) = house_of_quads_and_triangles();
    let good = mlod(Some(&geometry), Some(&floors));
    assert!(Meshes::of_mlod(&good).unwrap().is_some());
    let error = |change: fn(&mut P3D)| {
        let mut model = good.clone();
        change(&mut model);
        Meshes::of_mlod(&model).unwrap_err().to_string()
    };

    let short = error(|m| m.lods[0].taggs[0].data.truncate(3));
    assert!(short.contains("Component01"), "{short}");
    assert!(short.contains("its collision mesh:"), "{short}");
    let long = error(|m| m.lods[0].taggs[0].data.push(1));
    assert!(long.contains("Component01"), "{long}");
    let corner = error(|m| m.lods[1].faces[0].vertices[0].point_index = 60_000);
    assert!(corner.contains("its floors:"), "{corner}");
    let far = error(|m| m.lods[0].points[0].coords.1 = f32::NAN);
    assert!(far.contains("not a number"), "{far}");
    let corners = error(|m| m.lods[0].faces[0].vertices.truncate(2));
    assert!(corners.contains("3 or 4"), "{corners}");

    // a tag that is off is not read, whatever its length
    let mut off = good.clone();
    off.lods[0].taggs.push(Tagg::new(0, "doors7", Vec::new()));
    assert!(Meshes::of_mlod(&off).unwrap().is_some());

    let bytes = bytes_of(&good);
    assert!(Meshes::read(&bytes[..bytes.len() / 2]).is_err());
}

/// The model of these two synthetic LODs, read from a binarized file and from an MLOD file: the same triangles, so
/// that each test runs for both kinds of file.
fn both(geometry: &SyntheticMesh, roadway: Option<&SyntheticMesh>) -> [(&'static str, Meshes); 2] {
    let bytes = model_bytes_with_meshes(Some(geometry), roadway, [0.0; 3], false);
    let odol = Meshes::read(&bytes).unwrap().unwrap();
    let model = mlod(Some(geometry), roadway);
    let mlod = Meshes::read(&bytes_of(&model)).unwrap().unwrap();
    [("odol", odol), ("mlod", mlod)]
}

/// The points of the faces that the selection at `index` lists, without repeats.
fn points_of(mesh: &SyntheticMesh, index: usize) -> Vec<u16> {
    let mut all: Vec<u16> = mesh.selections[index]
        .faces
        .iter()
        .flat_map(|face| mesh.faces[usize::from(*face)].clone())
        .collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// Makes the selection at `index` a part that lists its points and no face.
fn points_only(mesh: &mut SyntheticMesh, index: usize) {
    let name = mesh.selections[index].name.clone();
    let vertices = points_of(mesh, index);
    mesh.selections[index] = SyntheticSelection {
        name,
        faces: Vec::new(),
        vertices,
    };
}

/// Adds a triangle of these three points in a `proxy:` selection; gives its index among the faces.
fn add_proxy(mesh: &mut SyntheticMesh, corners: [[f32; 3]; 3], name: &str) -> u16 {
    let first = u16::try_from(mesh.vertices.len()).unwrap();
    mesh.vertices.extend(corners);
    mesh.faces.push(vec![first, first + 1, first + 2]);
    let face = u16::try_from(mesh.faces.len() - 1).unwrap();
    mesh.selections.push(SyntheticSelection {
        name: name.to_string(),
        faces: vec![face],
        vertices: Vec::new(),
    });
    face
}

#[test]
fn a_proxy_triangle_over_the_roof_is_no_height() {
    let mut geometry = collision(&walls(false), &[]);
    // a triangle 5 m over the roof of 3.2 m, where the attached model stands
    add_proxy(
        &mut geometry,
        [[0.0, 8.2, 0.0], [1.0, 8.2, 0.0], [0.0, 8.2, 1.0]],
        r"proxy:\dz\structures\misc\antenna.p3d",
    );
    let floors = roadway(&[FLOOR]);
    for (kind, meshes) in both(&geometry, floors.as_ref()) {
        let shape = shape_of(&meshes).expect(kind);
        assert!(close(shape.height, 3.2, 1e-6), "{kind}: {}", shape.height);
        assert!(close(shape.depth, 1.0, 1e-6), "{kind}: {}", shape.depth);
    }
}

#[test]
fn a_point_without_a_face_is_no_height() {
    let mut geometry = collision(&walls(false), &[]);
    // a point 9 m over the zero that no face uses
    geometry.vertices.push([0.0, 9.0, 0.0]);
    let floors = roadway(&[FLOOR]);
    for (kind, meshes) in both(&geometry, floors.as_ref()) {
        let shape = shape_of(&meshes).expect(kind);
        assert!(close(shape.height, 3.2, 1e-6), "{kind}: {}", shape.height);
    }
}

#[test]
fn a_proxy_triangle_of_the_floors_is_no_floor() {
    // a house with a door, without a floor, and one `proxy:` triangle inside at the height of the sill
    let mut floors = SyntheticMesh {
        vertices: vec![
            [-1.0, 0.1, -2.0],
            [1.0, 0.1, -2.0],
            [1.0, 0.1, 2.0],
            [-1.0, 0.1, 2.0],
        ],
        faces: vec![vec![0, 1, 2, 3]],
        ..SyntheticMesh::default()
    };
    floors.selections.push(SyntheticSelection {
        name: r"proxy:\dz\structures\misc\barrel.p3d".to_string(),
        faces: vec![0],
        vertices: Vec::new(),
    });
    let geometry = collision(&walls(false), &[("doors1", door(0.0, -3.0, 0.1))]);
    for (kind, meshes) in both(&geometry, Some(&floors)) {
        let shape = shape_of(&meshes).expect(kind);
        assert_eq!(shape.floor, None, "{kind}: {:?}", shape.floor);
        assert!(!shape.enterable, "{kind}");
    }
}

#[test]
fn a_proxy_triangle_is_no_part() {
    // a cowshed that is open to the south, with a wall across the opening that is a part and a `proxy:` of the same
    // triangles: as a proxy triangle it is no part, so the shed stays open
    let mut geometry = collision(&shed_walls(), &[]);
    let (_, faces) = add_block(&mut geometry, Block([-5.0, 0.4, -3.1], [5.0, 2.4, -2.9]));
    let name = r"proxy:\dz\structures\misc\barrel.p3d".to_string();
    geometry.selections.push(SyntheticSelection {
        name: "Component99".to_string(),
        faces: faces.clone(),
        vertices: Vec::new(),
    });
    geometry.selections.push(SyntheticSelection {
        name,
        faces,
        vertices: Vec::new(),
    });

    let floors = roadway(&[FLOOR]);
    for (kind, meshes) in both(&geometry, floors.as_ref()) {
        let shape = shape_of(&meshes).expect(kind);
        let openings = shape
            .entrances
            .iter()
            .filter(|e| e.kind == EntranceKind::Opening)
            .count();
        assert_eq!(openings, 1, "{kind}: {:?}", shape.entrances);
    }
}

#[test]
fn a_part_of_points_closes_a_wall() {
    // a house with a door in the south wall, whose north wall is a part that lists its eight points and no face
    let mut geometry = collision(&walls(false), &[("doors1", door(0.0, -3.0, 0.1))]);
    let north = geometry
        .selections
        .iter()
        .position(|s| s.name == "Component06")
        .unwrap();
    points_only(&mut geometry, north);
    assert_eq!(geometry.selections[north].vertices.len(), 8);

    let floors = roadway(&[FLOOR]);
    for (kind, meshes) in both(&geometry, floors.as_ref()) {
        let shape = shape_of(&meshes).expect(kind);
        let kinds: Vec<EntranceKind> = shape.entrances.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [EntranceKind::Door], "{kind}");
    }
}

#[test]
fn a_mesh_has_components_when_a_part_has_only_points_of_faces() {
    let mut mesh = house(&walls(false), &[], &[]).collision;
    for selection in &mut mesh.selections {
        let mut all: Vec<u32> = selection
            .triangles
            .iter()
            .filter_map(|t| mesh.triangles.get(usize::try_from(*t).ok()?).copied())
            .flatten()
            .collect();
        all.sort_unstable();
        all.dedup();
        selection.vertices = all;
        selection.triangles = Vec::new();
    }
    assert!(mesh.has_components());
}

#[test]
fn an_open_side_is_an_opening() {
    // a shed without its south wall
    let mut walls = walls(false);
    walls.drain(2..4);
    let shape = shape(&walls, &[], &[FLOOR]);

    let [entrance] = &shape.entrances[..] else {
        panic!("{:?}", shape.entrances);
    };
    assert_eq!(entrance.kind, EntranceKind::Opening);
    assert!(
        is_at(entrance, (0.0, -3.0), (0.0, -1.0), 0.3),
        "{entrance:?}"
    );
    assert!(close(entrance.width, 9.8, 0.3), "{entrance:?}");
    assert!(close(entrance.sill, 0.1, 1e-6), "{entrance:?}");
    assert!(shape.enterable);
}

#[test]
fn a_roof_on_posts_is_open_on_every_side() {
    let post = |x: f32, z: f32| wall(x, z, x, z);
    let shed = [
        post(-5.0, -3.0),
        post(5.0, -3.0),
        post(-5.0, 3.0),
        post(5.0, 3.0),
        roof(-5.1, -3.1, 5.1, 3.1),
    ];
    let shape = shape(&shed, &[], &[[-5.0, -3.0, 5.0, 3.0, 0.1]]);

    let mut sides: Vec<(i32, i32)> = Vec::new();
    for e in &shape.entrances {
        for side in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
            let (x, z) = (f64::from(side.0), f64::from(side.1));
            if close(e.dir.0, x, 1e-6) && close(e.dir.1, z, 1e-6) {
                sides.push(side);
                // on that side of the shed, not in its middle
                let out = e.at.0 * x + e.at.1 * z;
                assert!(out > 2.5, "{e:?}");
            }
        }
    }
    sides.sort_unstable();
    assert_eq!(sides, [(-1, 0), (0, -1), (0, 1), (1, 0)], "{shape:?}");
}

#[test]
fn a_shed_turned_against_the_axes_keeps_its_open_side() {
    // the shed of `an_open_side_is_an_opening`, turned by 40 degrees
    let mut walls = walls(false);
    walls.drain(2..4);
    let mut meshes = house(&walls, &[], &[FLOOR]);
    let (sin, cos) = 40.0_f32.to_radians().sin_cos();
    let road = meshes.roadway.as_mut().unwrap();
    for p in meshes
        .collision
        .positions
        .iter_mut()
        .chain(&mut road.positions)
    {
        *p = [p[0] * cos - p[2] * sin, p[1], p[0] * sin + p[2] * cos];
    }
    let shape = shape_of(&meshes).unwrap();

    let [entrance] = &shape.entrances[..] else {
        panic!("{:?}", shape.entrances);
    };
    let (sin, cos) = 40.0_f64.to_radians().sin_cos();
    let (x, z) = (entrance.at.0 - 3.0 * sin, entrance.at.1 + 3.0 * cos);
    assert!(x.hypot(z) < 0.4, "{entrance:?}");
    assert!(close(entrance.dir.0, sin, 1e-3), "{entrance:?}");
    assert!(close(entrance.dir.1, -cos, 1e-3), "{entrance:?}");
}

#[test]
fn a_porch_is_no_opening_into_the_house() {
    let mut walls = walls(false);
    // a roof on two posts in front of the door
    walls.extend([
        wall(-2.0, -5.0, -2.0, -5.0),
        wall(2.0, -5.0, 2.0, -5.0),
        roof(-2.1, -5.1, 2.1, -3.0),
    ]);
    let floors = [FLOOR, [-2.0, -5.0, 2.0, -3.1, 0.0]];
    let shape = shape(&walls, &[("doors1", door(0.0, -3.0, 0.1))], &floors);

    let [entrance] = &shape.entrances[..] else {
        panic!("{:?}", shape.entrances);
    };
    assert_eq!(entrance.kind, EntranceKind::Door);
    // the floor of the porch is not the one of the house
    assert!(close(shape.floor.unwrap(), 0.1, 1e-6), "{shape:?}");
}

#[test]
fn a_hall_with_a_small_room_keeps_its_open_side() {
    let mut walls = walls(false);
    walls.drain(2..4);
    // a room of 2 m in the west end, with a door to the hall
    walls.extend([wall(-3.0, -3.0, -3.0, -0.6), wall(-3.0, 0.6, -3.0, 3.0)]);
    walls.push(wall(-5.0, -3.0, -3.0, -3.0));
    let room = Block([-3.05, 0.1, -0.5], [-2.95, 2.1, 0.5]);
    let shape = shape(&walls, &[("doors1", room)], &[FLOOR]);

    assert!(
        shape
            .entrances
            .iter()
            .any(|e| e.kind == EntranceKind::Opening && close(e.dir.1, -1.0, 1e-6)),
        "{:?}",
        shape.entrances
    );
}

#[test]
fn a_locked_block_has_no_entrance() {
    let block = [Block([-5.0, -1.0, -3.0], [5.0, 6.0, 3.0])];
    let shape = shape(&block, &[], &[]);

    assert_eq!(shape.entrances, []);
    assert!(!shape.enterable);
    assert_eq!(shape.floor, None);
}

#[test]
fn a_niche_shows_the_front_of_a_locked_house_but_leads_nowhere() {
    // solid but for a niche of 0.6 m in the south side
    let block = [
        Block([-5.0, -1.0, -2.4], [5.0, 2.8, 3.0]),
        Block([-5.0, -1.0, -3.0], [-0.8, 2.8, -2.4]),
        Block([0.8, -1.0, -3.0], [5.0, 2.8, -2.4]),
        Block([-5.0, 2.6, -3.0], [5.0, 3.2, 3.0]),
    ];
    let niche = [-0.8, -3.0, 0.8, -2.4, 0.1];
    let shape = shape(&block, &[], &[niche]);

    let [entrance] = &shape.entrances[..] else {
        panic!("{:?}", shape.entrances);
    };
    assert_eq!(entrance.kind, EntranceKind::Opening);
    assert!(close(entrance.dir.1, -1.0, 1e-6), "{entrance:?}");
    assert!(!shape.enterable);
}

#[test]
fn of_two_floors_on_each_other_the_upper_one_counts() {
    let doors = [("doors1", door(0.0, -3.0, 0.1))];
    let mut under = FLOOR;
    under[4] = -0.1;
    let shape = shape(&walls(false), &doors, &[under, FLOOR]);
    assert!(close(shape.floor.unwrap(), 0.1, 1e-6), "{shape:?}");
}

#[test]
fn stairs_are_seen() {
    let steps = [
        Block([-0.8, -1.0, -3.4], [0.8, 0.6, -3.1]),
        Block([-0.8, -1.0, -3.7], [0.8, 0.3, -3.4]),
    ];
    let floor = [-4.9, -2.9, 4.9, 2.9, 0.9];
    let treads = [[-0.8, -3.4, 0.8, -3.1, 0.6], [-0.8, -3.7, 0.8, -3.4, 0.3]];
    let doors = [("doors1", door(0.0, -3.0, 0.9))];
    let mut with_steps = walls(false);
    with_steps.extend(steps);

    let stairs = shape(&with_steps, &doors, &[floor, treads[0], treads[1]]);
    let none = shape(&walls(false), &doors, &[floor]);

    assert_eq!(stairs.entrances.len(), 1, "{:?}", stairs.entrances);
    assert!(stairs.entrances[0].stairs);
    assert!(close(stairs.entrances[0].sill, 0.9, 1e-6));
    assert_eq!(none.entrances.len(), 1, "{:?}", none.entrances);
    assert!(!none.entrances[0].stairs);
}

#[test]
fn a_door_to_nowhere_does_not_make_a_house_enterable() {
    let shape = shape(&walls(false), &[("doors1", door(0.0, -3.0, 0.1))], &[]);

    assert_eq!(shape.entrances.len(), 1);
    assert!(!shape.enterable);
}

#[test]
fn the_foundation_is_depth_not_height() {
    let deep = [Block([-5.0, -2.5, -3.0], [5.0, 4.0, 3.0])];
    let floating = [Block([-5.0, 0.2, -3.0], [5.0, 4.0, 3.0])];

    let shape_deep = shape(&deep, &[], &[]);
    assert!(close(shape_deep.height, 4.0, 1e-6));
    assert!(close(shape_deep.depth, 2.5, 1e-6));
    assert!(close(shape(&floating, &[], &[]).depth, 0.0, 1e-9));
}

#[test]
fn an_auto_centred_model_is_lifted() {
    let centre = [2.0, 1.5, -4.0];
    let moved = |mut mesh: SyntheticMesh| {
        for p in &mut mesh.vertices {
            for (c, by) in p.iter_mut().zip(centre) {
                *c -= by;
            }
        }
        mesh
    };
    let doors = [("doors1", door(0.0, -3.0, 0.1))];
    let bytes = model_bytes_with_meshes(
        Some(&moved(collision(&walls(false), &doors))),
        roadway(&[FLOOR]).map(moved).as_ref(),
        centre,
        true,
    );
    let meshes = Meshes::read(&bytes).unwrap().unwrap();
    let shape = shape_of(&meshes).unwrap();

    assert!(close(f64::from(meshes.lift), 1.5, 1e-6));
    assert!(close(shape.height, 3.2, 1e-5), "{shape:?}");
    assert!(close(shape.depth, 1.0, 1e-5), "{shape:?}");
    assert!(close(shape.rect.centre.0, 0.0, 1e-5), "{shape:?}");
    assert!(close(shape.rect.centre.1, 0.0, 1e-5), "{shape:?}");
    assert_eq!(shape.entrances.len(), 1);
    assert!(is_at(&shape.entrances[0], (0.0, -3.0), (0.0, -1.0), 0.01));
    assert!(close(shape.floor.unwrap(), 0.1, 1e-5), "{shape:?}");
    assert!(shape.enterable);
}

#[test]
fn a_garden_gate_is_no_entrance() {
    let fence = [
        wall(-5.0, -3.0, -0.6, -3.0),
        wall(0.6, -3.0, 5.0, -3.0),
        wall(-5.0, 3.0, 5.0, 3.0),
    ];
    let shape = shape(&fence, &[("gate1", door(0.0, -3.0, 0.0))], &[]);

    assert_eq!(shape.entrances, []);
}

#[test]
fn what_is_no_building_has_no_shape() {
    let of = |walls: &[Block]| shape_of(&house(walls, &[], &[]));

    // all above 2.5 m, all under 0.3 m, under 9 m2, under 1.8 m
    assert_eq!(of(&[Block([-5.0, 2.6, -3.0], [5.0, 4.0, 3.0])]), None);
    assert_eq!(of(&[Block([-5.0, -4.0, -3.0], [5.0, 0.2, 3.0])]), None);
    assert_eq!(of(&[Block([-1.0, 0.0, -1.0], [1.0, 4.0, 1.0])]), None);
    assert_eq!(of(&[Block([-5.0, 0.0, -3.0], [5.0, 1.7, 3.0])]), None);
}

#[test]
fn a_mesh_has_components_when_one_has_a_face() {
    let mut mesh = house(&walls(false), &[], &[]).collision;
    assert!(mesh.has_components());
    for selection in &mut mesh.selections {
        selection.triangles = vec![u32::MAX];
    }
    assert!(!mesh.has_components());
}

#[test]
fn a_face_without_its_positions_is_no_component() {
    let mut mesh = house(&walls(false), &[], &[]).collision;
    mesh.positions.truncate(1);
    mesh.triangles = vec![[0, 1, 2]];
    for (vertices, triangles) in [(vec![0], vec![0]), (vec![0, 1, 2], vec![])] {
        mesh.selections = vec![Selection::new("Component01", vertices, triangles)];
        assert!(!mesh.has_components(), "{:?}", mesh.selections);
    }
}

#[test]
fn a_model_without_a_collision_mesh_is_none() {
    let floor = roadway(&[FLOOR]);
    let bytes = model_bytes_with_meshes(None, floor.as_ref(), [0.0; 3], false);
    assert_eq!(Meshes::read(&bytes).unwrap(), None);
    assert!(Meshes::read(b"not a model").is_err());
}

#[test]
fn a_mesh_with_a_bad_index_is_an_error() {
    let mut mesh = collision(&walls(false), &[]);
    mesh.faces[3] = vec![0, 1, 60_000];
    let good = collision(&walls(false), &[]);
    let read = |geometry: &SyntheticMesh, road: &SyntheticMesh| {
        Meshes::read(&model_bytes_with_meshes(
            Some(geometry),
            Some(road),
            [0.0; 3],
            false,
        ))
    };
    assert!(read(&good, &good).is_ok());
    assert!(read(&mesh, &good).is_err());
    assert!(read(&good, &mesh).is_err());
    let mut mesh = good.clone();
    mesh.selections[0].vertices = vec![60_000];
    assert!(read(&mesh, &good).is_err());
}

#[test]
fn not_a_number_is_an_error() {
    for bad in [f32::NAN, f32::INFINITY, 1e30] {
        let mut mesh = collision(&walls(false), &[]);
        mesh.vertices[5][1] = bad;
        let bytes = model_bytes_with_meshes(Some(&mesh), None, [0.0; 3], false);
        assert!(Meshes::read(&bytes).is_err(), "{bad}");
    }
    let mesh = collision(&walls(false), &[]);
    let bytes = model_bytes_with_meshes(Some(&mesh), None, [0.0, 1e30, 0.0], true);
    assert!(Meshes::read(&bytes).is_err());
}

#[test]
fn hostile_meshes_give_none_and_no_panic() {
    let good = house(&walls(false), &[("doors1", door(0.0, -3.0, 0.1))], &[FLOOR]);
    let with = |change: &dyn Fn(&mut Meshes)| {
        let mut meshes = good.clone();
        change(&mut meshes);
        shape_of(&meshes)
    };
    assert!(with(&|_| {}).is_some());
    assert_eq!(with(&|m| m.collision.positions[0][0] = f32::NAN), None);
    assert_eq!(with(&|m| m.collision.positions[0][2] = 1e30), None);
    assert_eq!(with(&|m| m.lift = f32::NAN), None);
    // finite, but far larger than any building: no grid is made for it
    assert_eq!(with(&|m| m.collision.positions[0][0] = -900.0), None);
    assert_eq!(with(&|m| m.collision.positions[0][1] = -900.0), None);
    // indices that point nowhere are passed over
    let odd = with(&|m| {
        m.collision.triangles[0] = [0, 1, u32::MAX];
        m.collision.selections.push(Selection::new(
            "doors9",
            vec![u32::MAX, 0, 1],
            vec![u32::MAX],
        ));
        m.roadway.as_mut().unwrap().triangles.push([u32::MAX; 3]);
    });
    assert!(odd.is_some());
    let empty = Meshes::new(Mesh::default(), None, 0.0);
    assert_eq!(shape_of(&empty), None);
}

/// A small generator with a fixed seed, for models that lie anyhow.
struct Random(u64);

impl Random {
    /// A number from `low` to `high`.
    fn within(&mut self, low: f64, high: f64) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let part = f64::from(u32::try_from(z >> 32).unwrap()) / f64::from(u32::MAX);
        low + part * (high - low)
    }
}

/// How a model lies: mirrored in x or not, then turned, then moved.
struct Place {
    mirrored: bool,
    turn: f64,
    by: (f64, f64),
}

impl Place {
    fn dir(&self, (x, z): (f64, f64)) -> (f64, f64) {
        let x = if self.mirrored { -x } else { x };
        let (sin, cos) = self.turn.to_radians().sin_cos();
        (x * cos - z * sin, x * sin + z * cos)
    }

    fn at(&self, p: (f64, f64)) -> (f64, f64) {
        let (x, z) = self.dir(p);
        (x + self.by.0, z + self.by.1)
    }

    /// The model in this place, with each coordinate up to `noise` off.
    fn put(&self, model: &Meshes, noise: f64, random: &mut Random) -> Meshes {
        let mut model = model.clone();
        let road = model.roadway.iter_mut().flat_map(|r| &mut r.positions);
        for p in model.collision.positions.iter_mut().chain(road) {
            let (x, z) = self.at((f64::from(p[0]), f64::from(p[2])));
            *p = [x, f64::from(p[1]), z].map(|v| {
                let v = v + random.within(-noise, noise);
                #[expect(clippy::cast_possible_truncation, reason = "some metres")]
                let v = v as f32;
                v
            });
        }
        model
    }
}

/// Every place gives the same entrances: as many, within 0.3 m and 5 degrees.
fn assert_the_place_does_not_matter(name: &str, model: &Meshes, entrances: usize) {
    let as_built = shape_of(model).unwrap();
    assert_eq!(as_built.entrances.len(), entrances, "{name}: {as_built:?}");
    let mut random = Random(42);
    for round in 0..120 {
        let place = Place {
            mirrored: round % 2 == 1,
            turn: match round % 4 {
                // a little off an axis is the hardest for a raster
                0 | 1 => random.within(3.0, 12.0),
                2 => random.within(0.0, 360.0),
                _ => 90.0 * f64::from(round / 4),
            },
            by: (random.within(-5.0, 5.0), random.within(-5.0, 5.0)),
        };
        let noise = if round % 3 == 0 { 0.0 } else { 0.002 };
        let shape = shape_of(&place.put(model, noise, &mut random)).unwrap();

        let context = || {
            format!(
                "{name}, round {round}, turned {}: {:#?}",
                place.turn, shape.entrances
            )
        };
        assert_eq!(shape.entrances.len(), entrances, "{}", context());
        assert_eq!(shape.enterable, as_built.enterable, "{}", context());
        for e in &as_built.entrances {
            let (at, dir) = (place.at(e.at), place.dir(e.dir));
            let same = shape.entrances.iter().any(|other| {
                (other.at.0 - at.0).hypot(other.at.1 - at.1) <= 0.3
                    && other.dir.0 * dir.0 + other.dir.1 * dir.1 >= 5.0_f64.to_radians().cos()
                    && close(other.width, e.width, 0.3)
                    && close(other.sill, e.sill, 0.01)
                    && other.stairs == e.stairs
                    && other.kind == e.kind
            });
            assert!(same, "{e:?} at {at:?} to {dir:?} in {}", context());
        }
    }
}

/// Adds an upright prism over the counter-clockwise `plan` as a component.
fn add_prism(meshes: &mut Meshes, plan: &[(f32, f32)], low: f32, high: f32) {
    let mesh = &mut meshes.collision;
    let first = u32::try_from(mesh.positions.len()).unwrap();
    let first_triangle = u32::try_from(mesh.triangles.len()).unwrap();
    let n = u32::try_from(plan.len()).unwrap();
    for y in [low, high] {
        mesh.positions.extend(plan.iter().map(|(x, z)| [*x, y, *z]));
    }
    for i in 0..n {
        let next = (i + 1) % n;
        mesh.triangles.extend([
            [first + i, first + next, first + n + next],
            [first + i, first + n + next, first + n + i],
            [first, first + i, first + next],
            [first + n, first + n + i, first + n + next],
        ]);
    }
    let last = u32::try_from(mesh.triangles.len()).unwrap();
    mesh.selections.push(Selection::new(
        format!("Component{first}"),
        Vec::new(),
        (first_triangle..last).collect(),
    ));
}

/// Adds a level floor over the convex `plan`.
fn add_floor(meshes: &mut Meshes, plan: &[(f32, f32)], y: f32) {
    let mesh = meshes.roadway.get_or_insert_default();
    let first = u32::try_from(mesh.positions.len()).unwrap();
    mesh.positions.extend(plan.iter().map(|(x, z)| [*x, y, *z]));
    let n = u32::try_from(plan.len()).unwrap();
    mesh.triangles
        .extend((1..n - 1).map(|i| [first, first + i, first + i + 1]));
}

/// The house of [`walls`] without its south wall.
fn shed_walls() -> Vec<Block> {
    let mut walls = walls(false);
    walls.drain(2..4);
    walls
}

/// A house of 10 m x 6 m whose south-east corner is cut off: there it is open, 2.8 m wide.
fn open_corner() -> Meshes {
    let mut model = house(
        &[
            wall(-5.0, -3.0, -5.0, 3.0),
            wall(-5.0, 3.0, 5.0, 3.0),
            wall(-5.0, -3.0, 2.9, -3.0),
            wall(5.0, -0.9, 5.0, 3.0),
        ],
        &[],
        &[],
    );
    let plan = [
        (-5.0, -3.0),
        (3.0, -3.0),
        (5.0, -1.0),
        (5.0, 3.0),
        (-5.0, 3.0),
    ];
    add_prism(&mut model, &plan, 2.8, 3.2);
    add_floor(&mut model, &plan, 0.1);
    model
}

/// A cowshed of 24 m x 8 m, open to the south, with a post every 4 m.
fn cowshed() -> Vec<Block> {
    let mut walls = vec![
        wall(-12.0, -4.0, -12.0, 4.0),
        wall(12.0, -4.0, 12.0, 4.0),
        wall(-12.0, 4.0, 12.0, 4.0),
        roof(-12.4, -4.4, 12.4, 4.4),
    ];
    walls.extend([-8.0, -4.0, 0.0, 4.0, 8.0].map(|x| wall(x, -4.0, x, -4.0)));
    walls
}

const COWSHED_FLOOR: [f32; 5] = [-11.9, -4.0, 11.9, 3.9, 0.1];

#[test]
fn the_place_of_a_shed_does_not_matter() {
    let shed = house(&shed_walls(), &[], &[FLOOR]);
    assert_the_place_does_not_matter("shed", &shed, 1);
}

#[test]
fn the_place_of_an_open_corner_does_not_matter() {
    let model = open_corner();
    assert_the_place_does_not_matter("corner", &model, 1);

    let entrance = &shape_of(&model).unwrap().entrances[0];
    let half = 0.5_f64.sqrt();
    assert!(
        is_at(entrance, (4.0, -2.0), (half, -half), 0.3),
        "{entrance:?}"
    );
    assert!(close(entrance.width, 2.8, 0.35), "{entrance:?}");
}

#[test]
fn the_place_of_a_roof_on_posts_does_not_matter() {
    let post = |x: f32, z: f32| wall(x, z, x, z);
    let posts = [
        post(-5.0, -3.0),
        post(5.0, -3.0),
        post(-5.0, 3.0),
        post(5.0, 3.0),
        roof(-5.1, -3.1, 5.1, 3.1),
    ];
    let model = house(&posts, &[], &[[-5.0, -3.0, 5.0, 3.0, 0.1]]);
    assert_the_place_does_not_matter("posts", &model, 4);
}

#[test]
fn the_place_of_a_house_with_doors_does_not_matter() {
    let doors = [
        ("doors1", door(0.0, -3.0, 0.1)),
        ("doors2", door(0.0, 3.0, 0.1)),
    ];
    let model = house(&walls(true), &doors, &[FLOOR]);
    assert_the_place_does_not_matter("doors", &model, 2);
    let model = house(&walls(true), &[], &[FLOOR]);
    assert_the_place_does_not_matter("doorways", &model, 2);
}

#[test]
fn a_side_with_posts_is_one_opening() {
    let model = house(&cowshed(), &[], &[COWSHED_FLOOR]);
    assert_the_place_does_not_matter("cowshed", &model, 1);

    let entrance = &shape_of(&model).unwrap().entrances[0];
    assert!(
        is_at(entrance, (0.0, -4.0), (0.0, -1.0), 0.3),
        "{entrance:?}"
    );
    assert!(close(entrance.width, 23.8, 0.4), "{entrance:?}");
}

#[test]
fn bays_with_walls_between_them_are_an_opening_each() {
    let mut walls = cowshed();
    walls.extend([-4.0, 4.0].map(|x| wall(x, -4.0, x, 4.0)));
    let model = house(&walls, &[], &[COWSHED_FLOOR]);
    assert_the_place_does_not_matter("bays", &model, 3);
}

#[test]
fn a_door_upstairs_is_no_door_of_the_carport_under_it() {
    // a house of two storeys; under the upper one is a covered place of 4 m x 3 m with a floor, open to the south
    let storey = [
        Block([-5.0, -1.0, 0.0], [5.0, 2.9, 5.0]),
        Block([-2.2, -1.0, -3.0], [-2.0, 2.9, 0.0]),
        Block([2.0, -1.0, -3.0], [2.2, 2.9, 0.0]),
        Block([-2.2, 2.7, -3.0], [2.2, 3.0, 0.0]),
        Block([-5.0, 2.9, 0.0], [-0.5, 6.0, 0.2]),
        Block([0.5, 2.9, 0.0], [5.0, 6.0, 0.2]),
        Block([-5.0, 2.9, 4.8], [5.0, 6.0, 5.0]),
        Block([-5.0, 2.9, 0.0], [-4.8, 6.0, 5.0]),
        Block([4.8, 2.9, 0.0], [5.0, 6.0, 5.0]),
    ];
    // rooms at the back, larger than the carport and closed at its height
    let mut walls = storey.to_vec();
    walls[0] = Block([-5.0, -1.0, 0.0], [5.0, 2.9, 0.2]);
    walls.extend([
        Block([-5.0, -1.0, 4.8], [5.0, 2.9, 5.0]),
        Block([-5.0, -1.0, 0.0], [-4.8, 2.9, 5.0]),
        Block([4.8, -1.0, 0.0], [5.0, 2.9, 5.0]),
        Block([-5.0, 2.7, 0.0], [5.0, 3.0, 5.0]),
    ]);
    let floors = [[-2.0, -3.0, 2.0, 0.0, 0.1], [-4.8, 0.2, 4.8, 4.8, 3.0]];
    let shape = shape(&walls, &[("doors1", door(0.0, 0.1, 3.0))], &floors);

    let kinds: Vec<EntranceKind> = shape.entrances.iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [EntranceKind::Door, EntranceKind::Opening]);
    assert!(close(shape.entrances[1].sill, 0.1, 1e-3), "{shape:?}");
    assert!(shape.enterable);
}

#[test]
fn a_slab_in_front_of_the_door_is_no_stairs() {
    let of = |slab: f32| {
        let mut walls = walls(false);
        walls.push(Block([-1.0, -1.0, -5.0], [1.0, slab, -3.1]));
        let floors = [[-4.9, -2.9, 4.9, 2.9, 0.91], [-1.0, -5.0, 1.0, -3.1, slab]];
        let shape = shape(&walls, &[("doors1", door(0.0, -3.0, 0.91))], &floors);
        assert_eq!(shape.entrances.len(), 1, "{:?}", shape.entrances);
        shape.entrances[0].stairs
    };
    assert!(!of(0.9));
    assert!(!of(0.8));
    // a step of 0.2 m under the sill, but not one too low to get in from
    assert!(of(0.7));
    assert!(of(0.45));
    assert!(!of(0.35));
    assert!(!of(0.1));
}

#[test]
fn a_floor_that_is_not_quite_level_has_no_stairs() {
    let model = house(&shed_walls(), &[], &[[-4.9, -2.9, 4.9, 2.9, 0.5]]);
    let still = Place {
        mirrored: false,
        turn: 0.0,
        by: (0.0, 0.0),
    };
    let mut random = Random(7);
    for _ in 0..20 {
        let shape = shape_of(&still.put(&model, 0.002, &mut random)).unwrap();
        assert!(!shape.entrances[0].stairs, "{shape:?}");
    }
}

#[test]
fn a_post_or_a_partition_behind_an_opening_leaves_it_an_opening() {
    // each stands about 1 m behind the middle of the open side
    let post = wall(0.0, -2.0, 0.0, -2.0);
    let partition = wall(-1.5, -1.9, 1.5, -1.9);
    let along = wall(0.0, -2.1, 0.0, 3.0);
    for inside in [post, partition, along] {
        let mut walls = shed_walls();
        walls.push(inside);
        let shape = shape(&walls, &[], &[FLOOR]);
        assert_eq!(shape.entrances.len(), 1, "{:?}", shape.entrances);
        assert!(shape.enterable);
    }
}

#[test]
fn a_gap_of_a_metre_is_wide_enough_wherever_it_is() {
    for i in 0..60_u8 {
        let by = f32::from(i) * 0.005;
        // the gap moves along the wall, and the gable moves the raster
        let walls = [
            wall(-5.0, -3.0, -5.0, 3.0),
            wall(5.0, -3.0, 5.0, 3.0),
            wall(-5.0, 3.0, 5.0, 3.0),
            wall(-5.0, -3.0, -0.6 + by, -3.0),
            wall(0.6 + by, -3.0, 5.0, -3.0),
            roof(-5.1, -3.1, 5.1 + 2.0 * by, 3.1),
        ];
        let shape = shape(&walls, &[], &[FLOOR]);
        let [entrance] = &shape.entrances[..] else {
            panic!("{by}: {:?}", shape.entrances);
        };
        assert!(close(entrance.width, 1.0, 0.05), "{by}: {entrance:?}");
        assert!(
            is_at(entrance, (f64::from(by), -3.0), (0.0, -1.0), 0.2),
            "{by}: {entrance:?}"
        );
    }
}

#[test]
fn a_gap_too_narrow_to_walk_through_is_no_opening() {
    let mut walls = walls(false);
    walls[2] = wall(-5.0, -3.0, -0.45, -3.0);
    walls[3] = wall(0.45, -3.0, 5.0, -3.0);
    let shape = shape(&walls, &[], &[FLOOR]);
    assert_eq!(shape.entrances, []);
}

#[test]
fn a_door_that_is_a_sheet_shuts_the_house() {
    let sheet = Block([-0.5, 0.1, -3.0], [0.5, 2.1, -3.0]);
    let shape = shape(&walls(false), &[("doors1", sheet)], &[FLOOR]);
    let [entrance] = &shape.entrances[..] else {
        panic!("{:?}", shape.entrances);
    };
    assert_eq!(entrance.kind, EntranceKind::Door);
    assert!(close(entrance.width, 1.0, 0.01), "{entrance:?}");
}

#[test]
fn a_long_hall_has_a_shape() {
    for length in [290.0_f32, 299.0] {
        let half = length / 2.0;
        let walls = [
            wall(-half, -3.0, half, -3.0),
            wall(-half, 3.0, half, 3.0),
            wall(-half, -3.0, -half, 3.0),
            roof(-half, -3.0, half, 3.0),
        ];
        let shape = shape(&walls, &[], &[[-half, -2.9, half, 2.9, 0.1]]);
        assert_eq!(shape.entrances.len(), 1, "{:?}", shape.entrances);
    }
}

#[test]
fn a_vertex_too_far_out_with_the_centre_is_an_error() {
    let read = |vertex: f32, centre: [f32; 3], axis: usize| {
        let mut mesh = collision(&walls(false), &[]);
        mesh.vertices[0][axis] = vertex;
        Meshes::read(&model_bytes_with_meshes(Some(&mesh), None, centre, true))
    };
    for axis in 0..3 {
        let mut centre = [0.0; 3];
        centre[axis] = 600.0;
        assert!(read(600.0, centre, axis).is_err(), "axis {axis}");
        assert!(read(300.0, centre, axis).is_ok(), "axis {axis}");
    }
}

#[test]
fn a_niche_is_left_out_when_there_is_a_door() {
    // the house with a door in the south, and a block in the north with a niche of 0.6 m under the same roof
    let mut walls = walls(false);
    walls.extend([
        Block([-5.0, -1.0, 3.1], [-0.8, 3.0, 3.7]),
        Block([0.8, -1.0, 3.1], [5.0, 3.0, 3.7]),
        roof(-5.1, 3.0, 5.1, 3.7),
    ]);
    let floors = [FLOOR, [-0.8, 3.1, 0.8, 3.7, 0.1]];
    let with_door = shape(&walls, &[("doors1", door(0.0, -3.0, 0.1))], &floors);
    let kinds: Vec<EntranceKind> = with_door.entrances.iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [EntranceKind::Door]);

    // without a door the niche is all there is
    walls.push(wall(-0.6, -3.0, 0.6, -3.0));
    let without = shape(&walls, &[], &floors);
    assert_eq!(without.entrances.len(), 1, "{:?}", without.entrances);
    assert!(close(without.entrances[0].dir.1, 1.0, 1e-6));
    assert!(!without.enterable);
}

#[test]
fn a_floor_far_under_the_sill_does_not_make_a_house_enterable() {
    let of = |floor: f32| {
        let floor = [-4.9, -2.9, 4.9, 2.9, floor];
        shape(&walls(false), &[("doors1", door(0.0, -3.0, 0.9))], &[floor]).enterable
    };
    assert!(of(0.9));
    assert!(of(0.35));
    assert!(!of(0.25));
    assert!(of(1.45));
    assert!(!of(1.55));
}

#[test]
fn a_crack_in_a_wall_lets_nobody_in() {
    // the north wall has a gap of 0.3 m
    let mut walls = walls(false);
    walls.pop();
    walls.extend([wall(-5.0, 3.0, 1.9, 3.0), wall(2.4, 3.0, 5.0, 3.0)]);
    let shape = shape(&walls, &[("doors1", door(0.0, -3.0, 0.1))], &[FLOOR]);
    let kinds: Vec<EntranceKind> = shape.entrances.iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [EntranceKind::Door], "{:?}", shape.entrances);
}

#[test]
fn a_low_shop_window_is_no_way_in() {
    let mut walls = walls(false);
    walls.pop();
    walls.extend([
        wall(-5.0, 3.0, -2.1, 3.0),
        wall(2.1, 3.0, 5.0, 3.0),
        Block([-2.1, -1.0, 2.9], [2.1, 0.65, 3.1]),
    ]);
    let shape = shape(&walls, &[("doors1", door(0.0, -3.0, 0.1))], &[FLOOR]);
    let kinds: Vec<EntranceKind> = shape.entrances.iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [EntranceKind::Door], "{:?}", shape.entrances);
}

#[test]
fn a_landing_open_at_its_sides_leads_in() {
    // in front of the gap in the south wall is a roofed landing with a wall ahead: one comes from the sides
    let mut walls = walls(false);
    walls.extend([wall(-0.8, -4.6, 0.8, -4.6), roof(-0.8, -4.7, 0.8, -3.0)]);
    let floors = [FLOOR, [-0.7, -4.5, 0.7, -2.9, 0.1]];
    let shape = shape(&walls, &[], &floors);
    assert!(shape.enterable, "{shape:?}");
    let mut sides: Vec<bool> = shape.entrances.iter().map(|e| e.dir.0 > 0.9).collect();
    sides.sort_unstable();
    assert_eq!(sides, [false, true], "{:?}", shape.entrances);
}

#[test]
fn a_strip_of_floor_under_a_beam_is_no_niche() {
    let gate = [
        wall(-5.0, 0.0, -5.0, 0.0),
        wall(5.0, 0.0, 5.0, 0.0),
        wall(-5.0, 3.0, 5.0, 3.0),
        Block([-5.0, 3.0, -0.2], [5.0, 3.3, 0.2]),
    ];
    let shape = shape(&gate, &[], &[[-5.0, -2.0, 5.0, 2.0, 0.1]]);
    assert_eq!(shape.entrances, []);
}

#[test]
fn a_raised_floor_beside_a_low_yard_is_no_wall() {
    // the house stands on a slab of 0.6 m; a yard of 200 m2 at the zero belongs to the model
    for (slab, yard) in [(0.6, 0.0), (1.0, 0.0), (1.5, 0.1)] {
        let mut walls = walls(false);
        walls.push(Block([-5.1, -1.0, -3.1], [5.1, slab, 3.1]));
        walls[4] = Block([-5.1, slab + 2.7, -3.1], [5.1, slab + 3.0, 3.1]);
        for wall in &mut walls[..4] {
            wall.1[1] = slab + 2.7;
        }
        walls[5].1[1] = slab + 2.7;
        let floors = [[-4.9, -2.9, 4.9, 2.9, slab], [-5.0, -23.0, 5.0, -3.1, yard]];
        let shape = shape(&walls, &[], &floors);

        let slab = f64::from(slab);
        assert!(
            shape.floor.is_some_and(|floor| close(floor, slab, 1e-3)),
            "{slab}: {:?}",
            shape.floor
        );
        let [entrance] = &shape.entrances[..] else {
            panic!("{slab}: {:?}", shape.entrances);
        };
        assert!(
            is_at(entrance, (0.0, -3.0), (0.0, -1.0), 0.2),
            "{entrance:?}"
        );
        assert!(close(entrance.width, 1.0, 0.05), "{entrance:?}");
        assert!(close(entrance.sill, slab, 1e-3), "{entrance:?}");
        assert!(shape.enterable);
    }
}

#[test]
fn a_doorway_over_a_high_threshold_leads_in() {
    // outside a landing at 0.85 m, inside a floor at the zero, and the wall goes on under the gap up to 0.85 m
    let mut walls = walls(false);
    walls.extend([
        Block([-0.6, -1.0, -3.1], [0.6, 0.85, -2.9]),
        Block([-0.8, -1.0, -4.5], [0.8, 0.85, -3.1]),
    ]);
    let floors = [
        [-4.9, -2.8, 4.9, 2.9, 0.0],
        [-0.5, -3.1, 0.5, -2.8, 0.86],
        [-0.8, -4.5, 0.8, -3.1, 0.85],
        [-0.8, -4.9, 0.8, -4.5, 0.4],
    ];
    let shape = shape(&walls, &[], &floors);
    let [entrance] = &shape.entrances[..] else {
        panic!("{:?}", shape.entrances);
    };
    assert!(
        is_at(entrance, (0.0, -3.0), (0.0, -1.0), 0.2),
        "{entrance:?}"
    );
    assert!(entrance.stairs, "{entrance:?}");
    assert!(shape.enterable);
}

#[test]
fn a_window_over_a_raised_floor_is_no_way_in() {
    let mut walls = walls(false);
    walls.extend([
        Block([-5.1, -1.0, -3.1], [5.1, 0.6, 3.1]),
        Block([-0.6, 0.6, -3.1], [0.6, 1.3, -2.9]),
    ]);
    let floors = [[-4.9, -2.9, 4.9, 2.9, 0.6], [-5.0, -23.0, 5.0, -3.1, 0.0]];
    let shape = shape(&walls, &[], &floors);
    assert!(!shape.enterable, "{shape:?}");
    assert!(shape.floor.is_some_and(|floor| close(floor, 0.6, 1e-3)));
}

#[test]
fn a_thick_window_sill_and_rubble_are_no_raised_floor() {
    // a wall 0.5 m thick with a window over 1 m, and a heap of rubble that slopes, both with a floor on top
    let mut walls = walls(true);
    walls.extend([
        Block([-0.6, -1.0, -3.3], [0.6, 1.0, -2.8]),
        Block([-0.7, -1.0, 2.7], [0.7, 1.0, 5.5]),
    ]);
    let mut model = house(
        &walls,
        &[],
        &[[-4.9, -2.8, 4.9, 2.7, 0.0], [-0.5, -3.3, 0.5, -2.8, 1.0]],
    );
    let road = model.roadway.as_mut().unwrap();
    let first = u32::try_from(road.positions.len()).unwrap();
    let corners = [
        [-0.7, 0.9, 2.7],
        [0.7, 1.2, 2.7],
        [0.7, 0.9, 5.5],
        [-0.7, 1.2, 5.5],
    ];
    road.positions.extend(corners);
    road.triangles
        .extend([[0, 2, 1], [0, 3, 2]].map(|face| face.map(|corner| first + corner)));
    let shape = shape_of(&model).unwrap();
    assert!(!shape.enterable, "{:?}", shape.entrances);
}

#[test]
fn the_floor_behind_a_door_counts_under_a_low_roof() {
    let mut walls = walls(false);
    for wall in &mut walls {
        wall.1[1] = 2.2;
    }
    walls[4] = Block([-5.1, 2.1, -3.1], [5.1, 2.3, 3.1]);
    let shape = shape(&walls, &[("Doors1", door(0.0, -3.0, 0.1))], &[FLOOR]);
    assert!(shape.enterable);
    let floor = f64::from(FLOOR[4]);
    assert!(
        shape.floor.is_some_and(|it| close(it, floor, 1e-3)),
        "{:?}",
        shape.floor
    );
}

/// A dock 1.2 m high and 2.5 m deep before the south wall (z = -3), under a roof, with nothing to climb it.
fn dock() -> ([Block; 2], [f32; 5]) {
    (
        [
            Block([-5.1, -1.0, -5.6], [5.1, 1.2, -3.1]),
            roof_over_dock(),
        ],
        [-5.1, -5.6, 5.1, -3.1, 1.2],
    )
}

fn roof_over_dock() -> Block {
    Block([-5.1, 4.0, -5.6], [5.1, 4.2, -3.0])
}

/// The walls of a house of 10 m x 6 m that is `high`, with a gap of 1 m in the south wall from `south` up and,
/// if `north`, one in the north wall down to the ground.
fn tall_walls(high: f32, south: Option<f32>, north: bool) -> Vec<Block> {
    let mut all = walls(north);
    for wall in &mut all {
        if wall.0[1] < 0.0 {
            wall.1[1] = high;
        } else {
            *wall = Block([-5.1, high, -3.1], [5.1, high + 0.3, 3.1]);
        }
    }
    let top = south.unwrap_or(high);
    all.push(Block([-0.6, -1.0, -3.1], [0.6, top, -2.9]));
    all
}

#[test]
fn a_dock_before_a_closed_house_is_no_way_in() {
    let (blocks, floor) = dock();
    let mut walls = tall_walls(4.0, None, false);
    walls.extend(blocks);
    let shape = shape(&walls, &[], &[FLOOR, floor]);
    assert_eq!(shape.entrances, []);
    assert!(!shape.enterable);
}

#[test]
fn a_dock_that_goes_on_beyond_its_roof_is_no_way_in() {
    let mut walls = tall_walls(4.0, None, true);
    walls.extend([
        Block([-5.1, -1.0, -7.6], [5.1, 1.2, -3.1]),
        roof_over_dock(),
    ]);
    let shape = shape(&walls, &[], &[FLOOR, [-5.1, -7.6, 5.1, -3.1, 1.2]]);
    let [entrance] = &shape.entrances[..] else {
        panic!("{:?}", shape.entrances);
    };
    assert!(is_at(entrance, (0.0, 3.0), (0.0, 1.0), 0.2), "{entrance:?}");
}

#[test]
fn a_niche_over_a_high_terrace_still_shows_the_front() {
    // a closed house with a roof over the wall, 0.6 m deep, and a terrace of 1.2 m that goes on for 4 m
    let mut walls = tall_walls(4.0, None, false);
    walls.extend([
        Block([-5.1, -1.0, -7.1], [5.1, 1.2, -3.1]),
        Block([-1.0, 4.0, -3.7], [1.0, 4.2, -3.0]),
    ]);
    let shape = shape(&walls, &[], &[FLOOR, [-5.1, -7.1, 5.1, -3.1, 1.2]]);
    let [entrance] = &shape.entrances[..] else {
        panic!("{:?}", shape.entrances);
    };
    assert!(close(entrance.dir.1, -1.0, 1e-6), "{entrance:?}");
    assert!(!shape.enterable);
}

#[test]
fn the_edge_of_a_dock_is_left_out_when_there_is_another_way_in() {
    let (blocks, floor) = dock();
    let mut walls = tall_walls(4.0, None, true);
    walls.extend(blocks);
    let shape = shape(&walls, &[], &[FLOOR, floor]);
    let [entrance] = &shape.entrances[..] else {
        panic!("{:?}", shape.entrances);
    };
    assert!(is_at(entrance, (0.0, 3.0), (0.0, 1.0), 0.2), "{entrance:?}");
    assert!(shape.enterable);
}

#[test]
fn a_high_edge_that_is_the_only_way_in_is_kept() {
    // the floor of the house is as high as the dock, and there is a gap between them
    let (blocks, floor) = dock();
    let mut walls = tall_walls(4.0, Some(1.2), false);
    walls.extend(blocks);
    walls.push(Block([-5.0, -1.0, -3.0], [5.0, 1.2, 3.0]));
    let shape = shape(&walls, &[], &[[-4.9, -3.1, 4.9, 2.9, 1.2], floor]);
    assert!(shape.enterable);
    assert_ne!(shape.entrances, []);
    for entrance in &shape.entrances {
        assert!(close(entrance.sill, 1.2, 1e-3), "{entrance:?}");
        assert!(!entrance.stairs, "{entrance:?}");
    }
}

#[test]
fn steps_at_the_side_of_a_landing_are_its_stairs() {
    // a landing under a roof before the south wall, with a gap to the house; the steps are at its west side
    let mut walls = tall_walls(4.0, Some(0.9), false);
    walls.extend([
        Block([-5.0, -1.0, -3.0], [5.0, 0.9, 3.0]),
        Block([-0.9, -1.0, -4.5], [0.9, 0.9, -3.1]),
        Block([-0.9, 4.0, -4.5], [0.9, 4.2, -3.0]),
        Block([-1.3, -1.0, -4.5], [-0.9, 0.6, -3.1]),
        Block([-1.7, -1.0, -4.5], [-1.3, 0.3, -3.1]),
    ]);
    let floors = [
        [-4.9, -3.1, 4.9, 2.9, 0.9],
        [-0.9, -4.5, 0.9, -3.1, 0.9],
        [-1.3, -4.5, -0.9, -3.1, 0.6],
        [-1.7, -4.5, -1.3, -3.1, 0.3],
    ];
    let shape = shape(&walls, &[], &floors);
    assert!(shape.enterable);
    assert_ne!(shape.entrances, []);
    assert!(
        shape.entrances.iter().all(|e| e.stairs),
        "{:?}",
        shape.entrances
    );
}

/// A house with a door at 0.7 m behind a porch 3 m deep and under a roof, and `steps` (x0, z0, x1, z1, height).
fn house_with_a_porch(steps: &[[f32; 5]]) -> BuildingShape {
    let mut walls = tall_walls(4.0, Some(0.7), false);
    walls.extend([
        Block([-2.0, -1.0, -6.1], [2.0, 0.7, -3.1]),
        Block([-2.0, 4.0, -6.1], [2.0, 4.2, -3.0]),
    ]);
    walls.extend(
        steps
            .iter()
            .map(|[x0, z0, x1, z1, y]| Block([*x0, -1.0, *z0], [*x1, *y, *z1])),
    );
    let mut floors = vec![[-4.9, -2.9, 4.9, 2.9, 0.7], [-2.0, -6.1, 2.0, -3.1, 0.7]];
    floors.extend(steps);
    shape(&walls, &[("doors1", door(0.0, -3.0, 0.7))], &floors)
}

#[test]
fn the_steps_of_a_deep_porch_are_the_stairs_of_its_door() {
    let front = [[-0.8, -6.5, 0.8, -6.1, 0.4], [-0.8, -6.9, 0.8, -6.5, 0.2]];
    let side = [[2.0, -5.9, 2.4, -4.9, 0.4], [2.4, -5.9, 2.8, -4.9, 0.2]];
    for (steps, stairs) in [(&front[..], true), (&side[..], true), (&[], false)] {
        let shape = house_with_a_porch(steps);
        let [door] = &shape.entrances[..] else {
            panic!("{:?}", shape.entrances);
        };
        assert_eq!(door.kind, EntranceKind::Door);
        assert_eq!(door.stairs, stairs, "{steps:?}");
    }
}

#[test]
fn steps_at_the_back_door_are_not_those_of_the_front_door() {
    let mut walls = tall_walls(4.0, Some(0.7), true);
    let steps = [[-0.8, 3.1, 0.8, 3.5, 0.4], [-0.8, 3.5, 0.8, 3.9, 0.2]];
    walls.extend([
        Block([-0.6, -1.0, 2.9], [0.6, 0.7, 3.1]),
        Block([-2.0, -1.0, -6.1], [2.0, 0.7, -3.1]),
        Block([-0.8, -1.0, 3.1], [0.8, 0.4, 3.5]),
        Block([-0.8, -1.0, 3.5], [0.8, 0.2, 3.9]),
    ]);
    let doors = [
        ("doors1", door(0.0, -3.0, 0.7)),
        ("doors2", door(0.0, 3.0, 0.7)),
    ];
    let floors = [
        [-4.9, -3.1, 4.9, 3.1, 0.7],
        [-2.0, -6.1, 2.0, -3.1, 0.7],
        steps[0],
        steps[1],
    ];
    let shape = shape(&walls, &doors, &floors);
    let [front, back] = &shape.entrances[..] else {
        panic!("{:?}", shape.entrances);
    };
    assert!(front.dir.1 < 0.0 && !front.stairs, "{front:?}");
    assert!(back.dir.1 > 0.0 && back.stairs, "{back:?}");
}

#[test]
fn a_low_floor_under_an_upper_door_is_no_stairs() {
    let mut walls = tall_walls(6.0, Some(3.0), false);
    walls.push(Block([-2.0, -1.0, -6.1], [2.0, 0.5, -3.1]));
    let floors = [[-4.9, -2.9, 4.9, 2.9, 3.0], [-2.0, -6.1, 2.0, -3.1, 0.5]];
    let shape = shape(&walls, &[("doors1", door(0.0, -3.0, 3.0))], &floors);
    let [door] = &shape.entrances[..] else {
        panic!("{:?}", shape.entrances);
    };
    assert!(!door.stairs, "{door:?}");
}

#[test]
fn a_lod_of_an_infinite_resolution_is_not_the_geometry_lod() {
    let mut model = P3D::new(0x101);
    model
        .lods
        .push(mlod_lod(f32::INFINITY, &collision(&walls(false), &[])));
    assert_eq!(Meshes::of_mlod(&model).unwrap(), None);
}

#[test]
fn a_skipped_triangle_does_not_hide_a_door() {
    // a door that stands open to the front: it is no part of the outline of the walls
    let open = Block([-0.55, 0.0, -4.0], [-0.45, 2.0, -3.0]);
    let mut model = house(&walls(false), &[("doors1", open)], &[FLOOR]);
    let outline = shape_of(&model).unwrap().outline;
    assert!(outline.iter().all(|p| p.1 > -3.5), "{outline:?}");
    // 8 triangles of the part of the door name 16 corners of walls and one that is not there
    let first = u32::try_from(model.collision.triangles.len()).unwrap();
    model
        .collision
        .triangles
        .extend((0..8).map(|i| [2 * i, 2 * i + 1, u32::MAX]));
    let part = model
        .collision
        .selections
        .iter_mut()
        .rfind(|s| s.name.starts_with("Component"))
        .unwrap();
    part.triangles.extend(first..first + 8);
    assert_eq!(shape_of(&model).unwrap().outline, outline);
}

#[test]
fn a_door_of_skipped_triangles_is_no_door() {
    let mut model = house(&walls(false), &[], &[FLOOR]);
    let shape = shape_of(&model).unwrap();
    // each triangle names two corners of the first wall and one that is not there
    let first = u32::try_from(model.collision.triangles.len()).unwrap();
    model
        .collision
        .triangles
        .extend((0..4).map(|i| [2 * i, 2 * i + 1, u32::MAX]));
    model.collision.selections.push(Selection::new(
        "doors1",
        Vec::new(),
        (first..first + 4).collect(),
    ));
    assert_eq!(shape_of(&model).unwrap(), shape);
}

#[test]
fn a_part_named_very_often_is_given_up() {
    // 500 parts share the same 60,000 triangles: a small file, 30 million triangles
    let mut model = house(&walls(false), &[], &[FLOOR]);
    let first = u32::try_from(model.collision.triangles.len()).unwrap();
    model
        .collision
        .triangles
        .extend(std::iter::repeat_n([0, 1, 2], 60_000));
    for i in 0..500 {
        model.collision.selections.push(Selection::new(
            format!("Component{}", 100 + i),
            Vec::new(),
            (first..first + 60_000).collect(),
        ));
    }
    assert!(is_given_up(&model));
}

#[test]
fn a_door_of_many_vertices_is_given_up() {
    // 500 selections of one door list the same 60,000 vertices and no face: 30 million vertices
    let mut model = house(&walls(false), &[], &[FLOOR]);
    for _ in 0..500 {
        model.collision.selections.push(Selection::new(
            "doors1",
            [0, 1, 2].repeat(20_000),
            Vec::new(),
        ));
    }
    assert!(is_given_up(&model));
}

#[test]
fn a_mesh_over_the_limit_has_no_components() {
    // 500 parts list the same 60,000 triangles: 30 million triangles, before or after the parts of the house
    let house = house(&walls(false), &[], &[]).collision;
    let large = vec![Selection::new("Component99", Vec::new(), [0, 1, 2].repeat(20_000)); 500];
    let parts = house.selections.clone();
    for selections in [[parts.clone(), large.clone()], [large, parts]] {
        let mut mesh = house.clone();
        mesh.selections = selections.concat();
        assert!(
            !mesh.has_components(),
            "{} is first",
            mesh.selections[0].name
        );
    }
}

#[test]
fn a_model_with_many_large_parts_is_given_up() {
    // 2000 plates over 280 m x 280 m, one over the other: each covers the whole raster
    let mut model = house(&walls(false), &[], &[FLOOR]);
    let plate = [
        (-140.0, -140.0),
        (140.0, -140.0),
        (140.0, 140.0),
        (-140.0, 140.0),
    ];
    for _ in 0..2000 {
        add_prism(&mut model, &plate, 0.0, 5.0);
    }
    assert!(is_given_up(&model));
}

#[test]
fn many_small_floors_cost_no_more_than_their_area() {
    // 1000 patches of 0.6 m under one roof of 60 m: a place each, but no limit is hit
    let mut model = house(&[roof(-30.0, -30.0, 30.0, 30.0)], &[], &[]);
    add_prism(
        &mut model,
        &[(-30.0, 29.0), (30.0, 29.0), (30.0, 30.0), (-30.0, 30.0)],
        0.0,
        3.0,
    );
    for i in 0..1000_u16 {
        let (x, z) = (
            f32::from(i % 40) * 1.4 - 28.0,
            f32::from(i / 40) * 1.4 - 28.0,
        );
        let plan = [(x, z), (x + 0.6, z), (x + 0.6, z + 0.6), (x, z + 0.6)];
        add_floor(&mut model, &plan, 0.1);
    }
    let shape = building_shape(&model).unwrap().unwrap();
    assert!(shape.entrances.len() < 10, "{}", shape.entrances.len());
}

#[test]
fn a_part_with_very_many_corners_is_given_up() {
    let circle: Vec<(f32, f32)> = (0..60_000_u16)
        .map(|i| (f32::from(i) / 60_000.0 * std::f32::consts::TAU).sin_cos())
        .map(|(sin, cos)| (140.0 * cos, 140.0 * sin))
        .collect();
    let mut model = house(&walls(false), &[], &[FLOOR]);
    for _ in 0..4 {
        add_prism(&mut model, &circle, 0.0, 5.0);
    }
    assert!(is_given_up(&model));
}

#[test]
fn a_mesh_error_names_the_lod() {
    let good = collision(&walls(false), &[]);
    let mut bad = good.clone();
    bad.faces[3] = vec![0, 1, 60_000];
    for (geometry, road, lod) in [(&bad, &good, "Geometry"), (&good, &bad, "Roadway")] {
        let bytes = model_bytes_with_meshes(Some(geometry), Some(road), [0.0; 3], false);
        let error = Meshes::read(&bytes).unwrap_err().to_string();
        assert!(error.contains(&format!("the {lod} LOD")), "{error}");
    }
}

#[test]
fn a_model_read_without_its_meshes_is_an_error() {
    let mesh = collision(&walls(false), &[]);
    let bytes = model_bytes_with_meshes(Some(&mesh), None, [0.0; 3], false);
    let model = Odol::read(&mut Cursor::new(&bytes)).unwrap();
    let error = Meshes::of_odol(&model).unwrap_err().to_string();
    assert!(error.contains("was not read"), "{error}");
}

#[test]
fn an_index_past_the_mesh_is_an_error() {
    let mesh = collision(&walls(false), &[]);
    let bytes = model_bytes_with_meshes(Some(&mesh), None, [0.0; 3], false);
    let options = ReadOptions::new().meshes(MeshLods::All);
    let model = Odol::read_with(&mut Cursor::new(&bytes), &options).unwrap();
    assert!(Meshes::of_odol(&model).unwrap().is_some());

    // a model that a caller has changed
    let changed = |change: fn(&mut dayzmake_core::odol::OdolMesh)| {
        let mut model = model.clone();
        change(model.lods[0].mesh.as_mut().unwrap());
        Meshes::of_odol(&model).unwrap_err().to_string()
    };
    let error = changed(|m| m.triangles[0] = [0, 1, 60_000]);
    assert!(error.contains("its collision mesh:"), "{error}");
    assert!(error.contains("a face has a vertex"), "{error}");
    let error = changed(|m| m.selections[0].vertices = vec![60_000]);
    assert!(error.contains("Component01"), "{error}");
    let error = changed(|m| m.selections[0].triangles = vec![60_000]);
    assert!(error.contains("Component01"), "{error}");
}

/// The methods of `f64` whose result is not specified to the last bit: `building` calls `libm` instead, so that
/// its result is the same on every platform.
const UNSPECIFIED: [&str; 5] = [".hypot(", ".atan2(", ".sin_cos(", ".sin()", ".cos()"];

#[test]
fn the_building_finder_uses_no_function_of_unspecified_precision() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("building");
    let mut sources: Vec<std::path::PathBuf> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(std::ffi::OsStr::to_str) == Some("rs"))
        .collect();
    sources.sort();
    // every file, so that a new one is read too
    assert!(sources.len() > 5, "{sources:?}");

    let mut found = Vec::new();
    for path in &sources {
        let text = std::fs::read_to_string(path).unwrap();
        for (number, line) in text.lines().enumerate() {
            for method in UNSPECIFIED {
                if line.contains(method) {
                    let name = path.file_name().unwrap().to_string_lossy();
                    found.push(format!("{}:{}: {method}", name, number + 1));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "the shape of a building must have the same bits on every platform: {found:#?}"
    );
}

/// Category, style, storeys and the path filter of buildings.
mod kinds {
    use dayzmake_core::building::{
        BuildingFilter, BuildingShape, Category, Kind, KindOptions, Rect, Style, kind,
    };

    /// A shape whose outline is a square of `side`, `height` high.
    fn square(side: f64, height: f64) -> BuildingShape {
        let outline = vec![(0.0, 0.0), (side, 0.0), (side, side), (0.0, side)];
        let half = side / 2.0;
        BuildingShape::new(
            Rect::new((half, half), (1.0, 0.0), (half, half)),
            outline,
            height,
        )
    }

    /// The kind of a model of 80 m2 and one storey.
    /// [`kind`] with these options.
    fn by(
        path: &str,
        map: Option<&str>,
        shape: &BuildingShape,
        usage: &[String],
        storeys: Option<u8>,
    ) -> Kind {
        let mut options = KindOptions::default().with_usage(usage.to_vec());
        if let Some(map) = map {
            options = options.with_map(map.to_string());
        }
        if let Some(storeys) = storeys {
            options = options.with_storeys(storeys);
        }
        kind(path, shape, &options)
    }

    #[test]
    fn the_options_are_empty_by_default() {
        let none = KindOptions::default();
        assert_eq!(
            (&none.map, &none.usage[..], none.storeys),
            (&None, &[][..], None)
        );
    }

    #[test]
    fn the_styles_have_keys() {
        let styles = [Style::City, Style::Village, Style::Rural, Style::Any];
        assert_eq!(styles.map(Style::key), ["city", "village", "rural", "any"]);
    }

    #[cfg(feature = "index")]
    #[test]
    fn the_serialized_form_is_the_key() {
        for category in Category::ALL {
            let json = serde_json::to_string(category).unwrap();
            assert_eq!(json, format!("\"{}\"", category.key()));
        }
        for style in [Style::City, Style::Village, Style::Rural, Style::Any] {
            let json = serde_json::to_string(&style).unwrap();
            assert_eq!(json, format!("\"{}\"", style.key()));
        }
    }

    fn of(path: &str) -> Kind {
        by(path, None, &square(80f64.sqrt(), 3.0), &[], None)
    }

    fn category(path: &str, map: Option<&str>, side: f64, storeys: u8) -> Category {
        by(path, map, &square(side, 3.0), &[], Some(storeys)).category
    }

    fn usage(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn the_categories_have_keys_in_their_order() {
        let keys: Vec<&str> = Category::ALL.iter().map(|c| c.key()).collect();
        assert_eq!(
            keys,
            [
                "house",
                "row_house",
                "apartment",
                "shop",
                "office",
                "hotel",
                "church",
                "chapel",
                "school",
                "hospital",
                "fire_station",
                "police",
                "barn",
                "stable",
                "greenhouse",
                "workshop",
                "warehouse",
                "industrial",
                "garage",
                "shed",
                "hut",
                "station",
                "special"
            ]
        );
    }

    #[test]
    fn the_property_counts_before_the_name() {
        let path = r"dz\structures\specific\churches\church1.p3d";
        let with = |map| category(path, Some(map), 9.0, 1);
        assert_eq!(with("chapel"), Category::Chapel);
        assert_eq!(with(" Hospital "), Category::Hospital);
        assert_eq!(with("busstop"), Category::Special);
        assert_eq!(with("house"), Category::Church);
    }

    #[test]
    fn the_name_counts_before_the_folder() {
        for (path, expected) in [
            (r"a\churches\chapel.p3d", Category::Chapel),
            (r"a\industrial\sheds\shed_open2.p3d", Category::Shed),
            (r"a\industrial\farms\cowshed_a.p3d", Category::Stable),
            (r"a\industrial\farms\farm_cowsheda.p3d", Category::Stable),
            (r"a\industrial\farms\barn_metal.p3d", Category::Barn),
            (
                r"a\industrial\mines\mine_building.p3d",
                Category::Industrial,
            ),
            (r"a\residential\stores\village_pub.p3d", Category::Shop),
            (r"a\residential\offices\x.p3d", Category::Office),
            (r"a\residential\misc\public_toilet.p3d", Category::Special),
            (r"a\rail\rail_station.p3d", Category::Station),
            (
                r"a\residential\bus\busstation_building.p3d",
                Category::Special,
            ),
        ] {
            assert_eq!(of(path).category, expected, "{path}");
        }
    }

    #[test]
    fn the_case_and_the_separators_do_not_count() {
        let shape = square(9.0, 3.0);
        let found = by(
            "A/City/Residential/Houses/House_2W01.P3D",
            None,
            &shape,
            &[],
            None,
        );
        assert_eq!(
            found,
            by(
                r"a\city\residential\houses\house_2w01.p3d",
                None,
                &shape,
                &[],
                None
            )
        );
        assert_eq!(
            (found.category, found.style, found.storeys),
            (Category::House, Style::City, 2)
        );
    }

    #[test]
    fn a_military_building_is_special_whatever_its_name() {
        for path in [
            r"a\military\tisy\tisy_garages2.p3d",
            r"a\military\houses\mil_barracks1.p3d",
        ] {
            assert_eq!(of(path).category, Category::Special, "{path}");
        }
    }

    #[test]
    fn a_plant_part_in_an_industrial_folder_is_no_building() {
        for path in [
            r"a\industrial\cementworks\cementworks_conveyor_up1.p3d",
            r"a\industrial\cementworks\cementworks_silobig1a.p3d",
            r"a\industrial\dams\dam_stone_40.p3d",
            r"a\industrial\farms\farm_watertower_small.p3d",
            r"a\industrial\mines\mine_conveyer1_10.p3d",
            r"a\industrial\power\power_vhv_tower.p3d",
            r"a\industrial\smokestacks\smokestack_big.p3d",
        ] {
            assert_eq!(of(path).category, Category::Special, "{path}");
        }
        let path = r"a\industrial\houses\factory_damaged.p3d";
        assert_eq!(of(path).category, Category::Industrial);
    }

    #[test]
    fn house_blocks_are_row_houses_but_not_at_a_corner() {
        let folder = r"a\residential\houseblocks";
        for (file, expected) in [
            ("houseblock_2f1", Category::RowHouse),
            ("houseblock_5f", Category::RowHouse),
            ("houseblock_1f_corner", Category::Special),
            ("houseblock_3f_corner2", Category::Special),
        ] {
            let path = format!(r"{folder}\{file}.p3d");
            let found = by(&path, Some("house"), &square(18.0, 12.0), &[], None);
            assert_eq!(
                (found.category, found.style),
                (expected, Style::City),
                "{path}"
            );
        }
    }

    #[test]
    fn large_or_high_houses_are_apartments() {
        let path = r"a\residential\houses\house_1.p3d";
        // 250 m2, and a little more
        assert_eq!(
            by(path, None, &square(250f64.sqrt() - 1e-9, 3.0), &[], Some(3)).category,
            Category::House
        );
        assert_eq!(category(path, None, 251f64.sqrt(), 1), Category::Apartment);
        assert_eq!(category(path, None, 9.0, 4), Category::Apartment);
    }

    #[test]
    fn known_storeys_decide_about_apartments() {
        let path = r"a\residential\houses\house_a.p3d";
        let high = square(9.0, 13.1);
        let by_rule = by(path, None, &high, &[], None);
        assert_eq!(
            (by_rule.category, by_rule.storeys),
            (Category::Apartment, 4)
        );
        let known = by(path, None, &high, &[], Some(2));
        assert_eq!((known.category, known.storeys), (Category::House, 2));
    }

    #[test]
    fn storeys_are_rounded_and_at_least_one() {
        for (height, expected) in [(2.0, 1), (5.8, 1), (5.9, 2), (10.2, 3), (1e9, 255)] {
            let found = by(r"a\office.p3d", None, &square(9.0, height), &[], None);
            assert_eq!(found.storeys, expected, "{height}");
        }
    }

    #[test]
    fn a_hall_has_one_storey_however_high_it_is() {
        let high = square(9.0, 10.2);
        for name in [
            "church",
            "chapel",
            "barn",
            "cowshed",
            "greenhouse",
            "workshop",
            "warehouse",
            "industrial",
            "garage",
            "shed",
            "hut",
        ] {
            let found = by(&format!(r"a\{name}.p3d"), None, &high, &[], None);
            assert_eq!(found.storeys, 1, "{name}");
            assert_eq!(
                by(&format!(r"a\{name}.p3d"), None, &high, &[], Some(2)).storeys,
                2,
                "{name}"
            );
        }
        for name in ["office", "house", "thing"] {
            assert_eq!(
                by(&format!(r"a\{name}.p3d"), None, &high, &[], None).storeys,
                3,
                "{name}"
            );
        }
    }

    #[test]
    fn the_name_of_a_house_counts_before_its_height() {
        for (stem, expected) in [
            ("house_1w01", 1),
            ("house_2w03_brown", 2),
            ("houseblock_3f_corner1", 4),
            ("houseblock_1f1", 2),
            ("houseblock_5f", 6),
            ("houseblock_2b", 3),
            ("house_0w1", 3),
            ("house_2", 3),
            ("house_22w", 3),
            ("greenhouse_2w", 1),
            ("office_2w", 3),
        ] {
            let found = by(
                &format!(r"a\{stem}.p3d"),
                None,
                &square(9.0, 10.2),
                &[],
                None,
            );
            assert_eq!(found.storeys, expected, "{stem}");
        }
    }

    #[test]
    fn known_storeys_are_at_least_one() {
        let found = by(r"a\office.p3d", None, &square(9.0, 10.2), &[], Some(0));
        assert_eq!(found, Kind::new(Category::Office, Style::Any, 1));
    }

    #[test]
    fn a_new_kind_has_at_least_one_storey() {
        assert_eq!(Kind::new(Category::Shed, Style::Any, 0).storeys, 1);
    }

    #[test]
    fn the_folder_of_houses_can_start_the_path() {
        for path in [r"residential\houses\x.p3d", "Residential/Houses/a/x.p3d"] {
            let found = by(path, None, &square(9.0, 6.0), &[], None);
            assert_eq!(found.category, Category::House, "{path}");
        }
        let found = by(
            r"residential\x\houses.p3d",
            None,
            &square(9.0, 6.0),
            &[],
            None,
        );
        assert_eq!(found.category, Category::Special);
    }

    #[test]
    fn the_style_follows_the_name_then_the_usage() {
        let style =
            |path, names: &[&str]| by(path, None, &square(9.0, 3.0), &usage(names), None).style;
        assert_eq!(style(r"a\city_hall.p3d", &["Village"]), Style::City);
        assert_eq!(style(r"a\x.p3d", &["Village"]), Style::Village);
        assert_eq!(style(r"a\x.p3d", &["Farm"]), Style::Rural);
        assert_eq!(style(r"a\x.p3d", &["Town", "Village"]), Style::Any);
        assert_eq!(style(r"a\x.p3d", &[]), Style::Any);
    }

    #[test]
    fn hospitals_and_stores_with_stairs_are_buildings() {
        let filter = BuildingFilter::default();
        for path in [
            r"DZ\structures\residential\medical\city_hospital.p3d",
            r"dz\structures\residential\stores\city_store_withstairs.p3d",
            r"dz/structures_bliss/residential/houses/house_1w01.p3d",
            // a dam is no damaged variant
            r"dz\structures\industrial\dams\dam_concrete_20.p3d",
        ] {
            assert!(filter.accepts(path), "{path}");
        }
        for path in [
            r"dz\structures\residential\platforms\platform1_stairs_30.p3d",
            r"dz\structures\industrial\pipes\pipe_small_stairs.p3d",
            r"dz\structures\industrial\misc\service_pit.p3d",
            r"dz\structures\specific\castles\castle_stairs.p3d",
            r"dz\structures\industrial\containers\container_1a.p3d",
            r"dz\structures\walls\gate.p3d",
            r"dz\structures\industrial\harbour\boathouse_pierl.p3d",
            r"dz\plants\tree.p3d",
            r"dz\structures\residential\houses\house_1w13_dam.p3d",
            r"dz\structures\residential\houses\house_1w13_snow.p3d",
            r"dz\structures\residential\houses\house_1w13.paa",
        ] {
            assert!(!filter.accepts(path), "{path}");
        }
    }

    #[test]
    fn sakhal_and_nasdara_are_accepted_by_default() {
        let filter = BuildingFilter::default();
        assert_eq!(filter.roots, [r"dz\structures"]);
        assert!(filter.accepts(r"dz\structures_sakhal\residential\houses\house_1.p3d"));
        assert!(filter.accepts(r"dz\structures_takistan\residential\stores\store_street1.p3d"));
    }

    #[test]
    fn roots_limit_the_filter() {
        let filter = BuildingFilter::default().with_roots(vec![r"DZ/Structures\".to_string()]);
        assert!(filter.accepts(r"dz\structures\houses\house.p3d"));
        assert!(!filter.accepts(r"dz\structures_sakhal\houses\house.p3d"));
        // a root is a prefix of the folders, never of the file name
        let filter = BuildingFilter::default().with_roots(vec![r"mod\hou".to_string()]);
        assert!(filter.accepts(r"mod\houses\a.p3d"));
        assert!(!filter.accepts(r"mod\house.p3d"));
        assert!(
            !BuildingFilter::default()
                .with_roots(Vec::new())
                .accepts(r"dz\structures\a.p3d")
        );
    }

    #[test]
    fn a_leading_separator_does_not_count() {
        let path = r"dz\structures\residential\houses\house_1w01.p3d";
        for path in [format!(r"\{path}"), format!("/{}", path.replace('\\', "/"))] {
            assert!(BuildingFilter::default().accepts(&path), "{path}");
            assert_eq!(of(&path), of(&path[1..]), "{path}");
        }
        for root in [r"\dz\structures", "/dz/structures", r"\dz\structures\"] {
            let filter = BuildingFilter::default().with_roots(vec![root.to_string()]);
            assert!(filter.accepts(path), "{root}");
            assert!(filter.accepts(&format!(r"\{path}")), "{root}");
        }
        // the trailing separator of a root still counts
        let filter = BuildingFilter::default().with_roots(vec![r"\dz\structure\".to_string()]);
        assert!(!filter.accepts(path));
    }

    #[test]
    fn the_words_of_folders_count_in_the_name_of_a_mod_model() {
        for name in [
            "wall_1",
            "walls",
            "ruins_1",
            "data",
            "house_data2",
            "Wreck_house_signs",
            "furniture_a",
        ] {
            let path = format!(r"x\{name}.p3d");
            assert!(!BuildingFilter::accepts_name(&path), "{path}");
        }
        // whole words only
        for name in [
            "wallmart_shop",
            "database",
            "railway_house",
            "house_roadside",
        ] {
            let path = format!(r"x\{name}.p3d");
            assert!(BuildingFilter::accepts_name(&path), "{path}");
        }
        // the game is filtered by its folders
        assert!(BuildingFilter::default().accepts(r"dz\structures\houses\wall_1.p3d"));
    }

    #[test]
    fn a_mod_house_below_a_data_folder_is_accepted_by_name() {
        assert!(BuildingFilter::accepts_name(r"x\mymod\data\house.p3d"));
        assert!(BuildingFilter::accepts_name(
            "X/MyMod/Walls_Fence/HOUSE.P3D"
        ));
        assert!(!BuildingFilter::default().accepts(r"x\mymod\data\house.p3d"));
    }

    #[test]
    fn a_station_of_a_mod_can_be_at_a_rail() {
        for path in [r"x\rail_station_big.p3d", r"x\station2_rail.p3d"] {
            assert!(BuildingFilter::accepts_name(path), "{path}");
        }
        // only the word rail is exempt
        for path in [
            r"x\rail_1.p3d",
            r"x\station_ruins.p3d",
            r"x\station_wall.p3d",
        ] {
            assert!(!BuildingFilter::accepts_name(path), "{path}");
        }
    }

    #[test]
    fn a_mod_wall_is_not() {
        for path in [
            r"x\big_wall_1.p3d",
            r"x\stairs.p3d",
            r"x\house_dam.p3d",
            r"x\house_snow2.p3d",
            r"x\house.paa",
        ] {
            assert!(!BuildingFilter::accepts_name(path), "{path}");
        }
    }
}
