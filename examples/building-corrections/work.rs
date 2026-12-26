//! The work of `building-corrections`: the commands `status`, `show` and `accept`. See
//! `docs/building-corrections.md`.
//!
//! The commands read the data file each time, so an edit needs no new build.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Error, ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use dayzmake_core::building::{
    Building, BuildingFilter, BuildingShape, Computed, Correction, CorrectionOptions,
    CorrectionState, Corrections, Entrance, EntranceKind, Fingerprint, KindOptions, MadeFor,
    Meshes, apply_correction, building_shape, fingerprint, kind,
};
use dayzmake_core::error;
use dayzmake_core::error::printable;
use dayzmake_core::image::{self, ImageFormat, Rgba, RgbaImage};
use dayzmake_core::index::catalogue::model_key;
use dayzmake_core::index::load::Loaded;
use dayzmake_core::index::steam::Branch;
use dayzmake_core::plan::{Plan, PlanOptions, marks_of};
use dayzmake_core::render::{Assets, LookupAssets, RenderOptions, render_plan};
use dayzmake_core::sheet::{
    ModelRecord, PictureOptions, SelectOptions, Selection, SheetOptions, select, sheet,
};
use dayzmake_core::warning::WarningSink;
use toml_edit::{Array, DocumentMut, InlineTable, Item, Key, Table, Value};

/// The width and height of a plan in pixels.
const PLAN_SIDE: u32 = 1024;
/// Entrances that differ by less, in metres, are the same: the data file has rounded numbers.
const SAME_M: f64 = 0.05;
/// Two directions with a larger dot product are the same.
const SAME_DIR: f64 = 0.999;

/// How to call the tool.
pub const USAGE: &str = "\
Usage: building-corrections [options] status [--json]
       building-corrections [options] show <model> [<folder>]
       building-corrections [options] accept <model>...

Options:
    --dayz <dir>      DayZ client or server folder (else the Steam install)
    --experimental    use the experimental branch
    --data <file>     another data file (else the one of this worktree)
    --size <px>       show: the width and height of the six pictures, 64 to 4096 (400)

See docs/building-corrections.md.";

/// The command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// `--dayz`.
    pub dayz: Option<PathBuf>,
    /// `--experimental`.
    pub experimental: bool,
    /// `--data`.
    pub data: Option<PathBuf>,
    /// `--size`.
    pub size: Option<u32>,
    /// What to do.
    pub command: Command,
}

/// What to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `status [--json]`
    Status {
        /// `--json`.
        json: bool,
    },
    /// `show <model> [<folder>]`
    Show {
        /// A class or a model path.
        model: String,
        /// Where the pictures go.
        folder: Option<PathBuf>,
    },
    /// `accept <model>...`
    Accept {
        /// Classes or model paths; at least one.
        models: Vec<String>,
    },
}

impl Args {
    /// Reads the arguments after the name of the program.
    pub fn parse(args: &[String]) -> Result<Self, Error> {
        let (mut dayz, mut experimental, mut data, mut json) = (None, false, None, false);
        let mut size = None;
        let mut words = Vec::new();
        let mut rest = args.iter();
        while let Some(arg) = rest.next() {
            let mut value = || {
                rest.next()
                    .map(PathBuf::from)
                    .ok_or_else(|| error!("{arg} needs a value\n{USAGE}"))
            };
            match arg.as_str() {
                "--dayz" => dayz = Some(value()?),
                "--data" => data = Some(value()?),
                "--size" => size = Some(picture_side(&value()?)?),
                "--experimental" => experimental = true,
                "--json" => json = true,
                option if option.starts_with('-') => {
                    return Err(error!("unknown option {}\n{USAGE}", printable(option)));
                }
                word => words.push(word.to_string()),
            }
        }
        let command = match words.split_first() {
            Some((first, [])) if first == "status" => Command::Status { json },
            Some((first, [model])) if first == "show" && !json => Command::Show {
                model: model.clone(),
                folder: None,
            },
            Some((first, [model, folder])) if first == "show" && !json => Command::Show {
                model: model.clone(),
                folder: Some(PathBuf::from(folder)),
            },
            Some((first, models)) if first == "accept" && !models.is_empty() && !json => {
                Command::Accept {
                    models: models.to_vec(),
                }
            }
            _ => {
                return Err(error!(
                    "wrong or missing command (status, show or accept)\n{USAGE}"
                ));
            }
        };
        if size.is_some() && !matches!(command, Command::Show { .. }) {
            return Err(error!("--size is for show\n{USAGE}"));
        }
        Ok(Self {
            dayz,
            experimental,
            data,
            size,
            command,
        })
    }
}

/// The value of `--size`.
fn picture_side(value: &Path) -> Result<u32, Error> {
    let side: u32 = value
        .to_str()
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| error!("--size needs a number of pixels\n{USAGE}"))?;
    RenderOptions::new(side, side, None).check()?;
    Ok(side)
}

/// What stands for the version of a new entry, which has no `made_for` yet: no model has it.
const NEW: &str = "1:0000000000000000000000000000000000000000";

/// `text` with a `made_for` in each entry that has none, so that it reads.
fn completed(text: &str) -> String {
    // what is no TOML gets its message from `Corrections::parse`
    let Ok(mut document) = text.parse::<DocumentMut>() else {
        return text.to_string();
    };
    let mut added = false;
    if let Some(models) = document.get_mut("model").and_then(Item::as_table_mut) {
        for (_, item) in models.iter_mut() {
            if let Some(entry) = item.as_table_mut()
                && !entry.contains_key("made_for")
            {
                let mut versions = Array::new();
                put(&mut versions, NEW, "new");
                entry.insert("made_for", Item::Value(Value::Array(versions)));
                added = true;
            }
        }
    }
    if added {
        document.to_string()
    } else {
        text.to_string()
    }
}

fn read(file: &Path) -> Result<(String, Corrections), Error> {
    let shown = printable(&file.display().to_string());
    let text = fs::read_to_string(file).map_err(|why| error!("cannot read {shown}: {why}"))?;
    let data = Corrections::parse(&completed(&text)).map_err(|why| error!("{shown}: {why}"))?;
    Ok((text, data))
}

/// What has work, and how much of the data is current.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// Entries with a fingerprint of the model, and reviewed models that did not change.
    pub current: usize,
    /// Entries for another version of the model.
    pub outdated: Vec<String>,
    /// Buildings that nobody looked at, and reviewed models that changed.
    pub not_reviewed: Vec<String>,
    /// Entries that give the values that the finder and the rules give.
    pub without_effect: Vec<String>,
    /// Entries and reviewed models without a model file.
    pub missing: Vec<String>,
    /// Buildings or entries whose model cannot be read.
    pub unreadable: Vec<String>,
    /// Current models whose version has no label of the stable branch, after a promotion of the experimental one.
    pub other_branch: Vec<String>,
    /// Entries with values that are not necessary, and the names of these values. Not a part of the work count.
    pub redundant: Vec<(String, Vec<&'static str>)>,
}

impl Status {
    fn kinds(&self) -> [(&'static str, &'static str, &[String]); 6] {
        [
            ("outdated", "outdated", &self.outdated),
            ("not_reviewed", "not reviewed", &self.not_reviewed),
            ("without_effect", "without effect", &self.without_effect),
            ("missing", "missing model", &self.missing),
            ("unreadable", "unreadable", &self.unreadable),
            (
                "other_branch_only",
                "accepted for the other branch only",
                &self.other_branch,
            ),
        ]
    }

    /// The number of models that have work.
    pub fn todo(&self) -> usize {
        self.kinds().iter().map(|(_, _, list)| list.len()).sum()
    }

    /// 0 without work, else 1.
    pub fn exit_status(&self) -> u8 {
        u8::from(self.todo() > 0)
    }

    /// The lines of `status`.
    pub fn text(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for (_, name, list) in self.kinds() {
            if list.is_empty() {
                continue;
            }
            lines.push(format!("{name} ({}):", list.len()));
            lines.extend(list.iter().map(|model| format!("  {}", printable(model))));
        }
        if !self.redundant.is_empty() {
            lines.push(format!(
                "values that are not necessary, low priority ({}):",
                self.redundant.len()
            ));
            lines.extend(
                self.redundant.iter().map(|(model, fields)| {
                    format!("  {}: {}", printable(model), fields.join(", "))
                }),
            );
        }
        lines.push(format!("current: {}", self.current));
        lines.push(format!("{} to do", self.todo()));
        lines
    }

    /// The answer of `status --json`.
    pub fn json(&self) -> String {
        let mut answer = serde_json::Map::new();
        answer.insert("current".into(), self.current.into());
        answer.insert("todo".into(), self.todo().into());
        for (key, _, list) in self.kinds() {
            answer.insert(key.into(), list.to_vec().into());
        }
        let redundant = self
            .redundant
            .iter()
            .map(|(model, fields)| serde_json::json!({ "model": model, "fields": fields }));
        answer.insert("redundant".into(), redundant.collect());
        serde_json::Value::Object(answer).to_string()
    }
}

/// The path of the model file of `path`, as the install writes it.
fn existing(loaded: &Loaded, path: &str) -> Option<String> {
    let entry = loaded.catalogue.model(path)?;
    (!entry.model_source.is_empty()).then(|| entry.model.trim_start_matches(['\\', '/']).into())
}

/// The collision mesh and the floors of the model; the error says why there are none.
fn meshes(assets: &mut LookupAssets<'_>, model: &str) -> Result<Meshes, Error> {
    let failed = |why: &dyn std::fmt::Display| {
        error!("{}: the model cannot be read: {why}", printable(model))
    };
    let bytes = assets
        .read(model)
        .ok_or_else(|| failed(&"model not found"))?
        .map_err(|why| failed(&why))?;
    Meshes::read(&bytes)
        .map_err(|why| failed(&why))?
        .ok_or_else(|| error!("{}: the model has no collision mesh", printable(model)))
}

/// Whether the correction gives nothing that the finder and the rules do not give.
fn without_effect(path: &str, building: &Building, correction: &Correction) -> bool {
    let computed = &building.computed;
    let style_holds = correction.style.is_none() || path_decides_style(path, computed);
    !building.excluded
        && building.kind == computed.kind
        && building.shape.enterable == computed.shape.enterable
        && same_ways(&building.shape.entrances, &computed.shape.entrances)
        && style_holds
}

/// A program with loot usages gets another style than dayzmake, when the path does not decide it.
fn path_decides_style(path: &str, computed: &Computed) -> bool {
    ["Town", "Village", "Farm"].iter().all(|usage| {
        let known = KindOptions::default().with_usage(vec![(*usage).to_string()]);
        kind(path, &computed.shape, &known).style == computed.kind.style
    })
}

/// The values of a current correction without which the building is the same.
fn redundant(
    path: &str,
    building: &Building,
    correction: &Correction,
    known: &KindOptions,
) -> Vec<&'static str> {
    let Some(version) = correction.made_for.first().map(|made| made.fingerprint) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for name in ["category", "style", "storeys", "entrances"] {
        let mut less = correction.clone();
        let given = match name {
            "category" => less.category.take().is_some(),
            "style" => less.style.take().is_some(),
            "storeys" => less.storeys.take().is_some(),
            _ => less.entrances.take().is_some(),
        };
        if !given || name == "style" && !path_decides_style(path, &building.computed) {
            continue;
        }
        // as a current correction, whatever the version of the model is
        let options = CorrectionOptions::new(known.clone()).with_correction(&less, version);
        let other = apply_correction(path, building.computed.shape.clone(), &options);
        if other.kind == building.kind
            && other.shape.enterable == building.shape.enterable
            && same_ways(&other.shape.entrances, &building.shape.entrances)
        {
            found.push(name);
        }
    }
    found
}

/// What the rules know of the model of `record`: its property `map`.
fn kind_options(record: &ModelRecord) -> KindOptions {
    let map = record.shape.as_ref().and_then(|shape| {
        let mut all = shape.properties.iter();
        all.find(|(name, _)| name.eq_ignore_ascii_case("map"))
    });
    match map {
        Some((_, map)) if !map.is_empty() => KindOptions::default().with_map(map.clone()),
        _ => KindOptions::default(),
    }
}

/// Whether `version` of a list of the stable branch needs the label of the stable branch.
fn needs_label(versions: &[MadeFor], version: Fingerprint, on: Branch) -> bool {
    let mut same = versions.iter().filter(|v| v.fingerprint == version);
    on == Branch::Stable && !same.any(|v| branch(&v.build) == on.name())
}

fn same_ways(a: &[Entrance], b: &[Entrance]) -> bool {
    let near = |x: f64, y: f64| (x - y).abs() <= SAME_M;
    let mut left: Vec<&Entrance> = b.iter().collect();
    a.len() == b.len()
        && a.iter().all(|way| {
            let found = left.iter().position(|other| {
                way.kind == other.kind
                    && way.stairs == other.stairs
                    && near(way.at.0, other.at.0)
                    && near(way.at.1, other.at.1)
                    && near(way.width, other.width)
                    && near(way.sill, other.sill)
                    && way.dir.0 * other.dir.0 + way.dir.1 * other.dir.1 >= SAME_DIR
            });
            found.map(|at| left.swap_remove(at)).is_some()
        })
}

/// Compares the data file `file` with the models of the game in `loaded`.
pub fn status(
    loaded: &Loaded,
    file: &Path,
    on: Branch,
    warnings: &mut dyn WarningSink,
) -> Result<Status, Error> {
    let (_, data) = read(file)?;
    let mut status = Status::default();
    let buildings = Selection::Buildings(BuildingFilter::default());
    let mut models: BTreeMap<String, String> =
        select(loaded, &buildings, &SelectOptions::default())?
            .into_iter()
            .map(|model| (model_key(&model), model))
            .collect();
    let listed = data.iter().map(|(path, _)| path);
    for path in listed.chain(data.iter_reviewed().map(|(path, _)| path)) {
        match existing(loaded, path) {
            Some(model) => {
                models.insert(model_key(path), model);
            }
            None => status.missing.push(path.to_string()),
        }
    }
    let models: Vec<String> = models.into_values().collect();
    let mut assets = LookupAssets::new(&loaded.files, loaded.roots.clone());
    let options = SheetOptions::default().with_corrections(Some(data.clone()));
    let mut each = |record: ModelRecord| {
        sort(&data, &record, on, &mut assets, &mut status);
        Ok(())
    };
    sheet(loaded, &models, &options, &mut each, warnings)?;
    for list in [
        &mut status.outdated,
        &mut status.not_reviewed,
        &mut status.without_effect,
        &mut status.missing,
        &mut status.unreadable,
        &mut status.other_branch,
    ] {
        list.sort();
    }
    status.redundant.sort();
    Ok(status)
}

/// Puts the model of `record` in the list of `status` that fits.
fn sort(
    data: &Corrections,
    record: &ModelRecord,
    on: Branch,
    assets: &mut LookupAssets<'_>,
    status: &mut Status,
) {
    let path = model_key(&record.model);
    // the reason of an error is for `show`
    let now = |assets: &mut LookupAssets<'_>| {
        meshes(assets, &record.model)
            .ok()
            .map(|meshes| fingerprint(&meshes))
    };
    if record.plan.is_none() && !record.problems.is_empty() {
        status.unreadable.push(path);
    } else if let Some(correction) = data.get(&path) {
        match &record.building {
            Some(building) if building.correction == CorrectionState::Outdated => {
                status.outdated.push(path);
            }
            Some(building) if !without_effect(&path, building, correction) => {
                let fields = redundant(&path, building, correction, &kind_options(record));
                if !fields.is_empty() {
                    status.redundant.push((path.clone(), fields));
                }
                let labels = correction.made_for.iter();
                let promoted = labels.map(|v| branch(&v.build)).any(|b| b != on.name())
                    && now(assets).is_some_and(|now| needs_label(&correction.made_for, now, on));
                if promoted {
                    status.other_branch.push(path);
                } else {
                    status.current += 1;
                }
            }
            Some(_) => status.without_effect.push(path),
            // the finder sees no building, so nothing of the entry counts; first say that the model changed
            None => {
                if now(assets).is_some_and(|now| !correction.is_made_for(now)) {
                    status.outdated.push(path);
                } else {
                    status.without_effect.push(path);
                }
            }
        }
    } else if let Some(versions) = data.reviewed(&path) {
        match now(assets) {
            Some(now) if versions.iter().any(|v| v.fingerprint == now) => {
                if needs_label(versions, now, on) {
                    status.other_branch.push(path);
                } else {
                    status.current += 1;
                }
            }
            _ => status.not_reviewed.push(path),
        }
    } else if record.is_building {
        status.not_reviewed.push(path);
    }
}

/// The model that `name` names: a class or a model path.
fn resolve(loaded: &Loaded, name: &str) -> Result<String, Error> {
    let entries = loaded
        .catalogue
        .resolve(name)
        .map_err(|why| error!("{}: {why}", printable(name)))?;
    let models: BTreeSet<String> = entries
        .iter()
        .map(|entry| model_key(&entry.model))
        .collect();
    let mut models = models.into_iter();
    match (models.next(), models.next()) {
        (Some(model), None) => existing(loaded, &model)
            .ok_or_else(|| error!("{}: the model file is not there", printable(name))),
        _ => Err(error!(
            "{}: the name has more than one model; give a model path",
            printable(name)
        )),
    }
}

/// A number with `digits` decimals, without the sign of a zero.
fn number(value: f64, digits: usize) -> String {
    let text = format!("{value:.digits$}");
    match text.strip_prefix('-') {
        Some(rest) if rest.bytes().all(|b| b == b'0' || b == b'.') => rest.to_string(),
        _ => text,
    }
}

/// The entrances as the data file writes them.
fn toml_ways(ways: &[Entrance]) -> Vec<String> {
    if ways.is_empty() {
        return vec!["entrances = []".to_string()];
    }
    let mut lines = vec!["entrances = [".to_string()];
    lines.extend(ways.iter().map(|way| {
        let kind = match way.kind {
            EntranceKind::Opening => "opening",
            _ => "door",
        };
        format!(
            "    {{ at = [{}, {}], dir = [{}, {}], width = {}, sill = {}, stairs = {}, kind = \"{kind}\" }},",
            number(way.at.0, 2),
            number(way.at.1, 2),
            number(way.dir.0, 3),
            number(way.dir.1, 3),
            number(way.width, 2),
            number(way.sill, 2),
            way.stairs,
        )
    }));
    lines.push("]".to_string());
    lines
}

/// What `show` takes besides the model.
#[derive(Debug, Clone, Default)]
pub struct ShowOptions {
    /// Where the pictures go; without it, a new folder in the temporary folder.
    pub folder: Option<PathBuf>,
    /// The width and height of the six pictures; 400 without it.
    pub size: Option<u32>,
}

/// The pictures that `show` writes, without `.png`.
const PICTURES: [&str; 8] = [
    "plan",
    "plan-computed",
    "front",
    "right",
    "back",
    "left",
    "angled",
    "angled_back",
];

/// The name of the folder of a model: its whole path, so that two models with one file name have two.
pub fn folder_name(model: &str) -> String {
    let key = model_key(model);
    let key = key.strip_suffix(".p3d").unwrap_or(&key);
    key.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Makes a new folder for the pictures of a model in `base`. Its name has a random part and only its owner can open
/// it, so that no other user of the computer can prepare it.
pub fn new_folder(base: &Path, model: &str) -> Result<PathBuf, Error> {
    let made = tempfile::Builder::new()
        .prefix(&format!("building-corrections-{}-", folder_name(model)))
        .tempdir_in(base)
        .map_err(|why| error!("cannot make a folder in {}: {why}", base.display()))?;
    Ok(made.keep())
}

/// Makes `folder` and removes the pictures of an earlier call.
fn empty(folder: &Path) -> Result<(), Error> {
    fs::create_dir_all(folder).map_err(|why| error!("cannot make {}: {why}", folder.display()))?;
    for name in PICTURES {
        let old = folder.join(format!("{name}.png"));
        match fs::remove_file(&old) {
            Err(why) if why.kind() != ErrorKind::NotFound => {
                return Err(error!("cannot remove {}: {why}", old.display()));
            }
            _ => {}
        }
    }
    Ok(())
}

/// The record of the model, with its six pictures as PNG files in `folder`: not every viewer opens WebP.
fn pictures(
    loaded: &Loaded,
    model: &str,
    folder: &Path,
    size: Option<u32>,
    warnings: &mut dyn WarningSink,
) -> Result<ModelRecord, Error> {
    let drawn = tempfile::tempdir().map_err(|why| error!("no temporary folder: {why}"))?;
    let mut pictures = PictureOptions::new(drawn.path().to_path_buf(), "building-corrections");
    if let Some(side) = size {
        pictures = pictures.with_render(RenderOptions::new(side, side, None));
    }
    let options = SheetOptions::default()
        .with_corrections(None)
        .with_pictures(pictures);
    let mut record = None;
    let mut each = |found| {
        record = Some(found);
        Ok(())
    };
    let models = [model.to_string()];
    sheet(loaded, &models, &options, &mut each, warnings)?;
    let record: ModelRecord = record.ok_or_else(|| error!("{}: no record", printable(model)))?;
    for picture in &record.pictures {
        let to = folder.join(format!("{}.png", picture.shot));
        image::open(&picture.file)
            .and_then(|found| found.save_with_format(&to, ImageFormat::Png))
            .map_err(|why| error!("cannot write {}: {why}", to.display()))?;
    }
    Ok(record)
}

/// The computed values and those with the entry, and the entrances as the data file writes them.
fn values(building: Option<&Building>, correction: Option<&Correction>, lines: &mut Vec<String>) {
    let Some(building) = building else {
        lines.push("the finder sees no building: no entrances, no category".to_string());
        return;
    };
    let computed = &building.computed;
    let value = |name: &str, computed: &str, data: &str| {
        if correction.is_some() {
            format!("{name}: computed {computed}, with the entry {data}")
        } else {
            format!("{name}: {computed}")
        }
    };
    lines.push(value(
        "category",
        computed.kind.category.key(),
        building.kind.category.key(),
    ));
    lines.push(value(
        "style",
        &format!("{:?}", computed.kind.style).to_lowercase(),
        &format!("{:?}", building.kind.style).to_lowercase(),
    ));
    lines.push(value(
        "storeys",
        &computed.kind.storeys.to_string(),
        &building.kind.storeys.to_string(),
    ));
    if correction.is_some() {
        lines.push(format!("excluded by the entry: {}", building.excluded));
    }
    lines.push(value(
        "can be entered",
        yes(computed.shape.enterable),
        yes(building.shape.enterable),
    ));
    describe(&computed.shape, lines);
    lines.push("computed entrances:".to_string());
    lines.extend(toml_ways(&computed.shape.entrances));
    if let Some(ways) = correction.and_then(|entry| entry.entrances.as_ref()) {
        lines.push("entrances of the entry:".to_string());
        lines.extend(toml_ways(ways));
    }
}

/// Prints what is computed and what the data give for the model `name`, and writes the plans and the pictures to
/// `folder`.
pub fn show(
    loaded: &Loaded,
    file: &Path,
    name: &str,
    options: &ShowOptions,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<String>, Error> {
    let (_, data) = read(file)?;
    let model = resolve(loaded, name)?;
    let key = model_key(&model);
    let shown = printable(&model);
    let mut assets = LookupAssets::new(&loaded.files, loaded.roots.clone());
    let meshes = meshes(&mut assets, &model)?;
    let version = fingerprint(&meshes);
    let computed = building_shape(&meshes).map_err(|why| error!("{shown}: {why}"))?;

    let folder = match &options.folder {
        Some(folder) => folder.clone(),
        None => new_folder(&std::env::temp_dir(), &key)?,
    };
    let folder = folder.as_path();
    empty(folder)?;
    let record = pictures(loaded, &model, folder, options.size, warnings)?;

    // what the data give: the entry as `accept` would make it current, or the computed values
    let correction = data.get(&key);
    let made_current = correction.map(|entry| {
        let mut entry = entry.clone();
        entry.made_for.push(MadeFor::new(version, "shown"));
        entry
    });
    let known = kind_options(&record);
    let applied = computed.clone().map(|shape| {
        let mut options = CorrectionOptions::new(known);
        if let Some(entry) = &made_current {
            options = options.with_correction(entry, version);
        }
        apply_correction(&key, shape, &options)
    });
    write_plan(
        &meshes,
        applied.as_ref().map(|b| &b.shape),
        &folder.join("plan.png"),
    )?;
    if correction.is_some() {
        let to = folder.join("plan-computed.png");
        write_plan(&meshes, computed.as_ref(), &to)?;
    }

    let mut lines = vec![
        format!("model: {shown}"),
        format!("fingerprint: {version}"),
        format!("entry: {}", state(&data, &key, version)),
    ];
    for class in record.classes.iter().take(5) {
        lines.push(format!(
            "class: {} {}",
            printable(&class.class),
            printable(&class.display_name)
        ));
    }
    lines.extend(record.problems.iter().map(|p| format!("problem: {p}")));
    values(applied.as_ref(), correction, &mut lines);
    lines.push(format!("pictures in {}:", folder.display()));
    lines.push(if correction.is_some() {
        "  plan.png (with the entry), plan-computed.png (without)".to_string()
    } else {
        "  plan.png".to_string()
    });
    lines.extend(record.pictures.iter().map(|p| format!("  {}.png", p.shot)));
    Ok(lines)
}

fn state(data: &Corrections, key: &str, version: Fingerprint) -> &'static str {
    if let Some(entry) = data.get(key) {
        if entry.is_made_for(version) {
            "correction, current"
        } else {
            "correction, outdated or new: its entrances and storeys do not count before `accept`"
        }
    } else if let Some(versions) = data.reviewed(key) {
        if versions.iter().any(|v| v.fingerprint == version) {
            "reviewed, current"
        } else {
            "reviewed, but the model changed after the review"
        }
    } else {
        "none"
    }
}

fn yes(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn describe(shape: &BuildingShape, lines: &mut Vec<String>) {
    let rect = &shape.rect;
    lines.push(format!(
        "rectangle: centre [{}, {}], {} x {} m, long side along [{}, {}]",
        number(rect.centre.0, 2),
        number(rect.centre.1, 2),
        number(2.0 * rect.half.0, 2),
        number(2.0 * rect.half.1, 2),
        number(rect.along.0, 3),
        number(rect.along.1, 3),
    ));
    let floor = shape
        .floor
        .map_or_else(|| "unknown".to_string(), |f| number(f, 2));
    lines.push(format!(
        "height {} m, foundation depth {} m, floor at {floor}",
        number(shape.height, 2),
        number(shape.depth, 2),
    ));
    lines.push(format!(
        "doors between two rooms: {}",
        shape.inner_doors.len()
    ));
}

/// The plan with a grid of 1 m and its coordinates.
fn write_plan(meshes: &Meshes, shape: Option<&BuildingShape>, to: &Path) -> Result<(), Error> {
    let options = PlanOptions::default();
    let marks = shape.map_or_else(Vec::new, |shape| marks_of(shape, options.cut));
    let plan = Plan::new(meshes, shape.map(|s| &s.rect), &marks, &options)?;
    // without decorations, the whole of the bounds fills the picture, in the middle and with one scale
    let picture = RenderOptions::new(PLAN_SIDE, PLAN_SIDE, None).without_decorations();
    let mut picture = render_plan(&plan, &picture)?;
    grid(&mut picture, plan.bounds());
    picture
        .save_with_format(to, ImageFormat::Png)
        .map_err(|why| error!("cannot write {}: {why}", to.display()))
}

/// Draws a line for each whole metre, darker for each fifth and for zero, and the coordinates: x along the top,
/// z along the left side.
fn grid(picture: &mut RgbaImage, (low, high): ((f64, f64), (f64, f64))) {
    let side = f64::from(PLAN_SIDE);
    let scale = (side / (high.0 - low.0)).min(side / (high.1 - low.1));
    let middle = (f64::midpoint(low.0, high.0), f64::midpoint(low.1, high.1));
    let step = if scale >= 40.0 {
        1
    } else if scale >= 16.0 {
        2
    } else {
        5
    };
    // a model is at most 1000 m from its zero
    for metre in -1100_i16..=1100 {
        let ink = match metre {
            0 => 150,
            m if m % 5 == 0 => 90,
            _ => 35,
        };
        let x = side / 2.0 + (f64::from(metre) - middle.0) * scale;
        let y = side / 2.0 - (f64::from(metre) - middle.1) * scale;
        if let Some(x) = pixel(x) {
            (0..PLAN_SIDE).for_each(|y| shade(picture, x, y, ink));
            if metre % step == 0 {
                text(picture, x + 2, 2, &metre.to_string());
            }
        }
        if let Some(y) = pixel(y) {
            (0..PLAN_SIDE).for_each(|x| shade(picture, x, y, ink));
            // the top corner has the x coordinates
            if metre % step == 0 && y > 20 {
                text(picture, 2, y + 2, &metre.to_string());
            }
        }
    }
}

fn pixel(at: f64) -> Option<u32> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the value is in the picture"
    )]
    (0.0..f64::from(PLAN_SIDE))
        .contains(&at)
        .then_some(at as u32)
}

/// Makes a pixel darker by `ink` of 255.
fn shade(picture: &mut RgbaImage, x: u32, y: u32, ink: u16) {
    if let Some(Rgba(pixel)) = picture.get_pixel_mut_checked(x, y) {
        for channel in pixel.iter_mut().take(3) {
            let less = u16::from(*channel) * (255 - ink) / 255;
            *channel = u8::try_from(less).unwrap_or(u8::MAX);
        }
    }
}

/// The digits 0 to 9 and the minus sign: 3 x 5 dots, one row in 3 bits, the first row highest.
const GLYPHS: [u16; 11] = [
    0o75557, 0o26227, 0o71747, 0o71717, 0o55711, 0o74717, 0o74757, 0o71111, 0o75757, 0o75717,
    0o00700,
];

/// Writes a number with dots of 2 px.
fn text(picture: &mut RgbaImage, left: u32, top: u32, words: &str) {
    let mut left = left;
    for c in words.chars() {
        let at = c
            .to_digit(10)
            .map_or(10, |d| usize::try_from(d).unwrap_or(10));
        let glyph = GLYPHS.get(at).copied().unwrap_or_default();
        for row in 0..5_u32 {
            for column in 0..3_u32 {
                if glyph >> ((4 - row) * 3 + 2 - column) & 1 == 1 {
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        shade(picture, left + 2 * column + dx, top + 2 * row + dy, 230);
                    }
                }
            }
        }
        left += 8;
    }
}

/// Writes the fingerprint and `build` (`stable 27408730`) of each model of `names` to the data file `file`: to the
/// entry of the model, else to the list of reviewed models. It replaces the fingerprint of the same branch and
/// keeps that of the other branch, also when that is the same fingerprint. It changes nothing when one name is wrong.
pub fn accept(
    loaded: &Loaded,
    file: &Path,
    names: &[String],
    build: &str,
) -> Result<Vec<String>, Error> {
    if names.is_empty() {
        return Err(error!("accept needs at least one model\n{USAGE}"));
    }
    let (before, data) = read(file)?;
    let mut assets = LookupAssets::new(&loaded.files, loaded.roots.clone());
    let mut found = Vec::new();
    for name in names {
        let model = resolve(loaded, name)?;
        let meshes = meshes(&mut assets, &model)?;
        found.push((model_key(&model), fingerprint(&meshes)));
    }
    // the table of the reviewed models goes to the end, also after comments
    let mut text = before.clone();
    let without_table = before
        .parse::<DocumentMut>()
        .is_ok_and(|document| !document.contains_key("reviewed"));
    if without_table && found.iter().any(|(key, _)| data.get(key).is_none()) {
        text.push_str("\n[reviewed]\n");
    }
    let mut document: DocumentMut = text
        .parse()
        .map_err(|why| error!("the data file is no TOML: {why}"))?;
    let mut lines = Vec::new();
    for (key, version) in &found {
        let print = version.to_string();
        let corrected = data.get(key).is_some();
        if corrected {
            add_version(&mut document, key, &print, build)?;
        } else {
            add_reviewed(&mut document, key, &print, build)?;
        }
        lines.push(format!(
            "{}: {} {print}",
            printable(key),
            if corrected { "correction" } else { "reviewed" }
        ));
        lines.extend(
            data.get(key)
                .and_then(|entry| kept(key, entry, *version, build)),
        );
    }
    let after = document.to_string();
    Corrections::parse(&completed(&after))
        .map_err(|why| error!("the new data file does not read: {why}"))?;
    if after != before {
        write(file, &after)?;
    }
    Ok(lines)
}

/// The note when the other branch keeps a version of another model for values that count only for that model.
fn kept(key: &str, entry: &Correction, version: Fingerprint, build: &str) -> Option<String> {
    if entry.entrances.is_none() && entry.storeys.is_none() {
        return None;
    }
    let other = entry.made_for.iter().find(|made| {
        branch(&made.build) != branch(build)
            && made.fingerprint != version
            // the placeholder of a new entry
            && made.build != "new"
    })?;
    Some(format!(
        "note: {} keeps the version of {}, which is another model: when you changed its entrances or storeys, \
         check that branch with `show`, or remove its version",
        printable(key),
        printable(&other.build)
    ))
}

/// The key of the model as the table writes it: a path can have slashes.
fn written_key(table: &Table, key: &str) -> Option<String> {
    table
        .iter()
        .map(|(written, _)| written)
        .find(|written| model_key(written) == key)
        .map(str::to_string)
}

/// Puts the version into the entry of the model; a new entry gets `made_for` as its first line.
fn add_version(
    document: &mut DocumentMut,
    key: &str,
    print: &str,
    build: &str,
) -> Result<(), Error> {
    let wrong = || error!("{}: cannot change its entry", printable(key));
    let entry = document
        .get_mut("model")
        .and_then(Item::as_table_mut)
        .and_then(|models| {
            let written = written_key(models, key)?;
            models.get_mut(&written)
        })
        .and_then(Item::as_table_mut)
        .ok_or_else(wrong)?;
    if let Some(item) = entry.get_mut("made_for") {
        put(item.as_array_mut().ok_or_else(wrong)?, print, build);
        return Ok(());
    }
    let mut versions = Array::new();
    put(&mut versions, print, build);
    entry.insert("made_for", Item::Value(Value::Array(versions)));
    entry.sort_values_by(|a, _, b, _| (a.get() != "made_for").cmp(&(b.get() != "made_for")));
    Ok(())
}

fn add_reviewed(
    document: &mut DocumentMut,
    key: &str,
    print: &str,
    build: &str,
) -> Result<(), Error> {
    let wrong = || error!("cannot change the table [reviewed]");
    let reviewed = document
        .entry("reviewed")
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_mut()
        .ok_or_else(wrong)?;
    if let Some(item) = written_key(reviewed, key).and_then(|key| reviewed.get_mut(&key)) {
        put(item.as_array_mut().ok_or_else(wrong)?, print, build);
        return Ok(());
    }
    let mut versions = Array::new();
    put(&mut versions, print, build);
    // a path in single quotes, as the file writes it
    let literal: Key = format!("'{key}'").parse().unwrap_or_else(|_| Key::new(key));
    reviewed.insert_formatted(&literal, Item::Value(Value::Array(versions)));
    Ok(())
}

/// The branch of a build text: `stable` of `stable 27408730`.
fn branch(build: &str) -> &str {
    build.split(' ').next().unwrap_or_default()
}

/// Puts the version into the list `made_for`.
fn put(versions: &mut Array, print: &str, build: &str) {
    let field = |value: &Value, name: &str| {
        let table = value.as_inline_table()?;
        Some(table.get(name)?.as_str()?.to_string())
    };
    let own = |v: &Value| field(v, "build").is_some_and(|b| branch(&b) == branch(build));
    if versions
        .iter()
        .any(|v| own(v) && field(v, "fingerprint").as_deref() == Some(print))
    {
        return;
    }
    let same: Vec<usize> = versions
        .iter()
        .enumerate()
        .filter(|(_, v)| own(v))
        .map(|(at, _)| at)
        .collect();
    let Some((&first, more)) = same.split_first() else {
        let mut version = InlineTable::new();
        version.insert("fingerprint", print.into());
        version.insert("build", build.into());
        versions.push(version);
        return;
    };
    if let Some(table) = versions.get_mut(first).and_then(Value::as_inline_table_mut) {
        for (name, new) in [("fingerprint", print), ("build", build)] {
            if let Some(value) = table.get_mut(name) {
                let decor = value.decor().clone();
                *value = new.into();
                *value.decor_mut() = decor;
            }
        }
    }
    for &at in more.iter().rev() {
        versions.remove(at);
    }
}

/// Writes `text` to a temporary file beside `file` and renames it.
fn write(file: &Path, text: &str) -> Result<(), Error> {
    let folder = file.parent().filter(|p| !p.as_os_str().is_empty());
    let mut new = tempfile::NamedTempFile::new_in(folder.unwrap_or_else(|| Path::new(".")))?;
    new.write_all(text.as_bytes())?;
    new.as_file()
        .set_permissions(fs::metadata(file)?.permissions())?;
    new.persist(file).map_err(|why| why.error)?;
    Ok(())
}
