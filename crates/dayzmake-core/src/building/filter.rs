//! Which models are buildings, by their path alone.

use crate::measure::fold_path;

/// The default root: the folders of the buildings of the base game and of the maps (`structures`, `structures_bliss`,
/// `structures_sakhal`, ...).
const ROOT: &str = r"dz\structures";

/// Folders that hold no buildings.
const FOLDERS: [&str; 14] = [
    "walls",
    "roads",
    "rail",
    "ruins",
    "signs",
    "wrecks",
    "underground",
    "furniture",
    "proxy",
    "lamp",
    "lamps",
    "bridge",
    "bridges",
    "data",
];

/// Parts of a path that mark something that is no building, wherever they stand.
const PARTS: [&str; 18] = [
    "platform",
    "_wall",
    "fence",
    "pole",
    "lamp",
    "bridge",
    "pier",
    "pavement",
    "sidewalk",
    "scaffold",
    "pipe",
    "tank_",
    "roadblock",
    "barrier",
    "sandbag",
    "camonet",
    "hesco",
    "container",
];

/// Marks that count only as a whole word: "hospital" holds "pit", and a store "withstairs" is a building.
const WORDS: [&str; 3] = ["pit", "stair", "stairs"];

/// The words of a path: what stands between `\`, `_` and `.`, without the digits at the end.
pub(super) fn words(path: &str) -> impl Iterator<Item = &str> {
    path.split(['\\', '_', '.'])
        .map(|word| word.trim_end_matches(|c: char| c.is_ascii_digit()))
        .filter(|word| !word.is_empty())
}

/// `path` in lower case, with `\` and without a separator at the start.
pub(super) fn normalized(path: &str) -> String {
    fold_path(path).trim_start_matches('\\').to_string()
}

/// The folders of a normalized path, each with its `\`, and the file name.
fn split(path: &str) -> (&str, &str) {
    let at = path.rfind('\\').map_or(0, |at| at + 1);
    path.split_at_checked(at).unwrap_or(("", path))
}

/// Whether nothing in `text`, a normalized path or file name, says that it is no building. `file` is the file name.
fn says_building(text: &str, file: &str) -> bool {
    let Some(stem) = file.strip_suffix(".p3d") else {
        return false;
    };
    // the first word of a name is what it is: a "dam_concrete" is no damaged variant
    let variant = words(stem)
        .skip(1)
        .any(|word| word == "dam" || word == "snow");
    !variant
        && !PARTS.iter().any(|part| text.contains(part))
        && !words(text).any(|word| WORDS.contains(&word))
}

/// Which models are taken for buildings, by their path alone. A path can have any case, `/` or `\`, and a separator
/// at the start. The same is true for a root. Only `.p3d` files are models.
///
/// A model is left out when its path has a part that no building has (walls, fences, pipes, bridges, containers,
/// ...), or when it is the damaged (`_dam`) or snow (`_snow`) variant of a model. [`BuildingFilter::accepts`] is for
/// the models of the game, [`BuildingFilter::accepts_name`] for the models of mods. The filter does not look at the
/// model: use [`building_shape`](super::building_shape) for that.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct BuildingFilter {
    /// A model of the game is a building only when its folders start with one of these. A root is a prefix of the
    /// text, so `dz\structures` also has `dz\structures_sakhal`; end it with `\` for that folder only.
    pub roots: Vec<String>,
}

impl Default for BuildingFilter {
    /// The root `dz\structures`: the buildings of the base game and of all its maps.
    fn default() -> Self {
        Self {
            roots: vec![ROOT.to_string()],
        }
    }
}

impl BuildingFilter {
    /// The filter with `roots` in place of its roots. No root accepts no model.
    #[must_use]
    pub fn with_roots(mut self, roots: Vec<String>) -> Self {
        self.roots = roots;
        self
    }

    /// Whether the model of the game with this path is taken for a building: its folders start with a root, no folder
    /// is one without buildings (`walls`, `data`, ...), and neither the path nor the name says something else.
    #[must_use]
    pub fn accepts(&self, path: &str) -> bool {
        let path = normalized(path);
        let (folders, file) = split(&path);
        self.roots
            .iter()
            .any(|root| folders.starts_with(&normalized(root)))
            && !folders.split('\\').any(|folder| FOLDERS.contains(&folder))
            && says_building(&path, file)
    }

    /// Whether the model of a mod with this path can be a building. Only the file name counts, because a mod can have
    /// its models in any folder. A word of the name between `_` that names a folder without buildings (`walls`,
    /// `ruins`, `data`, ...), or `wall`, also leaves the model out. A name with the word `station` can have the word
    /// `rail`.
    #[must_use]
    pub fn accepts_name(path: &str) -> bool {
        let path = normalized(path);
        let (_, file) = split(&path);
        // a station can be at a rail
        let station = words(file).any(|word| word == "station");
        says_building(file, file)
            && !words(file).any(|word| {
                word == "wall" || FOLDERS.contains(&word) && !(station && word == "rail")
            })
    }
}
