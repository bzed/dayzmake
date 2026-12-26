//! The HTML of the list pages and of the page of each model.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Display, Write as _};
use std::io::Error;

use sha1::{Digest, Sha1};

use dayzmake_core::building::{
    Building, BuildingShape, Category, CorrectionState, Entrance, EntranceKind, Field, InnerDoor,
};
use dayzmake_core::measure::{Anchor, Bounds, Ground, ModelFormat, Placement};
use dayzmake_core::plan::{Plan, PlanOptions};
use dayzmake_core::sheet::{ModelRecord, Shot};

use super::{GeneratedFile, PageOptions, picture_path};

const HTML: &str = "text/html; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";
const SCRIPT: &str = "text/javascript; charset=utf-8";
const SVG: &str = "image/svg+xml";

/// Most items of one list on the page of a model.
const MOST_ITEMS: usize = 2000;
/// Most characters of the file name in the name of a page.
const SLUG_STEM: usize = 64;
/// The pixels of 1 m in a plan at the normal scale, as [`Plan::to_svg`] sets them.
const PIXELS_PER_M: f64 = 12.0;

/// The pictures of the page of a model: the name of the shot and the caption.
const SIDES: [(&str, &str); 6] = [
    ("front", "Front, seen from -z"),
    ("right", "Right, seen from -x"),
    ("back", "Back, seen from +z"),
    ("left", "Left, seen from +x"),
    ("angled", "Angled from the front"),
    ("angled_back", "Angled from the back"),
];
/// The pictures of a model on a list page.
const ON_LIST: [&str; 2] = ["angled", "angled_back"];

/// Makes the files of the site: [`Pages::add`] for each model, then [`Pages::finish`].
#[derive(Debug)]
pub struct Pages {
    options: PageOptions,
    css: String,
    script: String,
    plans: BTreeSet<String>,
    cards: Vec<Card>,
}

/// The group of a model, in the order of the side list.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Category(Category),
    /// The folder of the model in lower case.
    Folder(String),
    Excluded,
}

impl Group {
    fn title(&self) -> String {
        match self {
            Group::Category(category) => capital(&category.key().replace('_', " ")),
            Group::Folder(folder) if folder.is_empty() => "No folder".to_string(),
            Group::Folder(folder) => folder.clone(),
            Group::Excluded => "Excluded".to_string(),
        }
    }

    /// The name of the file of the group.
    fn id(&self) -> String {
        match self {
            Group::Category(category) => category.key().to_string(),
            Group::Folder(folder) => format!("dir_{}", slug(folder)),
            Group::Excluded => "excluded".to_string(),
        }
    }

    fn file(&self, page: usize) -> String {
        match page {
            0 | 1 => format!("g/{}.html", self.id()),
            _ => format!("g/{}-{page}.html", self.id()),
        }
    }
}

/// A plan as the pages show it.
#[derive(Debug, Clone)]
struct Drawing {
    path: String,
    /// West, north, width and depth in metres.
    bounds: [f64; 4],
}

impl Drawing {
    fn size(&self) -> (f64, f64) {
        let [_, _, width, depth] = self.bounds;
        (
            (width * PIXELS_PER_M).round(),
            (depth * PIXELS_PER_M).round(),
        )
    }

    /// The plan with its own size, and `over` on top of it.
    fn stack(&self, root: &str, alt: &str, over: &str) -> String {
        let [west, north, width, depth] = self.bounds;
        let (w, h) = self.size();
        format!(
            "<div class=\"plan-stack\" data-bounds=\"{west:.2} {north:.2} {width:.2} {depth:.2}\">\
             <img src=\"{root}{}\" width=\"{w:.0}\" height=\"{h:.0}\" alt=\"{}\" loading=\"lazy\" \
             decoding=\"async\">{over}</div>",
            self.path,
            text(alt),
        )
    }
}

/// What the lists need of a model.
#[derive(Debug)]
struct Card {
    group: Group,
    /// The order in the group.
    area: f64,
    model: String,
    slug: String,
    classes: String,
    /// `i` can be entered, `o` cannot, `c` corrected, `u` outdated correction.
    flags: String,
    plan: Option<Drawing>,
    pictures: Vec<(&'static str, Option<String>)>,
    /// The lines under the name, as HTML.
    facts: String,
    /// The list of the doors, as HTML.
    door_list: String,
    /// "1 door, 2 openings", for the alt text of the plan.
    ways: String,
}

impl Pages {
    /// Pages with these options and no model.
    #[must_use]
    pub fn new(options: PageOptions) -> Self {
        Self {
            options,
            css: asset(include_str!("page.css"), "css"),
            script: asset(include_str!("page.js"), "js"),
            plans: BTreeSet::new(),
            cards: Vec::new(),
        }
    }

    /// Adds a model. It gives the page of the model and its plan. A plan that an earlier model has is not given
    /// again. The plan is not kept.
    ///
    /// # Errors
    ///
    /// None at this time.
    pub fn add(&mut self, record: &ModelRecord) -> Result<Vec<GeneratedFile>, Error> {
        let mut files = Vec::new();
        let drawing = record.plan.as_ref().map(|plan| {
            let svg = plan.to_svg();
            let path = format!("plan/{}.svg", sha1_hex(svg.as_bytes()));
            if self.plans.insert(path.clone()) {
                files.push(GeneratedFile::new(path.clone(), svg.into_bytes(), SVG));
            }
            drawing_of(path, plan)
        });
        let card = card(record, drawing);
        files.push(self.model_page(record, &card));
        self.cards.push(card);
        Ok(files)
    }

    /// The list pages, the style, the script and the search index.
    ///
    /// # Errors
    ///
    /// The search index cannot be written as JSON.
    pub fn finish(mut self) -> Result<Vec<GeneratedFile>, Error> {
        self.cards.sort_by(|a, b| {
            a.group
                .cmp(&b.group)
                .then_with(|| a.area.total_cmp(&b.area))
                .then_with(|| a.model.cmp(&b.model))
        });
        let index = search_index(&self.cards)?;
        let search = asset(&index, "js");
        let mut files = vec![
            GeneratedFile::new(self.css.clone(), include_str!("page.css").into(), CSS),
            GeneratedFile::new(self.script.clone(), include_str!("page.js").into(), SCRIPT),
            GeneratedFile::new(search.clone(), index.into_bytes(), SCRIPT),
        ];
        let groups: Vec<&[Card]> = self.cards.chunk_by(|a, b| a.group == b.group).collect();
        let per_page = self.options.per_page.max(1);
        for (at, cards) in groups.iter().enumerate() {
            let Some(group) = cards.first().map(|card| &card.group) else {
                continue;
            };
            let pages: Vec<&[Card]> = cards.chunks(per_page).collect();
            for (number, shown) in (1..).zip(&pages) {
                let list = |root| {
                    self.list_page(&groups, cards, shown, (number, pages.len()), root, &search)
                };
                files.push(GeneratedFile::new(group.file(number), list("../"), HTML));
                if at == 0 && number == 1 {
                    files.push(GeneratedFile::new("index.html", list(""), HTML));
                }
            }
        }
        if groups.is_empty() {
            let body = "<main id=\"content\"><h1>No models</h1><p>There is no model in this sheet.</p></main>";
            let page = self.fill("", "No models", body, "", "0 models", "normal", "");
            files.push(GeneratedFile::new("index.html", page, HTML));
        }
        Ok(files)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the places of the template, private"
    )]
    fn fill(
        &self,
        root: &str,
        title: &str,
        body: &str,
        search: &str,
        count: &str,
        scale: &str,
        filters: &str,
    ) -> Vec<u8> {
        let mods = if self.options.mods.is_empty() {
            String::new()
        } else {
            format!(", mods {}", text(&self.options.mods.join(", ")))
        };
        let search = if search.is_empty() {
            String::new()
        } else {
            format!("<script src=\"{root}{search}\" defer></script>\n")
        };
        let title = format!("{title} \u{2013} {}", self.options.title);
        let (title, site, game) = (
            text(&title).to_string(),
            text(&self.options.title).to_string(),
            text(&self.options.game).to_string(),
        );
        substitute(
            include_str!("page.html"),
            &[
                ("scale", scale),
                ("title", &title),
                ("root", root),
                ("css", &self.css),
                ("js", &self.script),
                ("search", &search),
                ("site", &site),
                ("filters", filters),
                ("count", count),
                ("body", body),
                ("game", &game),
                ("mods", &mods),
            ],
        )
        .into_bytes()
    }

    fn list_page(
        &self,
        groups: &[&[Card]],
        cards: &[Card],
        shown: &[Card],
        (number, of): (usize, usize),
        root: &str,
        search: &str,
    ) -> Vec<u8> {
        let Some(group) = cards.first().map(|card| &card.group) else {
            return Vec::new();
        };
        let mut body = String::from("<div class=\"columns\">\n");
        side_list(&mut body, groups, group, root);
        let title = group.title();
        push(
            &mut body,
            format_args!(
                "<main id=\"content\">\n<section id=\"hits\" aria-labelledby=\"hits-head\" hidden>\
             <h1 id=\"hits-head\">Models found</h1><p><output id=\"found\"></output> <span id=\"more\"></span></p>\
             <ul id=\"list\"></ul></section>\n<div id=\"group\">\n<h1>{}</h1>\n",
                text(&title)
            ),
        );
        let inside = cards.iter().filter(|card| card.flags.contains('i')).count();
        let about = match group {
            Group::Excluded => {
                "A correction leaves these models out. Each one has its page.".to_string()
            }
            Group::Folder(_) => format!(
                "{}, sorted by size. {inside} can be entered.",
                models(cards.len())
            ),
            Group::Category(_) => format!(
                "{}, the smallest first. {inside} can be entered.",
                models(cards.len())
            ),
        };
        push(&mut body, format_args!("<p class=\"about\">{about}</p>\n"));
        body.push_str(EXPLAIN);
        legend(&mut body);
        pager(&mut body, group, number, of, root);
        body.push_str("<ul class=\"cards\">\n");
        for card in shown {
            list_card(&mut body, card, root);
        }
        body.push_str("</ul>\n");
        pager(&mut body, group, number, of, root);
        body.push_str("</div>\n</main>\n</div>");
        let total = self.cards.len();
        self.fill(
            root,
            &title,
            &body,
            search,
            &models(total),
            "normal",
            FILTERS,
        )
    }

    fn model_page(&self, record: &ModelRecord, card: &Card) -> GeneratedFile {
        let root = "../";
        let name = file_stem(&record.model);
        let mut body = String::from("<main id=\"content\">\n");
        push(
            &mut body,
            format_args!(
                "<p><a href=\"{root}{}\">All of {}</a></p>\n<h1>{}</h1>\n<p><code class=\"path\">{}</code></p>\n",
                card.group.file(1),
                text(&card.group.title()),
                text(name),
                text(&record.model),
            ),
        );
        push(&mut body, format_args!("{}", card.facts));
        problems(&mut body, record);
        plan_part(&mut body, record, card, name);
        body.push_str("<h2>Pictures</h2>\n<div class=\"pictures\">\n");
        for (shot, caption) in SIDES {
            let path = card
                .pictures
                .iter()
                .find(|(name, _)| *name == shot)
                .and_then(|(_, path)| path.as_deref());
            push(
                &mut body,
                format_args!(
                    "<figure>{}<figcaption>{caption}</figcaption></figure>\n",
                    picture(path, root, &format!("{name}: {caption}"), record)
                ),
            );
        }
        body.push_str("</div>\n");
        if let Some(building) = &record.building {
            doors(&mut body, building);
        }
        measurements(&mut body, record);
        if let Some(building) = &record.building {
            building_facts(&mut body, building);
        }
        lists(&mut body, record);
        body.push_str("</main>");
        let count = text(&card.group.title()).to_string();
        let page = self.fill(root, name, &body, "", &count, "large", "");
        GeneratedFile::new(format!("m/{}.html", card.slug), page, HTML)
    }
}

const FILTERS: &str = "<label>Find <input id=\"find\" type=\"search\" placeholder=\"part of the path or class\" \
autocomplete=\"off\"></label>\n<label>Show <select id=\"show\">\n<option value=\"\">all</option>\n\
<option value=\"in\">can be entered</option>\n<option value=\"out\">cannot be entered</option>\n\
<option value=\"corrected\">corrected</option>\n<option value=\"outdated\">outdated correction</option>\n\
</select></label>\n";

const EXPLAIN: &str = "<p class=\"about\">Each plan shows the model from above, x to the right and z up, all in one \
scale. Dark lines are the walls cut 1.2&#160;m over the zero, light lines all edges of the collision mesh, the \
dashed frame is the smallest rectangle around the body, the cross is the zero. The number at an arrow is the height \
of the sill in metres. The values are computed from the model. A value of a shipped correction is marked \
<em>corrected</em>.</p>\n";

/// The forms of the marks of a plan.
fn legend(out: &mut String) {
    let item = |class: &str, drawing: &str, words: &str| {
        format!(
            "<li><svg viewBox=\"0 0 120 50\" aria-hidden=\"true\" focusable=\"false\"><g class=\"{class}\">\
             {drawing}</g></svg>{words}</li>"
        )
    };
    let arrow = "<path class=\"bar\" d=\"M14 5V45\"/><path class=\"line\" d=\"M14 25H70\"/>\
                 <path class=\"head line\" d=\"M112 25L70 8V42Z\"/>";
    push(
        out,
        format_args!(
            "<ul class=\"legend\">{}{}{}</ul>\n",
            item("door", arrow, "outside door: filled arrow, solid bar"),
            item("opening", arrow, "opening: hollow arrow, broken bar"),
            item(
                "inner",
                "<path class=\"line\" d=\"M20 25H100M20 5V45M100 5V45\"/>",
                "inner door: bar with two ticks"
            ),
        ),
    );
}

/// The side list: the categories with their numbers, then the folders, then the excluded models.
fn side_list(out: &mut String, groups: &[&[Card]], current: &Group, root: &str) {
    let found: BTreeMap<&Group, usize> = groups
        .iter()
        .filter_map(|cards| Some((&cards.first()?.group, cards.len())))
        .collect();
    let link = |out: &mut String, group: &Group| {
        let number = found.get(group).copied().unwrap_or_default();
        let title = group.title();
        if number == 0 {
            push(
                out,
                format_args!("<li><span>{}</span> <b>0</b></li>\n", text(&title)),
            );
            return;
        }
        let here = if group == current {
            " aria-current=\"page\""
        } else {
            ""
        };
        push(
            out,
            format_args!(
                "<li><a href=\"{root}{}\"{here}>{}</a> <b>{number}</b></li>\n",
                group.file(1),
                text(&title)
            ),
        );
    };
    out.push_str("<nav aria-label=\"Groups\" class=\"groups\">\n");
    if found.keys().any(|g| matches!(g, Group::Category(_))) {
        out.push_str("<ul>\n");
        for category in Category::ALL {
            link(out, &Group::Category(*category));
        }
        out.push_str("</ul>\n");
    }
    if found.keys().any(|g| matches!(g, Group::Folder(_))) {
        out.push_str("<h2>Other models</h2>\n<ul>\n");
        for group in found.keys().filter(|g| matches!(g, Group::Folder(_))) {
            link(out, group);
        }
        out.push_str("</ul>\n");
    }
    if found.contains_key(&Group::Excluded) {
        out.push_str("<ul>\n");
        link(out, &Group::Excluded);
        out.push_str("</ul>\n");
    }
    out.push_str("</nav>\n");
}

fn pager(out: &mut String, group: &Group, number: usize, of: usize, root: &str) {
    if of < 2 {
        return;
    }
    out.push_str("<nav aria-label=\"Pages\"><p>Page: ");
    for page in 1..=of {
        let here = if page == number {
            " aria-current=\"page\""
        } else {
            ""
        };
        push(
            out,
            format_args!("<a href=\"{root}{}\"{here}>{page}</a> ", group.file(page)),
        );
    }
    out.push_str("</p></nav>\n");
}

fn list_card(out: &mut String, card: &Card, root: &str) {
    let name = file_stem(&card.model);
    out.push_str("<li class=\"model\">\n<div class=\"media\">\n");
    match &card.plan {
        Some(drawing) => {
            let alt = format!("Plan of {name} from above, {}", card.ways);
            push(
                out,
                format_args!(
                    "<div class=\"scroll\"><a href=\"{root}{}\">{}</a></div>\n",
                    drawing.path,
                    drawing.stack(root, &alt, "")
                ),
            );
        }
        None => out.push_str("<p class=\"missing\">No collision mesh, no plan</p>\n"),
    }
    for (shot, path) in card
        .pictures
        .iter()
        .filter(|(shot, _)| ON_LIST.contains(shot))
    {
        let caption = SIDES
            .iter()
            .find(|(side, _)| side == shot)
            .map_or("", |(_, caption)| caption);
        let alt = format!("{name}: {caption}");
        let shown = match path {
            Some(path) => image(path, root, &alt),
            None => "<p class=\"missing\">Not drawn yet</p>".to_string(),
        };
        push(
            out,
            format_args!("<figure class=\"shot\">{shown}</figure>\n"),
        );
    }
    push(
        out,
        format_args!(
            "</div>\n<h2><a href=\"{root}m/{}.html\">{}</a></h2>\n{}{}<p><code class=\"path\">{}</code></p>\n\
             <p><a href=\"{root}m/{0}.html\">All pictures and measurements of {1}</a></p>\n</li>\n",
            card.slug,
            text(name),
            card.facts,
            card.door_list,
            text(&card.model),
        ),
    );
}

fn image(path: &str, root: &str, alt: &str) -> String {
    format!(
        "<img src=\"{root}{path}\" width=\"400\" height=\"400\" alt=\"{}\" loading=\"lazy\" decoding=\"async\">",
        text(alt)
    )
}

/// The picture, or why there is none.
fn picture(path: Option<&str>, root: &str, alt: &str, record: &ModelRecord) -> String {
    match path {
        Some(path) => image(path, root, alt),
        None if record.problems.is_empty() => "<p class=\"missing\">Not drawn yet</p>".to_string(),
        None => "<p class=\"missing\">No picture yet, see the problems above</p>".to_string(),
    }
}

fn card(record: &ModelRecord, plan: Option<Drawing>) -> Card {
    let building = record.building.as_ref();
    let excluded = building.is_some_and(|b| b.excluded);
    let group = match building {
        _ if excluded => Group::Excluded,
        Some(building) if record.is_building => Group::Category(building.kind.category),
        _ => {
            let lower = record.model.to_lowercase();
            let folder = lower.rsplit_once('\\').map_or("", |(folder, _)| folder);
            Group::Folder(folder.to_string())
        }
    };
    let mut flags = String::new();
    let area = building.map_or(0.0, |b| {
        flags.push(if b.shape.enterable { 'i' } else { 'o' });
        if !b.corrected.is_empty() {
            flags.push('c');
        }
        if b.correction == CorrectionState::Outdated {
            flags.push('u');
        }
        b.shape.rect.half.0 * b.shape.rect.half.1
    });
    let pictures = Shot::SIX
        .iter()
        .map(|shot| {
            let found = record.pictures.iter().find(|p| p.shot == shot.name);
            (shot.name, found.and_then(picture_path))
        })
        .collect();
    let classes: Vec<&str> = record.classes.iter().map(|c| c.class.as_str()).collect();
    Card {
        group,
        area,
        model: record.model.clone(),
        slug: slug(&record.model),
        classes: classes.join(" "),
        flags,
        plan,
        pictures,
        facts: facts(record),
        door_list: building.map_or_else(String::new, |b| door_list(&b.shape)),
        ways: building.map_or_else(|| "no doors".to_string(), |b| counted(&b.shape)),
    }
}

/// The lines under the name of a model.
fn facts(record: &ModelRecord) -> String {
    let mut out = String::new();
    if let Some(class) = named(record) {
        push(&mut out, format_args!("<p>{}</p>\n", text(&class)));
    }
    if let Some(b) = &record.building {
        let (length, width) = b.shape.rect.half;
        let storeys = b.kind.storeys;
        push(
            &mut out,
            format_args!(
                "<p>{:.1} \u{d7} {:.1} m, {:.1} m high, {storeys} {}</p>\n<p>Style {}, {}</p>\n",
                2.0 * length,
                2.0 * width,
                b.shape.height,
                if storeys == 1 { "storey" } else { "storeys" },
                b.kind.style.key(),
                if b.shape.enterable {
                    "can be entered"
                } else {
                    "<strong>cannot be entered</strong>"
                },
            ),
        );
        if !b.corrected.is_empty() {
            let fields: Vec<&str> = b.corrected.iter().map(|f| field(*f)).collect();
            push(
                &mut out,
                format_args!("<p class=\"mark\">Corrected: {}</p>\n", fields.join(", ")),
            );
        }
        if b.correction == CorrectionState::Outdated {
            out.push_str("<p class=\"mark\">Outdated correction: the model changed since</p>\n");
        }
        if b.excluded {
            out.push_str("<p class=\"mark\">A correction leaves this model out</p>\n");
        }
    } else if let Some([x, y, z]) = record
        .measurement
        .and_then(|m| m.visual)
        .map(|bounds| bounds.size())
    {
        push(
            &mut out,
            format_args!("<p>{x:.1} \u{d7} {z:.1} m, {y:.1} m high</p>\n"),
        );
    }
    if !record.problems.is_empty() {
        push(
            &mut out,
            format_args!(
                "<p class=\"problems\">{}</p>\n",
                text(&record.problems.join("; "))
            ),
        );
    }
    out
}

/// The name of the first placeable class that has one, else of the first that has one.
fn named(record: &ModelRecord) -> Option<String> {
    let with_name = || record.classes.iter().filter(|c| !c.display_name.is_empty());
    let class = with_name()
        .find(|c| c.placeable)
        .or_else(|| with_name().next())?;
    Some(class.display_name.clone())
}

/// "1 door, 2 openings".
fn counted(shape: &BuildingShape) -> String {
    let doors = shape
        .entrances
        .iter()
        .filter(|e| e.kind == EntranceKind::Door)
        .count();
    let openings = shape.entrances.len().saturating_sub(doors);
    let some = |n: usize, name: &str| match n {
        0 => None,
        1 => Some(format!("1 {name}")),
        _ => Some(format!("{n} {name}s")),
    };
    let parts: Vec<String> = [
        some(doors, "door"),
        some(openings, "opening"),
        some(shape.inner_doors.len(), "inner door"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() {
        "no doors".to_string()
    } else {
        parts.join(", ")
    }
}

/// The doors of a model on a list page.
fn door_list(shape: &BuildingShape) -> String {
    if shape.entrances.is_empty() && shape.inner_doors.is_empty() {
        return "<p>No entrance</p>\n".to_string();
    }
    let ways = shape.entrances.iter().map(|e| {
        format!(
            "{} to {} at x {}, z {}, {} m wide, sill {} m{}",
            match e.kind {
                EntranceKind::Opening => "Opening",
                _ => "Door",
            },
            side(e.dir),
            number(e.at.0),
            number(e.at.1),
            number(e.width),
            number(e.sill),
            if e.stairs { ", steps" } else { "" },
        )
    });
    let inner = shape.inner_doors.iter().map(|d| {
        format!(
            "Inner door at x {}, z {}, {} m wide, sill {} m",
            number(d.at.0),
            number(d.at.1),
            number(d.width),
            number(d.sill),
        )
    });
    let mut out = format!("<details><summary>{}</summary><ul>\n", counted(shape));
    for line in ways.chain(inner).take(MOST_ITEMS) {
        push(&mut out, format_args!("<li>{line}</li>\n"));
    }
    out.push_str("</ul></details>\n");
    out
}

/// The axis that a direction out of the building is nearest to.
fn side((x, z): (f64, f64)) -> &'static str {
    if z.abs() >= x.abs() {
        if z < 0.0 { "-z" } else { "+z" }
    } else if x < 0.0 {
        "-x"
    } else {
        "+x"
    }
}

/// The side of a direction with the name of its picture.
fn facing(dir: (f64, f64)) -> String {
    let side = side(dir);
    let name = match side {
        "-z" => "front",
        "+z" => "back",
        "+x" => "left",
        _ => "right",
    };
    let (x, z) = dir;
    // a direction that is not along an axis says its values
    if x.abs().min(z.abs()) > 0.05 {
        format!("{side} ({name}; {}, {})", number(x), number(z))
    } else {
        format!("{side} ({name})")
    }
}

fn plan_part(out: &mut String, record: &ModelRecord, card: &Card, name: &str) {
    out.push_str("<h2>Plan</h2>\n");
    let Some(drawing) = &card.plan else {
        out.push_str("<p>No collision mesh: there is no plan.</p>\n");
        return;
    };
    let alt = format!("Plan of {name} from above, {}", card.ways);
    let numbers = record
        .building
        .as_ref()
        .map_or_else(String::new, |b| overlay(&b.shape, drawing));
    push(
        out,
        format_args!(
            "<div class=\"scroll\">{}</div>\n<p><a href=\"../{}\">Open the plan (SVG)</a></p>\n",
            drawing.stack("../", &alt, &numbers),
            drawing.path
        ),
    );
    legend(out);
}

/// The inner doors that the plan shows: those that its cut goes through.
fn shown_inner(door: &InnerDoor) -> bool {
    let cut = PlanOptions::default().cut;
    door.sill < cut && cut < door.top
}

/// The numbers of the doors of the table, on the plan.
fn overlay(shape: &BuildingShape, drawing: &Drawing) -> String {
    let [west, north, width, depth] = drawing.bounds;
    let (w, h) = drawing.size();
    // inside the building, so that the arrow and the height of the sill stay free
    let outer = shape
        .entrances
        .iter()
        .map(|e| Some((e.at.0 - e.dir.0 * 0.9, e.at.1 - e.dir.1 * 0.9)));
    let inner = shape
        .inner_doors
        .iter()
        .map(|d| shown_inner(d).then_some((d.at.0 + d.dir.0 * 0.9, d.at.1 + d.dir.1 * 0.9)));
    let mut marks = String::new();
    for (number, at) in (1..).zip(outer.chain(inner).take(MOST_ITEMS)) {
        let Some((x, z)) = at else { continue };
        push(
            &mut marks,
            format_args!(
                "<circle cx=\"{0:.0}\" cy=\"{1:.0}\" r=\"52\"/><text x=\"{0:.0}\" y=\"{1:.0}\" dy=\".35em\">{number}</text>",
                x * 100.0,
                -z * 100.0
            ),
        );
    }
    if marks.is_empty() {
        return marks;
    }
    format!(
        "<svg class=\"numbers\" viewBox=\"{:.0} {:.0} {:.0} {:.0}\" width=\"{w:.0}\" height=\"{h:.0}\" \
         preserveAspectRatio=\"none\" aria-hidden=\"true\" focusable=\"false\">{marks}</svg>",
        west * 100.0,
        -north * 100.0,
        width * 100.0,
        depth * 100.0,
    )
}

/// A table that scrolls when it is wider than the screen.
fn table(out: &mut String, id: &str, caption: &str, heads: &[&str], rows: &[Vec<String>]) {
    push(
        out,
        format_args!(
            "<div class=\"table\" role=\"region\" aria-labelledby=\"{id}\" tabindex=\"0\">\n<table>\n\
             <caption id=\"{id}\">{caption}</caption>\n<thead><tr>"
        ),
    );
    for head in heads {
        push(out, format_args!("<th scope=\"col\">{head}</th>"));
    }
    out.push_str("</tr></thead>\n<tbody>\n");
    for row in rows.iter().take(MOST_ITEMS) {
        let mut cells = row.iter();
        if let Some(first) = cells.next() {
            push(out, format_args!("<tr><th scope=\"row\">{first}</th>"));
        }
        for cell in cells {
            push(out, format_args!("<td>{cell}</td>"));
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</tbody>\n</table>\n</div>\n");
    left_out(out, rows.len());
}

fn left_out(out: &mut String, total: usize) {
    if total > MOST_ITEMS {
        push(
            out,
            format_args!("<p>{} more are not on the page.</p>\n", total - MOST_ITEMS),
        );
    }
}

fn door_rows(entrances: &[Entrance], inner: &[InnerDoor]) -> Vec<Vec<String>> {
    let outer = entrances.iter().map(|e| {
        let kind = match e.kind {
            EntranceKind::Opening => "Opening",
            _ => "Outside door",
        };
        [
            kind.to_string(),
            number(e.at.0),
            number(e.at.1),
            facing(e.dir),
            format!("{} m", number(e.width)),
            format!("{} m", number(e.sill)),
            if e.stairs { "yes" } else { "no" }.to_string(),
        ]
    });
    let inner = inner.iter().map(|d| {
        let across = if d.dir.0.abs() >= d.dir.1.abs() {
            "x"
        } else {
            "z"
        };
        [
            "Inner door".to_string(),
            number(d.at.0),
            number(d.at.1),
            format!("across {across}"),
            format!("{} m", number(d.width)),
            format!("{} m", number(d.sill)),
            "-".to_string(),
        ]
    });
    (1..)
        .zip(outer.chain(inner))
        .map(|(n, cells): (usize, _)| std::iter::once(n.to_string()).chain(cells).collect())
        .collect()
}

const DOOR_HEADS: [&str; 8] = [
    "No.",
    "Kind",
    "x",
    "z",
    "Direction",
    "Width",
    "Sill",
    "Steps",
];

fn doors(out: &mut String, building: &Building) {
    let shape = &building.shape;
    out.push_str("<h2>Doors and openings</h2>\n");
    let corrected = building.corrected.contains(&Field::Entrances);
    push(
        out,
        format_args!(
            "<p class=\"about\">Positions in metres in the axes of the model file. The direction of a door or an \
             opening points out of the building. {}</p>\n",
            if shape.enterable {
                "At least one way in leads to a floor."
            } else {
                "No way in leads to a floor."
            }
        ),
    );
    let rows = door_rows(&shape.entrances, &shape.inner_doors);
    if rows.is_empty() {
        out.push_str("<p>No doors and no openings.</p>\n");
    } else {
        let caption = if corrected {
            "Doors and openings, corrected"
        } else {
            "Doors and openings"
        };
        table(out, "doors", caption, &DOOR_HEADS, &rows);
    }
    if corrected {
        let computed = &building.computed.shape;
        let rows = door_rows(&computed.entrances, &computed.inner_doors);
        table(
            out,
            "computed-doors",
            "Computed doors and openings",
            &DOOR_HEADS,
            &rows,
        );
    }
}

/// One entry of the list of values. `value` is HTML.
fn fact(out: &mut String, label: &str, value: impl Display) {
    push(out, format_args!("<dt>{label}</dt><dd>{value}</dd>\n"));
}

fn measurements(out: &mut String, record: &ModelRecord) {
    out.push_str("<h2>Measurements</h2>\n<dl class=\"facts\">\n");
    if let Some(name) = named(record) {
        fact(out, "Name", text(&name));
    }
    let format = record
        .shape
        .as_ref()
        .map_or_else(String::new, |shape| match shape.format {
            ModelFormat::Odol(version) => format!(", ODOL v{version}"),
            ModelFormat::Mlod => ", MLOD".to_string(),
            _ => String::new(),
        });
    let from = if record.source.is_empty() {
        String::new()
    } else {
        format!(", file from {}", text(&record.source))
    };
    fact(
        out,
        "Model",
        format_args!("{}{format}{from}", text(&record.model)),
    );
    let mesh = record.measurement.unwrap_or_default();
    let boxed = |bounds: Option<Bounds>, axes: bool| {
        bounds.map_or_else(
            || "none".to_string(),
            |b| {
                format!(
                    "{}, box from {} to {}",
                    sizes(b.size(), axes),
                    point(b.min),
                    point(b.max)
                )
            },
        )
    };
    fact(out, "Size", boxed(mesh.visual, true));
    fact(out, "Collision", boxed(mesh.collision, false));
    if let Some(whole) = &record.whole {
        let mut value = whole
            .measurement
            .visual
            .map_or_else(|| "none".to_string(), |b| sizes(b.size(), false));
        if let Some(b) = whole.measurement.visual {
            push(
                &mut value,
                format_args!(", box from {} to {}", point(b.min), point(b.max)),
            );
        }
        if !whole.left_out.is_empty() {
            let names: Vec<String> = whole
                .left_out
                .iter()
                .take(MOST_ITEMS)
                .map(|m| text(m).to_string())
                .collect();
            push(
                &mut value,
                format_args!(" (not complete, left out: {})", names.join(", ")),
            );
        }
        if whole.cut {
            value.push_str(" (not complete: a limit cut the proxies)");
        }
        fact(out, "With parts", value);
    }
    let classes_hidden = record.classes.iter().any(|c| c.all_parts_hidden);
    let parts = record.shape.as_ref().is_some_and(|s| !s.hides.is_empty());
    let hidden = match (classes_hidden, parts) {
        (true, _) => "a class hides all parts in its start state; the sizes are those of all parts",
        (false, true) => "some parts can be hidden",
        (false, false) => "none can be hidden",
    };
    fact(out, "Parts", hidden);
    if let Some(shape) = &record.shape {
        let origin = match shape.center {
            None => "author\u{2019}s coordinates (MLOD stores no centre)",
            Some(c) if c.iter().all(|v| v.abs() <= 0.005) => {
                "not centred, the origin is the author\u{2019}s zero"
            }
            Some(_) => "centred",
        };
        fact(out, "Origin", origin);
        if let Some(c) = shape.center {
            fact(out, "Centre", point(c));
        }
        if let Some(c) = shape.binarized_center {
            fact(out, "Binarized centre", point(c));
        }
    }
    fact(out, "Ground", ground(record));
    fact(out, "To place", placement(record));
    out.push_str("</dl>\n");
}

fn ground(record: &ModelRecord) -> String {
    let whole = record.whole.as_ref().map(|w| w.measurement);
    let Some(found) = whole.and_then(|m| m.ground) else {
        return "none".to_string();
    };
    let (offset, can_sink) = match found {
        Ground::Offset(offset) => (offset, false),
        Ground::CanSink { depth, .. } => (depth, true),
        _ => return "none".to_string(),
    };
    let value = number(f64::from(offset));
    let mut text_of = if offset > 0.005 {
        format!("author\u{2019}s zero is {value} m above the lowest point")
    } else if offset < -0.005 {
        format!(
            "the lowest point is {} m above the author\u{2019}s zero",
            number(f64::from(-offset))
        )
    } else {
        "author\u{2019}s zero is at the lowest point".to_string()
    };
    let lowest = |m: Option<dayzmake_core::measure::Measurement>| m.and_then(|m| m.visual);
    if let (Some(own), Some(all)) = (lowest(record.measurement), lowest(whole))
        && let ([_, own, _], [_, all, _]) = (own.min, all.min)
        && own - all > 0.005
    {
        text_of.push_str("; a part reaches lower than the mesh");
    }
    if can_sink && offset > 0.005 {
        push(&mut text_of, format_args!("; can sink up to {value} m"));
    }
    if let Some(shape) = &record.shape
        && shape.follows_slope()
    {
        push(
            &mut text_of,
            format_args!(
                "; follows the slope (placement = {})",
                text(shape.placement().unwrap_or_default())
            ),
        );
    }
    text_of
}

fn placement(record: &ModelRecord) -> String {
    // the methods that give one height for one anchor share a line, as in `model info`
    let mut heights: Vec<(Vec<Placement>, Anchor, String)> = Vec::new();
    for place in &record.places {
        let y = number(f64::from(place.y));
        let same = heights
            .iter_mut()
            .find(|(_, anchor, have)| *anchor == place.anchor && *have == y);
        match same {
            Some((methods, _, _)) => methods.push(place.method),
            None => heights.push((vec![place.method], place.anchor, y)),
        }
    }
    let mut lines = String::new();
    for (methods, anchor, y) in heights {
        let anchor = match anchor {
            Anchor::AuthorZero => "author\u{2019}s zero",
            _ => "lowest point",
        };
        let y = match y.strip_prefix('-') {
            Some(below) => format!("y = ground - {below}"),
            None => format!("y = ground + {y}"),
        };
        push(
            &mut lines,
            format_args!(
                "<li>{}: {y} puts the {anchor} on the ground</li>",
                method_text(&methods)
            ),
        );
    }
    if lines.is_empty() {
        return "no height is known".to_string();
    }
    format!("<ul>{lines}</ul>")
}

fn method_text(methods: &[Placement]) -> &'static str {
    match methods {
        [Placement::WorldFile] => "World file",
        [Placement::ClassName] => "Class name (SetPosition, spawner, .dze)",
        [Placement::ModelPath] => "Model path (CreateStaticObjectUsingP3D, spawner, .dze)",
        [Placement::WorldFile, Placement::ClassName] => {
            "World file or class name (SetPosition, spawner, .dze)"
        }
        [_, _, _] => "World file, class name or model path (all methods)",
        _ => "Several methods",
    }
}

/// The value, and the computed one when a correction made another.
fn compared(value: &str, computed: &str, corrected: bool) -> String {
    if value != computed {
        format!("{value} (corrected; computed: {computed})")
    } else if corrected {
        format!("{value} (corrected)")
    } else {
        value.to_string()
    }
}

fn building_facts(out: &mut String, building: &Building) {
    let (shape, computed) = (&building.shape, &building.computed);
    out.push_str("<h2>Building</h2>\n<dl class=\"facts\">\n");
    let has = |field| building.corrected.contains(&field);
    fact(
        out,
        "Category",
        compared(
            building.kind.category.key(),
            computed.kind.category.key(),
            has(Field::Category),
        ),
    );
    fact(
        out,
        "Style",
        compared(
            building.kind.style.key(),
            computed.kind.style.key(),
            has(Field::Style),
        ),
    );
    fact(
        out,
        "Storeys",
        compared(
            &building.kind.storeys.to_string(),
            &computed.kind.storeys.to_string(),
            has(Field::Storeys),
        ),
    );
    let (length, width) = shape.rect.half;
    fact(
        out,
        "Smallest rectangle",
        format_args!(
            "{} \u{d7} {} m, centre x {}, z {}, long side along ({}, {})",
            number(2.0 * length),
            number(2.0 * width),
            number(shape.rect.centre.0),
            number(shape.rect.centre.1),
            number(shape.rect.along.0),
            number(shape.rect.along.1),
        ),
    );
    let outline: Vec<String> = shape
        .outline
        .iter()
        .take(MOST_ITEMS)
        .map(|(x, z)| format!("({}, {})", number(*x), number(*z)))
        .collect();
    fact(out, "Outline", outline.join(" "));
    fact(out, "Height", format_args!("{} m", number(shape.height)));
    fact(
        out,
        "Foundation depth",
        format_args!("{} m", number(shape.depth)),
    );
    fact(
        out,
        "Floor",
        shape
            .floor
            .map_or_else(|| "none known".to_string(), |f| format!("{} m", number(f))),
    );
    out.push_str("</dl>\n");
}

fn problems(out: &mut String, record: &ModelRecord) {
    if record.problems.is_empty() {
        return;
    }
    out.push_str("<h2>Problems</h2>\n<ul class=\"problems\">\n");
    for problem in &record.problems {
        push(out, format_args!("<li>{}</li>\n", text(problem)));
    }
    out.push_str("</ul>\n");
}

/// The lists of the page: the classes, the Roadway heights, the memory points, the animations and the proxies.
fn lists(out: &mut String, record: &ModelRecord) {
    let shape = record.shape.as_ref();
    let classes: Vec<Vec<String>> = record
        .classes
        .iter()
        .map(|class| {
            let mut notes = Vec::new();
            if !class.placeable {
                notes.push("not placeable");
            }
            if class.reversed {
                notes.push("the game has it turned by 180 degrees");
            }
            vec![
                text(&class.class).to_string(),
                text(&class.source).to_string(),
                text(&class.display_name).to_string(),
                text(&class.description).to_string(),
                notes.join(", "),
            ]
        })
        .collect();
    let section =
        |out: &mut String, id: &str, label: &str, heads: &[&str], rows: Vec<Vec<String>>| {
            push(out, format_args!("<h2>{label}</h2>\n"));
            if rows.is_empty() {
                out.push_str("<p>None.</p>\n");
            } else {
                table(out, id, &format!("{label} ({})", rows.len()), heads, &rows);
            }
        };
    section(
        out,
        "classes",
        "Classes",
        &["Class", "Source", "Name", "Description", "Notes"],
        classes,
    );
    let heights = shape.map_or_else(Vec::new, |s| {
        s.roadway_heights
            .iter()
            .map(|h| vec![format!("y = {} m", number(f64::from(*h)))])
            .collect()
    });
    section(out, "roadway", "Roadway heights", &["Height"], heights);
    let points = shape.map_or_else(Vec::new, |s| {
        s.memory_points
            .iter()
            .map(|(name, at)| vec![text(name).to_string(), point(*at)])
            .collect()
    });
    section(
        out,
        "memory",
        "Memory points",
        &["Name", "Position (x, y, z)"],
        points,
    );
    let animations = shape.map_or_else(Vec::new, |s| {
        s.animations
            .iter()
            .map(|(name, source)| vec![text(name).to_string(), text(source).to_string()])
            .collect()
    });
    section(
        out,
        "animations",
        "Animations",
        &["Name", "Source"],
        animations,
    );
    let proxies = record
        .proxies
        .iter()
        .map(|proxy| {
            let kind = match (proxy.slot, proxy.seat) {
                (true, _) => "attachment slot",
                (_, true) => "seat",
                _ => "part",
            };
            vec![
                text(&proxy.model).to_string(),
                proxy.count.to_string(),
                kind.to_string(),
            ]
        })
        .collect();
    section(
        out,
        "proxies",
        "Proxies",
        &["Model", "Number", "Kind"],
        proxies,
    );
}

fn drawing_of(path: String, plan: &Plan) -> Drawing {
    let ((west, south), (east, north)) = plan.bounds();
    Drawing {
        path,
        bounds: [west, north, east - west, north - south],
    }
}

/// The index of all models for the search: a script, because a page from disk cannot read a file.
fn search_index(cards: &[Card]) -> Result<String, Error> {
    let rows: Vec<[String; 5]> = cards
        .iter()
        .map(|card| {
            [
                card.slug.clone(),
                visible(&card.model),
                visible(&card.classes),
                card.flags.clone(),
                visible(&card.group.title()),
            ]
        })
        .collect();
    let json = serde_json::to_string(&rows)
        .map_err(|why| dayzmake_core::error!("cannot write the search index: {why}"))?;
    // `<` can end a script element; in JSON it stands only inside strings
    Ok(format!(
        "window.models = {};\n",
        json.replace('<', "\\u003c")
    ))
}

/// The text with control characters, also the bidirectional ones, as `\u{..}`.
fn visible(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if c.is_control()
            || matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

/// A text of a file for HTML, in an element or in a quoted attribute.
struct Text<'a>(&'a str);

fn text(value: &str) -> Text<'_> {
    Text(value)
}

impl Display for Text<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for c in visible(self.0).chars() {
            match c {
                '&' => f.write_str("&amp;")?,
                '<' => f.write_str("&lt;")?,
                '>' => f.write_str("&gt;")?,
                '"' => f.write_str("&quot;")?,
                '\'' => f.write_str("&#39;")?,
                c => f.write_char(c)?,
            }
        }
        Ok(())
    }
}

/// Puts the values into the `{{name}}` places of the template in one pass, so that a value is never read as a
/// place.
fn substitute(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((before, after)) = rest.split_once("{{") {
        out.push_str(before);
        let Some((name, after)) = after.split_once("}}") else {
            rest = after;
            break;
        };
        if let Some((_, value)) = values.iter().find(|(known, _)| *known == name) {
            out.push_str(value);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Appends to `out`.
fn push(out: &mut String, args: fmt::Arguments) {
    // writing into a String never fails
    let _ = out.write_fmt(args);
}

/// The path of a style or script, named by its content.
fn asset(content: &str, extension: &str) -> String {
    format!("a/{}.{extension}", sha1_hex(content.as_bytes()))
}

fn sha1_hex(bytes: &[u8]) -> String {
    Sha1::digest(bytes)
        .iter()
        .fold(String::new(), |mut out, byte| {
            push(&mut out, format_args!("{byte:02x}"));
            out
        })
}

/// The file name of the model without `.p3d`.
fn file_stem(model: &str) -> &str {
    let file = model.rsplit('\\').next().unwrap_or(model);
    let cut = file.len().saturating_sub(4);
    match file.get(cut..) {
        Some(end) if end.eq_ignore_ascii_case(".p3d") => file.get(..cut).unwrap_or(file),
        _ => file,
    }
}

/// The name of the file of a page: the file name with `[a-z0-9_]`, then `_` and the first 10 hex digits of the
/// SHA-1 of the path in lower case.
fn slug(path: &str) -> String {
    let lower = path.to_lowercase();
    let stem: String = file_stem(&lower)
        .chars()
        .take(SLUG_STEM)
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '_'
            }
        })
        .collect();
    let hash = sha1_hex(lower.as_bytes());
    format!("{stem}_{}", hash.get(..10).unwrap_or(&hash))
}

/// Two decimals, never `-0.00`.
fn number(value: f64) -> String {
    let out = format!("{value:.2}");
    match out.as_str() {
        "-0.00" => "0.00".to_string(),
        _ => out,
    }
}

fn point(at: [f32; 3]) -> String {
    let [x, y, z] = at.map(|v| number(f64::from(v)));
    format!("({x}, {y}, {z})")
}

/// `W 4.10, H 2.36, L 0.32 m`, with `axes` after each value.
fn sizes(size: [f32; 3], axes: bool) -> String {
    let [x, y, z] = size.map(|v| number(f64::from(v)));
    let [ax, ay, az] = if axes {
        [" (x)", " (y)", " (z)"]
    } else {
        ["", "", ""]
    };
    format!("W {x}{ax}, H {y}{ay}, L {z}{az} m")
}

fn models(count: usize) -> String {
    if count == 1 {
        "1 model".to_string()
    } else {
        format!("{count} models")
    }
}

fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn field(field: Field) -> &'static str {
    match field {
        Field::Category => "category",
        Field::Style => "style",
        Field::Storeys => "storeys",
        Field::Entrances => "doors",
        Field::Exclusion => "exclusion",
        _ => "value",
    }
}
