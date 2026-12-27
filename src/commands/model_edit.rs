//! `dayzmake model edit`: changes an MLOD model with the edits of `dayzmake_core::p3d`.

mod values;

use std::collections::BTreeSet;
use std::io::{Error, Write};
use std::path::Path;

use dayzmake_core::error;
use dayzmake_core::error::{ErrorExt, printable};
use dayzmake_core::measure::MAX_MODEL_BYTES;
use dayzmake_core::p3d::{LOD, LodKind, Movement, P3D, ProxyPlacement};

use self::values::{
    BoxEdit, CopyEdit, Corners, Directions, added, box_edit, copy_edit, movement, number, placed,
    placed_points, property, property_name, turned,
};
use super::model_check::{ModelFile, binarized, read_model};
use crate::cli_io::AtomicTarget;

/// The resolution number of a new Memory LOD.
const MEMORY: f32 = 1.0e15;

/// The edits of one call, with the values as the user gives them. [`cmd_edit`] runs them in the
/// order of the fields.
#[derive(Debug, Clone, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one bool per command-line flag, as in the docopt Args"
)]
pub struct Edits {
    /// Convert the axes of Blender to the axes of DayZ.
    pub from_blender: bool,
    /// The selections of the proxies to remove.
    pub remove_proxies: Vec<String>,
    /// The factor of the scale of the model, around its zero.
    pub scale: Option<String>,
    /// The turns of the model, each as `<axis>=<degrees>`.
    pub rotations: Vec<String>,
    /// The offset of the model, as `x,y,z`, after the scale and the turns.
    pub moved: Option<String>,
    /// The LODs of the movement, by index, name or kind; all LODs without them.
    pub only_lods: Vec<String>,
    /// The selection whose points move; all points without it.
    pub only_selection: Option<String>,
    /// Whether a point goes the share of its weight of the way.
    pub weighted: bool,
    /// Give each face of the visual LODs a twin.
    pub double_sided: bool,
    /// Split the quads of all LODs.
    pub triangulate: bool,
    /// The properties to set, each as `name=value`.
    pub properties: Vec<String>,
    /// The names of the properties to remove.
    pub remove_properties: Vec<String>,
    /// The LOD of the property edits, by index, name or kind; the Geometry LOD without it.
    pub property_lod: Option<String>,
    /// The new boxes, each as `lod=x,y,z;x,y,z` or `lod=visual`.
    pub add_boxes: Vec<String>,
    /// The material of the faces of the new boxes.
    pub box_material: Option<String>,
    /// The LODs to copy, each as `<source>=<target>`.
    pub copy_lods: Vec<String>,
    /// The material of the faces of the copied LODs that have no material.
    pub material: Option<String>,
    /// The mass of the Geometry LOD in kg.
    pub mass: Option<String>,
    /// The memory points, each as `name=x,y,z[;x,y,z]...`.
    pub memory_points: Vec<String>,
    /// The proxies to move, each as `name=x,y,z`.
    pub move_proxies: Vec<String>,
    /// The proxies to turn, each as `name=fx,fy,fz;ux,uy,uz`.
    pub turn_proxies: Vec<String>,
    /// The new proxies, each as `model=x,y,z` or `model=x,y,z;fx,fy,fz;ux,uy,uz`.
    pub add_proxies: Vec<String>,
}

fn plural(count: usize, one: &str) -> String {
    let ending = if count == 1 { "" } else { "s" };
    format!("{count} {one}{ending}")
}

fn lod_text(index: usize, lod: &LOD) -> String {
    format!("LOD {index} ({})", printable(&lod.name()))
}

/// The LODs with these indices, as `LOD 0 (Resolution 1), LOD 1 (Geometry)`.
fn lod_list(model: &P3D, lods: &[usize]) -> String {
    lods.iter()
        .filter_map(|&index| model.lods.get(index).map(|lod| lod_text(index, lod)))
        .collect::<Vec<_>>()
        .join(", ")
}

fn is_visual(lod: &LOD) -> bool {
    lod.kind() == Some(LodKind::Visual)
}

/// The error of a proxy edit, with `argument` in front when the option has one.
fn proxy_error(argument: Option<&str>, message: String) -> Error {
    match argument {
        Some(argument) => error!("{argument}: {message}"),
        None => Error::other(message),
    }
}

/// The LODs that have an active selection with the name `selection`, in file order.
///
/// `argument` is the option for the error of `--move-proxy` and `--turn-proxy`. [`None`] keeps the
/// texts that `--remove-proxy` prints.
fn proxy_lods(model: &P3D, selection: &str, argument: Option<&str>) -> Result<Vec<usize>, Error> {
    let mut lods = Vec::new();
    for (index, lod) in model.lods.iter().enumerate() {
        let count = lod
            .taggs
            .iter()
            .filter(|tagg| tagg.active != 0 && tagg.name == selection)
            .count();
        if count == 0 {
            continue;
        }
        // core edits one selection in each call, and each call reads the whole LOD
        if count > 1 {
            let option = argument.unwrap_or("--remove-proxy");
            let message = format!(
                "{} has {count} selections with the name \"{}\"; {option} needs a name that one \
                 selection has",
                lod_text(index, lod),
                printable(selection)
            );
            return Err(proxy_error(argument, message));
        }
        lods.push(index);
    }
    if lods.is_empty() {
        return Err(proxy_error(
            argument,
            format!("no LOD has the proxy \"{}\"", printable(selection)),
        ));
    }
    Ok(lods)
}

fn remove_proxy(model: &mut P3D, name: &str) -> Result<String, Error> {
    let lods = proxy_lods(model, name, None)?;
    for &index in &lods {
        let Some(lod) = model.lods.get_mut(index) else {
            continue;
        };
        lod.remove_proxy(name)?;
    }
    Ok(format!(
        "remove-proxy: \"{}\" removed from {}",
        printable(name),
        lod_list(model, &lods)
    ))
}

/// The LODs that a property edit changes: the LODs that `--property-lod` names, by index, name or
/// kind, or else the Geometry LOD.
fn property_lods(model: &P3D, argument: &str, wanted: Option<&str>) -> Result<Vec<usize>, Error> {
    let Some(wanted) = wanted else {
        let geometry = model
            .lods
            .iter()
            .position(|lod| lod.kind() == Some(LodKind::Geometry))
            .ok_or_else(|| error!("{argument}: the model has no Geometry LOD"))?;
        return Ok(vec![geometry]);
    };
    let lods = model.find_lods(wanted);
    if lods.is_empty() {
        return Err(error!(
            "--property-lod: the model has no LOD \"{}\"",
            printable(wanted)
        ));
    }
    Ok(lods)
}

fn set_property(model: &mut P3D, lods: &[usize], name: &str, value: &str) -> Result<String, Error> {
    for (index, lod) in model.lods.iter_mut().enumerate() {
        if lods.contains(&index) {
            lod.set_property(name, value)?;
        }
    }
    Ok(format!(
        "property: \"{}\" = \"{}\" in {}",
        printable(name),
        printable(value),
        lod_list(model, lods)
    ))
}

fn remove_property(model: &mut P3D, lods: &[usize], name: &str) -> Result<String, Error> {
    let mut removed = Vec::new();
    for (index, lod) in model.lods.iter_mut().enumerate() {
        if lods.contains(&index) && lod.remove_property(name) {
            removed.push(index);
        }
    }
    if removed.is_empty() {
        let have = if lods.len() == 1 { "has" } else { "have" };
        return Err(error!(
            "{} {have} no property \"{}\"",
            lod_list(model, lods),
            printable(name)
        ));
    }
    Ok(format!(
        "remove-property: \"{}\" removed from {}",
        printable(name),
        lod_list(model, &removed)
    ))
}

fn set_mass(model: &mut P3D, kg: f32) -> Result<String, Error> {
    let geometry = model
        .lods
        .iter()
        .position(|lod| lod.kind() == Some(LodKind::Geometry))
        .ok_or_else(|| error!("--mass: the model has no Geometry LOD"))?;
    let mut others = 0;
    let mut line = String::new();
    for (index, lod) in model.lods.iter_mut().enumerate() {
        if index == geometry {
            lod.set_total_mass(kg)?;
            line = format!(
                "mass: {kg} kg on {} of {}",
                plural(lod.points.len(), "point"),
                lod_text(index, lod)
            );
        } else if lod.remove_mass() {
            others += 1;
        }
    }
    if others > 0 {
        line.push_str(", removed from ");
        line.push_str(&plural(others, "other LOD"));
    }
    Ok(line)
}

fn set_memory_point(model: &mut P3D, name: &str, positions: &[[f32; 3]]) -> Result<String, Error> {
    let found = model
        .lods
        .iter()
        .position(|lod| lod.kind() == Some(LodKind::Memory));
    let index = found.unwrap_or(model.lods.len());
    if found.is_none() {
        model.lods.push(LOD::new(MEMORY));
    }
    let lod = model
        .lods
        .get_mut(index)
        .ok_or_else(|| error!("the model has no Memory LOD"))?;
    // `.ok()`: a tag that does not decode is no selection here; core decides about the edit
    let too_many = lod
        .selection(name)
        .ok()
        .flatten()
        .is_some_and(|weights| weights.point_indices().count() > positions.len());
    let points = match lod.set_memory_points(name, positions) {
        Ok(points) => points,
        Err(error) if too_many => {
            return Err(Error::new(
                error.kind(),
                format!(
                    "{error}; give one position for each point, as in --memory-point \"{}=x,y,z;x,y,z\" \
                     (MCP tool model_edit: memory_points)",
                    printable(name)
                ),
            ));
        }
        Err(error) => return Err(error),
    };
    let list = points
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let one = if points.len() == 1 { "point" } else { "points" };
    let at = positions
        .iter()
        .map(|&[x, y, z]| format!("({x}, {y}, {z})"))
        .collect::<Vec<_>>()
        .join(", ");
    Ok(format!(
        "memory point: \"{}\" is {one} {list} of {} at {at}",
        printable(name),
        lod_text(index, lod)
    ))
}

fn add_proxy(model: &mut P3D, edit: &AddedProxy) -> Result<String, Error> {
    let path = edit.path;
    let visual = model.lods.iter().filter(|lod| is_visual(lod)).count();
    if visual == 0 {
        return Err(error!("--add-proxy: the model has no visual LOD"));
    }
    // the first number that no visual LOD uses; core compares the names without case
    let used: BTreeSet<String> = model
        .lods
        .iter()
        .filter(|lod| is_visual(lod))
        .flat_map(|lod| &lod.taggs)
        .filter(|tagg| tagg.active != 0)
        .map(|tagg| tagg.name.to_ascii_lowercase())
        .collect();
    let number = (1..=u32::MAX)
        .find(|number| !used.contains(&format!("proxy:{path}.{number:03}").to_ascii_lowercase()))
        .ok_or_else(|| error!("--add-proxy: no free number"))?;
    let mut name = String::new();
    for lod in model.lods.iter_mut().filter(|lod| is_visual(lod)) {
        name = lod.add_proxy(path, number, &edit.placement)?;
    }
    let [x, y, z] = edit.placement.position;
    let directions = match edit.directions {
        Some(([fx, fy, fz], [ux, uy, uz])) => {
            format!(" forward ({fx}, {fy}, {fz}), up ({ux}, {uy}, {uz})")
        }
        None => String::new(),
    };
    Ok(format!(
        "add-proxy: \"{}\" at ({x}, {y}, {z}){directions} in {}",
        printable(&name),
        plural(visual, "visual LOD")
    ))
}

/// One `--add-proxy`: the model, the placement of the new triangle and the directions as the user
/// gives them.
struct AddedProxy<'a> {
    /// The path of the model of the proxy, without `proxy:` and without `.p3d`.
    path: &'a str,
    /// Where the new triangle goes in each visual LOD.
    placement: ProxyPlacement,
    /// The two directions as the user gives them; [`None`] without them.
    directions: Option<Directions>,
}

/// One `--move-proxy`: the name, the new position and the LODs that have the proxy.
struct MovedProxy {
    /// The name of the selection.
    name: String,
    /// The new position of the proxy.
    position: [f32; 3],
    /// The LODs that have the proxy, in file order.
    lods: Vec<usize>,
}

/// One `--turn-proxy`: the name, the raw frame that the directions give and the LODs that have the
/// proxy.
struct TurnedProxy {
    /// The name of the selection.
    name: String,
    /// The raw frame of the directions, see [`ProxyPlacement::facing`].
    frame: [[f32; 3]; 3],
    /// The forward direction as the user gives it.
    forward: [f32; 3],
    /// The up direction as the user gives it.
    up: [f32; 3],
    /// The LODs that have the proxy, in file order.
    lods: Vec<usize>,
}

/// The proxy edits of the call, which run after `--memory-point`.
///
/// # Errors
///
/// Returns an error when a value is not a name and a position or two directions, when the two
/// directions of a turn are parallel or one has no length, when no LOD has a proxy, or when a LOD
/// has its name more than one time. It also returns this error when `--move-proxy` names a proxy
/// without clear axes and the call has no `--turn-proxy` of that name.
fn proxy_edits(model: &P3D, edits: &Edits) -> Result<(Vec<MovedProxy>, Vec<TurnedProxy>), Error> {
    // all values are checked before the first edit
    let mut moves = Vec::new();
    for value in &edits.move_proxies {
        let (name, position) = placed(value, "--move-proxy")?;
        let lods = proxy_lods(model, name, Some("--move-proxy"))?;
        moves.push(MovedProxy {
            name: name.to_string(),
            position,
            lods,
        });
    }
    let mut turns = Vec::new();
    for value in &edits.turn_proxies {
        let (name, (forward, up)) = turned(value, "--turn-proxy")?;
        // the frame does not depend on the position, which each LOD has of its own
        let placement = ProxyPlacement::facing([0.0; 3], forward, up).map_err(|error| {
            proxy_error(
                Some("--turn-proxy"),
                format!("\"{}\": {error}", printable(value)),
            )
        })?;
        let lods = proxy_lods(model, name, Some("--turn-proxy"))?;
        turns.push(TurnedProxy {
            name: name.to_string(),
            frame: placement.frame,
            forward,
            up,
            lods,
        });
    }
    // the axes of a triangle with two equal smaller angles depend on the order of its corners, so
    // only a turn of the same proxy can set them
    for edit in &moves {
        if turns.iter().any(|turn| turn.name == edit.name) {
            continue;
        }
        for &index in &edit.lods {
            let Some(lod) = model.lods.get(index) else {
                continue;
            };
            if lod.proxy(&edit.name)?.ambiguous {
                return Err(proxy_error(
                    Some("--move-proxy"),
                    format!(
                        "{}: proxy \"{}\": the triangle gives no clear axes; use --turn-proxy \
                         too",
                        lod_text(index, lod),
                        printable(&edit.name)
                    ),
                ));
            }
        }
    }
    Ok((moves, turns))
}

/// Moves each LOD's proxy and returns the line of the result.
fn move_proxy(model: &mut P3D, edit: &MovedProxy) -> Result<String, Error> {
    for &index in &edit.lods {
        let Some(lod) = model.lods.get_mut(index) else {
            continue;
        };
        let proxy = lod.proxy(&edit.name)?;
        let placement = ProxyPlacement::raw(edit.position, proxy.frame).with_size(proxy.size);
        lod.align_proxy(&edit.name, &placement)?;
    }
    let [x, y, z] = edit.position;
    Ok(format!(
        "move-proxy: \"{}\" at ({x}, {y}, {z}) in {}",
        printable(&edit.name),
        lod_list(model, &edit.lods)
    ))
}

/// Turns each LOD's proxy, which keeps its position and its size, and returns the line of the
/// result.
fn turn_proxy(model: &mut P3D, edit: &TurnedProxy) -> Result<String, Error> {
    for &index in &edit.lods {
        let Some(lod) = model.lods.get_mut(index) else {
            continue;
        };
        let proxy = lod.proxy(&edit.name)?;
        let placement = ProxyPlacement::raw(proxy.position, edit.frame).with_size(proxy.size);
        lod.align_proxy(&edit.name, &placement)?;
    }
    let [fx, fy, fz] = edit.forward;
    let [ux, uy, uz] = edit.up;
    Ok(format!(
        "turn-proxy: \"{}\" forward ({fx}, {fy}, {fz}), up ({ux}, {uy}, {uz}) in {}",
        printable(&edit.name),
        lod_list(model, &edit.lods)
    ))
}

/// The LOD that a new box goes in: the first LOD of this kind, or else a new LOD at the end.
fn box_lod(model: &mut P3D, kind: LodKind) -> Result<usize, Error> {
    if let Some(index) = model.lods.iter().position(|lod| lod.kind() == Some(kind)) {
        return Ok(index);
    }
    let resolution = kind
        .resolution()
        .ok_or_else(|| error!("--add-box: a LOD of this kind has no one number"))?;
    model.lods.push(LOD::new(resolution));
    Ok(model.lods.len().saturating_sub(1))
}

/// Adds the box of one `--add-box` and returns its line.
fn add_box(model: &mut P3D, edit: &BoxEdit, material: &str) -> Result<String, Error> {
    let (a, b) = match &edit.corners {
        Corners::Visual => {
            let index = model
                .lods
                .iter()
                .position(is_visual)
                .ok_or_else(|| error!("--add-box: the model has no visual LOD"))?;
            let lod = model
                .lods
                .get(index)
                .ok_or_else(|| error!("--add-box: the model has no visual LOD"))?;
            lod.face_box().ok_or_else(|| {
                error!(
                    "--add-box: {} has no face with a finite point, so it has no box",
                    lod_text(index, lod)
                )
            })?
        }
        Corners::At(a, b) => (*a, *b),
    };
    let index = box_lod(model, edit.kind)?;
    let lod = model
        .lods
        .get_mut(index)
        .ok_or_else(|| error!("--add-box: the new LOD is missing"))?;
    let name = lod.add_box(a, b, material)?;
    let (min, max) = sorted(a, b);
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;
    Ok(format!(
        "add-box: \"{}\" in {}, from ({x0}, {y0}, {z0}) to ({x1}, {y1}, {z1})",
        printable(&name),
        lod_text(index, lod)
    ))
}

/// The two opposite corners, the smallest one first, axis by axis.
fn sorted(a: [f32; 3], b: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let (mut min, mut max) = ([0.0f32; 3], [0.0f32; 3]);
    let axes = min.iter_mut().zip(&mut max).zip(a.iter().zip(&b));
    for ((low, high), (first, second)) in axes {
        *low = first.min(*second);
        *high = first.max(*second);
    }
    (min, max)
}

/// The boxes of the call and their material, which needs a box.
fn box_values(edits: &Edits) -> Result<(Vec<BoxEdit>, Option<&str>), Error> {
    let boxes = edits
        .add_boxes
        .iter()
        .map(|value| box_edit(value))
        .collect::<Result<Vec<_>, _>>()?;
    let material = edits.box_material.as_deref();
    if let Some(material) = material
        && material.contains('\0')
    {
        return Err(error!(
            "--box-material: the path \"{}\" contains a NUL",
            printable(material)
        ));
    }
    Ok((boxes, material))
}

/// The copies of the call and their material, which needs a copy.
fn copy_values(edits: &Edits) -> Result<(Vec<CopyEdit>, Option<&str>), Error> {
    let copies = edits
        .copy_lods
        .iter()
        .map(|value| copy_edit(value))
        .collect::<Result<Vec<_>, _>>()?;
    let material = edits.material.as_deref();
    if let Some(material) = material
        && material.contains('\0')
    {
        return Err(error!(
            "--material: the path \"{}\" contains a NUL",
            printable(material)
        ));
    }
    Ok((copies, material))
}

/// Copies the LOD of one `--copy-lod` and returns its line.
fn copy_lod(model: &mut P3D, edit: &CopyEdit, material: &str) -> Result<String, Error> {
    let found = model
        .lods
        .iter()
        .enumerate()
        .find(|(_, lod)| lod.kind() == Some(edit.source))
        .map(|(index, lod)| (index, lod.name()));
    let target = model.copy_lod(edit.source, edit.target, material)?;
    let (Some((source, name)), Some(copied)) = (found, model.lods.get(target)) else {
        return Err(error!("--copy-lod: the new LOD is missing"));
    };
    Ok(format!(
        "copy-lod: LOD {source} ({}) to LOD {target} ({}) ({})",
        printable(&name),
        printable(&copied.name()),
        plural(copied.faces.len(), "face")
    ))
}

/// The LODs of each property edit, which the command reads before the first edit.
fn property_edit_lods(
    model: &P3D,
    edits: &Edits,
    properties: &[(&str, &str)],
    remove_properties: &[&str],
) -> Result<(Vec<usize>, Vec<usize>), Error> {
    if edits.property_lod.is_some() && properties.is_empty() && remove_properties.is_empty() {
        return Err(error!(
            "--property-lod needs --property or --remove-property"
        ));
    }
    let set = if properties.is_empty() {
        Vec::new()
    } else {
        property_lods(model, "--property", edits.property_lod.as_deref())?
    };
    let remove = if remove_properties.is_empty() {
        Vec::new()
    } else {
        property_lods(model, "--remove-property", edits.property_lod.as_deref())?
    };
    Ok((set, remove))
}

/// The movement of the call, before the model changes.
struct MovementEdit {
    /// The matrix, the offset, the LODs and the selection.
    movement: Movement,
    /// The LODs of the movement, in file order, for its line.
    lods: Vec<usize>,
    /// One line for each of `--scale`, `--rotate` and `--move`.
    lines: Vec<String>,
}

/// The movement of the call, which runs after `--remove-proxy`.
///
/// # Errors
///
/// Returns an error when a value of the movement is not valid, when `--only-lod` names no LOD of
/// the model, when `--only-lod`, `--only-selection` or `--weighted` come without `--scale`,
/// `--rotate` and `--move`, or when `--weighted` comes without `--only-selection`.
fn movement_edit(model: &P3D, edits: &Edits) -> Result<Option<MovementEdit>, Error> {
    // all values are checked before the first edit
    let (mut movement, lines) = movement(
        edits.scale.as_deref(),
        &edits.rotations,
        edits.moved.as_deref(),
    )?;
    let mut lods = Vec::new();
    for value in &edits.only_lods {
        let found = model.find_lods(value);
        if found.is_empty() {
            return Err(error!(
                "--only-lod: the model has no LOD \"{}\"",
                printable(value)
            ));
        }
        lods.extend(found);
    }
    lods.sort_unstable();
    lods.dedup();
    let given = edits.scale.is_some() || !edits.rotations.is_empty() || edits.moved.is_some();
    if !given {
        let alone = !edits.only_lods.is_empty() || edits.only_selection.is_some() || edits.weighted;
        if !alone {
            return Ok(None);
        }
        return Err(error!(
            "--only-lod, --only-selection and --weighted: the movement needs --scale, --rotate or \
             --move"
        ));
    }
    if edits.weighted && edits.only_selection.is_none() {
        return Err(error!("--weighted needs --only-selection"));
    }
    let shown = if edits.only_lods.is_empty() {
        (0..model.lods.len()).collect()
    } else {
        movement.lods = Some(lods.clone());
        lods
    };
    movement.selection.clone_from(&edits.only_selection);
    movement.weighted = edits.weighted;
    Ok(Some(MovementEdit {
        movement,
        lods: shown,
        lines,
    }))
}

/// Runs the movement of the call and returns the line of its result, with the points and the LODs
/// that it moved.
fn move_model(model: &mut P3D, edit: &MovementEdit) -> Result<String, Error> {
    let lods = moved_lods(model, &edit.movement, &edit.lods);
    let count = model.apply_movement(&edit.movement)?;
    Ok(format!(
        "moved {} of {}",
        plural(count, "point"),
        plural(lods.len(), "LOD")
    ))
}

/// The LODs of the movement in which at least one point moves, for the line of its result.
fn moved_lods(model: &P3D, movement: &Movement, lods: &[usize]) -> Vec<usize> {
    let Some(name) = movement.selection.as_deref() else {
        return lods.to_vec();
    };
    lods.iter()
        .copied()
        .filter(|&index| {
            model.lods.get(index).is_some_and(|lod| {
                // the movement itself reports a selection that does not decode
                lod.selection(name)
                    .ok()
                    .flatten()
                    .is_some_and(|weights| weights.point_indices().next().is_some())
            })
        })
        .collect()
}

/// The mass of the call, which the command reads before the first edit.
fn mass_of(edits: &Edits) -> Result<Option<f32>, Error> {
    edits
        .mass
        .as_deref()
        .map(|value| {
            number(value).ok_or_else(|| {
                error!(
                    "--mass must be a finite number of kg, not \"{}\"",
                    printable(value)
                )
            })
        })
        .transpose()
}

/// The `--add-proxy` values of the call, with the placement of each new proxy, before the first
/// edit.
fn added_proxies(edits: &Edits) -> Result<Vec<AddedProxy<'_>>, Error> {
    edits
        .add_proxies
        .iter()
        .map(|value| {
            let (path, position, directions) = added(value)?;
            let placement = match directions {
                Some((forward, up)) => {
                    ProxyPlacement::facing(position, forward, up).map_err(|error| {
                        proxy_error(
                            Some("--add-proxy"),
                            format!("\"{}\": {error}", printable(value)),
                        )
                    })?
                }
                None => ProxyPlacement::at(position),
            };
            Ok(AddedProxy {
                path,
                placement,
                directions,
            })
        })
        .collect()
}

/// Runs the edits on the model and returns one line for each.
fn apply(model: &mut P3D, edits: &Edits) -> Result<Vec<String>, Error> {
    // all values are checked before the first edit
    let mass = mass_of(edits)?;
    let memory_points = edits
        .memory_points
        .iter()
        .map(|value| placed_points(value, "--memory-point"))
        .collect::<Result<Vec<_>, _>>()?;
    let add_proxies = added_proxies(edits)?;
    let properties = edits
        .properties
        .iter()
        .map(|value| property(value))
        .collect::<Result<Vec<_>, _>>()?;
    let remove_properties = edits
        .remove_properties
        .iter()
        .map(|value| property_name(value))
        .collect::<Result<Vec<_>, _>>()?;
    let (add_boxes, box_material) = box_values(edits)?;
    let (copies, copy_material) = copy_values(edits)?;
    let (set_lods, remove_lods) =
        property_edit_lods(model, edits, &properties, &remove_properties)?;
    let (moved_proxies, turned_proxies) = proxy_edits(model, edits)?;
    let movement = movement_edit(model, edits)?;

    let mut lines = Vec::new();
    if edits.from_blender {
        model.convert_from_blender()?;
        lines.push(format!(
            "from-blender: converted {}",
            plural(model.lods.len(), "LOD")
        ));
    }
    for name in &edits.remove_proxies {
        lines.push(remove_proxy(model, name)?);
    }
    if let Some(mut edit) = movement {
        lines.append(&mut edit.lines);
        lines.push(move_model(model, &edit)?);
    }
    if edits.double_sided {
        let (mut faces, mut lods) = (0, 0);
        for lod in model.lods.iter_mut().filter(|lod| is_visual(lod)) {
            let added = lod.make_double_sided()?;
            faces += added;
            lods += usize::from(added > 0);
        }
        lines.push(format!(
            "double-sided: {} added in {}",
            plural(faces, "face"),
            plural(lods, "visual LOD")
        ));
    }
    if edits.triangulate {
        let (mut quads, mut lods) = (0, 0);
        for lod in &mut model.lods {
            let split = lod.triangulate()?;
            quads += split;
            lods += usize::from(split > 0);
        }
        lines.push(format!(
            "triangulate: {} split in {}",
            plural(quads, "quad"),
            plural(lods, "LOD")
        ));
    }
    for &name in &remove_properties {
        lines.push(remove_property(model, &remove_lods, name)?);
    }
    for &(name, value) in &properties {
        lines.push(set_property(model, &set_lods, name, value)?);
    }
    for edit in &add_boxes {
        lines.push(add_box(model, edit, box_material.unwrap_or_default())?);
    }
    for edit in &copies {
        lines.push(copy_lod(model, edit, copy_material.unwrap_or_default())?);
    }
    if let Some(kg) = mass {
        lines.push(set_mass(model, kg)?);
    }
    for (name, positions) in memory_points {
        lines.push(set_memory_point(model, name, &positions)?);
    }
    for edit in &moved_proxies {
        lines.push(move_proxy(model, edit)?);
    }
    for edit in &turned_proxies {
        lines.push(turn_proxy(model, edit)?);
    }
    for edit in &add_proxies {
        lines.push(add_proxy(model, edit)?);
    }
    Ok(lines)
}

/// A writer that keeps no more than `limit` bytes and counts each byte that it is given.
///
/// The byte count is exact, also after the limit: the model is written to its end, and [`finish`]
/// reports the size of the whole model. So the call fails with the two sizes, and not with a
/// truncated file.
///
/// [`finish`]: LimitedWriter::finish
struct LimitedWriter {
    /// The bytes that it keeps: all of them while they are not more than `limit`.
    data: Vec<u8>,
    /// The number of bytes that it was given.
    written: u64,
    /// The most bytes that it keeps.
    limit: u64,
}

impl LimitedWriter {
    /// A writer that keeps no more than `limit` bytes.
    fn new(limit: u64) -> LimitedWriter {
        LimitedWriter {
            data: Vec::new(),
            written: 0,
            limit,
        }
    }

    /// The bytes of a model within the limit.
    ///
    /// # Errors
    ///
    /// Returns an error that names the size of the model and the limit when the model is above the
    /// limit. The bytes that the writer kept are then dropped.
    fn finish(self) -> Result<Vec<u8>, Error> {
        if self.written > self.limit {
            return Err(error!(
                "the edited model has {} bytes, above the limit of {} bytes",
                self.written, self.limit
            ));
        }
        Ok(self.data)
    }
}

impl Write for LimitedWriter {
    fn write(&mut self, buf: &[u8]) -> Result<usize, Error> {
        self.written = self
            .written
            .saturating_add(u64::try_from(buf.len()).unwrap_or(u64::MAX));
        if self.written <= self.limit {
            // cap capacity growth so a write near the limit does not double the allocation past it
            let limit = usize::try_from(self.limit).unwrap_or(usize::MAX);
            if self.data.capacity().saturating_sub(self.data.len()) < buf.len() {
                let target = self
                    .data
                    .len()
                    .saturating_add(buf.len())
                    .max(self.data.capacity().saturating_mul(2))
                    .min(limit);
                self.data
                    .reserve_exact(target.saturating_sub(self.data.len()));
            }
            self.data.extend_from_slice(buf);
        } else if !self.data.is_empty() {
            // the model is too large: the bytes that came before go, and the next ones do not stay
            self.data = Vec::new();
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    }
}

/// Edits the model `source` and writes it to `target`, which can be the same file with `force`, if
/// the edited model has no more than `max_bytes` bytes. Returns one line for each edit. A failure
/// leaves the target as it was.
///
/// # Errors
///
/// Fails when the source is not an MLOD model, when an edit fails, when the edited model has more
/// than `max_bytes` bytes, or when the target cannot be written or exists without `force`.
fn edit_within(
    source: &Path,
    target: &Path,
    force: bool,
    edits: &Edits,
    max_bytes: u64,
) -> Result<Vec<String>, Error> {
    let mut output = AtomicTarget::create(target, force)?;
    let fail = |why: String| {
        let path = source.display().to_string();
        error!("{}: {}", printable(&path), printable(&why))
    };
    let mut model = match read_model(source) {
        Ok(ModelFile::Mlod(model)) => model,
        Ok(ModelFile::Binarized(magic)) => return Err(fail(binarized(magic))),
        Err(error) => return Err(fail(error.to_string())),
    };
    let lines = apply(&mut model, edits)?;
    let mut writer = LimitedWriter::new(max_bytes);
    model.write(&mut writer)?;
    let data = writer.finish()?;
    output
        .write_all(&data)
        .prepend_error("Failed to write output:")?;
    output.commit()?;
    Ok(lines)
}

/// Edits the model `source` and writes it to `target`, which can be the same file with `force`.
/// Returns one line for each edit. A failure leaves the target as it was.
///
/// The edited model must have no more than 256 MiB, the size that the readers of dayzmake accept
/// for one model.
///
/// # Errors
///
/// Fails when there is no edit, when a value is not valid, when the source is not an MLOD model,
/// when an edit fails, when the edited model has more than 256 MiB, or when the target cannot be
/// written or exists without `force`.
pub fn cmd_edit(
    source: &Path,
    target: &Path,
    force: bool,
    edits: &Edits,
) -> Result<Vec<String>, Error> {
    if edits.box_material.is_some() && edits.add_boxes.is_empty() {
        return Err(error!("--box-material needs --add-box"));
    }
    if edits.material.is_some() && edits.copy_lods.is_empty() {
        return Err(error!("--material needs --copy-lod"));
    }
    let none = !(edits.from_blender
        || edits.double_sided
        || edits.triangulate
        || edits.mass.is_some()
        || edits.scale.is_some()
        || !edits.rotations.is_empty()
        || edits.moved.is_some()
        || !edits.only_lods.is_empty()
        || edits.only_selection.is_some()
        || edits.weighted
        || !edits.remove_proxies.is_empty()
        || !edits.properties.is_empty()
        || !edits.remove_properties.is_empty()
        || !edits.add_boxes.is_empty()
        || !edits.copy_lods.is_empty()
        || !edits.memory_points.is_empty()
        || !edits.move_proxies.is_empty()
        || !edits.turn_proxies.is_empty()
        || !edits.add_proxies.is_empty());
    if none {
        return Err(error!("no edit is given"));
    }
    edit_within(source, target, force, edits, MAX_MODEL_BYTES)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use dayzmake_core::p3d::{Face, Point, Vertex};

    use super::*;

    /// The edits of the tests: the twin face of each face of the visual LOD.
    fn double_sided() -> Edits {
        Edits {
            double_sided: true,
            ..Edits::default()
        }
    }

    /// A model with one visual LOD: three points and one triangle.
    fn model() -> P3D {
        let mut lod = LOD::new(1.0);
        lod.points = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
            .into_iter()
            .map(|coords| {
                let mut point = Point::new();
                point.coords = (coords[0], coords[1], coords[2]);
                point
            })
            .collect();
        lod.face_normals = vec![(0.0, 0.0, 1.0)];
        let mut face = Face::new();
        face.vertices = (0..3u32)
            .map(|point_index| {
                let mut vertex = Vertex::new();
                vertex.point_index = point_index;
                vertex
            })
            .collect();
        lod.faces = vec![face];
        let mut model = P3D::new(0x101);
        model.lods = vec![lod];
        model
    }

    /// Writes `model` as the MLOD file `path`.
    fn wrote(path: &Path, model: &P3D) {
        let mut data = Vec::new();
        model.write(&mut data).unwrap();
        fs::write(path, &data).unwrap();
    }

    /// The bytes that an edit writes for the model at `source`.
    fn edited(source: &Path, edits: &Edits) -> Vec<u8> {
        let mut model = match read_model(source).unwrap() {
            ModelFile::Mlod(model) => model,
            ModelFile::Binarized(_) => panic!("the source is an MLOD model"),
        };
        apply(&mut model, edits).unwrap();
        let mut data = Vec::new();
        model.write(&mut data).unwrap();
        data
    }

    /// The file `a.p3d` of a temporary folder with the model of the tests, and the bytes of its edit.
    fn source_and_edit() -> (tempfile::TempDir, PathBuf, Vec<u8>) {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a.p3d");
        wrote(&source, &model());
        let data = edited(&source, &double_sided());
        (dir, source, data)
    }

    #[test]
    fn limited_writer_bounds_memory_and_counts_exact_size() {
        let mut writer = LimitedWriter::new(16);
        assert_eq!(writer.write(&[0u8; 10]).unwrap(), 10);
        assert!(
            writer.data.capacity() <= 16,
            "capacity {} exceeded limit 16",
            writer.data.capacity()
        );
        assert_eq!(writer.write(&[0u8; 20]).unwrap(), 20);
        assert_eq!(writer.written, 30);
        assert!(writer.data.is_empty(), "the kept bytes go after the limit");
        let text = writer.finish().unwrap_err().to_string();
        assert!(text.contains("30"), "{text}");
        assert!(text.contains("16"), "{text}");
    }

    #[test]
    fn cmd_edit_within_checks_exact_boundary_and_names_both_sizes() {
        let (dir, source, data) = source_and_edit();
        let edits = double_sided();
        let n = u64::try_from(data.len()).unwrap();

        let ok_target = dir.path().join("b.p3d");
        assert!(edit_within(&source, &ok_target, false, &edits, n).is_ok());
        assert!(ok_target.exists());

        let too_big_target = dir.path().join("c.p3d");
        let err = edit_within(&source, &too_big_target, false, &edits, n - 1).unwrap_err();
        assert!(!too_big_target.exists());
        let text = err.to_string();
        assert!(text.contains(&n.to_string()), "{text}");
        assert!(text.contains(&(n - 1).to_string()), "{text}");
    }

    #[test]
    fn cmd_edit_within_leaves_source_unchanged_in_place_when_over_limit() {
        let (dir, source, data) = source_and_edit();
        let edits = double_sided();
        let n = u64::try_from(data.len()).unwrap();
        let before = fs::read(&source).unwrap();

        assert!(edit_within(&source, &source, true, &edits, n - 1).is_err());
        assert_eq!(fs::read(&source).unwrap(), before);
        let mut names = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        names.sort();
        assert_eq!(names, ["a.p3d"]);
    }
}
