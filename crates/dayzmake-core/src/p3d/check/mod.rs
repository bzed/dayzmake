//! The check of MLOD models for faults that DayZ does not report.
//!
//! [`P3D::check`](crate::p3d::P3D::check) gives the faults of a model as [`Finding`]s. A finding has a
//! [`Severity`], a code and a message, and usually the LOD. [`codes`] lists the codes.
//!
//! The rules find faults in the structure, in the names, in the collision geometry, in the normals
//! and the direction of the edges, and in the Memory LOD. The triangle of a proxy does not count as
//! a face. A *part* is the faces that share corner positions, and a *component* is a selection
//! `Component` and a number.
//!
//! The first finding is about the model: `model-no-lod` tells which LODs the model does not have.
//! A missing visual LOD, Geometry LOD or Memory LOD is a note. [`CheckOptions::required_lods`]
//! names the LODs that a model must have, and a missing one of them is an error.
//!
//! [`CheckOptions::profile`] tells which kind of model it is, and that adds the rules of the kind.
//! The profile [`Profile::Vehicle`] is for the models that a player can drive or sit in. Its rules
//! are notes about the names of a vehicle: the property `class` = `vehicle` of the Geometry LOD, the
//! four points of a get-in in the Memory LOD, and the selections of the seats in a View Geometry
//! LOD or in the Geometry LOD. The finding about a seat is about the model, so it has no LOD, and
//! it comes after `model-no-lod`. The profile also makes an axle `wheel_<n>_<n>_axis` with fewer
//! than two points a warning, because the wheel turns around it.
//!
//! [`CheckOptions::wheel_slots`] adds the slots of the wheels of a vehicle, and each of them must
//! have a face in a Fire Geometry LOD. [`wheel_slots_from_config`] reads the slots from the config
//! of the vehicle. That finding is an error, because the wheel has no collision without it.
//!
//! A visual LOD can have a limited number of vertices, because the game gives it 16-bit indices.
//! [`CheckOptions::vertex_budget`] is that number, and more is an error. A vertex is a point with
//! its normal and its UV, and the triangle of a proxy does not count.
//!
//! Two faces that run a shared edge the same way are a warning in a collision LOD. In a visual LOD
//! they are only a note, because sheets that share points do this without a fault.
//!
//! A closed part whose faces point the wrong way is inside out. A collision LOD tests each closed
//! part of a component alone, and each closed part that no component holds, so that a turned part
//! which touches a healthy one is found. A visual LOD tests the closed parts of the whole LOD.
//!
//! In a collision LOD, each closed part of a component must be convex: no point of the part is
//! more than 1 mm + 0.1 % of its diagonal in front of one of its triangles. The rounding of the
//! coordinates adds to this distance for a narrow triangle, more for a part far from the origin.
//! A component must have one part, and no face can have a needle triangle: one with an area below
//! 1e-6 square metres, or below 1e-4 of the square of its longest edge. The test for convex
//! parts has a limit of work for the whole model; a note tells about the parts and components of a
//! LOD that it did not test.
//!
//! A face of a collision LOD without a material has no surface for the sound and the particles of
//! a hit. In a Fire Geometry LOD this is a warning. In a Geometry LOD or a View Geometry LOD the
//! game uses the faces for the hits only when the model has no Fire Geometry LOD with a face, so
//! the finding is a note, and it is there only then. Most models of the game have no material in
//! the Geometry LOD.
//!
//! The source of the rules is [py3d-dayz](https://github.com/willy92wins/py3d-dayz) (MIT licence,
//! Copyright (c) 2017 Felix Wiegand). The file `LICENSE-py3d` in the folder of the `p3d` module holds
//! the licence text.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::{LOD, LodKind, P3D};
use crate::config::{Config, ConfigArray, ConfigArrayElement, ConfigClass, ConfigEntry};
use crate::error::printable;
use parts::Mesh;

mod collision;
mod components;
mod convex;
mod lods;
mod materials;
mod memory;
mod names;
mod normals;
pub(super) mod parts;
mod vehicle;

/// The codes of all findings, sorted.
const CODES: &[&str] = &[
    "model-absolute-path",
    "model-axis-empty-selection",
    "model-axis-no-direction",
    "model-axis-points",
    "model-axis-short",
    "model-axis-without-selection",
    "model-bad-tag",
    "model-box-placing",
    "model-component-name",
    "model-component-parts",
    "model-degenerate-face",
    "model-edge-direction",
    "model-face-without-component",
    "model-inconsistent",
    "model-long-property",
    "model-mass-outside-geometry",
    "model-memory-faces",
    "model-no-autocenter",
    "model-no-component",
    "model-no-lod",
    "model-no-pos-center",
    "model-no-surface-material",
    "model-normals-against-winding",
    "model-normals-budget",
    "model-normals-mixed",
    "model-open-edges",
    "model-part-inside-out",
    "model-part-not-convex",
    "model-part-without-component",
    "model-thin-face",
    "model-unknown-lod",
    "model-vehicle-class",
    "model-vehicle-get-in",
    "model-vehicle-seat",
    "model-vehicle-wheel-slot",
    "model-vertex-budget",
];

/// How bad a finding is. The most severe value sorts first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Severity {
    /// The model does not work in the game, or dayzmake cannot write it.
    Error,
    /// The model probably does not work as intended.
    Warning,
    /// Something to know. Many healthy models have notes.
    Note,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Note => "note",
        })
    }
}

/// A fault of a model.
///
/// The text form is `error: LOD 1 (Geometry): <message> [model-no-component]`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Finding {
    /// How bad the fault is.
    pub severity: Severity,
    /// The name of the rule, one of [`codes`].
    pub code: &'static str,
    /// The index of the LOD in the file, from 0.
    pub lod: Option<usize>,
    /// The name of the LOD, see [`LOD::name`](crate::p3d::LOD::name).
    pub lod_name: Option<String>,
    /// What is wrong. Text from the file is safe to print.
    pub message: String,
}

impl Finding {
    /// Creates a finding without a LOD.
    #[must_use]
    pub fn new(severity: Severity, code: &'static str, message: impl Into<String>) -> Finding {
        Finding {
            severity,
            code,
            lod: None,
            lod_name: None,
            message: message.into(),
        }
    }

    /// The LOD and the message, without the severity and the code.
    pub(super) fn located(&self) -> String {
        let message = printable(&self.message);
        match (self.lod, &self.lod_name) {
            (Some(lod), Some(name)) => format!("LOD {lod} ({}): {message}", printable(name)),
            (Some(lod), None) => format!("LOD {lod}: {message}"),
            (None, _) => message,
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {} [{}]", self.severity, self.located(), self.code)
    }
}

/// The kind of model that the check tests with the rules of that kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Profile {
    /// A vehicle that a player can drive or sit in.
    Vehicle,
}

impl Profile {
    /// The profile with this name, without regard to case: `vehicle`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Profile> {
        if name.eq_ignore_ascii_case("vehicle") {
            Some(Profile::Vehicle)
        } else {
            None
        }
    }
}

/// The options of [`P3D::check`](crate::p3d::P3D::check).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct CheckOptions {
    /// The largest number of normals of a LOD without a finding. The default is 32768.
    pub normals_budget: usize,
    /// The largest number of vertices of a visual LOD without a finding. A vertex is a point with
    /// its normal and its UV. The game gives a visual LOD 16-bit indices, so the default is 65535.
    pub vertex_budget: usize,
    /// The LOD kinds that a model must have. A missing one is an error. The default is empty: then
    /// only a missing visual LOD, Geometry LOD or Memory LOD gives a note.
    pub required_lods: Vec<LodKind>,
    /// The kind of model, for the rules of that kind. The default is none: then the check has no
    /// finding about the names of a vehicle.
    pub profile: Option<Profile>,
    /// The selections that hold a wheel of the vehicle: the `selection` of each slot of
    /// `CfgSlots` that the axles of the config of the vehicle use, see [`wheel_slots_from_config`].
    /// The default is empty: then the check has no finding about a wheel slot.
    pub wheel_slots: Vec<String>,
}

impl CheckOptions {
    /// Creates the default options.
    #[must_use]
    pub fn new() -> CheckOptions {
        CheckOptions {
            normals_budget: 32768,
            vertex_budget: 65_535,
            required_lods: Vec::new(),
            profile: None,
            wheel_slots: Vec::new(),
        }
    }
}

impl Default for CheckOptions {
    fn default() -> CheckOptions {
        CheckOptions::new()
    }
}

/// The codes of all findings that [`P3D::check`](crate::p3d::P3D::check) can give, sorted.
#[must_use]
pub fn codes() -> &'static [&'static str] {
    CODES
}

/// The selections that hold a wheel of a vehicle, from the config of the vehicle.
///
/// A vehicle gives the slot of each wheel in the `inventorySlot` of a class `Axles`. A class
/// `CfgSlots` gives the name and the selection of each slot. This function matches each
/// `inventorySlot` of an `Axles` class against the `name` of a `CfgSlots` class, and gives the
/// `selection` of each match. Each selection is one time in the answer, and the answer is sorted.
///
/// The case of the letters does not count, in the names of the classes and of the properties and in
/// the values. A slot without a `selection`, or with an empty one, is not in the answer. Give the
/// answer to [`CheckOptions::wheel_slots`].
///
/// ```
/// use dayzmake_core::config::Config;
/// use dayzmake_core::p3d::check::wheel_slots_from_config;
/// use dayzmake_core::warning::Warnings;
///
/// let text = r#"
/// class CfgSlots {
///     class Slot_Wheel_1_1 { name = "wheel_1_1"; selection = "wheel_1_1"; };
/// };
/// class CfgVehicles {
///     class Car {
///         class SimulationModule {
///             class Axles {
///                 class Front { class Left { inventorySlot = "wheel_1_1"; }; };
///             };
///         };
///     };
/// };
/// "#;
///
/// let config =
///     Config::from_string(text.to_string(), None, &[], &mut Warnings::new()).expect("a config");
/// assert_eq!(wheel_slots_from_config(&config), ["wheel_1_1"]);
/// ```
#[must_use]
pub fn wheel_slots_from_config(config: &Config) -> Vec<String> {
    let mut slots = Slots::default();
    slots.walk(config.root(), false);
    slots.selections()
}

/// The slots of `CfgSlots` and the `inventorySlot` values of the classes `Axles` of a config.
#[derive(Default)]
struct Slots {
    /// The name of a slot in lower case, and its selection.
    named: BTreeMap<String, String>,
    /// The `inventorySlot` values in lower case.
    used: BTreeSet<String>,
}

impl Slots {
    /// Reads one class and its subclasses. `axles` says that a class `Axles` holds this class.
    fn walk(&mut self, class: &ConfigClass, axles: bool) {
        for (name, entry) in class.entries() {
            let ConfigEntry::ClassEntry(subclass) = entry else {
                continue;
            };
            let name = name.to_ascii_lowercase();
            let axles = axles || name == "axles";
            if name == "cfgslots" {
                self.cfg_slots(subclass);
            }
            if axles {
                self.inventory_slots(subclass);
            }
            self.walk(subclass, axles);
        }
    }

    /// Reads the class `CfgSlots`: the name and the selection of each of its subclasses.
    fn cfg_slots(&mut self, class: &ConfigClass) {
        for (_, entry) in class.entries() {
            let ConfigEntry::ClassEntry(slot) = entry else {
                continue;
            };
            let (Some(name), Some(selection)) = (
                string_property(slot, "name"),
                string_property(slot, "selection"),
            ) else {
                continue;
            };
            self.named
                .entry(name.to_ascii_lowercase())
                .or_insert_with(|| selection.to_string());
        }
    }

    /// Reads the `inventorySlot` properties of one class.
    fn inventory_slots(&mut self, class: &ConfigClass) {
        for (name, entry) in class.entries() {
            if !name.eq_ignore_ascii_case("inventorySlot") {
                continue;
            }
            match entry {
                ConfigEntry::StringEntry(value) => {
                    self.used.insert(value.to_ascii_lowercase());
                }
                ConfigEntry::ArrayEntry(array) => {
                    self.strings(array);
                }
                _ => {}
            }
        }
    }

    /// Reads the strings of an array, also in a nested array.
    fn strings(&mut self, array: &ConfigArray) {
        for element in array.elements() {
            match element {
                ConfigArrayElement::StringElement(value) => {
                    self.used.insert(value.to_ascii_lowercase());
                }
                ConfigArrayElement::ArrayElement(inner) => self.strings(inner),
                _ => {}
            }
        }
    }

    /// The `selection` of each slot that the axles use, each one time, sorted.
    fn selections(&self) -> Vec<String> {
        let mut answer: BTreeMap<String, String> = BTreeMap::new();
        for used in &self.used {
            let Some(selection) = self.named.get(used) else {
                continue;
            };
            if selection.is_empty() {
                continue;
            }
            answer
                .entry(selection.to_ascii_lowercase())
                .or_insert_with(|| selection.clone());
        }
        answer.into_values().collect()
    }
}

/// The value of the string property `name` of a class, without regard to the case of the name.
fn string_property<'a>(class: &'a ConfigClass, wanted: &str) -> Option<&'a str> {
    class.entries().find_map(|(name, entry)| match entry {
        ConfigEntry::StringEntry(value) if name.eq_ignore_ascii_case(wanted) => {
            Some(value.as_str())
        }
        _ => None,
    })
}

/// "1 face" or "2 faces".
fn count(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// Takes the findings of one LOD.
struct Report<'a> {
    findings: &'a mut Vec<Finding>,
    index: usize,
    name: String,
}

impl Report<'_> {
    fn add(&mut self, severity: Severity, code: &'static str, message: impl Into<String>) {
        let mut finding = Finding::new(severity, code, message);
        finding.lod = Some(self.index);
        finding.lod_name = Some(self.name.clone());
        self.findings.push(finding);
    }
}

impl P3D {
    /// The faults of the model, in the order of the LODs in the file.
    ///
    /// A finding that has no LOD is about the model: `model-no-lod` comes first. It tells which LODs
    /// the model does not have. A LOD of [`CheckOptions::required_lods`] that is missing is an
    /// error, and a missing visual LOD, Geometry LOD or Memory LOD is a note. The finding about the
    /// seats of a vehicle comes next, and the finding about its wheel slots after it. Both need the
    /// profile [`Profile::Vehicle`], and the second one also [`CheckOptions::wheel_slots`].
    ///
    /// In one LOD, the findings have the order of the rules. A rule gives at most one finding for
    /// a LOD, with two exceptions. `model-part-not-convex` gives one for each component that is not
    /// convex and one note for all that it did not test. `model-axis-no-direction` gives at most one
    /// note and two warnings: an axle of a vehicle with fewer than two points is a warning, and it
    /// is apart from the other axes with fewer than two points. A LOD that [`P3D::write`] would refuse
    /// gets only `model-inconsistent`.
    #[must_use]
    pub fn check(&self, options: &CheckOptions) -> Vec<Finding> {
        let mut findings = Vec::new();
        // the LODs of the model come before the LODs
        lods::check(self, options, &mut findings);
        vehicle::check_model(self, options, &mut findings);
        let visuals = memory::Visuals::new(self);
        // the Fire Geometry LODs do not change, so read them one time for all LODs
        let fire_faces = materials::has_fire_faces(self);
        let mut work = convex::Work::default();
        for (index, lod) in self.lods.iter().enumerate() {
            let mut report = Report {
                findings: &mut findings,
                index,
                name: lod.name(),
            };
            check_lod(lod, options, &visuals, fire_faces, &mut work, &mut report);
        }
        findings
    }
}

fn check_lod(
    lod: &LOD,
    options: &CheckOptions,
    visuals: &memory::Visuals,
    fire_faces: bool,
    work: &mut convex::Work,
    report: &mut Report<'_>,
) {
    if let Err(error) = lod.validate(report.index) {
        // The text starts with the LOD, which the finding has too.
        let text = error.to_string();
        let prefix = format!("LOD {} ({}): ", report.index, report.name);
        let message = text.strip_prefix(&prefix).unwrap_or(&text);
        report.add(Severity::Error, "model-inconsistent", message);
        return;
    }
    let proxies = parts::proxy_faces(lod);
    names::check(lod, &proxies, options, report);
    // The two checks of a collision LOD test the parts of the components, so this LOD computes
    // them one time.
    let (components, skipped) = if lod.kind().is_some_and(LodKind::is_collision) {
        components::components(&Mesh::without(lod, &proxies))
    } else {
        (Vec::new(), 0)
    };
    collision::check(lod, &proxies, &components, report);
    materials::check(lod, &proxies, fire_faces, report);
    convex::check(lod, &proxies, &components, skipped, work, report);
    normals::check(lod, &proxies, report);
    memory::check(lod, &proxies, visuals, options, report);
    vehicle::check_lod(lod, options, report);
}
