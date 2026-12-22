//! The text and JSON renderings of the lookup of one config class. The lookup is in
//! [`dayzmake_core::index::config_query`].

use std::fmt::Write as _;
use std::io::Error;

pub use dayzmake_core::index::config_query::{
    BaseChangeRef, ClassRef, ClassView, ConfigAnswer, ResolvedProp, lookup,
};

use super::config_index::{PropValue, nonfinite_text};
use dayzmake_core::error;
use dayzmake_core::error::printable;

/// Longest value shown in the text output.
const MAX_TEXT_VALUE: usize = 300;

/// A value as config text: strings quoted, arrays in braces; long values are cut.
fn value_text(value: &PropValue) -> String {
    fn go(v: &PropValue, out: &mut String) {
        match v {
            PropValue::String(s) => {
                out.push('"');
                out.push_str(&s.replace('"', "\"\""));
                out.push('"');
            }
            PropValue::Integer(i) => {
                let _ = write!(out, "{i}"); // writing to a String cannot fail
            }
            // A float prints as JSON printed it before: an infinity is the text `1e999`.
            PropValue::Number(f) => match serde_json::Number::from_f64(*f) {
                Some(n) => out.push_str(&n.to_string()),
                None => out.push_str(nonfinite_text(*f)),
            },
            PropValue::Array(items) => {
                out.push('{');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    go(item, out);
                    if out.len() > MAX_TEXT_VALUE * 4 {
                        return;
                    }
                }
                out.push('}');
            }
            _ => {}
        }
    }
    let mut text = String::new();
    go(value, &mut text);
    printable(&cut(&text))
}

fn cut(text: &str) -> String {
    if text.chars().count() <= MAX_TEXT_VALUE {
        return text.to_string();
    }
    let mut short: String = text.chars().take(MAX_TEXT_VALUE).collect();
    short.push_str(" ...");
    short
}

/// The text output: the path, the chain, the PBOs, the properties and the subclasses, at most `max` lines then
/// `... N more lines`.
#[must_use]
pub fn render_text(answer: &ConfigAnswer, max: usize) -> Vec<String> {
    let mut lines = vec![printable(&answer.path)];
    let mut chain: Vec<String> = answer.chain.iter().map(|c| printable(&c.name)).collect();
    if let Some(name) = answer.chain_end.strip_prefix("unknown base ") {
        chain.push(format!("{} (not found)", printable(name)));
    }
    lines.push(format!("chain: {}", chain.join(" : ")));
    let shown = |b: &Option<String>| b.as_deref().map_or_else(|| "(none)".to_string(), printable);
    lines.extend(answer.base_changes.iter().map(|c| {
        format!(
            "Base changed: {} -> {} by [{}] {}",
            shown(&c.from),
            shown(&c.to),
            printable(&c.source),
            printable(&c.pbo)
        )
    }));
    lines.push(format!("defined in ({}):", answer.pbos.len()));
    lines.extend(
        answer
            .pbos
            .iter()
            .map(|p| format!("  [{}] {}", printable(&p.source), printable(&p.pbo))),
    );
    lines.push(format!("properties ({}):", answer.properties.len()));
    lines.extend(answer.properties.iter().map(|p| {
        format!(
            "  {} = {}  (from {})",
            printable(&p.name),
            value_text(&p.value),
            printable(&p.origin)
        )
    }));
    lines.push(format!("classes ({}):", answer.classes.len()));
    lines.extend(
        answer
            .classes
            .iter()
            .map(|c| format!("  {}", printable(&c.name))),
    );
    lines.push(format!("subclasses ({}):", answer.subclasses.len()));
    lines.extend(
        answer
            .subclasses
            .iter()
            .map(|c| format!("  {}", printable(&c.name))),
    );
    if lines.len() > max {
        let more = lines.len() - max;
        lines.truncate(max);
        lines.push(format!(
            "... {more} more lines (raise --max or narrow the query)"
        ));
    }
    lines
}

/// The JSON output: one object with `path`, `name`, `chain`, `chain_end`, `properties`, `subclasses`, `classes`,
/// `pbos` and `truncated`. At most `max` properties, subclasses and nested classes are given; `truncated` counts the ones left out.
///
/// # Errors
///
/// Returns an error when the answer cannot be serialized.
pub fn render_json(answer: &ConfigAnswer, max: usize) -> Result<String, Error> {
    let props: Vec<&ResolvedProp> = answer.properties.iter().take(max).collect();
    let subs: Vec<&ClassRef> = answer.subclasses.iter().take(max).collect();
    let nested: Vec<&ClassRef> = answer.classes.iter().take(max).collect();
    let truncated = (answer.properties.len() - props.len())
        + (answer.subclasses.len() - subs.len())
        + (answer.classes.len() - nested.len());
    serde_json::to_string(&serde_json::json!({
        "path": answer.path,
        "name": answer.name,
        "chain": answer.chain,
        "chain_end": answer.chain_end,
        "properties": props,
        "subclasses": subs,
        "classes": nested,
        "pbos": answer.pbos,
        "base_changes": answer.base_changes,
        "truncated": truncated,
    }))
    .map_err(|e| error!("cannot serialize: {e}"))
}
