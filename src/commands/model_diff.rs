//! `dayzmake model diff`: reads two MLOD models and prints what `dayzmake_core::p3d::diff` finds.

use std::fmt::Write as _;
use std::io::Error;
use std::path::Path;

use serde::Serialize;

use dayzmake_core::error;
use dayzmake_core::error::printable;
use dayzmake_core::p3d::P3D;
use dayzmake_core::p3d::diff::{DiffOptions, Difference, diff};

use super::model_check::{ModelFile, binarized, read_model};

/// The version of the JSON output.
const SCHEMA: u32 = 1;

/// The tolerance of the command and of the MCP tool without one.
const DEFAULT_TOLERANCE: f32 = 0.00001;

/// The answer of a comparison.
#[derive(Debug, Clone)]
pub struct DiffReport {
    /// The differences and their number, or the JSON. It ends without a line break.
    pub text: String,
    /// Why the status is 1.
    pub failed: Option<String>,
}

#[derive(Serialize)]
struct Answer {
    schema: u32,
    equal: bool,
    tolerance: f32,
    differences: Vec<Entry>,
}

#[derive(Serialize)]
struct Entry {
    what: &'static str,
    lod_a: Option<usize>,
    lod_b: Option<usize>,
    lod_name: Option<String>,
    message: String,
}

impl From<Difference> for Entry {
    fn from(difference: Difference) -> Entry {
        Entry {
            what: difference.what,
            lod_a: difference.lod_a,
            lod_b: difference.lod_b,
            lod_name: difference.lod_name,
            message: difference.message,
        }
    }
}

/// The tolerance that the user gives as `value` for the argument `name`.
///
/// # Errors
///
/// Fails when `value` is not a finite number of 0 or more.
pub fn parse_tolerance(value: Option<&str>, name: &str) -> Result<f32, Error> {
    let Some(value) = value else {
        return Ok(DEFAULT_TOLERANCE);
    };
    value
        .parse::<f32>()
        .ok()
        .filter(|tolerance| tolerance.is_finite() && *tolerance >= 0.0)
        // -0 is shown as 0
        .map(f32::abs)
        .ok_or_else(|| {
            error!(
                "{name} must be a number of 0 or more, not \"{}\"",
                printable(value)
            )
        })
}

/// Reads one of the two models. An error names the file.
fn read(path: &Path) -> Result<P3D, Error> {
    let fail = |why: String| {
        let path = path.display().to_string();
        error!("{}: {}", printable(&path), printable(&why))
    };
    match read_model(path) {
        Ok(ModelFile::Mlod(model)) => Ok(model),
        Ok(ModelFile::Binarized(magic)) => Err(fail(binarized(magic))),
        Err(error) => Err(fail(error.to_string())),
    }
}

/// Compares the models `a` and `b`, see [`diff`].
///
/// # Errors
///
/// Fails when a file cannot be read as an MLOD model, or the answer cannot be made into JSON.
pub fn cmd_diff(a: &Path, b: &Path, tolerance: f32, json: bool) -> Result<DiffReport, Error> {
    let differences = diff(&read(a)?, &read(b)?, &DiffOptions::new(tolerance));
    let count = differences.len();
    let failed = (count > 0).then(|| "the models differ".to_string());
    let text = if json {
        let answer = Answer {
            schema: SCHEMA,
            equal: count == 0,
            tolerance,
            differences: differences.into_iter().map(Entry::from).collect(),
        };
        serde_json::to_string(&answer).map_err(|why| error!("cannot serialize: {why}"))?
    } else if count == 0 {
        format!("no differences (tolerance {tolerance})")
    } else {
        let mut text = String::new();
        for difference in &differences {
            // a write to a String does not fail
            let _ = writeln!(text, "{difference}");
        }
        let plural = if count == 1 { "" } else { "s" };
        // a write to a String does not fail
        let _ = write!(text, "{count} difference{plural}");
        text
    };
    Ok(DiffReport { text, failed })
}
