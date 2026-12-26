//! `dayzmake model export` and `model import`: converts an MLOD model to JSON and back with
//! `dayzmake_core::p3d::json`.

use std::fs::{self, File};
use std::io::{Error, Read, Write};
use std::path::Path;

use dayzmake_core::error;
use dayzmake_core::error::{ErrorExt, printable};
use dayzmake_core::p3d::P3D;
use dayzmake_core::p3d::json::{ExportOptions, MAX_JSON_BYTES, from_json, to_json_with};

use super::model_check::{ModelFile, binarized, read_model};
use crate::cli_io::AtomicTarget;

/// The error with the path of the file in front.
fn named(path: &Path, why: &str) -> Error {
    let path = path.display().to_string();
    error!("{}: {}", printable(&path), why)
}

fn too_large() -> Error {
    error!("the JSON text has more than {MAX_JSON_BYTES} bytes")
}

/// Reads a text of at most [`MAX_JSON_BYTES`] from a regular file.
fn read_text(path: &Path) -> Result<String, Error> {
    let metadata = fs::metadata(path)?;
    // a device or a pipe can have no end
    if !metadata.is_file() {
        return Err(error!("not a regular file"));
    }
    let limit = u64::try_from(MAX_JSON_BYTES).map_err(|_| too_large())?;
    if metadata.len() > limit {
        return Err(too_large());
    }
    let mut text = String::new();
    // the file can grow after the check
    File::open(path)?
        .take(limit.saturating_add(1))
        .read_to_string(&mut text)?;
    if text.len() > MAX_JSON_BYTES {
        return Err(too_large());
    }
    // some Windows tools start a UTF-8 file with a byte order mark
    if text.starts_with('\u{feff}') {
        text.remove(0);
    }
    Ok(text)
}

fn write_output(mut output: AtomicTarget, data: &[u8]) -> Result<(), Error> {
    output
        .write_all(data)
        .prepend_error("Failed to write output:")?;
    output.commit()
}

/// The options of `model export`.
#[derive(Debug, Clone, Default)]
pub struct ExportArgs {
    /// The LODs to write, each by index, name or kind; all LODs without a value.
    pub lods: Vec<String>,
    /// Whether the export leaves out the proxies.
    pub no_proxies: bool,
}

/// The most LODs that an error lists.
const SHOWN_LODS: usize = 20;

/// The LODs of `model` with their names, as an error lists them:
/// `0 (Resolution 1), 1 (Geometry)`, and after [`SHOWN_LODS`] LODs `and 5 more`.
fn lod_names(model: &P3D) -> String {
    if model.lods.is_empty() {
        return "no LODs".to_string();
    }
    let mut names: Vec<String> = model
        .lods
        .iter()
        .take(SHOWN_LODS)
        .enumerate()
        .map(|(index, lod)| format!("{index} ({})", printable(&lod.name())))
        .collect();
    if let Some(more) = model.lods.len().checked_sub(SHOWN_LODS).filter(|&n| n > 0) {
        names.push(format!("and {more} more"));
    }
    names.join(", ")
}

/// The LODs that the values of `--lod` name, in the order of the file, or `None` for all LODs.
///
/// # Errors
///
/// Returns an error for a value that names no LOD of `model`. The message lists the LODs that the
/// model has.
fn lod_selection(model: &P3D, wanted: &[String]) -> Result<Option<Vec<usize>>, Error> {
    if wanted.is_empty() {
        return Ok(None);
    }
    let mut chosen = vec![false; model.lods.len()];
    for value in wanted {
        let found = model.find_lods(value);
        if found.is_empty() {
            return Err(error!(
                "the model has no LOD \"{}\"; it has {}",
                printable(value),
                lod_names(model)
            ));
        }
        for index in found {
            if let Some(slot) = chosen.get_mut(index) {
                *slot = true;
            }
        }
    }
    let lods = model
        .lods
        .iter()
        .enumerate()
        .filter(|&(index, _)| chosen.get(index) == Some(&true))
        .map(|(index, _)| index)
        .collect();
    Ok(Some(lods))
}

/// The options of an export of `model` with the arguments of the command.
fn export_options(model: &P3D, args: &ExportArgs) -> Result<ExportOptions, Error> {
    let mut options = ExportOptions::new();
    options.lods = lod_selection(model, &args.lods)?;
    options.proxies = !args.no_proxies;
    Ok(options)
}

/// Converts the MLOD model `source` to JSON. With a `target`, writes the text there and returns
/// `None`. Without one, returns the text. A failure leaves the target as it was.
///
/// The export writes the LODs of `args.lods` and leaves out the proxies if `args.no_proxies` is
/// set. Such an export is partial: `model import` refuses it.
///
/// # Errors
///
/// Fails when the source is not an MLOD model in a regular file, when a value of `--lod` names no
/// LOD, when the model or its text is too large, or when the target cannot be written or exists
/// without `force`.
pub fn cmd_export(
    source: &Path,
    target: Option<&Path>,
    force: bool,
    args: &ExportArgs,
) -> Result<Option<String>, Error> {
    let output = target
        .map(|target| AtomicTarget::create(target, force))
        .transpose()?;
    let model = match read_model(source) {
        Ok(ModelFile::Mlod(model)) => model,
        Ok(ModelFile::Binarized(magic)) => return Err(named(source, &binarized(magic))),
        Err(error) => return Err(named(source, &error.to_string())),
    };
    let text = export_options(&model, args)
        .and_then(|options| to_json_with(&model, &options))
        .map_err(|error| named(source, &error.to_string()))?;
    match output {
        Some(output) => write_output(output, text.as_bytes()).map(|()| None),
        None => Ok(Some(text)),
    }
}

/// Converts the JSON text in `source` to an MLOD model and writes it to `target`. A failure
/// leaves the target as it was.
///
/// # Errors
///
/// Fails when the source is not a regular file, when it has more than [`MAX_JSON_BYTES`], when it
/// is not the JSON of a model, when it is a partial export, or when the target cannot be written
/// or exists without `force`.
pub fn cmd_import(source: &Path, target: &Path, force: bool) -> Result<(), Error> {
    let output = AtomicTarget::create(target, force)?;
    let model = read_text(source)
        .and_then(|text| from_json(&text))
        .map_err(|error| named(source, &error.to_string()))?;
    let mut data = Vec::new();
    model.write(&mut data)?;
    write_output(output, &data)
}
