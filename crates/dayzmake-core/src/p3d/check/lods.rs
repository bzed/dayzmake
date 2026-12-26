//! The LODs that a model does not have.
//!
//! Most models have a visual LOD, a Geometry LOD and a Memory LOD. The option
//! [`CheckOptions::required_lods`] has the LODs that the caller needs. The finding is about the
//! model and not about a LOD, so it has no LOD, and it comes before the findings of the LODs.

use super::{CheckOptions, Finding, Severity};
use crate::p3d::kind::NAMED;
use crate::p3d::{LodKind, P3D};

/// The LODs that most models have, with what is missing without them. The order is that of [`LodKind`].
const DEFAULT: &[(LodKind, &str)] = &[
    (LodKind::Visual, "nothing to see"),
    (LodKind::Geometry, "no collision"),
    (LodKind::Memory, "no axes and named points"),
];

/// The name of the kind in a finding: the well known name of a named LOD, or `visual`. The visual
/// LODs have no one number, so they have no well known name.
fn name(kind: LodKind) -> &'static str {
    NAMED
        .iter()
        .find(|(_, named, _)| *named == kind)
        .map_or("visual", |&(_, _, name)| name)
}

/// `a`, `a and b` or `a, b and c`.
fn joined(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// Adds the finding for the LODs that the model does not have: an error for a LOD that the caller
/// requires, and a note for the others of [`DEFAULT`].
pub(super) fn check(model: &P3D, options: &CheckOptions, findings: &mut Vec<Finding>) {
    let mut wanted: Vec<LodKind> = options.required_lods.clone();
    wanted.extend(DEFAULT.iter().map(|&(kind, _)| kind));
    // the same LOD two times counts one time
    wanted.sort_unstable();
    wanted.dedup();
    let missing: Vec<LodKind> = wanted
        .into_iter()
        .filter(|kind| !model.lods.iter().any(|lod| lod.kind() == Some(*kind)))
        .collect();
    let required: Vec<LodKind> = missing
        .iter()
        .copied()
        .filter(|kind| options.required_lods.contains(kind))
        .collect();
    if !required.is_empty() {
        let names: Vec<String> = required
            .iter()
            .map(|&kind| format!("no {} LOD", name(kind)))
            .collect();
        findings.push(Finding::new(
            Severity::Error,
            "model-no-lod",
            format!("the model has {}, which must be there", joined(&names)),
        ));
    }
    // a LOD that the caller requires is in the error only
    let names: Vec<String> = DEFAULT
        .iter()
        .filter(|(kind, _)| missing.contains(kind) && !required.contains(kind))
        .map(|&(kind, reason)| format!("no {} LOD ({reason})", name(kind)))
        .collect();
    if !names.is_empty() {
        findings.push(Finding::new(
            Severity::Note,
            "model-no-lod",
            format!("the model has {}", joined(&names)),
        ));
    }
}
