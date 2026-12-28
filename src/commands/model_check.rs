//! `dayzmake model check`: reads MLOD models and prints the findings of `dayzmake_core::p3d::check`.

use std::fmt::Write as _;
use std::fs;
use std::io::{Cursor, Error};
use std::path::{Path, PathBuf};

use serde::Serialize;

use dayzmake_core::config::Config;
use dayzmake_core::error;
use dayzmake_core::error::printable;
use dayzmake_core::measure::read_model_file;
use dayzmake_core::p3d::LodKind;
use dayzmake_core::p3d::P3D;
use dayzmake_core::p3d::check::{
    CheckOptions, Finding, Profile, Severity, wheel_slots_from_config,
};
use dayzmake_core::warning::WarningSink;

/// The version of the JSON output.
const SCHEMA: u32 = 1;

/// The names that a required LOD can have, with the kind of each, in the order of the message about
/// a wrong name.
const LOD_NAMES: &[(&str, LodKind)] = &[
    ("visual", LodKind::Visual),
    ("view-gunner", LodKind::ViewGunner),
    ("view-pilot", LodKind::ViewPilot),
    ("view-cargo", LodKind::ViewCargo),
    ("shadow-volume", LodKind::ShadowVolume),
    ("geometry", LodKind::Geometry),
    ("memory", LodKind::Memory),
    ("land-contact", LodKind::LandContact),
    ("roadway", LodKind::Roadway),
    ("paths", LodKind::Paths),
    ("hit-points", LodKind::HitPoints),
    ("view-geometry", LodKind::ViewGeometry),
    ("fire-geometry", LodKind::FireGeometry),
];

/// The names of the profiles of a model, in the order of the message about a wrong name.
const PROFILE_NAMES: &[&str] = &["vehicle"];

/// The options of [`cmd_check`].
#[derive(Debug, Clone)]
pub struct CheckArgs {
    /// Whether the answer is JSON.
    pub json: bool,
    /// Whether the notes are in the text.
    pub notes: bool,
    /// The LODs that a model must have, as the names that the caller gave.
    pub require_lods: Vec<String>,
    /// The kind of model, as the caller gave it.
    pub profile: Option<String>,
    /// The `config.cpp` of the vehicle, for the slots of its wheels. Needs the profile `vehicle`.
    pub config: Option<PathBuf>,
}

/// `a`, `a or b` or `a, b or c`.
fn or_list(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [only] => (*only).to_string(),
        [first @ .., last] => format!("{} or {last}", first.join(", ")),
    }
}

/// Reads the names of the LODs that a model must have. `name` is the name of the argument in the
/// message about a wrong name.
///
/// # Errors
///
/// Fails when a name is none of the [`LodKind`]s of `LOD_NAMES`.
pub fn parse_lods(names: &[String], name: &str) -> Result<Vec<LodKind>, Error> {
    names
        .iter()
        .map(|value| {
            LodKind::from_name(value)
                .and_then(|kind| LOD_NAMES.iter().find(|(_, named)| *named == kind))
                .map(|&(_, kind)| kind)
                .ok_or_else(|| {
                    let accepted: Vec<&str> = LOD_NAMES.iter().map(|&(name, _)| name).collect();
                    error!(
                        "{name} must be {}, not \"{}\"",
                        or_list(&accepted),
                        printable(value)
                    )
                })
        })
        .collect()
}

/// Reads the name of the profile of a model, or no profile. `name` is the name of the argument in
/// the message about a wrong name.
///
/// # Errors
///
/// Fails when the name is none of the profiles of `PROFILE_NAMES`.
pub fn parse_profile(name: Option<&str>, argument: &str) -> Result<Option<Profile>, Error> {
    name.map_or(Ok(None), |value| {
        Profile::from_name(value).map(Some).ok_or_else(|| {
            error!(
                "{argument} must be {}, not \"{}\"",
                or_list(PROFILE_NAMES),
                printable(value)
            )
        })
    })
}

/// The answer of a check.
#[derive(Debug, Clone)]
pub struct CheckReport {
    /// The findings and the summary, or the JSON. It ends without a line break.
    pub text: String,
    /// Why the status is 1.
    pub failed: Option<String>,
    /// A path that the caller named cannot be read or is binarized, or no model was checked.
    pub incomplete: bool,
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
    /// The user gave the path, so a binarized model is an error and a failure leaves the check
    /// incomplete.
    named: bool,
    error: Option<Error>,
}

/// What one file gives.
enum Outcome {
    Checked(Vec<Finding>),
    /// The file has the magic of a binarized model.
    Binarized(&'static str),
}

/// All files with the extension `p3d` below `root`, in the order of their paths. Links to folders
/// are not followed, so the search has an end. Links to files count as files. Only `root` is named:
/// it is the folder that the caller gave.
fn search(root: &Path) -> Vec<Target> {
    let mut found = Vec::new();
    let mut fail = |named: bool, path: PathBuf, error: Option<Error>| {
        found.push(Target { path, named, error });
    };
    // a list in place of recursion: the depth of the folders has no limit
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let named = folder == root;
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) => {
                fail(named, folder, Some(error));
                continue;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    fail(named, folder.clone(), Some(error));
                    break;
                }
            };
            let path = entry.path();
            let is_model = path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("p3d"));
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(path),
                Ok(kind) if is_model && !(kind.is_symlink() && path.is_dir()) => {
                    fail(false, path, None);
                }
                Ok(_) => {}
                Err(error) => fail(false, path, Some(error)),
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
fn check_file(path: &Path, options: &CheckOptions) -> Result<Outcome, Error> {
    Ok(match read_model(path)? {
        ModelFile::Mlod(model) => Outcome::Checked(model.check(options)),
        ModelFile::Binarized(magic) => Outcome::Binarized(magic),
    })
}

/// Reads and preprocesses the config at this path, text or rapified.
///
/// # Errors
///
/// Fails when the file cannot be read, or when the preprocessing or the parse fails.
fn read_config(path: &Path, warnings: &mut dyn WarningSink) -> Result<Config, Error> {
    // a device or a pipe can have no end
    if !fs::metadata(path)?.is_file() {
        return Err(error!(
            "{}: not a regular file",
            printable(&path.display().to_string())
        ));
    }
    let mut file = fs::File::open(path)?;
    Config::read(&mut file, Some(path.to_path_buf()), &[], warnings)
}

/// "1 error" or "2 errors".
fn count(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

/// Adds the summary to the text: `checked 1 model: 1 error, 0 warnings, 2 notes (1 binarized model
/// left out)`.
fn write_summary(text: &mut String, checked: usize, answer: &Answer) {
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

/// Checks each model: a file, or all files with the extension `p3d` in a folder and its subfolders.
/// Notes are in the text only with `options.notes`; the summary and the JSON always have them. The
/// report is incomplete when a path that the caller named was not checked, or when there was no model
/// to check.
///
/// # Errors
///
/// Fails when a name of `options.require_lods` is no LOD kind or the name of `options.profile` is no
/// profile, before it reads a model, and when the answer cannot be made into JSON. Fails too when
/// `options.config` is given without the profile `vehicle`, and when the config cannot be read. A
/// model that cannot be read is part of the answer.
pub fn cmd_check(
    models: &[PathBuf],
    options: &CheckArgs,
    warnings: &mut dyn WarningSink,
) -> Result<CheckReport, Error> {
    let mut check_options = CheckOptions::new();
    check_options.required_lods = parse_lods(&options.require_lods, "--require-lod")?;
    check_options.profile = parse_profile(options.profile.as_deref(), "--profile")?;
    if let Some(path) = &options.config {
        if check_options.profile != Some(Profile::Vehicle) {
            return Err(error!("--config needs --profile vehicle"));
        }
        check_options.wheel_slots = wheel_slots_from_config(&read_config(path, warnings)?);
    }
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
    let mut incomplete = false;
    let mut text = String::new();
    for target in targets {
        let outcome = match target.error {
            Some(error) => Err(error.to_string()),
            None => match check_file(&target.path, &check_options) {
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
                    if options.notes || finding.severity != Severity::Note {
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
                // a named path that was not checked leaves the answer incomplete; a bad file that
                // the search found in a named folder is a finding of that folder
                incomplete |= target.named;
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
    if options.json {
        text = serde_json::to_string(&answer).map_err(|why| error!("cannot serialize: {why}"))?;
    } else {
        write_summary(&mut text, checked, &answer);
    }
    Ok(CheckReport {
        text,
        failed,
        incomplete: incomplete || checked == 0,
    })
}
