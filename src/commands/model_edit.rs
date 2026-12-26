//! `dayzmake model edit`: changes an MLOD model with the edits of `dayzmake_core::p3d`.

mod values;

use std::collections::BTreeSet;
use std::io::{Error, Write};
use std::path::Path;

use dayzmake_core::error;
use dayzmake_core::error::{ErrorExt, printable};
use dayzmake_core::p3d::{LOD, LodKind, Movement, P3D, ProxyPlacement};

use self::values::{BoxEdit, Corners, box_edit, movement, number, placed, property, property_name};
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
    /// The mass of the Geometry LOD in kg.
    pub mass: Option<String>,
    /// The memory points, each as `name=x,y,z`.
    pub memory_points: Vec<String>,
    /// The new proxies, each as `model=x,y,z`.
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

fn remove_proxy(model: &mut P3D, name: &str) -> Result<String, Error> {
    let mut lods = Vec::new();
    for (index, lod) in model.lods.iter_mut().enumerate() {
        let count = lod
            .taggs
            .iter()
            .filter(|tagg| tagg.active != 0 && tagg.name == name)
            .count();
        if count == 0 {
            continue;
        }
        // core removes one selection in each call, and each call reads the whole LOD
        if count > 1 {
            return Err(error!(
                "{} has {count} selections with the name \"{}\"; --remove-proxy needs a name that one \
                 selection has",
                lod_text(index, lod),
                printable(name)
            ));
        }
        lod.remove_proxy(name)?;
        lods.push(lod_text(index, lod));
    }
    if lods.is_empty() {
        return Err(error!("no LOD has the proxy \"{}\"", printable(name)));
    }
    Ok(format!(
        "remove-proxy: \"{}\" removed from {}",
        printable(name),
        lods.join(", ")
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

fn set_memory_point(model: &mut P3D, name: &str, position: [f32; 3]) -> Result<String, Error> {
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
    let point = lod.set_memory_point(name, position)?;
    let [x, y, z] = position;
    Ok(format!(
        "memory point: \"{}\" is point {point} of {} at ({x}, {y}, {z})",
        printable(name),
        lod_text(index, lod)
    ))
}

fn add_proxy(model: &mut P3D, path: &str, position: [f32; 3]) -> Result<String, Error> {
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
    let placement = ProxyPlacement::at(position);
    let mut name = String::new();
    for lod in model.lods.iter_mut().filter(|lod| is_visual(lod)) {
        name = lod.add_proxy(path, number, &placement)?;
    }
    let [x, y, z] = position;
    Ok(format!(
        "add-proxy: \"{}\" at ({x}, {y}, {z}) in {}",
        printable(&name),
        plural(visual, "visual LOD")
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

/// Runs the edits on the model and returns one line for each.
fn apply(model: &mut P3D, edits: &Edits) -> Result<Vec<String>, Error> {
    // all values are checked before the first edit
    let mass = edits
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
        .transpose()?;
    let memory_points = edits
        .memory_points
        .iter()
        .map(|value| placed(value, "--memory-point"))
        .collect::<Result<Vec<_>, _>>()?;
    let add_proxies = edits
        .add_proxies
        .iter()
        .map(|value| placed(value, "--add-proxy"))
        .collect::<Result<Vec<_>, _>>()?;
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
    let (add_boxes, material) = box_values(edits)?;
    let (set_lods, remove_lods) =
        property_edit_lods(model, edits, &properties, &remove_properties)?;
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
        lines.push(add_box(model, edit, material.unwrap_or_default())?);
    }
    if let Some(kg) = mass {
        lines.push(set_mass(model, kg)?);
    }
    for (name, position) in memory_points {
        lines.push(set_memory_point(model, name, position)?);
    }
    for (path, position) in add_proxies {
        lines.push(add_proxy(model, path, position)?);
    }
    Ok(lines)
}

/// Edits the model `source` and writes it to `target`, which can be the same file with `force`.
/// Returns one line for each edit. A failure leaves the target as it was.
///
/// # Errors
///
/// Fails when there is no edit, when a value is not valid, when the source is not an MLOD model,
/// when an edit fails, or when the target cannot be written or exists without `force`.
pub fn cmd_edit(
    source: &Path,
    target: &Path,
    force: bool,
    edits: &Edits,
) -> Result<Vec<String>, Error> {
    if edits.box_material.is_some() && edits.add_boxes.is_empty() {
        return Err(error!("--box-material needs --add-box"));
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
        || !edits.memory_points.is_empty()
        || !edits.add_proxies.is_empty());
    if none {
        return Err(error!("no edit is given"));
    }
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
    let mut data = Vec::new();
    model.write(&mut data)?;
    output
        .write_all(&data)
        .prepend_error("Failed to write output:")?;
    output.commit()?;
    Ok(lines)
}
