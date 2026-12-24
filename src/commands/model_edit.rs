//! `dayzmake model edit`: changes an MLOD model with the edits of `dayzmake_core::p3d`.

use std::collections::BTreeSet;
use std::io::{Error, Write};
use std::path::Path;

use dayzmake_core::error;
use dayzmake_core::error::{ErrorExt, printable};
use dayzmake_core::p3d::{LOD, LodKind, P3D, ProxyPlacement};

use super::model_check::{ModelFile, binarized, read_model};
use crate::cli_io::AtomicTarget;

/// The resolution number of a new Memory LOD.
const MEMORY: f32 = 1.0e15;

/// The edits of one call, with the values as the user gives them. [`cmd_edit`] runs them in the
/// order of the fields.
#[derive(Debug, Clone, Default)]
pub struct Edits {
    /// Convert the axes of Blender to the axes of DayZ.
    pub from_blender: bool,
    /// The selections of the proxies to remove.
    pub remove_proxies: Vec<String>,
    /// Give each face of the visual LODs a twin.
    pub double_sided: bool,
    /// Split the quads of all LODs.
    pub triangulate: bool,
    /// The mass of the Geometry LOD in kg.
    pub mass: Option<String>,
    /// The memory points, each as `name=x,y,z`.
    pub memory_points: Vec<String>,
    /// The new proxies, each as `model=x,y,z`.
    pub add_proxies: Vec<String>,
}

/// A name with a position.
type Placed<'a> = (&'a str, [f32; 3]);

/// A number that is finite as an `f32`.
fn number(value: &str) -> Option<f32> {
    value.trim().parse::<f32>().ok().filter(|n| n.is_finite())
}

/// Splits `name=x,y,z` at the last `=`.
fn placed<'a>(value: &'a str, argument: &str) -> Result<Placed<'a>, Error> {
    value
        .rsplit_once('=')
        .and_then(|(name, position)| {
            let mut numbers = position.split(',').map(number);
            let position = [numbers.next()??, numbers.next()??, numbers.next()??];
            numbers.next().is_none().then_some((name, position))
        })
        .ok_or_else(|| {
            error!(
                "{argument} must be a name, \"=\" and three numbers x,y,z, not \"{}\"",
                printable(value)
            )
        })
}

fn plural(count: usize, one: &str) -> String {
    let ending = if count == 1 { "" } else { "s" };
    format!("{count} {one}{ending}")
}

fn lod_text(index: usize, lod: &LOD) -> String {
    format!("LOD {index} ({})", printable(&lod.name()))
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
    let none = !(edits.from_blender
        || edits.double_sided
        || edits.triangulate
        || edits.mass.is_some()
        || !edits.remove_proxies.is_empty()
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
