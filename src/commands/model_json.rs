//! `dayzmake model export` and `model import`: converts an MLOD model to JSON and back with
//! `dayzmake_core::p3d::json`.

use std::fs::{self, File};
use std::io::{Error, Read, Write};
use std::path::Path;

use dayzmake_core::error;
use dayzmake_core::error::{ErrorExt, printable};
use dayzmake_core::p3d::json::{MAX_JSON_BYTES, from_json, to_json};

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

/// Converts the MLOD model `source` to JSON. With a `target`, writes the text there and returns
/// `None`. Without one, returns the text. A failure leaves the target as it was.
///
/// # Errors
///
/// Fails when the source is not an MLOD model in a regular file, when the model or its text is
/// too large, or when the target cannot be written or exists without `force`.
pub fn cmd_export(
    source: &Path,
    target: Option<&Path>,
    force: bool,
) -> Result<Option<String>, Error> {
    let output = target
        .map(|target| AtomicTarget::create(target, force))
        .transpose()?;
    let text = match read_model(source) {
        Ok(ModelFile::Mlod(model)) => to_json(&model).map_err(|error| error.to_string()),
        Ok(ModelFile::Binarized(magic)) => Err(binarized(magic)),
        Err(error) => Err(error.to_string()),
    }
    .map_err(|why| named(source, &why))?;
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
/// is not the JSON of a model, or when the target cannot be written or exists without `force`.
pub fn cmd_import(source: &Path, target: &Path, force: bool) -> Result<(), Error> {
    let output = AtomicTarget::create(target, force)?;
    let model = read_text(source)
        .and_then(|text| from_json(&text))
        .map_err(|error| named(source, &error.to_string()))?;
    let mut data = Vec::new();
    model.write(&mut data)?;
    write_output(output, &data)
}
