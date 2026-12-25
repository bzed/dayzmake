//! The search of the model catalogue.
//!
//! [`find`] searches the entries of a [`Catalogue`](super::catalogue::Catalogue) by words, by a regular expression
//! and by size. [`parse_size`] reads the text form of a size limit.
//!
//! # Texts
//!
//! The search reads these texts of an entry:
//!
//! - the class name (the last part of the class path),
//! - the file name of the model, with and without `.p3d`,
//! - the folder names of the model,
//! - the in-game name,
//! - the description and the tags.
//!
//! # Words
//!
//! A word matches a part of a text, without regard to case (Unicode lowercase). Each word must match somewhere in
//! the entry. In a word and in all texts, `/` and `\` are the same character. A word with a separator can also match
//! the path of the model, at the rank of the folder names. Separators at the start of such a word also match the
//! start of the path.
//!
//! # Regular expression
//!
//! A regular expression is matched against each text on its own. It ignores case, but `(?-i)` changes that. It does
//! not change separators. At the rank of the folder names, it is matched against each folder name, and against the
//! whole path of the model: one time with `\` and one time with `/`. An empty regular expression is no regular
//! expression. With words and a regular expression, both must match.
//!
//! # Size
//!
//! The size is that of the whole object (see [`CatalogueEntry::whole`]): the visible mesh of the start state
//! and its fixed parts, as width (x), height (y) and length (z) in metres. An object can be turned, so the width and length limits also apply in the other order. The height does not turn.
//! For a class whose start state hides all parts ([`CatalogueEntry::all_parts_hidden`]), it is the size of all
//! of them.
//!
//! The limits are inclusive, with a tolerance of 1 mm. An entry without a size does not match a limit. A size
//! that is not complete ([`Whole::is_complete`](super::catalogue::Whole::is_complete)) is compared as it is.
//!
//! # Order
//!
//! A match in the class name or file name comes first, then in the in-game name, then in the folder names, then in
//! the description or the tags. With several words, the worst of their ranks decides. Inside a rank, an exact name
//! comes before a part of a name. Ties go by the class name (the file name without a class), then by the model
//! path, without regard to case. With words and a regular expression, the worse of their ranks decides.
//!
//! All input is untrusted. The time of a search is linear in the length of the texts. The size of a compiled
//! regular expression has a limit.

use std::io::Error;

use regex::{Regex, RegexBuilder};

use super::catalogue::CatalogueEntry;
use crate::error::printable;

/// The tolerance of a size limit in metres.
const TOLERANCE: f32 = 0.001;
/// Most bytes of a compiled regular expression, and of the cache of its automaton.
pub(crate) const MAX_REGEX_BYTES: usize = 1 << 20;

/// What [`find`] looks for. Start with [`Query::default`] and set the fields.
///
/// A query needs words, a regular expression or a size limit.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct Query {
    /// The words; each must match. Empty words do not count.
    pub words: Vec<String>,
    /// A regular expression in the syntax of the `regex` crate. An empty text is no regular expression.
    pub regex: Option<String>,
    /// The smallest width, height and length; [`None`] is no limit.
    pub min_size: [Option<f32>; 3],
    /// The largest width, height and length; [`None`] is no limit.
    pub max_size: [Option<f32>; 3],
    /// The name of one source (`vanilla` or a mod), compared whole and without case.
    pub source: Option<String>,
    /// Also the entries that are not placeable.
    pub all: bool,
    /// The most hits; 0 is no limit.
    pub max: usize,
}

/// The result of [`find`].
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Found<'a> {
    /// The entries that match, the best first.
    pub hits: Vec<&'a CatalogueEntry>,
    /// The number of matches that [`Query::max`] cut off.
    pub left_out: usize,
    /// With a size limit: the number of entries that match everything else but have no size (the model does not
    /// read, or neither it nor a fixed part has a visible mesh). Without a size limit: 0.
    pub without_size: usize,
}

/// How well a text matches: the rank of the text, and true when the match is only a part of it. Smaller is better.
type Rank = (u8, bool);

/// The texts of one entry in their folded form (lower case, `\` separators). The buffers are used again for
/// the next entry.
#[derive(Default)]
struct Folded {
    class: String,
    model: String,
    display: String,
    description: String,
    tags: Vec<String>,
}

/// Replaces `into` with the lower-case form of `text`.
fn fold_into(into: &mut String, text: &str) {
    into.clear();
    if text.is_ascii() {
        into.push_str(text);
        into.make_ascii_lowercase();
    } else {
        into.extend(text.chars().flat_map(char::to_lowercase));
    }
}

/// Replaces `into` with the form of `text` that words are compared with: lower case, with `\` for each `/`.
fn search_fold_into(into: &mut String, text: &str) {
    fold_into(into, text);
    if into.contains('/') {
        *into = into.replace('/', "\\");
    }
}

/// The lower-case form of `text`.
fn fold(text: &str) -> String {
    let mut folded = String::new();
    fold_into(&mut folded, text);
    folded
}

/// The class name of an entry, as written; empty without a class.
fn class_name(entry: &CatalogueEntry) -> &str {
    let class = entry.class.as_deref().unwrap_or_default();
    class.rsplit('/').next().unwrap_or_default()
}

/// The folder path and the file name of a model path.
fn split_model(model: &str) -> (&str, &str) {
    model.rsplit_once(['\\', '/']).unwrap_or(("", model))
}

/// The file name without `.p3d`, without regard to case.
fn stem(file: &str) -> &str {
    file.len()
        .checked_sub(4)
        .filter(|at| {
            file.get(*at..)
                .is_some_and(|end| end.eq_ignore_ascii_case(".p3d"))
        })
        .and_then(|at| file.get(..at))
        .unwrap_or(file)
}

impl Folded {
    fn set(&mut self, entry: &CatalogueEntry) {
        search_fold_into(&mut self.class, class_name(entry));
        search_fold_into(&mut self.model, &entry.model);
        search_fold_into(&mut self.display, &entry.display_name);
        search_fold_into(&mut self.description, &entry.description);
        self.tags.resize_with(entry.tags.len(), String::new);
        for (into, tag) in self.tags.iter_mut().zip(&entry.tags) {
            search_fold_into(into, tag);
        }
    }

    /// The rank of the best text that holds `word`, which [`search_fold_into`] made.
    fn rank(&self, word: &str) -> Option<Rank> {
        let (folders, file) = split_model(&self.model);
        if self.class.contains(word) || file.contains(word) {
            let exact = self.class == word || file == word || stem(file) == word;
            return Some((0, !exact));
        }
        if self.display.contains(word) {
            return Some((1, self.display != word));
        }
        if word.contains('\\') {
            // separators at the start of the word also match the start of the path
            let start = word.trim_start_matches('\\');
            if self.model.contains(word) || (!start.is_empty() && self.model.starts_with(start)) {
                return Some((2, self.model != word && self.model != start));
            }
        } else if folders.contains(word) {
            return Some((2, folders.split('\\').all(|folder| folder != word)));
        }
        let mut texts = std::iter::once(&self.description).chain(&self.tags);
        if texts.clone().any(|text| text == word) {
            return Some((3, false));
        }
        texts.any(|text| text.contains(word)).then_some((3, true))
    }
}

/// The rank of the best text of `entry` that `regex` matches.
fn regex_rank(regex: &Regex, entry: &CatalogueEntry) -> Option<Rank> {
    let (folders, file) = split_model(&entry.model);
    let names = [class_name(entry), file, stem(file)];
    best(regex, 0, names.into_iter())
        .or_else(|| best(regex, 1, std::iter::once(entry.display_name.as_str())))
        .or_else(|| {
            let paths = [
                entry.model.replace('/', "\\"),
                entry.model.replace('\\', "/"),
            ];
            let folders = folders.split(['\\', '/']);
            best(regex, 2, folders.chain(paths.iter().map(String::as_str)))
        })
        .or_else(|| {
            let tags = entry.tags.iter().map(String::as_str);
            best(
                regex,
                3,
                std::iter::once(entry.description.as_str()).chain(tags),
            )
        })
}

/// The rank `rank` if `regex` matches one of the texts that are not empty.
fn best<'a>(regex: &Regex, rank: u8, texts: impl Iterator<Item = &'a str>) -> Option<Rank> {
    let mut found = None;
    for text in texts.filter(|text| !text.is_empty()) {
        if let Some(hit) = regex.find(text) {
            if hit.start() == 0 && hit.end() == text.len() {
                return Some((rank, false));
            }
            found = Some((rank, true));
        }
    }
    found
}

/// True if `size` is inside the limits of `query`, as it is or turned by a quarter.
fn fits(size: [f32; 3], query: &Query) -> bool {
    let inside = |value: f32, min: Option<f32>, max: Option<f32>| {
        min.is_none_or(|min| value >= min - TOLERANCE)
            && max.is_none_or(|max| value <= max + TOLERANCE)
    };
    let [min_w, min_h, min_l] = query.min_size;
    let [max_w, max_h, max_l] = query.max_size;
    let [width, height, length] = size;
    let ground = |w: f32, l: f32| inside(w, min_w, max_w) && inside(l, min_l, max_l);
    inside(height, min_h, max_h) && (ground(width, length) || ground(length, width))
}

/// The size of the whole object of `entry`, if it has one.
fn size_of(entry: &CatalogueEntry) -> Option<[f32; 3]> {
    let size = entry.whole.measurement.visual?.size();
    size.iter().all(|value| value.is_finite()).then_some(size)
}

/// Checks the size limits of `query`; true if it has one.
fn limits(query: &Query) -> Result<bool, Error> {
    let mut limited = false;
    for (min, max) in query.min_size.iter().zip(&query.max_size) {
        for value in [min, max].into_iter().flatten() {
            if !(value.is_finite() && *value >= 0.0) {
                return Err(error!(
                    "the size limit {value} is not a number of 0 or more"
                ));
            }
            limited = true;
        }
        if let (Some(min), Some(max)) = (min, max)
            && min > max
        {
            return Err(error!(
                "the smallest size {min} is above the largest size {max}"
            ));
        }
    }
    Ok(limited)
}

/// The entries of `entries` that match `query`, the best first. See the module documentation.
///
/// # Errors
///
/// Returns an error when the query has no word, no regular expression and no size limit, when the regular
/// expression is bad or too large, when a size limit is negative or not finite, and when a smallest size is above
/// the largest size.
pub fn find<'a>(entries: &'a [CatalogueEntry], query: &Query) -> Result<Found<'a>, Error> {
    let limited = limits(query)?;
    let words: Vec<String> = query
        .words
        .iter()
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut folded = String::new();
            search_fold_into(&mut folded, word);
            folded
        })
        .collect();
    let regex = query
        .regex
        .as_deref()
        .filter(|pattern| !pattern.is_empty())
        .map(|pattern| {
            RegexBuilder::new(pattern)
                .case_insensitive(true)
                .size_limit(MAX_REGEX_BYTES)
                .dfa_size_limit(MAX_REGEX_BYTES)
                .build()
                .map_err(|why| error!("bad regular expression: {}", printable_lines(&why)))
        })
        .transpose()?;
    if words.is_empty() && regex.is_none() && !limited {
        return Err(error!(
            "nothing to search for: give words, a regular expression or a size limit"
        ));
    }
    let source = query.source.as_deref().map(fold);
    let mut folded = Folded::default();
    let mut hits: Vec<(Rank, &CatalogueEntry)> = Vec::new();
    let mut without_size = 0_usize;
    for entry in entries {
        if !(query.all || entry.placeable)
            || source
                .as_ref()
                .is_some_and(|source| fold(&entry.source) != *source)
        {
            continue;
        }
        let size = if limited { size_of(entry) } else { None };
        if size.is_some_and(|size| !fits(size, query)) {
            continue;
        }
        let mut rank = (0, false);
        if !words.is_empty() {
            folded.set(entry);
            let worst = words
                .iter()
                .try_fold(rank, |worst, word| Some(worst.max(folded.rank(word)?)));
            let Some(worst) = worst else { continue };
            rank = worst;
        }
        if let Some(regex) = &regex {
            let Some(found) = regex_rank(regex, entry) else {
                continue;
            };
            rank = rank.max(found);
        }
        if limited && size.is_none() {
            without_size = without_size.saturating_add(1);
        } else {
            hits.push((rank, entry));
        }
    }
    hits.sort_by_cached_key(|(rank, entry)| {
        let name = match class_name(entry) {
            "" => split_model(&entry.model).1,
            name => name,
        };
        let class = entry.class.as_deref().map(fold);
        (*rank, fold(name), fold(&entry.model), class)
    });
    let kept = match query.max {
        0 => hits.len(),
        max => max.min(hits.len()),
    };
    let left_out = hits.len().saturating_sub(kept);
    hits.truncate(kept);
    Ok(Found {
        hits: hits.into_iter().map(|(_, entry)| entry).collect(),
        left_out,
        without_size,
    })
}

/// The message of the regex error, safe to print; its lines stay lines.
fn printable_lines(why: &regex::Error) -> String {
    why.to_string()
        .split('\n')
        .map(printable)
        .collect::<Vec<_>>()
        .join("\n")
}

/// The size limit of a text `WxHxL` in metres, for example `3x2x5`. An empty part is no limit, so `x2x` limits
/// only the height.
///
/// # Errors
///
/// Returns an error when the text does not have three parts, has no number, or has a part that is not a finite
/// number of 0 or more.
pub fn parse_size(text: &str) -> Result<[Option<f32>; 3], Error> {
    let bad = || {
        error!(
            "bad size \"{}\": give W x H x L in metres with at least one number, for example \"3x2x5\" or \"x2x\"",
            printable(text)
        )
    };
    let mut parts = text.split(['x', 'X']).map(|part| {
        let part = part.trim();
        if part.is_empty() {
            return Ok(None);
        }
        part.parse::<f32>()
            .ok()
            .filter(|value| value.is_finite() && *value >= 0.0)
            .map(Some)
            .ok_or_else(bad)
    });
    let mut size = [None; 3];
    for into in &mut size {
        *into = parts.next().ok_or_else(bad)??;
    }
    if parts.next().is_some() || size.iter().all(Option::is_none) {
        return Err(bad());
    }
    Ok(size)
}
