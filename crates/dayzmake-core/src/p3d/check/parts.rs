//! The geometry of the faces of a LOD: proxy triangles, edges and connected parts.
//!
//! All functions expect a LOD whose indices are in range. An index that is out of range does not
//! count.

use std::collections::BTreeMap;

use crate::measure::proxy_path;
use crate::p3d::proxy::triangle_of;
use crate::p3d::{LOD, Vertex};

/// A position: the bits of the three coordinates, with -0.0 as 0.0. Corners with the same position
/// are the same corner of the mesh, although they can be separate points.
pub(crate) type Corner = [u32; 3];

/// The corner of the point with this index.
pub(crate) fn corner(lod: &LOD, point: u32) -> Option<Corner> {
    let point = lod.points.get(usize::try_from(point).ok()?)?;
    let (x, y, z) = point.coords;
    // Adding 0.0 makes -0.0 to 0.0.
    Some([x, y, z].map(|value| (value + 0.0).to_bits()))
}

/// One flag for each face: the face is the triangle of a proxy.
///
/// A proxy is an active selection `proxy:<path>` with exactly one face, a triangle, and the three
/// points of that face. The area of the triangle does not count. This is stricter than the rule of
/// `measure`: a box below a proxy name is not a proxy and stays collision geometry.
pub(crate) fn proxy_faces(lod: &LOD) -> Vec<bool> {
    let mut proxies = vec![false; lod.faces.len()];
    let counts = lod.counts();
    for tagg in &lod.taggs {
        if tagg.active == 0 || proxy_path(&tagg.name).is_none() {
            continue;
        }
        // A selection of a different shape is not a proxy.
        if let Ok((face, _)) = triangle_of(lod, tagg, counts)
            && let Some(flag) = proxies.get_mut(face)
        {
            *flag = true;
        }
    }
    proxies
}

/// Faces of a LOD.
pub(crate) struct Mesh<'a> {
    /// The LOD.
    pub lod: &'a LOD,
    /// The indices of the faces in file order. A proxy triangle is never one of them.
    pub faces: Vec<usize>,
}

impl<'a> Mesh<'a> {
    /// All faces of the LOD that are not a proxy triangle. `proxies` is from [`proxy_faces`].
    pub(crate) fn without(lod: &'a LOD, proxies: &[bool]) -> Mesh<'a> {
        let faces = (0..lod.faces.len())
            .filter(|&face| proxies.get(face) != Some(&true))
            .collect();
        Mesh { lod, faces }
    }
}

/// How often faces use an undirected edge.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Uses {
    /// The uses from the first key of the edge to the second. An edge from a key to itself counts
    /// here.
    pub forward: usize,
    /// The uses in the other direction.
    pub backward: usize,
    /// The first face in the list that uses the edge.
    pub face: usize,
}

/// The undirected edges of these faces. `key` gives the identity of the point of a corner: the
/// point index, or its position. The two keys of an edge are in ascending order.
pub(crate) fn edges<K: Ord + Copy>(
    lod: &LOD,
    faces: &[usize],
    key: impl Fn(&Vertex) -> Option<K>,
) -> BTreeMap<(K, K), Uses> {
    let mut edges = BTreeMap::new();
    for &index in faces {
        let Some(face) = lod.faces.get(index) else {
            continue;
        };
        let next = face.vertices.iter().cycle().skip(1);
        for (from, to) in face.vertices.iter().zip(next) {
            let (Some(from), Some(to)) = (key(from), key(to)) else {
                continue;
            };
            let edge = if from <= to { (from, to) } else { (to, from) };
            let uses = edges.entry(edge).or_insert(Uses {
                forward: 0,
                backward: 0,
                face: index,
            });
            // A count of the corners of a file cannot overflow.
            if from <= to {
                uses.forward = uses.forward.saturating_add(1);
            } else {
                uses.backward = uses.backward.saturating_add(1);
            }
        }
    }
    edges
}

/// A connected part of a mesh: faces that share corner positions.
pub(crate) struct Part {
    /// The indices of the faces, in the order of the mesh.
    pub faces: Vec<usize>,
    /// The part is a closed solid: each edge is used equally often in both directions, all
    /// coordinates are finite, and the thickness is above the rounding of the coordinates. An
    /// edge from a corner to itself does not count.
    pub closed: bool,
    /// The signed volume, negative when the faces point in. It has a meaning only for a closed
    /// part.
    pub volume: f64,
}

/// The root of `node`, with path halving.
fn root(parents: &mut [usize], mut node: usize) -> usize {
    while let Some(&parent) = parents.get(node) {
        if parent == node {
            break;
        }
        let above = parents.get(parent).copied().unwrap_or(parent);
        if let Some(slot) = parents.get_mut(node) {
            *slot = above;
        }
        node = above;
    }
    node
}

/// The connected parts of the mesh, in the order of their first face.
pub(crate) fn parts(mesh: &Mesh<'_>) -> Vec<Part> {
    let lod = mesh.lod;
    // Union-find over the corners.
    let mut nodes: BTreeMap<Corner, usize> = BTreeMap::new();
    let mut parents: Vec<usize> = Vec::new();
    let mut first_nodes: Vec<(usize, usize)> = Vec::new();
    for &index in &mesh.faces {
        let Some(face) = lod.faces.get(index) else {
            continue;
        };
        let mut first = None;
        for vertex in &face.vertices {
            let Some(key) = corner(lod, vertex.point_index) else {
                continue;
            };
            let node = *nodes.entry(key).or_insert_with(|| {
                parents.push(parents.len());
                parents.len() - 1
            });
            match first {
                None => first = Some(node),
                Some(first) => {
                    let (a, b) = (root(&mut parents, first), root(&mut parents, node));
                    if let Some(parent) = parents.get_mut(b) {
                        *parent = a;
                    }
                }
            }
        }
        if let Some(first) = first {
            first_nodes.push((index, first));
        }
    }
    let mut numbers: BTreeMap<usize, usize> = BTreeMap::new();
    let mut lists: Vec<Vec<usize>> = Vec::new();
    for (face, node) in first_nodes {
        let number = *numbers.entry(root(&mut parents, node)).or_insert_with(|| {
            lists.push(Vec::new());
            lists.len() - 1
        });
        if let Some(list) = lists.get_mut(number) {
            list.push(face);
        }
    }
    lists.into_iter().map(|faces| solid(lod, faces)).collect()
}

fn solid(lod: &LOD, faces: Vec<usize>) -> Part {
    let balanced = edges(lod, &faces, |vertex| corner(lod, vertex.point_index))
        .iter()
        // An edge from a corner to itself counts forward only and is not an edge of the mesh.
        .all(|((a, b), uses)| a == b || uses.forward == uses.backward);
    // The volume is relative to the first corner, so that the distance to the origin does not
    // lose precision.
    let origin = faces
        .first()
        .and_then(|&face| lod.faces.get(face))
        .and_then(|face| face.vertices.first())
        .and_then(|vertex| position(lod, vertex.point_index));
    let origin = origin.unwrap_or_default();
    let mut finite = true;
    let mut reach = 1.0f64;
    let mut area = 0.0;
    let mut volume = 0.0;
    for &index in &faces {
        area += length(vector_area(lod, index));
        let Some(face) = lod.faces.get(index) else {
            continue;
        };
        let mut corners = face.vertices.iter().filter_map(|vertex| {
            let at = position(lod, vertex.point_index)?;
            for value in at {
                finite &= value.is_finite();
                reach = reach.max(value.abs());
            }
            Some(sub(at, origin))
        });
        let (Some(first), Some(mut before)) = (corners.next(), corners.next()) else {
            continue;
        };
        for after in corners {
            volume += dot(first, cross(before, after)) / 6.0;
            before = after;
        }
    }
    // A flat part, such as a sheet with two sides, has only the rounding of the file as its
    // thickness.
    let thick = 2.0 * volume.abs() / area > 16.0 * f64::from(f32::EPSILON) * reach;
    Part {
        closed: balanced && finite && thick,
        faces,
        volume,
    }
}

pub(crate) fn position(lod: &LOD, point: u32) -> Option<[f64; 3]> {
    let point = lod.points.get(usize::try_from(point).ok()?)?;
    let (x, y, z) = point.coords;
    Some([x, y, z].map(f64::from))
}

/// Half the sum of the cross products of the triangle fan of the face. Its length is the area of
/// a flat face, and it points to the side from which the corners run counterclockwise (right
/// hand rule).
pub(crate) fn vector_area(lod: &LOD, face: usize) -> [f64; 3] {
    let mut sum = [0.0; 3];
    let Some(face) = lod.faces.get(face) else {
        return sum;
    };
    let mut corners = face
        .vertices
        .iter()
        .filter_map(|vertex| position(lod, vertex.point_index));
    let (Some(first), Some(second)) = (corners.next(), corners.next()) else {
        return sum;
    };
    let mut before = sub(second, first);
    for after in corners {
        let after = sub(after, first);
        for (total, value) in sum.iter_mut().zip(cross(before, after)) {
            *total += value / 2.0;
        }
        before = after;
    }
    sum
}

/// The length of a vector.
pub(crate) fn length(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

pub(crate) fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::p3d::{Face, Point, Tagg};

    fn lod(points: &[[f32; 3]], faces: &[&[u32]]) -> LOD {
        let mut lod = LOD::new(1.0);
        for &coords in points {
            let mut point = Point::new();
            point.coords = coords.into();
            lod.points.push(point);
        }
        for corners in faces {
            let mut face = Face::new();
            for &index in *corners {
                let mut vertex = Vertex::new();
                vertex.point_index = index;
                face.vertices.push(vertex);
            }
            lod.faces.push(face);
        }
        lod
    }

    /// A tetrahedron of the unit axes whose faces point out.
    const TETRAHEDRON: [[f32; 3]; 4] = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
    ];
    const OUT: [&[u32]; 4] = [&[0, 2, 1], &[0, 1, 3], &[0, 3, 2], &[1, 2, 3]];

    #[test]
    fn the_volume_is_positive_when_the_faces_point_out() {
        let lod = lod(&TETRAHEDRON, &OUT);
        let found = parts(&Mesh::without(&lod, &[]));
        assert_eq!(found.len(), 1);
        assert!(found[0].closed);
        assert!((found[0].volume - 1.0 / 6.0).abs() < 1e-12);
    }

    #[test]
    fn parts_are_in_the_order_of_their_first_face() {
        let mut points = TETRAHEDRON.to_vec();
        points.extend(TETRAHEDRON.map(|[x, y, z]| [x + 5.0, y, z]));
        let lod = lod(
            &points,
            &[&[4, 5, 6], &[0, 1, 2], &[6, 5, 7], &[2, 1, 3], &[0, 1, 1]],
        );
        let found = parts(&Mesh::without(&lod, &[]));
        let faces: Vec<_> = found.iter().map(|part| part.faces.clone()).collect();
        assert_eq!(faces, [vec![0, 2], vec![1, 3, 4]]);
        assert!(found.iter().all(|part| !part.closed));
    }

    #[test]
    fn the_vector_area_of_a_square_is_its_area() {
        let lod = lod(
            &[
                [0.0, 0.0, 0.0],
                [2.0, 0.0, 0.0],
                [2.0, 2.0, 0.0],
                [0.0, 2.0, 0.0],
            ],
            &[&[0, 1, 2, 3]],
        );
        let area = vector_area(&lod, 0);
        assert!((area[2] - 4.0).abs() < 1e-12 && length(area) - 4.0 < 1e-12);
        assert!(length(vector_area(&lod, 1)) <= 0.0);
    }

    #[test]
    fn a_proxy_is_one_triangle_with_its_three_points() {
        let mut lod = lod(
            &[[0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3]],
            &[&[0, 1, 2], &[0, 1, 3], &[0, 1, 2, 3]],
        );
        // A triangle without area is a proxy too.
        lod.taggs
            .push(Tagg::new(1, "proxy:a.1", vec![1, 1, 1, 0, 1, 0, 0]));
        assert_eq!(proxy_faces(&lod), [true, false, false]);
        // A point too many, two faces, a quad, and an inactive tag.
        lod.taggs = vec![
            Tagg::new(1, "proxy:a.1", vec![1, 1, 1, 1, 1, 0, 0]),
            Tagg::new(1, "proxy:a.2", vec![1, 1, 1, 1, 1, 1, 0]),
            Tagg::new(1, "proxy:a.3", vec![1, 1, 1, 1, 0, 0, 1]),
            Tagg::new(0, "proxy:a.4", vec![1, 1, 1, 0, 1, 0, 0]),
        ];
        assert_eq!(proxy_faces(&lod), [false; 3]);
    }

    /// A box of 1 m by 1 m with this thickness in z, with its lowest corner at `x`, as one part.
    /// Its faces point out.
    fn slab(x: f32, thickness: f32) -> LOD {
        let points: Vec<[f32; 3]> = (0..8u8)
            .map(|corner| {
                let at = |bit: u8, size: f32| if corner & bit == 0 { 0.0 } else { size };
                [x + at(1, 1.0), at(2, 1.0), at(4, thickness)]
            })
            .collect();
        lod(
            &points,
            &[
                &[0, 4, 6, 2],
                &[1, 3, 7, 5],
                &[0, 1, 5, 4],
                &[2, 6, 7, 3],
                &[0, 2, 3, 1],
                &[4, 5, 7, 6],
            ],
        )
    }

    fn closed(lod: &LOD) -> bool {
        let found = parts(&Mesh::without(lod, &[]));
        assert_eq!(found.len(), 1);
        found.iter().all(|part| part.closed)
    }

    // The limit is 16 * 2^-23 * reach: 1.9e-6 near the origin and 1.9e-3 at 1000 m.
    #[test]
    fn a_part_must_be_thicker_than_the_rounding_of_its_coordinates() {
        assert!(!closed(&slab(0.0, 1e-6)));
        assert!(closed(&slab(0.0, 4e-6)));
        assert!(!closed(&slab(1000.0, 0.001)));
        assert!(closed(&slab(1000.0, 0.003)));
    }

    #[test]
    fn a_box_with_a_turned_face_is_not_closed() {
        let mut lod = slab(0.0, 1.0);
        assert!(closed(&lod));
        lod.faces[0].vertices.reverse();
        assert!(!closed(&lod));
    }

    #[test]
    fn a_face_that_repeats_a_corner_does_not_open_its_part() {
        let mut slab = slab(0.0, 1.0);
        let extra = lod(&[], &[&[0, 1, 1]]);
        slab.faces.extend(extra.faces);
        assert!(closed(&slab));
    }
}
