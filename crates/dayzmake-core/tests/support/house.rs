//! A synthetic house made of boxes, for the tests of the floor plans.

use dayzmake_core::building::{Mesh, Meshes, Selection};

/// A box from the lower to the upper corner (x, y, z).
#[derive(Clone, Copy)]
pub struct Block(pub [f32; 3], pub [f32; 3]);

const FACES: [[u32; 4]; 6] = [
    [0, 1, 3, 2],
    [4, 6, 7, 5],
    [0, 4, 5, 1],
    [2, 3, 7, 6],
    [0, 2, 6, 4],
    [1, 5, 7, 3],
];

/// The collision mesh of `walls` and the named `doors`: every box is a component, a door also has a selection.
pub fn collision(walls: &[Block], doors: &[(&str, Block)]) -> Mesh {
    let (mut positions, mut triangles, mut selections) = (Vec::new(), Vec::new(), Vec::new());
    let named = walls.iter().map(|b| (None, *b));
    let named = named.chain(doors.iter().map(|(n, b)| (Some(*n), *b)));
    for (i, (door, block)) in named.enumerate() {
        let first = u32::try_from(positions.len()).unwrap();
        for corner in 0..8_usize {
            positions.push(std::array::from_fn(|axis| {
                if corner & (1 << axis) == 0 {
                    block.0[axis]
                } else {
                    block.1[axis]
                }
            }));
        }
        let start = u32::try_from(triangles.len()).unwrap();
        for [a, b, c, d] in FACES.map(|f| f.map(|v| v + first)) {
            triangles.extend([[a, b, c], [a, c, d]]);
        }
        let own: Vec<u32> = (start..start + 12).collect();
        selections.push(Selection::new(
            format!("Component{:02}", i + 1),
            Vec::new(),
            own.clone(),
        ));
        if let Some(name) = door {
            selections.push(Selection::new(name, Vec::new(), own));
        }
    }
    Mesh::new(positions, triangles, selections)
}

/// Level floors: each is (x0, z0, x1, z1, height).
pub fn floors(list: &[[f32; 5]]) -> Mesh {
    let (mut positions, mut triangles) = (Vec::new(), Vec::new());
    for [x0, z0, x1, z1, y] in list {
        let first = u32::try_from(positions.len()).unwrap();
        positions.extend([
            [*x0, *y, *z0],
            [*x1, *y, *z0],
            [*x1, *y, *z1],
            [*x0, *y, *z1],
        ]);
        triangles.extend([[first, first + 1, first + 2], [first, first + 2, first + 3]]);
    }
    Mesh::new(positions, triangles, Vec::new())
}

pub fn model(walls: &[Block], doors: &[(&str, Block)], road: &[[f32; 5]]) -> Meshes {
    Meshes::new(collision(walls, doors), Some(floors(road)), 0.0)
}

/// A wall 0.2 m thick from (x0, z0) to (x1, z1), 1 m into the ground and 3 m high.
pub fn wall(x0: f32, z0: f32, x1: f32, z1: f32) -> Block {
    Block(
        [x0.min(x1) - 0.1, -1.0, z0.min(z1) - 0.1],
        [x0.max(x1) + 0.1, 3.0, z0.max(z1) + 0.1],
    )
}

/// A house of 10 m x 6 m: a door in the south wall, two closed rooms with a door between them, a room that is
/// open to the north, a window in its east wall from 1.0 to 1.4 m, a porch and a floor upstairs.
pub fn house() -> Meshes {
    let walls = [
        wall(-5.0, -3.0, -5.0, 3.0),
        wall(5.0, -3.0, 5.0, -1.0),
        wall(5.0, 1.0, 5.0, 3.0),
        Block([4.9, -1.0, -0.9], [5.1, 1.0, 0.9]),
        Block([4.9, 1.4, -0.9], [5.1, 3.0, 0.9]),
        wall(-5.0, -3.0, -0.6, -3.0),
        wall(0.6, -3.0, 5.0, -3.0),
        wall(-5.0, 3.0, 2.9, 3.0),
        wall(4.1, 3.0, 5.0, 3.0),
        wall(2.0, -3.0, 2.0, 3.0),
        wall(-2.0, -3.0, -2.0, 0.4),
        wall(-2.0, 1.6, -2.0, 3.0),
        Block([-5.1, 2.8, -3.1], [5.1, 3.2, 3.1]),
    ];
    let doors = [
        ("doors1", Block([-0.5, 0.1, -3.05], [0.5, 2.1, -2.95])),
        ("doors2", Block([-2.05, 0.1, 0.5], [-1.95, 2.1, 1.5])),
    ];
    let road = [
        [-4.9, -2.9, 4.9, 2.9, 0.1],
        [-1.0, -4.0, 1.0, -3.1, 0.1],
        [-4.5, -2.0, -3.0, 2.0, 1.6],
        [-4.0, -2.0, 4.0, 2.0, 2.5],
    ];
    model(&walls, &doors, &road)
}
