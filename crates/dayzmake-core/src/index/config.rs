//! The config index: the classes of every `config.bin` and `config.cpp` of the game and of mods, merged the way
//! the engine merges them.
//!
//! One [`ConfigSource`] is built per source (vanilla, each mod) and cached as JSON; it holds one
//! [`ConfigLayer`] per config PBO. The layers of all selected sources are merged in load order at query time.
//! All input is untrusted: PBO bytes are read through the bounded PBO and config readers, nothing is allocated
//! from a length field, nesting and the number of classes and properties are limited, and no file system path
//! is built from config content.
//!
//! # Merge rules
//!
//! A class defined again extends the earlier definition (its parent is replaced only when the new definition names
//! one); properties are overwritten; `x[] += {..}` appends to the array; `delete X;` removes the class with
//! everything below it; `class X;` (an external declaration) creates nothing. The config PBOs of all selected
//! sources are sorted together by their `CfgPatches.*.requiredAddons`, as the engine does, so a game addon that
//! requires a mod addon loads after it. Ties are broken by the source (vanilla first, then the mods in the order
//! they were selected) and then by the sorted path.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{Cursor, Error};
use std::path::{Path, PathBuf};

use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::cache::{Cacheable, InputStamp};
use super::files::WarningNames;
use super::steam::is_absent;
use crate::config::{
    Config, ConfigArray, ConfigArrayElement, ConfigClass, ConfigEntry, is_rapified,
};
use crate::error::printable;
use crate::pbo::{EntryFilter, PBO, SelectedEntry, TolerantRead};
use crate::preprocess::{IncludeFolders, MemoryIncludes};
use crate::warning::{Warning, WarningSink, Warnings};

/// The texts and the warning names of the folder walk of [`vanilla_config_pbos_with_warnings`].
const CONFIG_NAMES: WarningNames = WarningNames {
    capped: "api-config-limit",
    unsafe_path: "api-bad-config",
    noun: "config",
};

/// Version of the config index layout. Bump it on every change of the model; the cache treats other values as
/// stale.
pub const CONFIG_FORMAT: u32 = 3;

/// Most classes one layer holds; the rest of a hostile config is skipped with a warning.
const MAX_CLASSES: usize = 2_000_000;

/// Most properties one layer holds.
const MAX_PROPS: usize = 10_000_000;

/// Deepest class nesting that is walked (the readers of dayzmake-core accept 129 levels).
const MAX_DEPTH: usize = 130;

/// Array nesting kept in a property value; deeper levels are cut so the cache file stays readable.
const MAX_VALUE_DEPTH: u32 = 32;

/// A PBO that defines or modifies classes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PboRef {
    /// The index the PBO belongs to: `vanilla` or the mod name.
    pub source: String,
    /// The PBO file relative to its install or mod directory, `/`-separated.
    pub pbo: String,
}

impl PboRef {
    /// The reference to the PBO `pbo` (`/`-separated, relative to the folder of the source) of `source`.
    #[must_use]
    pub fn new(source: impl Into<String>, pbo: impl Into<String>) -> Self {
        PboRef {
            source: source.into(),
            pbo: pbo.into(),
        }
    }
}

/// The key of the JSON object that holds an infinite float in [`Prop::value`].
pub const NONFINITE: &str = "nonfinite";

/// The text an infinite float is written as in [`NONFINITE`]: `1e999` or `-1e999`. The sign of `value` selects
/// the text.
#[must_use]
pub fn nonfinite_text(value: f64) -> &'static str {
    if value.is_sign_positive() {
        "1e999"
    } else {
        "-1e999"
    }
}

/// The value of a property: a string, an integer, a float or an array of those.
///
/// The JSON form is the form of the cache file: a string is a JSON string, an integer a JSON integer, a finite
/// float a JSON float and an array a JSON array. An infinite float is the object `{"nonfinite": "1e999"}`, so
/// that it stays apart from a string that reads the same; a NaN is the string `NaN`, because JSON has no NaN.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum PropValue {
    /// A string, quoted in the config.
    String(String),
    /// A whole number, as written in the config.
    Integer(i64),
    /// A float. An infinite value is written as the object `{"nonfinite": "1e999"}`; a NaN as the string `NaN`.
    Number(f64),
    /// An array of values, in file order.
    Array(Vec<PropValue>),
}

impl Serialize for PropValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            PropValue::String(s) => serializer.serialize_str(s),
            PropValue::Integer(i) => serializer.serialize_i64(*i),
            PropValue::Number(f) if f.is_finite() => serializer.serialize_f64(*f),
            PropValue::Number(f) if f.is_nan() => serializer.serialize_str("NaN"),
            PropValue::Number(f) => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry(NONFINITE, nonfinite_text(*f))?;
                map.end()
            }
            PropValue::Array(items) => items.serialize(serializer),
        }
    }
}

/// The JSON form of a [`PropValue`] the cache is read through.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawValue {
    String(String),
    Integer(i64),
    Number(f64),
    Array(Vec<PropValue>),
    NonFinite { nonfinite: String },
}

impl<'de> Deserialize<'de> for PropValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match RawValue::deserialize(deserializer)? {
            RawValue::String(s) => PropValue::String(s),
            RawValue::Integer(i) => PropValue::Integer(i),
            RawValue::Number(f) => PropValue::Number(f),
            RawValue::Array(items) => PropValue::Array(items),
            RawValue::NonFinite { nonfinite } => match nonfinite.as_str() {
                "1e999" => PropValue::Number(f64::INFINITY),
                "-1e999" => PropValue::Number(f64::NEG_INFINITY),
                other => PropValue::String(other.to_string()),
            },
        })
    }
}

/// A property of a class.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Prop {
    /// The name as first written.
    pub name: String,
    /// The value: a string, a number or an array of those.
    pub value: PropValue,
    /// An array that was only extended (`+=`) in this layer, with nothing to extend yet: it is appended to the
    /// array of the earlier layer or of the base class.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub append: bool,
}

/// A class of the merged config.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ConfigNode {
    /// The name as first written.
    pub name: String,
    /// The base class name as written, if the class names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The properties by lowercase name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, Prop>,
    /// The PBOs that define or modify the class, as indices into [`ConfigLayer::pbos`], in load order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pbos: Vec<u32>,
    /// `delete X;`: the class is gone, and so is its content in the layers before this one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    /// The class was deleted and defined again: the content of the layers before this one is dropped.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
    /// Redefinitions that replaced the base class, in load order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub base_changes: Vec<BaseChange>,
}

/// A redefinition that gave a class another base class (or none): the engine takes the base of the last
/// definition, so a mod that writes `class X {..}` without `: Base` cuts X off from its base.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct BaseChange {
    /// The base before, `None` for no base.
    pub from: Option<String>,
    /// The base after, `None` for no base.
    pub to: Option<String>,
    /// The PBO of the redefinition, an index into [`ConfigLayer::pbos`].
    pub pbo: u32,
}

/// The classes of one source, or of all selected sources merged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ConfigLayer {
    /// Layout version, [`CONFIG_FORMAT`].
    pub format: u32,
    /// The dayzmake version that built the layer; the cache treats other versions as stale.
    #[serde(default)]
    pub version: String,
    /// `vanilla` or the mod name.
    pub name: String,
    /// The layer is made of the game's own configs: its base class changes are not warned about.
    #[serde(default)]
    pub is_vanilla: bool,
    /// Build or version the layer was made from.
    pub build: String,
    /// Files the layer was built from.
    pub inputs: Vec<InputStamp>,
    /// PBOs, referenced by [`ConfigNode::pbos`], in load order.
    pub pbos: Vec<PboRef>,
    /// The classes by lowercase path (`cfgvehicles/car`). A parent always sorts before its children.
    pub nodes: BTreeMap<String, ConfigNode>,
    /// How many properties the nodes hold, for the size limit.
    #[serde(default)]
    pub prop_count: usize,
}

/// The addons a config PBO provides (`CfgPatches` classes) and requires (`requiredAddons`), in lowercase.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Patches {
    /// The `CfgPatches` class names.
    pub provides: Vec<String>,
    /// The `requiredAddons` entries.
    pub requires: Vec<String>,
}

/// The classes of one config PBO.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ConfigPart {
    /// The PBO file relative to its install or mod directory, `/`-separated.
    pub pbo: String,
    /// The addons the PBO provides and requires.
    pub patches: Patches,
    /// The classes of the PBO, with its path as the only entry of the PBO table.
    pub layer: ConfigLayer,
}

/// The config PBOs of one source (the game or a mod), each as a layer of its own so that the PBOs of all sources
/// can be merged in one global order. This is what the cache stores.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ConfigSource {
    /// Layout version, [`CONFIG_FORMAT`].
    pub format: u32,
    /// The dayzmake version that built the source; the cache treats other versions as stale.
    #[serde(default)]
    pub version: String,
    /// `vanilla` or the mod name.
    pub name: String,
    /// The source is the game itself.
    #[serde(default)]
    pub is_vanilla: bool,
    /// Build or version the source was made from.
    pub build: String,
    /// Files the source was built from.
    pub inputs: Vec<InputStamp>,
    /// The PBOs that have a config, in sorted path order.
    pub parts: Vec<ConfigPart>,
}

impl ConfigSource {
    /// How many distinct classes the source defines (deletions are not counted).
    #[must_use]
    pub fn class_count(&self) -> usize {
        self.parts
            .iter()
            .flat_map(|p| p.layer.nodes.iter())
            .filter(|(_, n)| !n.deleted)
            .map(|(k, _)| k.as_str())
            .collect::<BTreeSet<&str>>()
            .len()
    }
}

impl Cacheable for ConfigSource {
    /// The layout and the builder of a config source are this crate's, so this crate's version decides;
    /// `_tool_version` is the caller's and has no say.
    fn is_current(&self, want: &[InputStamp], _tool_version: &str) -> bool {
        self.format == CONFIG_FORMAT
            && self.version == env!("CARGO_PKG_VERSION")
            && self.inputs == want
    }

    fn set_inputs(&mut self, inputs: Vec<InputStamp>) {
        self.inputs = inputs;
    }
}

/// A size limit was hit: no more classes or properties are taken.
#[derive(Debug, Clone, Copy)]
struct LimitHit;

impl ConfigLayer {
    /// An empty layer of the current format.
    #[must_use]
    pub fn new(name: &str, build: &str) -> Self {
        ConfigLayer {
            format: CONFIG_FORMAT,
            version: env!("CARGO_PKG_VERSION").to_string(),
            name: name.to_string(),
            is_vanilla: false,
            build: build.to_string(),
            inputs: Vec::new(),
            pbos: Vec::new(),
            nodes: BTreeMap::new(),
            prop_count: 0,
        }
    }

    /// How many classes the layer holds (deletions are not counted).
    #[must_use]
    pub fn class_count(&self) -> usize {
        self.nodes.values().filter(|n| !n.deleted).count()
    }

    /// The class at `key` (a lowercase path), unless it was deleted.
    #[must_use]
    pub fn live(&self, key: &str) -> Option<&ConfigNode> {
        self.nodes.get(key).filter(|n| !n.deleted)
    }

    /// The index of `pbo` in the PBO table, added when new.
    fn pbo_index(&mut self, pbo: PboRef) -> u32 {
        let at = self.pbos.iter().position(|p| *p == pbo).unwrap_or_else(|| {
            self.pbos.push(pbo);
            self.pbos.len() - 1
        });
        u32::try_from(at).unwrap_or(u32::MAX)
    }

    /// Removes everything below `key`.
    fn remove_below(&mut self, key: &str) {
        // `/` + 1 is `0`: every key below `key` lies in `key/` .. `key0`
        let below: Vec<String> = self
            .nodes
            .range(format!("{key}/")..format!("{key}0"))
            .map(|(k, _)| k.clone())
            .collect();
        for k in below {
            self.drop_node(&k);
        }
    }

    fn drop_node(&mut self, key: &str) {
        if let Some(old) = self.nodes.remove(key) {
            self.prop_count = self.prop_count.saturating_sub(old.props.len());
        }
    }

    /// `delete X;`: the class and everything below it are removed, a tombstone stays.
    fn delete_class(&mut self, key: &str, name: &str) {
        self.remove_below(key);
        self.drop_node(key);
        self.nodes.insert(
            key.to_string(),
            ConfigNode {
                name: name.to_string(),
                parent: None,
                props: BTreeMap::new(),
                pbos: Vec::new(),
                deleted: true,
                reset: false,
                base_changes: Vec::new(),
            },
        );
    }

    /// A definition of the class `key`: creates it, extends it, or revives a deleted one. A definition with a
    /// body sets the base class to what it names, none included (the engine does the same); the returned change
    /// says the base changed, and the change is recorded with `pbo`. An external declaration never gets here.
    fn define_class(
        &mut self,
        key: &str,
        name: &str,
        parent: Option<&str>,
        pbo: u32,
    ) -> Result<(&mut ConfigNode, Option<BaseChange>), LimitHit> {
        let fresh = |reset: bool| ConfigNode {
            name: name.to_string(),
            parent: parent.map(str::to_string),
            props: BTreeMap::new(),
            pbos: Vec::new(),
            deleted: false,
            reset,
            base_changes: Vec::new(),
        };
        let existed = self.nodes.contains_key(key);
        if !existed && self.nodes.len() >= MAX_CLASSES {
            return Err(LimitHit);
        }
        let node = self
            .nodes
            .entry(key.to_string())
            .or_insert_with(|| fresh(false));
        let mut changed = None;
        if node.deleted {
            *node = fresh(true);
        } else if existed {
            let same = match (&node.parent, parent) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                (None, None) => true,
                _ => false,
            };
            if !same {
                let change = BaseChange {
                    from: node.parent.take(),
                    to: parent.map(str::to_string),
                    pbo,
                };
                node.base_changes.push(change.clone());
                node.parent = parent.map(str::to_string);
                changed = Some(change);
            }
        }
        Ok((node, changed))
    }

    /// The `api-config-base-changed` warning for `change` of the class `key`.
    fn base_changed_warning(&self, key: &str, change: &BaseChange) -> Warning {
        let shown = |b: Option<&String>| b.map_or_else(|| "(none)".to_string(), |b| printable(b));
        let file = self
            .pbos
            .get(usize::try_from(change.pbo).unwrap_or(usize::MAX))
            .map(|p| format!("{}: {}", p.source, p.pbo));
        let warning = Warning::new(
            Some("api-config-base-changed"),
            format!(
                "class {} changes its base class: {} -> {}",
                printable(&display_path(self, key)),
                shown(change.from.as_ref()),
                shown(change.to.as_ref())
            ),
        );
        match file {
            Some(f) => warning.in_file(f),
            None => warning,
        }
    }

    /// Sets the property `name` of the class `key`; `append` extends an existing array (`+=`).
    fn set_prop(
        &mut self,
        key: &str,
        name: &str,
        value: PropValue,
        append: bool,
    ) -> Result<(), LimitHit> {
        let lower = name.to_ascii_lowercase();
        let mut added = false;
        let Some(node) = self.nodes.get_mut(key) else {
            return Ok(());
        };
        if node.deleted {
            return Ok(());
        }
        if let Some(prop) = node.props.get_mut(&lower) {
            if append
                && let (PropValue::Array(have), PropValue::Array(more)) = (&mut prop.value, &value)
            {
                have.extend(more.iter().cloned());
            } else {
                prop.value = value;
                prop.append = false;
            }
        } else {
            if self.prop_count >= MAX_PROPS {
                return Err(LimitHit);
            }
            node.props.insert(
                lower,
                Prop {
                    name: name.to_string(),
                    value,
                    append,
                },
            );
            added = true;
        }
        if added {
            self.prop_count += 1;
        }
        Ok(())
    }

    /// Merges `over`, loaded after this layer, into it: the engine's rules, see the module documentation.
    ///
    /// The PBOs of `over` are added to the PBO table. A layer that reaches a size limit stops taking classes
    /// and the function returns `false`.
    pub fn merge(&mut self, over: ConfigLayer, warnings: &mut dyn WarningSink) -> bool {
        let over_is_vanilla = over.is_vanilla;
        let map: Vec<u32> = over
            .pbos
            .iter()
            .map(|p| self.pbo_index(p.clone()))
            .collect();
        let mapped = |p: u32| map.get(usize::try_from(p).unwrap_or(usize::MAX)).copied();
        for (key, node) in over.nodes {
            if node.deleted {
                self.delete_class(&key, &node.name);
                continue;
            }
            if node.reset {
                self.delete_class(&key, &node.name);
            }
            // The layer boundary: the base the mod's first definition names (the base before its own first
            // change, else its final base) against the base so far, at the PBO of that first definition.
            let first_base = node
                .base_changes
                .first()
                .map_or(node.parent.as_deref(), |c| c.from.as_deref());
            let first_pbo = node.pbos.first().and_then(|p| mapped(*p)).unwrap_or(0);
            let Ok((mine, boundary)) = self.define_class(&key, &node.name, first_base, first_pbo)
            else {
                return false;
            };
            mine.reset |= node.reset;
            for p in node.pbos {
                if let Some(at) = mapped(p)
                    && !mine.pbos.contains(&at)
                {
                    mine.pbos.push(at);
                }
            }
            // the changes inside `over` follow unchanged, and the class ends with the base `over` ends with
            for c in node.base_changes {
                if let Some(at) = mapped(c.pbo) {
                    mine.base_changes.push(BaseChange { pbo: at, ..c });
                }
            }
            mine.parent = node.parent;
            // the game's own layout changes bases on purpose; only a mod's change is worth a warning
            if let Some(change) = boundary.filter(|_| !over_is_vanilla) {
                let warning = self.base_changed_warning(&key, &change);
                warnings.warn(warning);
            }
            for (_, prop) in node.props {
                if self
                    .set_prop(&key, &prop.name, prop.value, prop.append)
                    .is_err()
                {
                    return false;
                }
            }
        }
        true
    }
}

/// The path of `key` with the names as written, `/`-separated.
#[must_use]
pub fn display_path(layer: &ConfigLayer, key: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut end = 0usize;
    for part in key.split('/') {
        end += part.len();
        let prefix = key.get(..end).unwrap_or(key);
        out.push(layer.nodes.get(prefix).map_or(part, |n| n.name.as_str()));
        end += 1;
    }
    out.join("/")
}

/// The key of the child `name` of the class at `scope` (`""` for the top level), or `None` for a name that
/// cannot be a path segment.
fn child_key(scope: &str, name: &str) -> Option<String> {
    if name.is_empty() || name.contains('/') || name.chars().any(char::is_control) {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    Some(if scope.is_empty() {
        lower
    } else {
        format!("{scope}/{lower}")
    })
}

/// A float as the shortest number that reads back as the same `f32`.
fn float_value(f: f32) -> PropValue {
    if f.is_finite()
        && let Ok(d) = f.to_string().parse::<f64>()
    {
        return PropValue::Number(d);
    }
    // An infinity is kept apart from a string that reads the same: `{"nonfinite": "1e999"}` (derapify's text).
    // A query shows it as `1e999` in the text output and as the string `"1e999"` in JSON. NaN has no literal
    // and stays the string `NaN`.
    if f.is_infinite() {
        return PropValue::Number(if f.is_sign_positive() {
            f64::INFINITY
        } else {
            f64::NEG_INFINITY
        });
    }
    PropValue::String(f.to_string())
}

fn array_value(array: &ConfigArray, depth: u32) -> PropValue {
    if depth >= MAX_VALUE_DEPTH {
        return PropValue::String("{...}".to_string());
    }
    PropValue::Array(
        array
            .elements()
            .iter()
            .map(|e| match e {
                ConfigArrayElement::StringElement(s) => PropValue::String(s.clone()),
                ConfigArrayElement::FloatElement(f) => float_value(*f),
                ConfigArrayElement::IntElement(i) => PropValue::Integer(i64::from(*i)),
                ConfigArrayElement::ArrayElement(a) => array_value(a, depth + 1),
            })
            .collect(),
    )
}

/// Applies the entries of `class` (the class at `scope`) to `layer`, in file order.
fn apply_class(
    layer: &mut ConfigLayer,
    scope: &str,
    class: &ConfigClass,
    pbo: u32,
    depth: usize,
    warnings: &mut dyn WarningSink,
    origin: &str,
) -> Result<(), LimitHit> {
    for (name, entry) in class.entries() {
        match entry {
            ConfigEntry::ClassEntry(c) => {
                let Some(key) = child_key(scope, name) else {
                    warnings.warn(
                        Warning::new(
                            Some("api-bad-config"),
                            format!(
                                "skipping class with the unusable name \"{}\"",
                                printable(name)
                            ),
                        )
                        .in_file(origin.to_string()),
                    );
                    continue;
                };
                if c.is_deletion() {
                    layer.delete_class(&key, name);
                } else if c.is_external() {
                    // a forward declaration: it only tells the parser where the base class is
                } else if depth < MAX_DEPTH {
                    let (node, change) = layer.define_class(&key, name, c.parent(), pbo)?;
                    if !node.pbos.contains(&pbo) {
                        node.pbos.push(pbo);
                    }
                    // the game's own layout changes bases on purpose; only a mod's change is worth a warning
                    if let Some(change) = change.filter(|_| !layer.is_vanilla) {
                        warnings.warn(
                            layer
                                .base_changed_warning(&key, &change)
                                .in_file(origin.to_string()),
                        );
                    }
                    apply_class(layer, &key, c, pbo, depth + 1, warnings, origin)?;
                }
            }
            // properties of the top level belong to no class
            _ if scope.is_empty() => {}
            ConfigEntry::ArrayEntry(a) => {
                layer.set_prop(scope, name, array_value(a, 0), a.is_expansion())?;
            }
            ConfigEntry::StringEntry(s) => {
                layer.set_prop(scope, name, PropValue::String(s.clone()), false)?;
            }
            ConfigEntry::FloatEntry(f) => {
                layer.set_prop(scope, name, float_value(*f), false)?;
            }
            ConfigEntry::IntEntry(i) => {
                layer.set_prop(scope, name, PropValue::Integer(i64::from(*i)), false)?;
            }
            ConfigEntry::Int64Entry(i) => {
                layer.set_prop(scope, name, PropValue::Integer(*i), false)?;
            }
        }
    }
    Ok(())
}

fn patches_of(config: &Config) -> Patches {
    let mut out = Patches::default();
    let Some(ConfigEntry::ClassEntry(patches)) = config.root().get("CfgPatches") else {
        return out;
    };
    for (name, entry) in patches.entries() {
        let ConfigEntry::ClassEntry(patch) = entry else {
            continue;
        };
        out.provides.push(name.to_ascii_lowercase());
        if let Some(ConfigEntry::ArrayEntry(required)) = patch.get("requiredAddons") {
            for element in required.elements() {
                if let ConfigArrayElement::StringElement(s) = element {
                    out.requires.push(s.to_ascii_lowercase());
                }
            }
        }
    }
    out
}

/// A config entry of a PBO and what reading it gave.
type ReadConfig = (String, Result<Config, Error>);

/// A chosen config: entry name, whether it is a `config.bin`, and its bytes (none for a text config, whose bytes
/// live in the include map).
type ChosenConfig = (String, bool, Result<Option<Vec<u8>>, Error>);

/// Whether a PBO entry can be the target of an `#include` of a config (a header or text file).
fn is_includable(name: &str) -> bool {
    let lower = name.to_lowercase();
    ["hpp", "h", "inc", "hh", "hxx", "cpp", "ext", "txt", "cfg"]
        .iter()
        .any(|e| lower.rsplit_once('.').is_some_and(|(_, x)| x == *e))
}

/// The include source of a PBO with a text config: the text configs in `files` and the other includable
/// entries, read tolerantly (a damaged one and the ones past `cap` bytes in all are skipped with a warning).
fn read_includes(
    path: &Path,
    file: &mut File,
    filter: &EntryFilter,
    prefix: &str,
    mut files: Vec<(String, Vec<u8>)>,
    cap: u64,
    warnings: &mut dyn WarningSink,
) -> Result<IncludeFolders, Error> {
    let used: u64 = files.iter().map(|(_, d)| d.len() as u64).sum();
    let rest = PBO::read_entries_tolerant(
        file,
        |n| is_includable(n) && !filter.matches(n),
        &TolerantRead::new(cap.saturating_sub(used)),
    )
    .map_err(|e| error!("{}: {e}", printable(&path.display().to_string())))?;
    let mut unreadable: Vec<(String, String)> = Vec::new();
    let mut capped = false;
    for entry in rest.into_entries() {
        let name = entry.name().to_string();
        let over = entry.is_over_limit();
        match entry.into_data() {
            Ok(data) => files.push((name, data)),
            Err(e) if over => {
                capped = true;
                unreadable.push((name, e.to_string()));
            }
            Err(e) => {
                warnings.warn(
                    Warning::new(
                        Some("api-config-include-unreadable"),
                        format!(
                            "cannot read the includable {}: {e}; it is skipped",
                            printable(&name)
                        ),
                    )
                    .in_file(path.display().to_string()),
                );
                unreadable.push((name, e.to_string()));
            }
        }
    }
    if capped {
        warnings.warn(
            Warning::new(
                Some("api-config-includes-capped"),
                format!("the includable files of this PBO are more than {cap} bytes; the rest is skipped"),
            )
            .in_file(path.display().to_string()),
        );
    }
    Ok(IncludeFolders::new(Vec::new())
        .with_memory(MemoryIncludes::new(prefix, files).with_unreadable(unreadable)))
}

/// Most bytes of includable entries read from one PBO; the rest are skipped with a warning.
const MAX_INCLUDE_BYTES: u64 = 64 << 20;

/// The configs of a PBO: `config.bin` (rapified) or `config.cpp` (text) of the top level and of every folder
/// below it, `config.bin` winning where a folder has both. The top level comes first, then the folders in path
/// order. A config that cannot be read is an `Err` in its place. The text files the configs may include are
/// read only when a text config is chosen, and a damaged one is skipped with a warning.
fn read_configs(
    path: &Path,
    filter: &EntryFilter,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<ReadConfig>, Error> {
    read_configs_capped(path, filter, MAX_INCLUDE_BYTES, warnings)
}

/// [`read_configs`] with the byte cap of the includable entries as a parameter.
fn read_configs_capped(
    path: &Path,
    filter: &EntryFilter,
    include_cap: u64,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<ReadConfig>, Error> {
    let shown = printable(&path.display().to_string());
    let mut file = File::open(path).map_err(|e| error!("{shown}: {e}"))?;
    let selection =
        PBO::read_entries(&mut file, |n| filter.matches(n)).map_err(|e| error!("{shown}: {e}"))?;
    // folder (lowercase, `/`-separated, with a trailing `/`) -> (is config.bin, entry index)
    let mut chosen: BTreeMap<String, (bool, usize)> = BTreeMap::new();
    for (i, entry) in selection.entries().iter().enumerate() {
        let name = entry.name().replace('\\', "/").to_lowercase();
        let (folder, file_name) = name
            .rsplit_once('/')
            .map_or(("", name.as_str()), |(f, n)| (f, n));
        let is_bin = file_name == "config.bin";
        let slot = chosen.entry(folder.to_string()).or_insert((is_bin, i));
        if is_bin && !slot.0 {
            *slot = (true, i);
        }
    }
    let prefix = selection
        .header_extension("prefix")
        .unwrap_or("")
        .to_string();
    let mut slots: Vec<Option<SelectedEntry>> =
        selection.into_entries().into_iter().map(Some).collect();
    let has_text = chosen.values().any(|(is_bin, _)| !is_bin);
    // what each chosen config gives: its bytes (a `config.bin`), or nothing for a text config, whose bytes were
    // moved into the include map together with the other text entries
    let mut todo: Vec<ChosenConfig> = Vec::new();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for (_, (is_bin, i)) in chosen {
        let Some(entry) = slots.get_mut(i).and_then(Option::take) else {
            continue;
        };
        let name = entry.name().to_string();
        let data = if is_bin || !has_text {
            entry.into_data().map(Some)
        } else {
            entry.into_data().map(|bytes| {
                files.push((name.clone(), bytes));
                None
            })
        };
        todo.push((name, is_bin, data));
    }
    if has_text {
        // a config.cpp that lost to a config.bin of its folder can still be included
        for entry in slots.into_iter().flatten() {
            let name = entry.name().to_string();
            if is_includable(&name)
                && let Ok(bytes) = entry.into_data()
            {
                files.push((name, bytes));
            }
        }
    }
    let folders = if has_text {
        read_includes(
            path,
            &mut file,
            filter,
            &prefix,
            files,
            include_cap,
            warnings,
        )?
    } else {
        IncludeFolders::new(Vec::new())
    };
    let mut out = Vec::new();
    for (name, is_bin, data) in todo {
        let kind = if is_bin { "config.bin" } else { "config.cpp" };
        let parsed = data
            .map_err(|e| error!("cannot read {kind}: {e}"))
            .and_then(|own| {
                let bytes = own
                    .as_deref()
                    .or_else(|| folders.memory.as_ref().and_then(|m| m.get(&name)))
                    .ok_or_else(|| error!("cannot read {kind}: the entry is missing"))?;
                if is_rapified(bytes) {
                    Config::read_rapified(&mut Cursor::new(bytes))
                } else {
                    // the preprocessor warnings say nothing about the classes, only about how they were written
                    Config::from_string_in(
                        String::from_utf8_lossy(bytes).into_owned(),
                        Some(PathBuf::from(&name)),
                        &folders,
                        &mut Warnings::new(),
                    )
                }
                .map_err(|e| error!("cannot read {kind}: {e}"))
            });
        out.push((name, parsed));
    }
    Ok(out)
}

/// The order to load `infos` in: every config after the configs that provide the addons it requires, ties and
/// the rest in index order (the sources in selection order, each with its PBOs sorted by path). `None` entries
/// have no config and are left out. Kahn's algorithm with the lowest ready index first, so the result does not
/// depend on anything but the input; a cycle is reported and its members are appended in index order.
fn load_order(
    infos: &[Option<&Patches>],
    names: &[String],
    warnings: &mut dyn WarningSink,
) -> Vec<usize> {
    let mut provider: HashMap<&str, usize> = HashMap::new();
    for (i, info) in infos.iter().enumerate() {
        for p in info.iter().flat_map(|i| &i.provides) {
            provider.entry(p.as_str()).or_insert(i);
        }
    }
    let mut waiting = vec![0usize; infos.len()];
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); infos.len()];
    for (i, info) in infos.iter().enumerate() {
        let Some(info) = info else { continue };
        let needs: BTreeSet<usize> = info
            .requires
            .iter()
            .filter_map(|r| provider.get(r.as_str()).copied())
            .filter(|p| *p != i)
            .collect();
        for p in needs {
            if let Some(slot) = waiting.get_mut(i) {
                *slot += 1;
            }
            if let Some(d) = dependents.get_mut(p) {
                d.push(i);
            }
        }
    }
    let mut ready: BTreeSet<usize> = infos
        .iter()
        .enumerate()
        .filter(|(i, info)| info.is_some() && waiting.get(*i) == Some(&0))
        .map(|(i, _)| i)
        .collect();
    let total = infos.iter().flatten().count();
    let mut order = Vec::with_capacity(total);
    let mut done = vec![false; infos.len()];
    while let Some(next) = ready.pop_first() {
        order.push(next);
        if let Some(d) = done.get_mut(next) {
            *d = true;
        }
        for d in dependents.get(next).into_iter().flatten() {
            if let Some(slot) = waiting.get_mut(*d) {
                *slot -= 1;
                if *slot == 0 {
                    ready.insert(*d);
                }
            }
        }
    }
    if order.len() < total {
        let stuck: Vec<usize> = infos
            .iter()
            .enumerate()
            .filter(|(i, info)| info.is_some() && done.get(*i) == Some(&false))
            .map(|(i, _)| i)
            .collect();
        // Only the configs that really are in a cycle are named; the ones that merely depend on it are not.
        let in_cycle = cycle_members(&stuck, &dependents);
        let shown: Vec<String> = in_cycle
            .iter()
            .take(5)
            .filter_map(|i| names.get(*i))
            .map(|n| printable(n))
            .collect();
        warnings.warn(Warning::new(
            Some("api-config-order"),
            format!(
                "requiredAddons form a cycle between {} configs ({}{}); they and the configs that depend on them load last, in source and path order",
                in_cycle.len(),
                shown.join(", "),
                if in_cycle.len() > shown.len() {
                    ", ..."
                } else {
                    ""
                }
            ),
        ));
        order.extend(stuck);
    }
    order
}

/// The members of `nodes` that lie on a cycle of `edges` (`edges[a]` lists the nodes that follow `a`): the
/// nodes of strongly connected components of more than one node (a node alone is no cycle: a config does not
/// wait for itself). Tarjan's algorithm without recursion, in index order.
fn cycle_members(nodes: &[usize], edges: &[Vec<usize>]) -> Vec<usize> {
    let in_set: BTreeSet<usize> = nodes.iter().copied().collect();
    let mut index: HashMap<usize, usize> = HashMap::new();
    let mut low: HashMap<usize, usize> = HashMap::new();
    let mut on_stack: BTreeSet<usize> = BTreeSet::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut next = 0usize;
    let mut out: BTreeSet<usize> = BTreeSet::new();
    for &root in nodes {
        if index.contains_key(&root) {
            continue;
        }
        // (node, position of the next edge to look at)
        let mut work: Vec<(usize, usize)> = vec![(root, 0)];
        index.insert(root, next);
        low.insert(root, next);
        next += 1;
        stack.push(root);
        on_stack.insert(root);
        while let Some(&(v, at)) = work.last() {
            let succ = edges
                .get(v)
                .and_then(|e| e.get(at))
                .copied()
                .filter(|w| in_set.contains(w));
            let has_edge = edges.get(v).is_some_and(|e| at < e.len());
            if let Some(top) = work.last_mut() {
                top.1 += 1;
            }
            if !has_edge {
                work.pop();
                let lv = low.get(&v).copied().unwrap_or(0);
                if Some(lv) == index.get(&v).copied() {
                    let mut component = Vec::new();
                    while let Some(w) = stack.pop() {
                        on_stack.remove(&w);
                        component.push(w);
                        if w == v {
                            break;
                        }
                    }
                    if component.len() > 1 {
                        out.extend(component);
                    }
                }
                if let Some(&(parent, _)) = work.last() {
                    let lp = low.get(&parent).copied().unwrap_or(0);
                    low.insert(parent, lp.min(lv));
                }
                continue;
            }
            let Some(w) = succ else { continue };
            if let std::collections::hash_map::Entry::Vacant(slot) = index.entry(w) {
                slot.insert(next);
                low.insert(w, next);
                next += 1;
                stack.push(w);
                on_stack.insert(w);
                work.push((w, 0));
            } else if on_stack.contains(&w) {
                let lv = low.get(&v).copied().unwrap_or(0);
                let iw = index.get(&w).copied().unwrap_or(0);
                low.insert(v, lv.min(iw));
            }
        }
    }
    out.into_iter().collect()
}

/// Builds the config source from its PBOs, given as (file, name relative to the source, `/`-separated), sorted
/// by path. A PBO that cannot be read is skipped with a warning, and so is one without a config. Each PBO becomes
/// a layer of its own; the load order is decided across all sources by [`merge_sources`].
///
/// # Errors
///
/// Never fails today; the `Result` is kept so the cache can call it like the other builders.
pub fn build_source(
    name: &str,
    build: &str,
    is_vanilla: bool,
    pbos: &[(PathBuf, String)],
    warnings: &mut dyn WarningSink,
) -> Result<ConfigSource, Error> {
    let filter = EntryFilter::new(
        ["config.bin", "config.cpp", "*/config.bin", "*/config.cpp"]
            .map(str::to_string)
            .to_vec(),
        Vec::new(),
    );
    let bad = |warnings: &mut dyn WarningSink, path: &Path, what: &str, e: &Error| {
        warnings.warn(
            Warning::new(Some("api-bad-config"), format!("{what}{e}"))
                .in_file(path.display().to_string()),
        );
    };
    let mut parts: Vec<ConfigPart> = Vec::new();
    'pbos: for (path, rel) in pbos {
        let configs = match read_configs(path, &filter, warnings) {
            Ok(configs) if configs.is_empty() => continue,
            Ok(configs) => configs,
            Err(e) => {
                bad(warnings, path, "", &e);
                continue;
            }
        };
        let mut layer = ConfigLayer::new(name, build);
        layer.is_vanilla = is_vanilla;
        let pbo = layer.pbo_index(PboRef {
            source: name.to_string(),
            pbo: rel.clone(),
        });
        let origin = path.display().to_string();
        let mut patches = Patches::default();
        for (entry, parsed) in configs {
            let config = match parsed {
                Ok(config) => config,
                Err(e) => {
                    bad(warnings, path, &format!("{}: ", printable(&entry)), &e);
                    continue;
                }
            };
            let mut one = patches_of(&config);
            patches.provides.append(&mut one.provides);
            patches.requires.append(&mut one.requires);
            if apply_class(&mut layer, "", config.root(), pbo, 0, warnings, &origin).is_err() {
                warnings.warn(
                    Warning::new(
                        Some("api-config-limit"),
                        format!(
                            "the config of {name} is too large (more than {MAX_CLASSES} classes or {MAX_PROPS} properties); the rest is skipped"
                        ),
                    )
                    .in_file(origin),
                );
                parts.push(ConfigPart {
                    pbo: rel.clone(),
                    patches,
                    layer,
                });
                break 'pbos;
            }
        }
        parts.push(ConfigPart {
            pbo: rel.clone(),
            patches,
            layer,
        });
    }
    Ok(ConfigSource {
        format: CONFIG_FORMAT,
        version: env!("CARGO_PKG_VERSION").to_string(),
        name: name.to_string(),
        is_vanilla,
        build: build.to_string(),
        inputs: Vec::new(),
        parts,
    })
}

/// Merges the config PBOs of all `sources` into one layer. The PBOs of all sources are sorted together by
/// `requiredAddons` (Kahn's algorithm, lowest index first); the order of `sources` and the order of the PBOs inside a source break
/// ties. A cycle is a warning (`api-config-order`). A merge that reaches a size limit stops taking classes
/// (`api-config-limit`).
#[must_use]
pub fn merge_sources(
    sources: Vec<ConfigSource>,
    build: &str,
    warnings: &mut dyn WarningSink,
) -> ConfigLayer {
    let mut flat: Vec<(String, Patches, Option<ConfigLayer>)> = Vec::new();
    for source in sources {
        for part in source.parts {
            flat.push((source.name.clone(), part.patches, Some(part.layer)));
        }
    }
    merge_flat(flat, build, warnings, ConfigLayer::merge)
}

/// The body of [`merge_sources`] with the layer merge as a parameter, so that a test can make it hit the limit
/// without a layer of millions of classes. `flat` is (source name, patches, layer) per PBO.
fn merge_flat(
    mut flat: Vec<(String, Patches, Option<ConfigLayer>)>,
    build: &str,
    warnings: &mut dyn WarningSink,
    mut merge: impl FnMut(&mut ConfigLayer, ConfigLayer, &mut dyn WarningSink) -> bool,
) -> ConfigLayer {
    let infos: Vec<Option<&Patches>> = flat.iter().map(|(_, p, _)| Some(p)).collect();
    let names: Vec<String> = flat
        .iter()
        .map(|(source, _, l)| {
            let pbo = l
                .as_ref()
                .and_then(|l| l.pbos.first())
                .map_or("", |p| p.pbo.as_str());
            format!("[{source}] {pbo}")
        })
        .collect();
    let order = load_order(&infos, &names, warnings);
    let mut merged = ConfigLayer::new("merged", build);
    for i in order {
        let Some((_, _, layer)) = flat.get_mut(i) else {
            continue;
        };
        let Some(layer) = layer.take() else { continue };
        if !merge(&mut merged, layer, warnings) {
            // every later layer would hit the same limit: one warning, naming where the merge stopped
            warnings.warn(Warning::new(
                Some("api-config-limit"),
                format!(
                    "the merged config is too large; it stops at {} and the PBOs after it are skipped",
                    printable(names.get(i).map_or("", String::as_str))
                ),
            ));
            break;
        }
    }
    merged
}

/// [`vanilla_config_pbos_with_warnings`] for a caller that does not show the warnings of the folder walk.
///
/// # Errors
///
/// As [`vanilla_config_pbos_with_warnings`].
pub fn vanilla_config_pbos(game: &Path) -> Result<Vec<(PathBuf, String)>, Error> {
    vanilla_config_pbos_with_warnings(game, &mut Warnings::new())
}

/// The PBOs of the game that can hold a config, as (file, name relative to the game directory).
///
/// The list starts with every `*.pbo` of `dta` and `addons` (any case), sorted by name. The `*.pbo` files of
/// the other addons folders follow, also sorted by name: the folders of the maps, such as `sakhal/addons`. The
/// sequence is the tie-break of [`merge_sources`], so a map config without a load order stays behind the
/// configs of `dta` and `addons`. [`super::files::pbo_files_with`] uses the same folder walk with the option
/// [`super::files::FileIndexOptions::without_mod_folders`].
/// A folder whose name starts with `@` or `!` holds mods, so the list does not include it. The list also does not
/// include deeper addons folders, such as the workshop items in `steamapps/workshop` of a server.
///
/// A folder that cannot be read (also `dta` and `addons`), or a limit of the walk, gives the warning
/// `api-config-limit`.
///
/// # Errors
///
/// Returns an error when the list is empty, or when the game directory cannot be listed.
pub fn vanilla_config_pbos_with_warnings(
    game: &Path,
    warnings: &mut dyn WarningSink,
) -> Result<Vec<(PathBuf, String)>, Error> {
    let mut out: Vec<(PathBuf, String)> = Vec::new();
    // the top folders that cannot be read: the walk of the map folders does not report them a second time
    let mut unreadable: Vec<PathBuf> = Vec::new();
    let mut top = Warnings::new();
    top.unlimited();
    // these two folders are looked up by name, so that a symbolic link to one of them is followed
    for folder in ["dta", "addons"] {
        // the walk of the map folders reports a game directory, or an entry of it, that cannot be read
        if let Some(dir) = readable_child(game, folder)
            && !top_folder_pbos(&dir, &mut out, &mut top)
        {
            unreadable.push(dir);
        }
    }
    sort_by_name(&mut out);
    let mut walk = Warnings::new();
    walk.unlimited();
    let maps = map_config_pbos(game, &unreadable, &mut walk);
    warn_once_for_each_file(top, walk, warnings);
    let mut maps = maps?;
    sort_by_name(&mut maps);
    out.append(&mut maps);
    if out.is_empty() {
        return Err(error!(
            "no PBOs found in the dta or addons folders of \"{}\"",
            printable(&game.display().to_string())
        ));
    }
    Ok(out)
}

/// The child of `game` with this name in any case; an entry that cannot be read does not hide it.
fn readable_child(game: &Path, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(game)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(name)
        })
        .map(|entry| entry.path())
        .min()
}

/// Passes on the warnings `first`, then those of `second` about files and folders that `first` does not name. The
/// walk of the map folders also visits the top folders, so it can meet the same fault again.
fn warn_once_for_each_file(first: Warnings, second: Warnings, warnings: &mut dyn WarningSink) {
    let first = first.into_warnings();
    let named: BTreeSet<String> = first.iter().filter_map(|w| w.file.clone()).collect();
    for warning in first {
        warnings.warn(warning);
    }
    for warning in second.into_warnings() {
        if !warning
            .file
            .as_ref()
            .is_some_and(|file| named.contains(file))
        {
            warnings.warn(warning);
        }
    }
}

/// Adds the `*.pbo` files of `dir` (the `dta` or `addons` folder of the game) to `out`. What cannot be read is
/// left out with the warning `api-config-limit`. Returns `false` when the folder itself cannot be read.
fn top_folder_pbos(
    dir: &Path,
    out: &mut Vec<(PathBuf, String)>,
    warnings: &mut dyn WarningSink,
) -> bool {
    let unread = |path: &Path, why: &Error, warnings: &mut dyn WarningSink| {
        let shown = printable(&path.display().to_string());
        warnings.warn(
            Warning::new(
                Some(CONFIG_NAMES.capped),
                format!("cannot read \"{shown}\"; some configs are missing: {why}"),
            )
            .in_file(shown),
        );
    };
    match std::fs::metadata(dir) {
        Ok(found) if found.is_dir() => {}
        Ok(_) => return true,
        Err(e) => {
            if is_absent(&e) {
                return true;
            }
            unread(dir, &e, warnings);
            return false;
        }
    }
    // `dir/.` fails for a folder that can be listed but whose entries cannot be read
    let entries = std::fs::read_dir(dir)
        .and_then(|entries| std::fs::metadata(dir.join(".")).map(|_| entries));
    let entries = match entries {
        Ok(entries) => entries,
        Err(e) => {
            unread(dir, &e, warnings);
            return false;
        }
    };
    let dir_name = dir
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                unread(dir, &e, warnings);
                continue;
            }
        };
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("pbo"))
        {
            continue;
        }
        match std::fs::metadata(&path) {
            Ok(found) if found.is_file() => {
                let rel = format!("{dir_name}/{}", entry.file_name().to_string_lossy());
                out.push((path, rel));
            }
            Ok(_) => {}
            Err(e) => {
                if !is_absent(&e) {
                    unread(&path, &e, warnings);
                }
            }
        }
    }
    true
}

/// The PBOs of the addons folders of the maps below `game`: every walked PBO that is not in the top `addons`
/// folder and not below a mod folder (the rule of
/// [`FileIndexOptions::skip_mod_folders`](super::files::FileIndexOptions::skip_mod_folders)).
fn map_config_pbos(
    game: &Path,
    unreadable: &[PathBuf],
    warnings: &mut dyn WarningSink,
) -> Result<Vec<(PathBuf, String)>, Error> {
    if !game.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let walked =
        super::files::walked_pbos_without(game, true, unreadable, &CONFIG_NAMES, warnings)?;
    for path in walked {
        let Ok(relative) = path.strip_prefix(game) else {
            continue;
        };
        let parts: Vec<String> = relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let top = parts.len() == 2
            && parts
                .first()
                .is_some_and(|p| p.eq_ignore_ascii_case("addons"));
        if top {
            continue;
        }
        let name = parts.join("/");
        out.push((path, name));
    }
    Ok(out)
}

/// Sorts `(file, name)` pairs by the name without regard to case, then by the name.
fn sort_by_name(pbos: &mut [(PathBuf, String)]) {
    pbos.sort_by_cached_key(|(_, name)| (name.to_lowercase(), name.clone()));
}

/// The `stringtable.csv` entries of the PBOs of a source, in load order.
///
/// `pbos` are the PBO files of the source, in load order, as `(file, name relative to the source,
/// `/`-separated)`; `source` is the name the index uses for the source. The result is one `(PBO, entry name)`
/// pair per `stringtable.csv` entry, in the order of `pbos` and then in the order of the entries inside a PBO.
///
/// Only the header block of each PBO is read, so this is cheap for PBOs of any size. A PBO that cannot be read is
/// skipped with a warning.
pub fn stringtable_files(
    source: &str,
    pbos: &[(PathBuf, String)],
    warnings: &mut dyn WarningSink,
) -> Vec<(PboRef, String)> {
    let mut out: Vec<(PboRef, String)> = Vec::new();
    for (path, rel) in pbos {
        let shown = printable(&path.display().to_string());
        let unreadable = |warnings: &mut dyn WarningSink, why: String| {
            warnings.warn(
                Warning::new(
                    Some("api-bad-stringtable"),
                    format!("cannot read the stringtable of the PBO: {why}"),
                )
                .in_file(shown.clone()),
            );
        };
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(e) => {
                unreadable(warnings, e.to_string());
                continue;
            }
        };
        match PBO::read_headers(&mut file) {
            Ok((_, names)) => {
                let reference = PboRef {
                    source: source.to_string(),
                    pbo: rel.clone(),
                };
                for name in names {
                    if super::stringtable::is_stringtable(&name) {
                        out.push((reference.clone(), name));
                    }
                }
            }
            Err(e) => unreadable(warnings, e.to_string()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PBO file with `config.cpp` including `a.txt` and `b.txt` (60 bytes each).
    fn capped_pbo(dir: &Path) -> (PathBuf, u64) {
        let config = "class CfgPatches { class P { requiredAddons[] = {}; }; };\nclass X {\n#include \"a.txt\"\n#include \"b.txt\"\n};\n";
        let mut pbo = PBO::new();
        pbo.insert_entry("config.cpp", config.as_bytes().to_vec())
            .unwrap();
        pbo.insert_entry("a.txt", format!("a = 1; {}\n", " ".repeat(50)).into_bytes())
            .unwrap();
        pbo.insert_entry("b.txt", format!("b = 2; {}\n", " ".repeat(50)).into_bytes())
            .unwrap();
        let path = dir.join("c.pbo");
        let mut bytes = Vec::new();
        pbo.write(&mut bytes).unwrap();
        std::fs::write(&path, bytes).unwrap();
        (path, config.len() as u64)
    }

    fn filter() -> EntryFilter {
        EntryFilter::new(
            ["config.bin", "config.cpp"].map(str::to_string).to_vec(),
            Vec::new(),
        )
    }

    #[test]
    fn a_file_that_the_top_folders_name_is_not_reported_again() {
        let sink = |files: &[&str]| {
            let mut sink = Warnings::new();
            for file in files {
                sink.warn(Warning::new(Some("api-config-limit"), "x").in_file(*file));
            }
            sink
        };
        let mut all = Warnings::new();
        warn_once_for_each_file(sink(&["g/dta"]), sink(&["g/dta", "g/map/addons"]), &mut all);
        let files: Vec<_> = all.warnings().iter().map(|w| w.file.as_deref()).collect();
        assert_eq!(files, [Some("g/dta"), Some("g/map/addons")]);
    }

    #[test]
    fn includables_past_the_cap_are_skipped_with_one_warning() {
        let dir = tempfile::tempdir().unwrap();
        let (path, config_len) = capped_pbo(dir.path());
        let mut warnings = Warnings::new();
        let read = read_configs_capped(&path, &filter(), config_len + 70, &mut warnings).unwrap();
        let names: Vec<_> = warnings
            .warnings()
            .iter()
            .map(|w| w.message.clone())
            .collect();
        assert_eq!(read.len(), 1);
        // b.txt does not fit: its include fails with the cap as the reason, and a.txt was read
        let err = read[0].1.as_ref().unwrap_err().to_string();
        assert!(
            err.contains("b.txt") && err.contains("cannot be read"),
            "{err}"
        );
        assert!(!err.contains("a.txt"), "{err}");
        let capped = warnings
            .warnings()
            .iter()
            .filter(|w| w.name == Some("api-config-includes-capped"))
            .count();
        assert_eq!(capped, 1, "{names:?}");
    }

    #[test]
    fn includables_within_the_cap_are_all_read() {
        let dir = tempfile::tempdir().unwrap();
        let (path, _) = capped_pbo(dir.path());
        let mut warnings = Warnings::new();
        let read = read_configs(&path, &filter(), &mut warnings).unwrap();
        assert!(read[0].1.is_ok());
        assert_eq!(warnings.warnings(), []);
    }

    /// A PBO file with only the given `config.cpp`.
    fn config_pbo(dir: &Path, file: &str, config: &str) -> (PathBuf, String) {
        let mut pbo = PBO::new();
        pbo.insert_entry("config.cpp", config.as_bytes().to_vec())
            .unwrap();
        let path = dir.join(file);
        let mut bytes = Vec::new();
        pbo.write(&mut bytes).unwrap();
        std::fs::write(&path, bytes).unwrap();
        (path, file.to_string())
    }

    fn patches(provides: &str, requires: &[&str]) -> Patches {
        Patches {
            provides: vec![provides.to_string()],
            requires: requires.iter().map(|r| (*r).to_string()).collect(),
        }
    }

    fn part(source: &str, pbo: &str, patches: Patches) -> (String, Patches, Option<ConfigLayer>) {
        let mut layer = ConfigLayer::new(source, "b");
        layer.pbo_index(PboRef {
            source: source.to_string(),
            pbo: pbo.to_string(),
        });
        (source.to_string(), patches, Some(layer))
    }

    /// The warning names the PBOs of the cycle with their source, and not the PBOs that merely require one.
    #[test]
    fn cycle_warning_counts_only_the_cycle() {
        let flat = vec![
            part("m", "a.pbo", patches("a", &["b"])),
            part("m", "b.pbo", patches("b", &["a"])),
            part("m", "c.pbo", patches("c", &["a"])),
        ];
        let mut warnings = Warnings::new();
        let _ = merge_flat(flat, "b", &mut warnings, ConfigLayer::merge);
        let found: Vec<_> = warnings
            .warnings()
            .iter()
            .filter(|w| w.name == Some("api-config-order"))
            .collect();
        assert_eq!(found.len(), 1);
        let message = &found[0].message;
        assert!(message.contains("between 2 configs"), "{message}");
        assert!(
            message.contains("[m] a.pbo") && message.contains("[m] b.pbo"),
            "{message}"
        );
        assert!(!message.contains("c.pbo"), "{message}");
    }

    /// Once the merge hits its limit the rest is skipped with one warning that names where it stopped.
    #[test]
    fn merge_limit_warns_once_and_names_the_pbo() {
        let flat = vec![
            part("one", "a.pbo", patches("a", &[])),
            part("two", "b.pbo", patches("b", &[])),
            part("two", "c.pbo", patches("c", &[])),
            part("two", "d.pbo", patches("d", &[])),
        ];
        let mut warnings = Warnings::new();
        let mut calls = 0;
        let _ = merge_flat(flat, "b", &mut warnings, |_, _, _| {
            calls += 1;
            calls < 2
        });
        assert_eq!(calls, 2, "the merge stops at the first failure");
        let found: Vec<_> = warnings
            .warnings()
            .iter()
            .filter(|w| w.name == Some("api-config-limit"))
            .collect();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].message.contains("[two] b.pbo"), "{found:?}");
    }

    /// A mod that happens to be called `vanilla` is not the game: its base class change is warned about.
    #[test]
    fn a_source_named_vanilla_is_not_filtered_like_the_game() {
        let dir = tempfile::tempdir().unwrap();
        let base = config_pbo(
            dir.path(),
            "base.pbo",
            "class CfgPatches { class P1 { requiredAddons[] = {}; }; };\nclass CfgVehicles { class Base {}; class X: Base {}; };",
        );
        let named = config_pbo(
            dir.path(),
            "named.pbo",
            "class CfgPatches { class P2 { requiredAddons[] = {\"P1\"}; }; };\nclass CfgVehicles { class X {}; };",
        );
        let mut warnings = Warnings::new();
        let sources = vec![
            build_source("base", "b", false, &[base], &mut warnings).unwrap(),
            build_source("vanilla", "b", false, &[named], &mut warnings).unwrap(),
        ];
        assert!(!sources[1].is_vanilla);
        let _ = merge_sources(sources, "b", &mut warnings);
        assert!(
            warnings
                .warnings()
                .iter()
                .any(|w| w.name == Some("api-config-base-changed")),
            "{:?}",
            warnings.warnings()
        );
    }

    /// The JSON form of a value is the form of the cache file, which must not change: `CONFIG_FORMAT` stays 3.
    #[test]
    fn a_value_keeps_the_json_form_of_the_cache() {
        let json = |v: &PropValue| serde_json::to_string(v).unwrap();
        assert_eq!(json(&PropValue::Integer(2)), "2");
        assert_eq!(json(&PropValue::String("a\"b".to_string())), r#""a\"b""#);
        // a float keeps its fraction, the way serde_json printed it before
        assert_eq!(json(&PropValue::Number(0.5)), "0.5");
        assert_eq!(json(&PropValue::Number(1.0)), "1.0");
        assert_eq!(
            json(&PropValue::Number(f64::INFINITY)),
            r#"{"nonfinite":"1e999"}"#
        );
        assert_eq!(
            json(&PropValue::Number(f64::NEG_INFINITY)),
            r#"{"nonfinite":"-1e999"}"#
        );
        let array = PropValue::Array(vec![
            PropValue::String("a".to_string()),
            PropValue::Integer(-1),
            PropValue::Number(f64::NEG_INFINITY),
        ]);
        assert_eq!(json(&array), r#"["a",-1,{"nonfinite":"-1e999"}]"#);
        let back: PropValue = serde_json::from_str(&json(&array)).unwrap();
        assert_eq!(back, array);
        // a NaN has no literal and stays the string
        assert_eq!(
            serde_json::from_str::<PropValue>("\"NaN\"").unwrap(),
            PropValue::String("NaN".to_string())
        );
    }
}
