//! `dayzmake inspect` for models.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Error, Read, Seek, SeekFrom, Write};

use dayzmake_core::error;
use dayzmake_core::error::{ErrorExt, printable};
use dayzmake_core::odol::Odol;
use dayzmake_core::p3d::{LodCounts, LodKind, P3D, TagData, Tagg, Weights, model_magic};

/// Writes what is in a model to the output. MLOD and ODOL versions 53 to 56 are
/// listed; for other ODOL versions and for BMTR only the format and version are known.
///
/// # Errors
///
/// Returns an error if the input is not a model or cannot be read, or the output cannot be written.
pub fn cmd_inspect<I: Read + Seek, O: Write>(input: &mut I, output: &mut O) -> Result<(), Error> {
    match model_magic(input)? {
        Some(ref m) if m == b"MLOD" => {}
        Some(m) => {
            input.seek(SeekFrom::Current(4))?;
            let mut bytes = [0u8; 4];
            input
                .read_exact(&mut bytes)
                .prepend_error("Failed to read the version:")?;
            let version = u32::from_le_bytes(bytes);
            let (name, what) = if &m == b"ODOL" {
                ("ODOL", "binarized model")
            } else {
                ("BMTR", "binarized animation")
            };
            writeln!(output, "Format:  {name} ({what})")?;
            writeln!(output, "Version: {version}")?;
            if &m == b"ODOL" {
                if Odol::supports(version) {
                    input.seek(SeekFrom::Start(0))?;
                    let odol = Odol::read(input).prepend_error("Failed to read model:")?;
                    return write_odol(&odol, output);
                }
                writeln!(
                    output,
                    "Note: only versions 53 to 56 are decoded; the contents of this model are not listed."
                )?;
            }
            return Ok(());
        }
        None => return Err(error!("Not a P3D model (no MLOD, ODOL or BMTR header).")),
    }

    let p3d = P3D::read(input).prepend_error("Failed to read model:")?;

    writeln!(output, "Format:  MLOD (editable model)")?;
    writeln!(output, "Version: {}", p3d.version)?;
    writeln!(output, "LODs:    {}", p3d.lods.len())?;
    writeln!(output)?;

    writeln!(
        output,
        "  #  {:24} {:>8} {:>8} {:>8} {:>8}",
        "LOD", "Points", "Faces", "Normals", "UV sets"
    )?;
    for (i, lod) in p3d.lods.iter().enumerate() {
        writeln!(
            output,
            "{:3}  {:24} {:8} {:8} {:8} {:8}",
            i,
            printable(&lod.name()),
            lod.points.len(),
            lod.faces.len(),
            lod.face_normals.len(),
            lod.uv_set_count()
        )?;
    }

    writeln!(output)?;
    writeln!(output, "Textures:")?;
    for (name, count) in p3d.textures() {
        writeln!(output, "- {} ({count} faces)", printable(name))?;
    }
    writeln!(output, "Materials:")?;
    for (name, count) in p3d.materials() {
        writeln!(output, "- {} ({count} faces)", printable(name))?;
    }

    writeln!(output)?;
    writeln!(output, "Properties:")?;
    for (i, lod) in p3d.lods.iter().enumerate() {
        for (name, value) in lod.properties() {
            writeln!(
                output,
                "- LOD {i}: {} = {}",
                printable(&name),
                printable(&value)
            )?;
        }
    }

    writeln!(output)?;
    writeln!(output, "Selections:")?;
    for (i, lod) in p3d.lods.iter().enumerate() {
        let counts = lod.counts();
        let selections: Vec<String> = lod
            .taggs
            .iter()
            .filter(|tagg| tagg.is_selection())
            .map(|tagg| describe_selection(tagg, counts))
            .collect();
        if !selections.is_empty() {
            writeln!(
                output,
                "- LOD {} ({}): {}",
                i,
                printable(&lod.name()),
                selections.join(", ")
            )?;
        }
    }

    write_mlod_sections(&p3d, output)
}

/// The weights of the active selection `tagg`, or [`None`] if they cannot be decoded.
fn weights(tagg: &Tagg, counts: LodCounts) -> Option<Weights> {
    match TagData::decode(tagg, counts) {
        Ok(TagData::Weights(weights)) => Some(weights),
        _ => None,
    }
}

/// The name of a selection with its numbers of points and faces.
fn describe_selection(tagg: &Tagg, counts: LodCounts) -> String {
    let name = printable(&tagg.name);
    if tagg.active == 0 {
        return format!("{name} (inactive)");
    }
    match weights(tagg, counts) {
        Some(weights) => format!(
            "{name} ({}p/{}f)",
            weights.point_indices().count(),
            weights.face_indices().count()
        ),
        None => format!("{name} (unreadable)"),
    }
}

/// The mass, the proxies and the memory points of an MLOD model; a section without items is left
/// out.
fn write_mlod_sections<O: Write>(p3d: &P3D, output: &mut O) -> Result<(), Error> {
    let mut masses = Vec::new();
    let mut proxies = Vec::new();
    for (i, lod) in p3d.lods.iter().enumerate() {
        let mass = match lod.total_mass() {
            Ok(None) => None,
            Ok(Some(total)) => {
                // The file has `f32` masses; more digits would only show noise.
                #[expect(clippy::cast_possible_truncation, reason = "shown as f32")]
                let shown = total as f32;
                // A sum of large masses can be too large for `f32`.
                Some(if shown.is_finite() || !total.is_finite() {
                    shown.to_string()
                } else {
                    total.to_string()
                })
            }
            Err(_) => Some("(unreadable)".to_string()),
        };
        if let Some(mass) = mass {
            masses.push(format!("- LOD {i} ({}): {mass}", printable(&lod.name())));
        }
        for proxy in lod.proxies() {
            proxies.push(format!(
                "- LOD {i}: {} at {}",
                printable(&proxy.model),
                point_text(proxy.position)
            ));
        }
    }

    for (header, lines) in [
        ("Mass:", masses),
        ("Proxies:", proxies),
        ("Memory points:", memory_point_lines(p3d)),
    ] {
        if lines.is_empty() {
            continue;
        }
        writeln!(output)?;
        writeln!(output, "{header}")?;
        for line in lines {
            writeln!(output, "{line}")?;
        }
    }
    Ok(())
}

/// One line for each selection of the Memory LOD that has points or cannot be decoded.
/// (`P3D::memory_points` fails as a whole for one bad selection.)
fn memory_point_lines(p3d: &P3D) -> Vec<String> {
    let Some(lod) = p3d.lod(LodKind::Memory) else {
        return Vec::new();
    };
    let counts = lod.counts();
    lod.taggs
        .iter()
        .filter(|tagg| tagg.active != 0 && tagg.is_selection())
        .filter_map(|tagg| {
            let name = printable(&tagg.name);
            let Some(weights) = weights(tagg, counts) else {
                return Some(format!("- {name}: (unreadable)"));
            };
            let points: Vec<String> = weights
                .point_indices()
                .filter_map(|index| lod.points.get(index))
                .map(|point| point_text(point.coords.into()))
                .collect();
            (!points.is_empty()).then(|| format!("- {name}: {}", points.join(", ")))
        })
        .collect()
}

fn point_text([x, y, z]: [f32; 3]) -> String {
    format!("({x}, {y}, {z})")
}

/// The listing of an ODOL model, laid out like the MLOD one.
fn write_odol<O: Write>(odol: &Odol, output: &mut O) -> Result<(), Error> {
    writeln!(output, "LODs:    {}", odol.lods.len())?;
    if odol.skeleton_name.is_empty() {
        writeln!(output, "Skeleton: none")?;
    } else {
        writeln!(
            output,
            "Skeleton: {} ({} bones)",
            printable(&odol.skeleton_name),
            odol.bone_count
        )?;
    }
    if !odol.property_class.is_empty() {
        writeln!(output, "Class:   {}", printable(&odol.property_class))?;
    }
    if !odol.property_damage.is_empty() {
        writeln!(output, "Damage:  {}", printable(&odol.property_damage))?;
    }
    writeln!(output, "Mass:    {}", odol.mass)?;
    writeln!(
        output,
        "Bounding box: ({}, {}, {}) to ({}, {}, {})",
        odol.bbox_min[0],
        odol.bbox_min[1],
        odol.bbox_min[2],
        odol.bbox_max[0],
        odol.bbox_max[1],
        odol.bbox_max[2]
    )?;
    let [x, y, z] = odol.bounding_center;
    writeln!(output, "Centre:  ({x}, {y}, {z})")?;
    writeln!(output)?;

    writeln!(output, "  #  {:24} {:>8} {:>8}", "LOD", "Vertices", "Faces")?;
    for (i, lod) in odol.lods.iter().enumerate() {
        writeln!(
            output,
            "{:3}  {:24} {:8} {:8}",
            i,
            printable(&lod.name()),
            lod.vertex_count,
            lod.face_count
        )?;
    }

    write_odol_sections(odol, output)
}

/// The sections after the LOD table; one without items is left out.
fn write_odol_sections<O: Write>(odol: &Odol, output: &mut O) -> Result<(), Error> {
    let (textures, materials) = count_names(odol);
    let textures: Vec<String> = textures
        .iter()
        .map(|(name, count)| format!("- {} ({count} LODs)", printable(name)))
        .collect();
    let materials: Vec<String> = materials
        .iter()
        .map(|(name, count)| {
            // an empty name is a built-in material, not a missing line
            let shown = if name.is_empty() {
                "(none)".to_string()
            } else {
                printable(name)
            };
            format!("- {shown} ({count} LODs)")
        })
        .collect();
    let mut proxies = Vec::new();
    let mut properties = Vec::new();
    let mut selections = Vec::new();
    for (i, lod) in odol.lods.iter().enumerate() {
        for proxy in &lod.proxies {
            proxies.push(format!("- LOD {i}: {}", printable(proxy)));
        }
        for (name, value) in &lod.properties {
            properties.push(format!(
                "- LOD {i}: {} = {}",
                printable(name),
                printable(value)
            ));
        }
        if !lod.selections.is_empty() {
            selections.push(format!(
                "- LOD {} ({}): {}",
                i,
                printable(&lod.name()),
                printable(&lod.selections.join(", "))
            ));
        }
    }
    let animations: Vec<String> = odol
        .animations
        .iter()
        .map(|a| {
            format!(
                "- {} (source {}, type {})",
                printable(&a.name),
                printable(&a.source),
                a.kind
            )
        })
        .collect();

    // Sections without items are left out. The materials follow the textures directly.
    let mut glue = false;
    for (header, lines, joined) in [
        ("Textures:", &textures, false),
        ("Materials:", &materials, true),
        ("Proxies:", &proxies, false),
        ("Properties:", &properties, false),
        ("Selections:", &selections, false),
        ("Animations:", &animations, false),
    ] {
        if lines.is_empty() {
            continue;
        }
        if !(joined && glue) {
            writeln!(output)?;
        }
        writeln!(output, "{header}")?;
        for line in lines {
            writeln!(output, "{line}")?;
        }
        glue = header == "Textures:";
    }
    Ok(())
}

/// Texture and material names in sorted order, with the number of LODs that use each.
fn count_names(odol: &Odol) -> (BTreeMap<&str, usize>, BTreeMap<&str, usize>) {
    let mut textures: BTreeMap<&str, usize> = BTreeMap::new();
    let mut materials: BTreeMap<&str, usize> = BTreeMap::new();
    for lod in &odol.lods {
        // Each name counts once per LOD, however often the LOD mentions it.
        let mut lod_textures: BTreeSet<&str> = lod
            .textures
            .iter()
            .filter(|t| !t.is_empty())
            .map(String::as_str)
            .collect();
        let mut lod_materials: BTreeSet<&str> = BTreeSet::new();
        for m in &lod.materials {
            lod_materials.insert(&m.name);
            lod_textures.extend(
                m.textures
                    .iter()
                    .filter(|t| !t.is_empty())
                    .map(String::as_str),
            );
        }
        for t in lod_textures {
            *textures.entry(t).or_default() += 1;
        }
        for m in lod_materials {
            *materials.entry(m).or_default() += 1;
        }
    }
    (textures, materials)
}
