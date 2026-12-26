//! Category, style and storeys of a building model, by rules over its path and shape.

use super::filter::{normalized, words};
use super::shape::{BuildingShape, area};

/// A house this large is a block of flats.
const APARTMENT_AREA_M2: f64 = 250.0;
/// A house this high is a block of flats.
const APARTMENT_STOREYS: u8 = 4;
/// The roof and the plinth, and the height of a storey.
const ROOF_M: f64 = 1.5;
const STOREY_M: f64 = 2.9;

/// What a building is used as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "index", serde(rename_all = "snake_case"))]
#[non_exhaustive]
pub enum Category {
    /// A house for a family.
    House,
    /// A house made to stand wall to wall.
    RowHouse,
    /// A block of flats.
    Apartment,
    /// A shop, a pub or a market stand.
    Shop,
    /// Offices, also a town hall.
    Office,
    /// A hotel.
    Hotel,
    /// A church.
    Church,
    /// A chapel.
    Chapel,
    /// A school.
    School,
    /// A hospital or a doctor's house.
    Hospital,
    /// A fire station.
    FireStation,
    /// A police station.
    Police,
    /// A barn.
    Barn,
    /// A stable or cowshed.
    Stable,
    /// A greenhouse.
    Greenhouse,
    /// A workshop.
    Workshop,
    /// A warehouse.
    Warehouse,
    /// An industrial building.
    Industrial,
    /// A garage.
    Garage,
    /// A shed.
    Shed,
    /// A hut.
    Hut,
    /// A railway station.
    Station,
    /// Anything else.
    Special,
}

impl Category {
    /// All categories, in their order.
    pub const ALL: &'static [Category] = &[
        Category::House,
        Category::RowHouse,
        Category::Apartment,
        Category::Shop,
        Category::Office,
        Category::Hotel,
        Category::Church,
        Category::Chapel,
        Category::School,
        Category::Hospital,
        Category::FireStation,
        Category::Police,
        Category::Barn,
        Category::Stable,
        Category::Greenhouse,
        Category::Workshop,
        Category::Warehouse,
        Category::Industrial,
        Category::Garage,
        Category::Shed,
        Category::Hut,
        Category::Station,
        Category::Special,
    ];

    /// The name in files and on command lines, as `row_house`. The serialized form (feature `index`) is the same.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Category::House => "house",
            Category::RowHouse => "row_house",
            Category::Apartment => "apartment",
            Category::Shop => "shop",
            Category::Office => "office",
            Category::Hotel => "hotel",
            Category::Church => "church",
            Category::Chapel => "chapel",
            Category::School => "school",
            Category::Hospital => "hospital",
            Category::FireStation => "fire_station",
            Category::Police => "police",
            Category::Barn => "barn",
            Category::Stable => "stable",
            Category::Greenhouse => "greenhouse",
            Category::Workshop => "workshop",
            Category::Warehouse => "warehouse",
            Category::Industrial => "industrial",
            Category::Garage => "garage",
            Category::Shed => "shed",
            Category::Hut => "hut",
            Category::Station => "station",
            Category::Special => "special",
        }
    }

    /// Whether the height of such a building says nothing about its storeys: it is one high room, or has a tower.
    fn is_hall(self) -> bool {
        matches!(
            self,
            Category::Church
                | Category::Chapel
                | Category::Barn
                | Category::Stable
                | Category::Greenhouse
                | Category::Workshop
                | Category::Warehouse
                | Category::Industrial
                | Category::Garage
                | Category::Shed
                | Category::Hut
        )
    }
}

/// Where a building looks at home.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "index", serde(rename_all = "snake_case"))]
#[non_exhaustive]
pub enum Style {
    /// In a town or city.
    City,
    /// In a village.
    Village,
    /// On a farm or in the open country.
    Rural,
    /// Anywhere.
    Any,
}

impl Style {
    /// The name in files and on command lines, as `city`. The serialized form (feature `index`) is the same.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Style::City => "city",
            Style::Village => "village",
            Style::Rural => "rural",
            Style::Any => "any",
        }
    }
}

/// What [`kind`] says about a building model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Kind {
    /// What it is used as.
    pub category: Category,
    /// Where it looks at home.
    pub style: Style,
    /// Number of storeys, at least 1.
    pub storeys: u8,
}

impl Kind {
    /// A kind of this category, style and number of storeys (0 counts as 1).
    #[must_use]
    pub fn new(category: Category, style: Style, storeys: u8) -> Self {
        Self {
            category,
            style,
            storeys: storeys.max(1),
        }
    }
}

/// What [`kind`] knows about a model besides its path and shape. All values are optional.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "index", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct KindOptions {
    /// The property `map` of the Geometry LOD of the model. For a binarized model,
    /// [`Odol::geometry_properties`](crate::odol::Odol::geometry_properties) gives it. For an MLOD model, it is in a
    /// `#Property#` tag of the Geometry LOD, which [`Tagg::property`](crate::p3d::Tagg::property) reads.
    pub map: Option<String>,
    /// The loot usages of the class of the model (as `Town`). A model does not contain them.
    pub usage: Vec<String>,
    /// A number of storeys that you know (0 counts as 1); [`None`] gets it by rule.
    pub storeys: Option<u8>,
}

impl KindOptions {
    /// The same options with this property `map`.
    #[must_use]
    pub fn with_map(mut self, map: String) -> Self {
        self.map = Some(map);
        self
    }

    /// The same options with these loot usages.
    #[must_use]
    pub fn with_usage(mut self, usage: Vec<String>) -> Self {
        self.usage = usage;
        self
    }

    /// The same options with this number of storeys.
    #[must_use]
    pub fn with_storeys(mut self, storeys: u8) -> Self {
        self.storeys = Some(storeys);
        self
    }
}

/// Category, style and storeys of the building model at `path` (any case, `/` or `\`) with this `shape`.
///
/// - Category, by the first of these rules that fits:
///   1. The value `church`, `chapel` or `hospital` of `map`. The value `busstop` gives [`Category::Special`].
///   2. A model with the word `military` or `dams` in the name of a folder (`military`, `military_base`) and a part of
///      a plant are [`Category::Special`].
///   3. A `houseblock` is a [`Category::RowHouse`], and one for a corner is [`Category::Special`].
///   4. The words of the file name, then those of the folders.
///   5. A house of `residential\houses` over 250 m2, or with 4 storeys or more, is an [`Category::Apartment`]. Another
///      one is a [`Category::House`].
///   6. Else it is [`Category::Special`].
/// - Style: the words of the path (`city`, `town`, `village`, `farm`, ...), else the loot usages.
/// - Storeys: the number in the name of a house (`house_2w03`), else from the height. A building that is one high
///   room (a church, a barn, a shed, ...) has 1.
#[must_use]
pub fn kind(path: &str, shape: &BuildingShape, options: &KindOptions) -> Kind {
    kind_with(path, shape, options, None, None)
}

/// [`kind`] with a category and a style that a person knows. The storeys of a hall follow the category that is
/// given.
pub(super) fn kind_with(
    path: &str,
    shape: &BuildingShape,
    options: &KindOptions,
    known_category: Option<Category>,
    known_style: Option<Style>,
) -> Kind {
    let path = normalized(path);
    let file = path.rsplit('\\').next().unwrap_or(&path);
    let stem = file.strip_suffix(".p3d").unwrap_or(file);
    let known = options.storeys.map(|storeys| storeys.max(1));
    let by_rule = storeys_of(stem, shape.height);
    let category = known_category.unwrap_or_else(|| {
        category(
            &path,
            options.map.as_deref(),
            area(&shape.outline),
            known.unwrap_or(by_rule),
        )
    });
    Kind {
        category,
        style: known_style.unwrap_or_else(|| style(&path, &options.usage)),
        storeys: known.unwrap_or(if category.is_hall() { 1 } else { by_rule }),
    }
}

/// What the words of a name or folder say, the first that fits.
const BY_WORD: [(&str, Category); 24] = [
    ("church", Category::Church),
    ("chapel", Category::Chapel),
    ("barn", Category::Barn),
    ("cowshed", Category::Stable),
    ("stable", Category::Stable),
    ("greenhouse", Category::Greenhouse),
    ("garage", Category::Garage),
    ("shed", Category::Shed),
    ("hut", Category::Hut),
    ("school", Category::School),
    ("hospital", Category::Hospital),
    ("health", Category::Hospital),
    ("healthcare", Category::Hospital),
    ("police", Category::Police),
    ("policestation", Category::Police),
    ("firestation", Category::FireStation),
    ("hotel", Category::Hotel),
    ("shop", Category::Shop),
    ("store", Category::Shop),
    ("market", Category::Shop),
    ("pub", Category::Shop),
    ("office", Category::Office),
    ("warehouse", Category::Warehouse),
    ("workshop", Category::Workshop),
];

/// Parts of a plant and masts, by the start of a word of the name: they stand in the folders of buildings.
const PLANT_PARTS: [&str; 8] = [
    "convey",
    "crane",
    "heap",
    "hopper",
    "silo",
    "smokestack",
    "tower",
    "watertower",
];

/// Whether the model is no building that a building of the map could become: military, or a part of a plant.
fn is_apart(folder: &str, file: &str) -> bool {
    words(folder).any(|word| matches!(word, "military" | "dams"))
        || words(file).any(|word| PLANT_PARTS.iter().any(|part| word.starts_with(part)))
}

/// Whether `word` is `key` or its plural. The game numbers its cowsheds with letters (`farm_cowsheda`).
fn is(word: &str, key: &str) -> bool {
    if key == "cowshed" {
        return word.starts_with(key);
    }
    word.strip_prefix(key)
        .is_some_and(|rest| matches!(rest, "" | "s" | "es"))
}

fn by_words(text: &str) -> Option<Category> {
    let has = |key: &str| words(text).any(|word| is(word, key));
    BY_WORD
        .iter()
        .find(|(key, _)| has(key))
        .map(|(_, category)| *category)
        .or_else(|| has("industrial").then_some(Category::Industrial))
        .or_else(|| (has("rail") && has("station")).then_some(Category::Station))
}

/// The category of the model at `path` (lower case, `\`). `map` is its property of that name, `area` that of its
/// outline.
///
/// The property is a kind of map symbol: `house` stands on barracks, pipes and castle walls alike and says nothing,
/// so only the unambiguous values count.
fn category(path: &str, map: Option<&str>, area: f64, storeys: u8) -> Category {
    match map
        .map(|value| value.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("church") => return Category::Church,
        Some("chapel") => return Category::Chapel,
        Some("hospital") => return Category::Hospital,
        Some("busstop") => return Category::Special,
        _ => {}
    }
    let (folder, file) = path.rsplit_once('\\').unwrap_or(("", path));
    if is_apart(folder, file) {
        return Category::Special;
    }
    if words(file).any(|word| word == "houseblock") {
        // blank gables on both sides; one for a corner has them on two sides that meet
        return if words(file).any(|word| word == "corner") {
            Category::Special
        } else {
            Category::RowHouse
        };
    }
    if let Some(found) = by_words(file).or_else(|| by_words(folder)) {
        return found;
    }
    let parts: Vec<&str> = folder.split('\\').collect();
    if parts
        .windows(2)
        .any(|pair| pair == ["residential", "houses"])
    {
        return if area > APARTMENT_AREA_M2 || storeys >= APARTMENT_STOREYS {
            Category::Apartment
        } else {
            Category::House
        };
    }
    Category::Special
}

/// Where a model looks at home: by its path, else by its loot usages.
fn style(path: &str, usage: &[String]) -> Style {
    let has = |key: &str| words(path).any(|word| is(word, key));
    if has("city") || has("town") || has("houseblock") {
        return Style::City;
    }
    if has("village") {
        return Style::Village;
    }
    if has("farm") {
        return Style::Rural;
    }
    let used = |name: &str| usage.iter().any(|u| u.eq_ignore_ascii_case(name));
    match (used("Town"), used("Village"), used("Farm")) {
        (true, false, _) => Style::City,
        (false, true, _) => Style::Village,
        (false, false, true) => Style::Rural,
        _ => Style::Any,
    }
}

/// The storeys that the name of a house tells. The number of `house_<N><letter>` counts the storeys (`house_2w03`
/// has 2); that of `houseblock_<N>f` counts the floors above the ground floor (`houseblock_3f1` has 4). N is 1 to 9.
fn storeys_in_name(stem: &str) -> Option<u8> {
    let (rest, block) = match stem.strip_prefix("house_") {
        Some(rest) => (rest, false),
        None => (stem.strip_prefix("houseblock_")?, true),
    };
    let mut chars = rest.chars();
    let digit = chars.next()?.to_digit(10).filter(|digit| *digit > 0)?;
    let letter = chars.next()?;
    let fits = if block {
        letter == 'f'
    } else {
        letter.is_ascii_alphabetic()
    };
    fits.then_some(())?;
    u8::try_from(digit + u32::from(block)).ok()
}

/// The number of storeys of the model with this file name: that in the name of a house, else
/// `round((height - 1.5) / 2.9)`, at least 1.
fn storeys_of(stem: &str, height: f64) -> u8 {
    if let Some(storeys) = storeys_in_name(stem) {
        return storeys;
    }
    let storeys = (height - ROOF_M) / STOREY_M;
    (2..=u8::MAX)
        .take_while(|n| f64::from(*n) - 0.5 <= storeys)
        .last()
        .unwrap_or(1)
}
