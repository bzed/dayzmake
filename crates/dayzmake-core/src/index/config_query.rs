//! Lookup of one config class in the merged config index: inheritance chain, resolved properties, subclasses and
//! the PBOs that define it.
//!
//! [`lookup`] gives all that is known about one class. [`ClassView`] answers small questions about many classes of
//! one layer.
//!
//! # Inheritance lookup
//!
//! For `class B: A` the base `A` is searched in the scope that holds `B` first: among the classes of that scope
//! (never `B` itself), then among the classes the scope inherits from. When that fails the search moves out one
//! scope at a time, up to the top level. So `class Inner: Inner` inside a derived class finds the `Inner` of its
//! base class. A base that is only found as the class itself, or that leads back to a class already on the
//! chain, is an inheritance cycle. The lookup is bounded in depth and in chain length.
//!
//! The search of a base class in [`lookup`] skips a deleted class. [`ClassView`] does not skip it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::io::Error;

use serde::{Serialize, Serializer};

use super::config::{
    ConfigLayer, ConfigNode, PboRef, Prop, PropValue, display_path, nonfinite_text,
};
use crate::error::printable;

/// Deepest nesting of base class lookups.
const MAX_RESOLVE_DEPTH: u32 = 64;

/// Longest inheritance chain that is followed.
const MAX_CHAIN: usize = 256;

/// Most suggestions of a failed lookup.
const MAX_SUGGESTIONS: usize = 5;

/// Where the base class of a class is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Base {
    /// The class has no base.
    Root,
    /// The base class, by key.
    Found(String),
    /// The base class name is defined nowhere.
    Unknown(String),
    /// The base is the class itself or leads back to a class being resolved.
    Cycle,
    /// The lookups are nested too deeply.
    TooDeep,
}

struct Resolver<'a> {
    layer: &'a ConfigLayer,
    /// Resolved bases, each with the number of nested lookups that it needs; `None` while a class is being
    /// resolved. With that number the depth limit does not depend on the lookups that came before.
    memo: HashMap<String, Option<(Base, u32)>>,
    /// The deepest lookup of the running resolution.
    deepest: u32,
}

/// The key of the scope that holds `key` (`""` for the top level).
fn scope_of(key: &str) -> &str {
    key.rsplit_once('/').map_or("", |(scope, _)| scope)
}

fn join(scope: &str, lower: &str) -> String {
    if scope.is_empty() {
        lower.to_string()
    } else {
        format!("{scope}/{lower}")
    }
}

impl<'a> Resolver<'a> {
    fn new(layer: &'a ConfigLayer) -> Self {
        Resolver {
            layer,
            memo: HashMap::new(),
            deepest: 0,
        }
    }

    fn base_of(&mut self, key: &str, depth: u32) -> Base {
        let (known, height) = match self.memo.get(key) {
            Some(Some((base, height))) => (Some(base.clone()), *height),
            Some(None) => return Base::Cycle,
            None => (None, 0),
        };
        let reach = depth.saturating_add(height);
        if reach > MAX_RESOLVE_DEPTH {
            return Base::TooDeep;
        }
        let outer = self.deepest.max(reach);
        if let Some(base) = known {
            self.deepest = outer;
            return base;
        }
        let Some(parent) = self.layer.live(key).and_then(|n| n.parent.clone()) else {
            self.deepest = outer;
            return Base::Root;
        };
        self.memo.insert(key.to_string(), None);
        self.deepest = depth;
        let found = self.find_base(key, &parent, depth);
        if found == Base::TooDeep {
            // depends on where the lookup started, so it must not stick
            self.memo.remove(key);
        } else {
            let height = self.deepest.saturating_sub(depth);
            self.memo
                .insert(key.to_string(), Some((found.clone(), height)));
        }
        self.deepest = self.deepest.max(outer);
        found
    }

    fn find_base(&mut self, key: &str, name: &str, depth: u32) -> Base {
        // no class name holds a `/`; only a rapified config can name such a base
        if name.contains('/') {
            return Base::Unknown(name.to_string());
        }
        let lower = name.to_ascii_lowercase();
        let mut itself = false;
        let mut scope = scope_of(key).to_string();
        loop {
            let direct = join(&scope, &lower);
            if direct == key {
                itself = true;
            } else if self.layer.live(&direct).is_some() {
                return Base::Found(direct);
            }
            if !scope.is_empty() {
                // the classes the scope inherits
                let mut seen: BTreeSet<String> = BTreeSet::new();
                let mut cur = scope.clone();
                while seen.len() < MAX_CHAIN {
                    match self.base_of(&cur, depth + 1) {
                        Base::Found(next) => {
                            if !seen.insert(next.clone()) {
                                break;
                            }
                            let inherited = join(&next, &lower);
                            if inherited == key {
                                itself = true;
                            } else if self.layer.live(&inherited).is_some() {
                                return Base::Found(inherited);
                            }
                            cur = next;
                        }
                        Base::TooDeep => return Base::TooDeep,
                        _ => break,
                    }
                }
            }
            if scope.is_empty() {
                break;
            }
            scope = scope_of(&scope).to_string();
        }
        if itself {
            Base::Cycle
        } else {
            Base::Unknown(name.to_string())
        }
    }

    /// The class and its bases, most derived first.
    fn chain(&mut self, key: &str) -> (Vec<String>, ChainEnd) {
        let mut keys = vec![key.to_string()];
        loop {
            let Some(cur) = keys.last().cloned() else {
                return (keys, ChainEnd::Root);
            };
            match self.base_of(&cur, 0) {
                Base::Root => return (keys, ChainEnd::Root),
                Base::Unknown(name) => return (keys, ChainEnd::Unknown(name)),
                Base::TooDeep => return (keys, ChainEnd::TooDeep),
                Base::Cycle => return (keys, ChainEnd::Cycle(None)),
                Base::Found(next) => {
                    if keys.contains(&next) {
                        return (keys, ChainEnd::Cycle(Some(next)));
                    }
                    if keys.len() >= MAX_CHAIN {
                        return (keys, ChainEnd::TooDeep);
                    }
                    keys.push(next);
                }
            }
        }
    }
}

/// How an inheritance chain ends.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ChainEnd {
    Root,
    Unknown(String),
    Cycle(Option<String>),
    TooDeep,
}

/// A class in a chain or a list of subclasses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct ClassRef {
    /// The class name.
    pub name: String,
    /// The class path with the names as written, `/`-separated.
    pub path: String,
}

/// A property with its resolved value.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub struct ResolvedProp {
    /// The property name.
    pub name: String,
    /// The value. An infinite float is the string `"1e999"` / `"-1e999"` in JSON, as JSON has no infinity.
    #[serde(serialize_with = "plain_value")]
    pub value: PropValue,
    /// The name of the class the value comes from (the last one that set or extended it).
    pub origin: String,
    /// The path of that class.
    pub origin_path: String,
}

/// A redefinition that changed the base class of the class.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct BaseChangeRef {
    /// The base before; `None` for no base.
    pub from: Option<String>,
    /// The base after; `None` for no base.
    pub to: Option<String>,
    /// The name of the source of the redefinition: `vanilla` or the mod.
    pub source: String,
    /// The PBO, relative to its install or mod directory.
    pub pbo: String,
}

/// The answer of a config lookup.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ConfigAnswer {
    /// The class path with the names as written.
    pub path: String,
    /// The class name.
    pub name: String,
    /// The class and its base classes, most derived first.
    pub chain: Vec<ClassRef>,
    /// `root`, or `unknown base <name>` when the last base is defined nowhere.
    pub chain_end: String,
    /// The own and inherited properties, sorted by name.
    pub properties: Vec<ResolvedProp>,
    /// The direct subclasses, sorted by path.
    pub subclasses: Vec<ClassRef>,
    /// The classes declared inside this class, sorted by path.
    pub classes: Vec<ClassRef>,
    /// The PBOs that define or modify the class, in load order.
    pub pbos: Vec<PboRef>,
    /// Redefinitions that replaced the base class (including with none), in load order.
    pub base_changes: Vec<BaseChangeRef>,
}

fn class_ref(layer: &ConfigLayer, key: &str) -> ClassRef {
    ClassRef {
        name: layer
            .nodes
            .get(key)
            .map_or_else(|| key.to_string(), |n| n.name.clone()),
        path: display_path(layer, key),
    }
}

/// The keys of the classes directly below `key` (`""`: the top level), in key order.
fn direct_classes<'a>(layer: &'a ConfigLayer, key: &str) -> Vec<&'a str> {
    direct_nodes(layer, key)
        .into_iter()
        .filter(|(_, node)| !node.deleted)
        .map(|(k, _)| k)
        .collect()
}

/// The classes directly below `key` in key order, with the deleted ones.
fn direct_nodes<'a>(layer: &'a ConfigLayer, key: &str) -> Vec<(&'a str, &'a ConfigNode)> {
    let prefix = if key.is_empty() {
        String::new()
    } else {
        format!("{key}/")
    };
    let mut out = Vec::new();
    let mut from = prefix.clone();
    while let Some((k, node)) = layer
        .nodes
        .range::<str, _>((
            std::ops::Bound::Included(from.as_str()),
            std::ops::Bound::Unbounded,
        ))
        .next()
    {
        let Some(rest) = k.strip_prefix(prefix.as_str()) else {
            break;
        };
        if let Some((child, _)) = rest.split_once('/') {
            // below a child that sorted after its descendants' siblings: skip its whole subtree
            from = format!("{prefix}{child}0");
            continue;
        }
        out.push((k.as_str(), node));
        from = format!("{k}\0");
    }
    out
}

/// What is wrong with the path `wanted` that has no class: the closest existing scope and similar names.
fn not_found(layer: &ConfigLayer, wanted: &str, parts: &[&str]) -> Error {
    let mut scope = String::new();
    let mut deepest = String::new();
    for part in parts.iter().take(parts.len().saturating_sub(1)) {
        let next = join(&scope, &part.to_ascii_lowercase());
        if layer.live(&next).is_none() {
            break;
        }
        scope = next;
        deepest = display_path(layer, &scope);
    }
    let last = parts
        .last()
        .map(|p| p.to_ascii_lowercase())
        .unwrap_or_default();
    let scope_is_parent =
        parts.len().saturating_sub(1) == scope.split('/').filter(|s| !s.is_empty()).count();
    let similar: Vec<String> = if scope_is_parent && !last.is_empty() {
        direct_classes(layer, &scope)
            .into_iter()
            .filter(|k| k.rsplit('/').next().is_some_and(|n| n.contains(&last)))
            .take(MAX_SUGGESTIONS)
            .map(|k| class_ref(layer, k).name)
            .collect()
    } else {
        Vec::new()
    };
    let mut msg = format!("no config class \"{}\"", printable(wanted));
    if !similar.is_empty() {
        let _ = write!(
            msg,
            "; similar in {}: {}",
            if deepest.is_empty() {
                "the top level"
            } else {
                deepest.as_str()
            },
            similar
                .iter()
                .map(|s| printable(s))
                .collect::<Vec<_>>()
                .join(", ")
        ); // writing to a String cannot fail
    } else if !deepest.is_empty() {
        let _ = write!(
            msg,
            "; the deepest class found is \"{}\"",
            printable(&deepest)
        ); // writing to a String cannot fail
    }
    error!("{msg}")
}

/// The value of `prop` over the value `have` of the bases: the nearer class wins and `+=` extends what the bases
/// have.
fn inherit(have: Option<PropValue>, prop: &Prop) -> PropValue {
    match (have, &prop.value) {
        (Some(PropValue::Array(mut all)), PropValue::Array(more)) if prop.append => {
            all.extend(more.iter().cloned());
            PropValue::Array(all)
        }
        _ => prop.value.clone(),
    }
}

/// The properties of the chain, from the root class down.
fn resolve_props(layer: &ConfigLayer, keys: &[String]) -> Vec<ResolvedProp> {
    let mut props: BTreeMap<&str, ResolvedProp> = BTreeMap::new();
    for k in keys.iter().rev() {
        let Some(class) = layer.nodes.get(k) else {
            continue;
        };
        let origin = class_ref(layer, k);
        for (lower, prop) in &class.props {
            let have = props.remove(lower.as_str()).map(|have| have.value);
            let value = inherit(have, prop);
            props.insert(
                lower.as_str(),
                ResolvedProp {
                    name: prop.name.clone(),
                    value,
                    origin: origin.name.clone(),
                    origin_path: origin.path.clone(),
                },
            );
        }
    }
    props.into_values().collect()
}

/// The classes whose base resolves to `key`.
fn subclasses_of(
    layer: &ConfigLayer,
    resolver: &mut Resolver<'_>,
    key: &str,
    node: &ConfigNode,
) -> Vec<ClassRef> {
    let mut subclasses = Vec::new();
    for (k, candidate) in &layer.nodes {
        if candidate.deleted
            || k == key
            || !candidate
                .parent
                .as_deref()
                .is_some_and(|p| p.eq_ignore_ascii_case(&node.name))
        {
            continue;
        }
        if resolver.base_of(k, 0) == Base::Found(key.to_string()) {
            subclasses.push(class_ref(layer, k));
        }
    }
    subclasses
}

/// Looks up the class at `path` (`/`-separated, case-insensitive) in `layer`.
///
/// # Errors
///
/// Returns an error for an empty path, a class that does not exist (or was deleted), and an inheritance cycle or
/// a chain that is too long on the way to the root.
pub fn lookup(layer: &ConfigLayer, path: &str) -> Result<ConfigAnswer, Error> {
    let parts: Vec<&str> = path
        .split('/')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return Err(error!(
            "the config class path is empty; give a path like CfgVehicles/Car"
        ));
    }
    let key = parts
        .iter()
        .map(|p| p.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join("/");
    let Some(node) = layer.live(&key) else {
        return Err(not_found(layer, &parts.join("/"), &parts));
    };
    let mut resolver = Resolver::new(layer);
    let (keys, end) = resolver.chain(&key);
    let chain: Vec<ClassRef> = keys.iter().map(|k| class_ref(layer, k)).collect();
    let chain_end = match end {
        ChainEnd::Root => "root".to_string(),
        ChainEnd::Unknown(name) => format!("unknown base {name}"),
        ChainEnd::Cycle(back) => {
            let names: Vec<&str> = chain.iter().map(|c| c.name.as_str()).collect();
            let back_name = back.as_deref().map_or_else(
                || names.last().copied().unwrap_or_default().to_string(),
                |k| class_ref(layer, k).name,
            );
            return Err(error!(
                "inheritance cycle at \"{}\": {} : {}",
                printable(&display_path(layer, &key)),
                printable(&names.join(" : ")),
                printable(&back_name)
            ));
        }
        ChainEnd::TooDeep => {
            return Err(error!(
                "the inheritance chain of \"{}\" is longer than {MAX_CHAIN} classes or nested too deeply",
                printable(&display_path(layer, &key))
            ));
        }
    };
    let properties = resolve_props(layer, &keys);
    let subclasses = subclasses_of(layer, &mut resolver, &key, node);
    let base_changes = node
        .base_changes
        .iter()
        .filter_map(|c| {
            let p = layer.pbos.get(usize::try_from(c.pbo).ok()?)?;
            Some(BaseChangeRef {
                from: c.from.clone(),
                to: c.to.clone(),
                source: p.source.clone(),
                pbo: p.pbo.clone(),
            })
        })
        .collect();
    let pbos = node
        .pbos
        .iter()
        .filter_map(|i| layer.pbos.get(usize::try_from(*i).ok()?))
        .cloned()
        .collect();
    Ok(ConfigAnswer {
        path: display_path(layer, &key),
        name: node.name.clone(),
        chain,
        chain_end,
        properties,
        subclasses,
        classes: direct_classes(layer, &key)
            .into_iter()
            .map(|k| class_ref(layer, k))
            .collect(),
        pbos,
        base_changes,
    })
}

/// Answers questions about many classes of one layer.
///
/// A view keeps the base classes that it already found, so a query for one class does not look at the other
/// classes of the layer. A class path is the `/`-separated path that [`lookup`] takes, without regard to case.
/// A path can also go through a nested class that only a base class declares, for example
/// `CfgVehicles/Derived/AnimationSources/Door`. `delete X;` in a derived class hides the class `X` of its base
/// classes. The answer to a query does not depend on the queries before it.
///
/// A query gives no result when the inheritance chain of a class has a cycle or is longer than the limit of
/// [`lookup`]. An unknown base class ends the chain.
pub struct ClassView<'a> {
    resolver: Resolver<'a>,
}

impl<'a> ClassView<'a> {
    /// A view of the classes of `layer`.
    #[must_use]
    pub fn new(layer: &'a ConfigLayer) -> Self {
        ClassView {
            resolver: Resolver::new(layer),
        }
    }

    /// The value of the property `name` of the class at `class`, from the class or from a base class. `+=` adds
    /// to the array of the base classes. `None` when there is no such class or property.
    pub fn property(&mut self, class: &str, name: &str) -> Option<PropValue> {
        self.definitions(class, name)
            .into_iter()
            .rev()
            .fold(None, |have, prop| Some(inherit(have, prop)))
    }

    /// The definitions that make the value of the property `name` of the class at `class`, the nearest first:
    /// up to the first one that does not add with `+=`. Nothing is copied. The first item alone gives the value of
    /// a string or a number.
    pub(super) fn definitions(&mut self, class: &str, name: &str) -> Vec<&'a Prop> {
        let Some(keys) = self.chain_of(class) else {
            return Vec::new();
        };
        let lower = name.to_ascii_lowercase();
        let layer = self.resolver.layer;
        let mut definitions = Vec::new();
        for prop in keys
            .iter()
            .filter_map(|k| layer.nodes.get(k)?.props.get(&lower))
        {
            definitions.push(prop);
            if !prop.append {
                break;
            }
        }
        definitions
    }

    /// The classes declared inside the class at `class` and inside its base classes. Each item is a key of
    /// [`ConfigLayer::nodes`] (a lowercase path), which the other queries take. Of the classes with one name,
    /// only that of the nearest class is in the list. A name that the nearest class deleted (`delete X;`) is not
    /// in the list.
    ///
    /// The list is sorted by the full key. Thus the classes are in groups by the class that declares them, not in
    /// the order of their names. The list is empty when there is no such class.
    pub fn children(&mut self, class: &str) -> Vec<String> {
        let Some(keys) = self.chain_of(class) else {
            return Vec::new();
        };
        // by name; `None` for a deleted class
        let mut nearest: BTreeMap<&str, Option<&str>> = BTreeMap::new();
        for scope in &keys {
            for (child, node) in direct_nodes(self.resolver.layer, scope) {
                let name = child.rsplit('/').next().unwrap_or(child);
                nearest
                    .entry(name)
                    .or_insert((!node.deleted).then_some(child));
            }
        }
        let mut out: Vec<String> = nearest
            .into_values()
            .flatten()
            .map(str::to_string)
            .collect();
        out.sort_unstable();
        out
    }

    /// Whether the class at `path`, or one of its base classes, has the name `base`, without regard to case. A
    /// base that the config names but does not have counts too.
    pub(super) fn derives_from(&mut self, path: &str, base: &str) -> bool {
        let Some(keys) = self.chain_of(path) else {
            return false;
        };
        let last = |name: &str| name.rsplit('/').next().unwrap_or(name).to_string();
        if keys.iter().any(|key| last(key).eq_ignore_ascii_case(base)) {
            return true;
        }
        matches!(
            keys.last().map(|key| self.resolver.base_of(key, 0)),
            Some(Base::Unknown(name)) if name.eq_ignore_ascii_case(base)
        )
    }

    /// Whether there is a class at `path`, own or inherited, with a sound inheritance chain.
    pub(super) fn exists(&mut self, path: &str) -> bool {
        self.chain_of(path).is_some()
    }

    /// The keys of the class at `path` and of its bases, most derived first.
    fn chain_of(&mut self, path: &str) -> Option<Vec<String>> {
        let mut key = String::new();
        for part in path.split('/').map(str::trim).filter(|p| !p.is_empty()) {
            key = self.member(&key, &part.to_ascii_lowercase())?;
        }
        if key.is_empty() {
            return None;
        }
        self.sound_chain(&key)
    }

    /// The key of the class `lower` in the class `scope` (`""`: the top level), own or inherited. `None` when the
    /// nearest class that has the name deleted it.
    fn member(&mut self, scope: &str, lower: &str) -> Option<String> {
        let layer = self.resolver.layer;
        let own = join(scope, lower);
        let key = if layer.nodes.contains_key(&own) {
            own
        } else if scope.is_empty() {
            return None;
        } else {
            self.sound_chain(scope)?
                .iter()
                .skip(1)
                .map(|base| join(base, lower))
                .find(|k| layer.nodes.contains_key(k))?
        };
        layer.live(&key).is_some().then_some(key)
    }

    /// The chain of the class `key`, unless it has a cycle or is too long.
    fn sound_chain(&mut self, key: &str) -> Option<Vec<String>> {
        match self.resolver.chain(key) {
            (keys, ChainEnd::Root | ChainEnd::Unknown(_)) => Some(keys),
            (_, ChainEnd::Cycle(_) | ChainEnd::TooDeep) => None,
        }
    }
}

/// A value as JSON shows it: an infinite float becomes a string, because JSON has no infinity.
struct Plain<'a>(&'a PropValue);

impl Serialize for Plain<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            PropValue::Number(f) if f.is_infinite() => serializer.serialize_str(nonfinite_text(*f)),
            PropValue::Number(f) if f.is_nan() => serializer.serialize_str("NaN"),
            PropValue::Array(items) => items
                .iter()
                .map(Plain)
                .collect::<Vec<_>>()
                .serialize(serializer),
            other => other.serialize(serializer),
        }
    }
}

fn plain_value<S: Serializer>(value: &PropValue, serializer: S) -> Result<S::Ok, S::Error> {
    Plain(value).serialize(serializer)
}
