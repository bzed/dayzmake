//! `dayzmake model check`: reads MLOD models and prints the findings of `dayzmake_core::p3d::check`.

use std::fmt::Write as _;
use std::fs;
use std::io::{Cursor, Error};
use std::path::{Path, PathBuf};

use serde::Serialize;

use dayzmake_core::error;
use dayzmake_core::error::printable;
use dayzmake_core::measure::read_model_file;
use dayzmake_core::p3d::P3D;
use dayzmake_core::p3d::check::{CheckOptions, Finding, Severity};

/// The version of the JSON output.
const SCHEMA: u32 = 1;

/// The answer of a check.
#[derive(Debug, Clone)]
pub struct CheckReport {
    /// The findings and the summary, or the JSON. It ends without a line break.
    pub text: String,
    /// Why the status is 1.
    pub failed: Option<String>,
}

#[derive(Serialize)]
struct Answer {
    schema: u32,
    models: Vec<Model>,
    skipped_binarized: usize,
    errors: usize,
    warnings: usize,
    notes: usize,
}

#[derive(Serialize)]
struct Model {
    path: String,
    /// Why the file was not checked.
    error: Option<String>,
    findings: Vec<Entry>,
}

#[derive(Serialize)]
struct Entry {
    severity: String,
    code: &'static str,
    lod: Option<usize>,
    lod_name: Option<String>,
    message: String,
}

impl From<&Finding> for Entry {
    fn from(finding: &Finding) -> Entry {
        Entry {
            severity: finding.severity.to_string(),
            code: finding.code,
            lod: finding.lod,
            lod_name: finding.lod_name.clone(),
            message: finding.message.clone(),
        }
    }
}

/// A path to check. `error` is set when the folder search cannot read it.
struct Target {
    path: PathBuf,
    /// The user gave the path, so a binarized model is an error.
    named: bool,
    error: Option<Error>,
}

/// What one file gives.
enum Outcome {
    Checked(Vec<Finding>),
    /// The file has the magic of a binarized model.
    Binarized(&'static str),
}

/// All files with the extension `p3d` below `folder`, in the order of their paths. Links to folders
/// are not followed, so the search has an end. Links to files count as files.
fn search(folder: &Path) -> Vec<Target> {
    let mut found = Vec::new();
    let mut fail = |path: PathBuf, error: Option<Error>| {
        found.push(Target {
            path,
            named: false,
            error,
        });
    };
    // a list in place of recursion: the depth of the folders has no limit
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) => {
                fail(folder, Some(error));
                continue;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    fail(folder.clone(), Some(error));
                    break;
                }
            };
            let path = entry.path();
            let is_model = path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("p3d"));
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(path),
                Ok(kind) if is_model && !(kind.is_symlink() && path.is_dir()) => fail(path, None),
                Ok(_) => {}
                Err(error) => fail(path, Some(error)),
            }
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

/// A model file that can be read.
pub(super) enum ModelFile {
    Mlod(P3D),
    /// The file has the magic of a binarized model.
    Binarized(&'static str),
}

/// Why a binarized model with this magic cannot be read.
pub(super) fn binarized(magic: &str) -> String {
    format!("this is a binarized {magic} model; only MLOD models can be read")
}

/// Reads an MLOD model, or finds that the file is binarized.
pub(super) fn read_model(path: &Path) -> Result<ModelFile, Error> {
    // a device or a pipe can have no end
    if !fs::metadata(path)?.is_file() {
        return Err(error!("not a regular file"));
    }
    let data = read_model_file(path)?;
    for magic in ["ODOL", "BMTR"] {
        if data.starts_with(magic.as_bytes()) {
            return Ok(ModelFile::Binarized(magic));
        }
    }
    P3D::read(&mut Cursor::new(data)).map(ModelFile::Mlod)
}

/// Reads and checks one file.
fn check_file(path: &Path) -> Result<Outcome, Error> {
    Ok(match read_model(path)? {
        ModelFile::Mlod(model) => Outcome::Checked(model.check(&CheckOptions::new())),
        ModelFile::Binarized(magic) => Outcome::Binarized(magic),
    })
}

/// "1 error" or "2 errors".
fn count(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

/// Checks each model: a file, or all files with the extension `p3d` in a folder and its subfolders.
/// Notes are in the text only with `notes`; the summary and the JSON always have them.
///
/// # Errors
///
/// Fails when the answer cannot be made into JSON. A file that cannot be read is part of the answer.
pub fn cmd_check(models: &[PathBuf], json: bool, notes: bool) -> Result<CheckReport, Error> {
    let targets = models.iter().flat_map(|path| {
        if path.is_dir() {
            search(path)
        } else {
            vec![Target {
                path: path.clone(),
                named: true,
                error: None,
            }]
        }
    });
    let mut answer = Answer {
        schema: SCHEMA,
        models: Vec::new(),
        skipped_binarized: 0,
        errors: 0,
        warnings: 0,
        notes: 0,
    };
    let mut checked = 0usize;
    let mut text = String::new();
    for target in targets {
        let outcome = match target.error {
            Some(error) => Err(error.to_string()),
            None => match check_file(&target.path) {
                Ok(Outcome::Binarized(magic)) if target.named => Err(binarized(magic)),
                Ok(outcome) => Ok(outcome),
                Err(error) => Err(error.to_string()),
            },
        };
        let path = target.path.display().to_string();
        let shown = printable(&path);
        let model = match outcome {
            Ok(Outcome::Binarized(_)) => {
                answer.skipped_binarized += 1;
                continue;
            }
            Ok(Outcome::Checked(findings)) => {
                checked += 1;
                for finding in &findings {
                    match finding.severity {
                        Severity::Error => answer.errors += 1,
                        Severity::Warning => answer.warnings += 1,
                        _ => answer.notes += 1,
                    }
                    if notes || finding.severity != Severity::Note {
                        // a write to a String does not fail
                        let _ = writeln!(text, "{shown}: {finding}");
                    }
                }
                Model {
                    path,
                    error: None,
                    findings: findings.iter().map(Entry::from).collect(),
                }
            }
            Err(why) => {
                answer.errors += 1;
                // a write to a String does not fail
                let _ = writeln!(text, "{shown}: error: {}", printable(&why));
                Model {
                    path,
                    error: Some(why),
                    findings: Vec::new(),
                }
            }
        };
        answer.models.push(model);
    }
    let failed = if answer.errors > 0 {
        Some(format!("the check found {}", count(answer.errors, "error")))
    } else if checked == 0 {
        Some("no models to check".to_string())
    } else {
        None
    };
    if json {
        text = serde_json::to_string(&answer).map_err(|why| error!("cannot serialize: {why}"))?;
    } else {
        // a write to a String does not fail
        let _ = write!(
            text,
            "checked {}: {}, {}, {}",
            count(checked, "model"),
            count(answer.errors, "error"),
            count(answer.warnings, "warning"),
            count(answer.notes, "note"),
        );
        if answer.skipped_binarized > 0 {
            let _ = write!(
                text,
                " ({} left out)",
                count(answer.skipped_binarized, "binarized model")
            );
        }
    }
    Ok(CheckReport { text, failed })
}
