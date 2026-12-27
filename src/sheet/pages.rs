//! The HTML of the list pages and of the page of each model.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Display, Write as _};
use std::io::Error;

use sha1::{Digest, Sha1};

use dayzmake_core::building::{
    Building, BuildingShape, Category, CorrectionState, Entrance, EntranceKind, Field, InnerDoor,
};
use dayzmake_core::error::is_deceptive;
use dayzmake_core::measure::{Anchor, Bounds, Ground, ModelFormat, ModelShape, Placement};
use dayzmake_core::plan::Plan;
use dayzmake_core::sheet::{ModelRecord, PictureState, Shot};

use super::{GeneratedFile, PageOptions, picture_path};

const HTML: &str = "text/html; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";
const SCRIPT: &str = "text/javascript; charset=utf-8";
const SVG: &str = "image/svg+xml";

/// Most items of one list on the page of a model.
const MOST_ITEMS: usize = 2000;
/// Most characters of the file name in the name of a page.
const SLUG_STEM: usize = 64;
/// Most characters of a name or description of a class: each class of a config can have one long text of a class
/// that it derives from.
const MOST_TEXT: usize = 500;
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
    /// The names of the pages of the models.
    names: BTreeSet<String>,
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
            Group::Folder(folder) => format!("dir_{}", slug(folder, 0)),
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
    /// The number of the storey of the plan and the height at which its walls are cut; [`None`] for a record that
    /// does not name its storeys: the cut of [`PageOptions::cut`] is that of the plan.
    storey: Option<(usize, f64)>,
}

impl Drawing {
    /// The height at which the walls of the plan are cut.
    fn cut(&self, options: &PageOptions) -> f64 {
        self.storey.map_or(options.cut, |(_, cut)| cut)
    }

    /// The heading of the plan, with the storey and its cut, or [`None`] for a record that does not name its
    /// storeys.
    fn heading(&self) -> Option<String> {
        let (storey, cut) = self.storey?;
        Some(format!(
            "<h3>Storey {storey}: the walls cut at {}&#160;m</h3>\n",
            number(cut)
        ))
    }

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
    /// `i` can be entered, `o` cannot, `c` corrected, `u` outdated correction, `d` sizes differ
    /// much.
    flags: String,
    /// The plan of each storey, the lowest storey first; empty without a plan.
    plans: Vec<Drawing>,
    /// What stands in place of a missing plan or picture.
    no_plan: &'static str,
    no_picture: &'static str,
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
            names: BTreeSet::new(),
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
        let mut plans: Vec<Drawing> = Vec::new();
        if record.storeys.is_empty() {
            // a record built by hand does not name its storeys: the cut of the options is that of its plan
            if let Some(plan) = &record.plan {
                plans.push(self.drawing(&mut files, plan, None));
            }
        } else {
            for storey in &record.storeys {
                let label = Some((storey.number, storey.cut));
                plans.push(self.drawing(&mut files, &storey.plan, label));
            }
        }
        // two paths with one name, such as paths that differ only in case, both get a page
        let mut name = slug(&record.model, 0);
        let mut again = 0_usize;
        while !self.names.insert(name.clone()) {
            again = again.saturating_add(1);
            name = slug(&record.model, again);
        }
        let card = card(record, plans, name);
        files.push(self.model_page(record, &card));
        self.cards.push(card);
        Ok(files)
    }

    /// The drawing of `plan`, and its file when no earlier model has the same plan.
    fn drawing(
        &mut self,
        files: &mut Vec<GeneratedFile>,
        plan: &Plan,
        storey: Option<(usize, f64)>,
    ) -> Drawing {
        let svg = plan.to_svg();
        let path = format!("plan/{}.svg", sha1_hex(svg.as_bytes()));
        if self.plans.insert(path.clone()) {
            files.push(GeneratedFile::new(path.clone(), svg.into_bytes(), SVG));
        }
        drawing_of(path, plan, storey)
    }

    /// Gives the list pages, the style, the script and the search index to `write`, one file at a time.
    ///
    /// # Errors
    ///
    /// The search index cannot be written as JSON, or the error of `write`.
    pub fn finish(
        mut self,
        write: &mut dyn FnMut(GeneratedFile) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.cards.sort_by(|a, b| {
            a.group
                .cmp(&b.group)
                .then_with(|| a.area.total_cmp(&b.area))
                .then_with(|| a.model.cmp(&b.model))
        });
        let index = search_index(&self.cards)?;
        let search = asset(&index, "js");
        write(GeneratedFile::new(
            self.css.clone(),
            include_str!("page.css").into(),
            CSS,
        ))?;
        write(GeneratedFile::new(
            self.script.clone(),
            include_str!("page.js").into(),
            SCRIPT,
        ))?;
        write(GeneratedFile::new(
            search.clone(),
            index.into_bytes(),
            SCRIPT,
        ))?;
        let groups: Vec<&[Card]> = self.cards.chunk_by(|a, b| a.group == b.group).collect();
        let side = Side::new(&groups);
        let per_page = self.options.per_page.max(1);
        for (at, cards) in groups.iter().enumerate() {
            let Some(group) = cards.first().map(|card| &card.group) else {
                continue;
            };
            let of = cards.len().div_ceil(per_page);
            let inside = cards.iter().filter(|card| card.flags.contains('i')).count();
            for (number, shown) in (1..).zip(cards.chunks(per_page)) {
                let group = GroupPage {
                    group,
                    models: cards.len(),
                    inside,
                    shown,
                    number,
                    of,
                };
                let list = |root| self.list_page(&side, &group, root, &search);
                write(GeneratedFile::new(
                    group.group.file(number),
                    list("../"),
                    HTML,
                ))?;
                if at == 0 && number == 1 {
                    write(GeneratedFile::new("index.html", list(""), HTML))?;
                }
            }
        }
        if side.cut {
            let of = side.folders.len().div_ceil(MOST_FOLDERS);
            for (number, shown) in (1..).zip(side.folders.chunks(MOST_FOLDERS)) {
                let page = self.folders_page(&side, shown, (number, of), &search);
                write(GeneratedFile::new(folders_file(number), page, HTML))?;
            }
        }
        if groups.is_empty() {
            let body = "<main id=\"content\"><h1>No models</h1><p>There is no model in this sheet.</p></main>";
            let page = self.fill("", "No models", body, "", "0 models", "normal", "");
            write(GeneratedFile::new("index.html", page, HTML))?;
        }
        Ok(())
    }

    /// A page of the list of all folders, for the folders that a side list does not show.
    fn folders_page(
        &self,
        side: &Side,
        shown: &[(Group, usize)],
        (number, of): (usize, usize),
        search: &str,
    ) -> Vec<u8> {
        let root = "../";
        let mut body = String::from("<div class=\"columns\">\n");
        side_list(&mut body, side, None, root);
        body.push_str("<main id=\"content\">\n");
        body.push_str(SEARCH_HITS);
        body.push_str("<div id=\"group\">\n<h1>Folders</h1>\n");
        push(
            &mut body,
            format_args!(
                "<p class=\"about\">{} folders of other models.</p>\n",
                side.folders.len()
            ),
        );
        pager(&mut body, &folders_file, number, of, root);
        body.push_str("<ul>\n");
        for (group, models) in shown {
            link(&mut body, group, &group.title(), *models, false, root);
        }
        body.push_str("</ul>\n");
        pager(&mut body, &folders_file, number, of, root);
        body.push_str("</div>\n</main>\n</div>");
        let total = models(self.cards.len());
        self.fill(root, "Folders", &body, search, &total, "normal", FILTERS)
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

    fn list_page(&self, side: &Side, page: &GroupPage<'_>, root: &str, search: &str) -> Vec<u8> {
        let &GroupPage {
            group,
            models: number_of_models,
            inside,
            shown,
            number,
            of,
        } = page;
        let mut body = String::from("<div class=\"columns\">\n");
        side_list(&mut body, side, Some(group), root);
        let title = group.title();
        body.push_str("<main id=\"content\">\n");
        body.push_str(SEARCH_HITS);
        push(
            &mut body,
            format_args!("<div id=\"group\">\n<h1>{}</h1>\n", text(&title)),
        );
        let about = match group {
            Group::Excluded => {
                "A correction leaves these models out. Each one has its page.".to_string()
            }
            Group::Folder(_) => format!(
                "{}, sorted by size. {inside} can be entered.",
                models(number_of_models)
            ),
            Group::Category(_) => format!(
                "{}, the smallest first. {inside} can be entered.",
                models(number_of_models)
            ),
        };
        push(&mut body, format_args!("<p class=\"about\">{about}</p>\n"));
        explain(&mut body, self.options.cut);
        legend(&mut body);
        let file = |page| group.file(page);
        pager(&mut body, &file, number, of, root);
        body.push_str("<ul class=\"cards\">\n");
        for card in shown {
            list_card(&mut body, card, root);
        }
        body.push_str("</ul>\n");
        pager(&mut body, &file, number, of, root);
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
        plan_part(&mut body, record, card, name, &self.options);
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
                    picture(path, root, &format!("{name}: {caption}"), card.no_picture)
                ),
            );
        }
        body.push_str("</div>\n");
        if let Some(building) = &record.building {
            doors(&mut body, building, &cuts(card, &self.options));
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

/// One page of a group.
struct GroupPage<'a> {
    group: &'a Group,
    /// The number of models of the group, and of those that can be entered.
    models: usize,
    inside: usize,
    /// The models of this page.
    shown: &'a [Card],
    number: usize,
    of: usize,
}

/// The place of the list of the models that the search of the script finds.
const SEARCH_HITS: &str = "<section id=\"hits\" aria-labelledby=\"hits-head\" hidden>\
<h1 id=\"hits-head\">Models found</h1><p><output id=\"found\"></output> <span id=\"more\"></span></p>\
<ul id=\"list\"></ul></section>\n";

const FILTERS: &str = "<label>Find <input id=\"find\" type=\"search\" placeholder=\"part of the path or class\" \
autocomplete=\"off\"></label>\n<label>Show <select id=\"show\">\n<option value=\"\">all</option>\n\
<option value=\"in\">can be entered</option>\n<option value=\"out\">cannot be entered</option>\n\
<option value=\"corrected\">corrected</option>\n<option value=\"outdated\">outdated correction</option>\n\
<option value=\"differ\">sizes differ much</option>\n\
</select></label>\n";

fn explain(out: &mut String, cut: f64) {
    push(
        out,
        format_args!(
            "<p class=\"about\">Each plan shows one storey of the model from above, x to the right and z up, all in \
             one scale. Dark lines are the walls, cut 1.2&#160;m over the floor of the storey, or {cut}&#160;m over \
             the zero of a model without a floor. Light lines are all edges of the collision mesh, the dashed frame \
             is the smallest rectangle around the body, the cross is the zero. The number at an arrow is the height of \
             the sill in metres. The values are computed from the model. A value of a shipped correction is marked \
             <em>corrected</em>.</p>\n"
        ),
    );
}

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

/// Most folders in the side list of a page, and on one page of the list of the folders.
const MOST_FOLDERS: usize = 200;
/// Most characters of the name of a folder in a list.
const FOLDER_NAME: usize = 120;
/// Most pages of a list that the pager names all of them.
const MOST_PAGE_LINKS: usize = 20;

/// The first two parts of a folder: the folders of the side list are grouped by them.
fn parent(folder: &str) -> &str {
    folder
        .match_indices('\\')
        .nth(1)
        .and_then(|(at, _)| folder.get(..at))
        .unwrap_or(folder)
}

/// What the side lists of all pages need. It is made once, so that a page costs only what it shows.
struct Side {
    /// The number of models of each category and of the excluded ones.
    numbers: BTreeMap<Group, usize>,
    /// The folders and their numbers of models, those of one parent in a row.
    folders: Vec<(Group, usize)>,
    parents: Vec<Parent>,
    /// The parent and the place in `folders` of each folder.
    places: BTreeMap<Group, (usize, usize)>,
    /// A list of some page does not have all folders, so the sheet has pages that list them.
    cut: bool,
}

/// The folders with one [`parent`]: those from `start` on, `count` of them.
struct Parent {
    name: String,
    start: usize,
    count: usize,
    models: usize,
}

impl Side {
    fn new(groups: &[&[Card]]) -> Self {
        let mut numbers = BTreeMap::new();
        let mut grouped: BTreeMap<&str, Vec<(&Group, usize)>> = BTreeMap::new();
        for cards in groups {
            let Some(card) = cards.first() else { continue };
            if let Group::Folder(folder) = &card.group {
                let folders = grouped.entry(parent(folder)).or_default();
                folders.push((&card.group, cards.len()));
            } else {
                numbers.insert(card.group.clone(), cards.len());
            }
        }
        let mut folders = Vec::new();
        let mut parents = Vec::new();
        let mut places = BTreeMap::new();
        for (name, of_parent) in grouped {
            let start = folders.len();
            let (count, models) = (
                of_parent.len(),
                of_parent.iter().map(|(_, number)| number).sum(),
            );
            for (group, number) in of_parent {
                places.insert(group.clone(), (parents.len(), folders.len()));
                folders.push((group.clone(), number));
            }
            parents.push(Parent {
                name: name.to_string(),
                start,
                count,
                models,
            });
        }
        // the longest list is that with the largest parent open
        let largest = parents.iter().map(|p| p.count).max().unwrap_or(0);
        let cut = (parents.len() + largest).saturating_sub(1) > MOST_FOLDERS;
        Self {
            numbers,
            folders,
            parents,
            places,
            cut,
        }
    }
}

fn link(out: &mut String, group: &Group, title: &str, number: usize, here: bool, root: &str) {
    let here = if here { " aria-current=\"page\"" } else { "" };
    push(
        out,
        format_args!(
            "<li><a href=\"{root}{}\"{here}>{}</a> <b>{number}</b></li>\n",
            group.file(1),
            text(&short(title, FOLDER_NAME))
        ),
    );
}

/// The side list: the categories with their numbers, then the folders, then the excluded models.
fn side_list(out: &mut String, side: &Side, current: Option<&Group>, root: &str) {
    let fixed = |out: &mut String, group: &Group| {
        let number = side.numbers.get(group).copied().unwrap_or_default();
        let title = group.title();
        if number == 0 {
            push(
                out,
                format_args!("<li><span>{}</span> <b>0</b></li>\n", text(&title)),
            );
            return;
        }
        link(out, group, &title, number, current == Some(group), root);
    };
    out.push_str("<nav aria-label=\"Groups\" class=\"groups\">\n");
    if side.numbers.keys().any(|g| matches!(g, Group::Category(_))) {
        out.push_str("<ul>\n");
        for category in Category::ALL {
            fixed(out, &Group::Category(*category));
        }
        out.push_str("</ul>\n");
    }
    folder_list(out, side, current, root);
    if side.numbers.contains_key(&Group::Excluded) {
        out.push_str("<ul>\n");
        fixed(out, &Group::Excluded);
        out.push_str("</ul>\n");
    }
    out.push_str("</nav>\n");
}

/// The folders in groups. Only the group of the current page lists its folders, so that a page stays small with many
/// folders; each other group is a link to its first folder. The list has at most [`MOST_FOLDERS`] entries, those
/// around the current page; a link at each end leads to the list of the folders.
fn folder_list(out: &mut String, side: &Side, current: Option<&Group>, root: &str) {
    if side.parents.is_empty() {
        return;
    }
    let place = current.and_then(|group| side.places.get(group)).copied();
    let open = place.and_then(|(at, _)| Some((at, side.parents.get(at)?)));
    // the entries: the parents, with the folders of the open one in its place
    let (length, here) = match (open, place) {
        (Some((at, open)), Some((_, folder))) => (
            side.parents.len() - 1 + open.count,
            at + folder.saturating_sub(open.start),
        ),
        _ => (side.parents.len(), 0),
    };
    let first = here
        .saturating_sub(MOST_FOLDERS / 2)
        .min(length.saturating_sub(MOST_FOLDERS));
    let end = length.min(first + MOST_FOLDERS);
    // the parent of an entry and, for the open parent, the folder
    let entry = |number: usize| match open {
        Some((at, open)) if number >= at && number < at + open.count => {
            (at, Some(open.start + number - at))
        }
        Some((at, open)) if number >= at => (number + 1 - open.count, None),
        _ => (number, None),
    };
    // the folders before an entry, in the order of the list of the folders
    let before = |number: usize| match entry(number) {
        (_, Some(folder)) => folder,
        (at, None) => side
            .parents
            .get(at)
            .map_or(side.folders.len(), |parent| parent.start),
    };
    let (shown_from, shown_to) = (
        before(first),
        if end < length {
            before(end)
        } else {
            side.folders.len()
        },
    );
    out.push_str("<h2>Other models</h2>\n<ul>\n");
    more(
        out,
        shown_from,
        "before",
        shown_from.saturating_sub(1),
        root,
    );
    let mut details = false;
    for number in first..end {
        let (at, folder) = entry(number);
        let Some(parent) = side.parents.get(at) else {
            continue;
        };
        let title = if parent.name.is_empty() {
            "No folder"
        } else {
            &parent.name
        };
        if let Some((group, models)) = folder.and_then(|folder| side.folders.get(folder)) {
            if !details {
                push(
                    out,
                    format_args!(
                        "<li><details open><summary>{} <b>{}</b></summary>\n<ul>\n",
                        text(&short(title, FOLDER_NAME)),
                        parent.models
                    ),
                );
                details = true;
            }
            let here = current == Some(group);
            link(out, group, &group.title(), *models, here, root);
        } else {
            if details {
                out.push_str("</ul></details></li>\n");
                details = false;
            }
            if let Some((group, _)) = side.folders.get(parent.start) {
                // the link to another group is not the current page
                link(out, group, title, parent.models, false, root);
            }
        }
    }
    if details {
        out.push_str("</ul></details></li>\n");
    }
    let after = side.folders.len().saturating_sub(shown_to);
    more(out, after, "after", shown_to, root);
    out.push_str("</ul>\n");
}

/// The link to the page of the list of the folders that has the folder at `place`, for `number` folders that the
/// side list does not show.
fn more(out: &mut String, number: usize, word: &str, place: usize, root: &str) {
    if number == 0 {
        return;
    }
    push(
        out,
        format_args!(
            "<li><a href=\"{root}{}\">{number} more folders {word}</a></li>\n",
            folders_file(place / MOST_FOLDERS + 1)
        ),
    );
}

/// The file of a page of the list of the folders.
fn folders_file(page: usize) -> String {
    match page {
        0 | 1 => "g/folders.html".to_string(),
        _ => format!("g/folders-{page}.html"),
    }
}

/// The links to the pages of a list. A long list names the first and last page, those near the current one and
/// those in steps of powers of ten, so that the links of all pages stay short and each page is soon reached.
fn pager(out: &mut String, file: &dyn Fn(usize) -> String, number: usize, of: usize, root: &str) {
    if of < 2 {
        return;
    }
    let pages: BTreeSet<usize> = if of <= MOST_PAGE_LINKS {
        (1..=of).collect()
    } else {
        let near = number.saturating_sub(4).max(1)..=of.min(number.saturating_add(4));
        let steps = [10, 100, 1000, 10_000, 100_000]
            .into_iter()
            .flat_map(|step| [number.saturating_sub(step), number.saturating_add(step)]);
        near.chain(steps.filter(|page| (1..=of).contains(page)))
            .chain([1, of])
            .collect()
    };
    out.push_str("<nav aria-label=\"Pages\"><p>Page: ");
    for page in pages {
        let here = if page == number {
            " aria-current=\"page\""
        } else {
            ""
        };
        push(
            out,
            format_args!("<a href=\"{root}{}\"{here}>{page}</a> ", file(page)),
        );
    }
    out.push_str("</p></nav>\n");
}

fn list_card(out: &mut String, card: &Card, root: &str) {
    let name = file_stem(&card.model);
    out.push_str("<li class=\"model\">\n<div class=\"media\">\n");
    match card.plans.first() {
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
        None => push(
            out,
            format_args!("<p class=\"missing\">{}</p>\n", card.no_plan),
        ),
    }
    out.push_str("<div class=\"shots\">\n");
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
        let shown = picture(path.as_deref(), root, &alt, card.no_picture);
        push(
            out,
            format_args!("<figure class=\"shot\">{shown}</figure>\n"),
        );
    }
    push(
        out,
        format_args!(
            "</div>\n</div>\n<h2><a href=\"{root}m/{}.html\">{}</a></h2>\n{}{}<p><code class=\"path\">{}</code></p>\n\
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
fn picture(path: Option<&str>, root: &str, alt: &str, missing: &str) -> String {
    match path {
        Some(path) => image(path, root, alt),
        None => format!("<p class=\"missing\">{missing}</p>"),
    }
}

/// Why a record has no picture.
fn no_picture(record: &ModelRecord) -> &'static str {
    match record.picture_state {
        PictureState::NotAsked => "No pictures in this sheet",
        PictureState::Waiting => "Not drawn yet",
        PictureState::Failed => "No picture, see the problems",
        _ => "No picture",
    }
}

/// Why a record has no plan.
fn no_plan(record: &ModelRecord) -> &'static str {
    if record.no_collision_mesh {
        "No collision mesh, no plan"
    } else if record.problems.is_empty() {
        "No plan"
    } else {
        "No plan, see the problems"
    }
}

fn card(record: &ModelRecord, plans: Vec<Drawing>, slug: String) -> Card {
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
    let size = record.measurement.and_then(|m| m.visual).map(|b| b.size());
    // without a building shape, the visible size along x and z
    let mut area = size.map_or(0.0, |[x, _, z]| f64::from(x) * f64::from(z));
    if let Some(b) = building {
        flags.push(if b.shape.enterable { 'i' } else { 'o' });
        if !b.corrected.is_empty() {
            flags.push('c');
        }
        if b.correction == CorrectionState::Outdated {
            flags.push('u');
        }
        area = 4.0 * b.shape.rect.half.0 * b.shape.rect.half.1;
    }
    if differ_much(record) {
        flags.push('d');
    }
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
        slug,
        classes: classes.join(" "),
        flags,
        plans,
        no_plan: no_plan(record),
        no_picture: no_picture(record),
        pictures,
        facts: facts(record),
        door_list: building.map_or_else(String::new, |b| door_list(&b.shape)),
        ways: building.map_or_else(|| "no doors".to_string(), |b| counted(&b.shape)),
    }
}

/// The visible and the collision box differ in one axis by more than 1 m and by more than 20 % of the larger one.
fn differ_much(record: &ModelRecord) -> bool {
    let boxes = record.measurement.and_then(|m| m.visual.zip(m.collision));
    boxes.is_some_and(|(visual, collision)| {
        visual
            .size()
            .into_iter()
            .zip(collision.size())
            .any(|(v, c)| (v - c).abs() > 1.0 && (v - c).abs() > 0.2 * v.max(c))
    })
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
                "<p>{:.1} \u{d7} {:.1} m, highest point {:.1} m above the zero, {storeys} {}</p>\n\
                 <p>Style {}, {}</p>\n",
                2.0 * length,
                2.0 * width,
                b.shape.height,
                if storeys == 1 { "storey" } else { "storeys" },
                b.kind.style.key(),
                if b.shape.enterable {
                    "can be entered"
                } else if b.shape.entrances.is_empty() {
                    "<strong>cannot be entered</strong>"
                } else {
                    "<strong>cannot be entered</strong>: no way in leads to a floor"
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
            format_args!("<p>{x:.2} \u{d7} {z:.2} m, {y:.2} m high</p>\n"),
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
    Some(short(&class.display_name, MOST_TEXT))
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
    out.push_str("</ul>");
    left_out(
        &mut out,
        shape
            .entrances
            .len()
            .saturating_add(shape.inner_doors.len()),
    );
    out.push_str("</details>\n");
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

fn plan_part(
    out: &mut String,
    record: &ModelRecord,
    card: &Card,
    name: &str,
    options: &PageOptions,
) {
    out.push_str("<h2>Plan</h2>\n");
    if card.plans.is_empty() {
        push(out, format_args!("<p>{}.</p>\n", card.no_plan));
        return;
    }
    if card.plans.len() > 1 {
        push(
            out,
            format_args!(
                "<p class=\"about\">The model has {} storeys, and each has a plan: the lowest first.</p>\n",
                card.plans.len()
            ),
        );
    }
    for drawing in &card.plans {
        if let Some(heading) = drawing.heading() {
            out.push_str(&heading);
        }
        let alt = format!("Plan of {name} from above, {}", card.ways);
        let cut = drawing.cut(options);
        let numbers = record
            .building
            .as_ref()
            .map_or_else(String::new, |b| overlay(&b.shape, drawing, cut));
        push(
            out,
            format_args!(
                "<div class=\"scroll\" role=\"region\" aria-label=\"Plan\" tabindex=\"0\">{}</div>\n\
                 <p class=\"about\">x to the right and z up, in metres from the zero of the author.</p>\n\
                 <p><a href=\"../{}\">Open the plan (SVG)</a></p>\n",
                drawing.stack("../", &alt, &numbers),
                drawing.path
            ),
        );
    }
    if record.building.as_ref().is_some_and(|b| {
        b.shape
            .entrances
            .len()
            .saturating_add(b.shape.inner_doors.len())
            > MOST_NUMBERS
    }) {
        push(
            out,
            format_args!("<p>The plan numbers the first {MOST_NUMBERS} doors.</p>\n"),
        );
    }
    legend(out);
}

/// The heights at which the walls of the plans of `card` are cut, the lowest storey first.
fn cuts(card: &Card, options: &PageOptions) -> Vec<f64> {
    card.plans
        .iter()
        .map(|drawing| drawing.cut(options))
        .collect()
}

/// Whether a plan shows an inner door: the cut goes through it.
fn shown_inner(door: &InnerDoor, cut: f64) -> bool {
    door.sill < cut && cut < door.top
}

/// Half the height of a number on the plan, in metres.
const BADGE: f64 = 0.52;
/// Doors whose middles are not further apart than this are at one place: their numbers share a label.
const ONE_PLACE: f64 = 0.5;
/// How far a label stands from its door, across the leaf or the wall, and along it.
const ACROSS: [f64; 6] = [0.9, 0.7, 1.3, 1.8, 2.4, 3.0];
const ALONG: [f64; 9] = [0.0, 0.7, -0.7, 1.4, -1.4, 2.1, -2.1, 2.8, -2.8];
/// A label that stands further from its door than this has a line to it.
const LEADER: f64 = 1.1;
/// Most doors with a number on one plan; it bounds the time of the placing.
const MOST_NUMBERS: usize = 500;

/// A door of the table that the plan shows.
struct Door {
    number: usize,
    at: (f64, f64),
    /// Across the leaf or the wall; out of the building for a way in.
    dir: (f64, f64),
    inner: bool,
}

fn distance((ax, az): (f64, f64), (bx, bz): (f64, f64)) -> f64 {
    ((ax - bx) * (ax - bx) + (az - bz) * (az - bz)).sqrt()
}

/// The doors of each place, in the order of the numbers. A door joins a place only when it is near every door of it.
fn places(doors: &[Door]) -> Vec<Vec<&Door>> {
    let mut places: Vec<Vec<&Door>> = Vec::new();
    for door in doors {
        let near = places.iter_mut().find(|place| {
            place
                .iter()
                .all(|other| distance(other.at, door.at) <= ONE_PLACE)
        });
        match near {
            Some(place) => place.push(door),
            None => places.push(vec![door]),
        }
    }
    places
}

/// Where a label can stand, as factors across and along, the nearest first. A label of a way in stays inside the
/// building, so that the arrow and the height of the sill stay free; that of an inner door can take either side.
fn spots(inner: bool) -> Vec<(f64, f64)> {
    let sides: &[f64] = if inner { &[1.0, -1.0] } else { &[-1.0] };
    let mut spots: Vec<(f64, f64)> = ACROSS
        .iter()
        .flat_map(|across| {
            sides
                .iter()
                .flat_map(move |side| ALONG.iter().map(move |along| (side * across, *along)))
        })
        .collect();
    // a stable sort: the order of the lists decides between equal distances
    spots.sort_by(|a, b| (a.0 * a.0 + a.1 * a.1).total_cmp(&(b.0 * b.0 + b.1 * b.1)));
    spots
}

/// A label of the plan.
struct Label {
    x: f64,
    z: f64,
    /// Half the width in metres: a circle for one digit, longer for a longer text.
    half: f64,
    text: String,
    /// The middle of the first door of the label.
    door: (f64, f64),
}

impl Label {
    fn covers(&self, (x, z): (f64, f64)) -> bool {
        (self.x - x).abs() < self.half && (self.z - z).abs() < BADGE
    }

    fn overlaps(&self, other: &Label) -> bool {
        (self.x - other.x).abs() < self.half + other.half && (self.z - other.z).abs() < 2.0 * BADGE
    }
}

/// One label for each place: the nearest spot that overlaps no earlier label and covers no door, else the spot that
/// does so least.
fn labels(doors: &[Door]) -> Vec<Label> {
    let (outer, inner) = (spots(false), spots(true));
    let mut labels: Vec<Label> = Vec::new();
    for place in places(doors) {
        let Some(first) = place.first() else { continue };
        let numbers: Vec<String> = place.iter().map(|door| door.number.to_string()).collect();
        let text = numbers.join(", ");
        let characters = text.chars().fold(0.0, |sum, _| sum + 1.0);
        let mut label = Label {
            x: 0.0,
            z: 0.0,
            half: BADGE.max(0.19 * characters + 0.2),
            text,
            door: first.at,
        };
        let spots = if first.inner { &inner } else { &outer };
        let (dx, dz) = first.dir;
        let mut best = (usize::MAX, first.at);
        for &(across, along) in spots {
            label.x = first.at.0 + dx * across - dz * along;
            label.z = first.at.1 + dz * across + dx * along;
            let conflicts = labels.iter().filter(|old| old.overlaps(&label)).count()
                + doors.iter().filter(|door| label.covers(door.at)).count();
            if conflicts < best.0 {
                best = (conflicts, (label.x, label.z));
            }
            if conflicts == 0 {
                break;
            }
        }
        (label.x, label.z) = best.1;
        labels.push(label);
    }
    labels
}

/// The numbers of the doors of the table, on the plan.
fn overlay(shape: &BuildingShape, drawing: &Drawing, cut: f64) -> String {
    let [west, north, width, depth] = drawing.bounds;
    let (w, h) = drawing.size();
    let outer = shape.entrances.iter().map(|e| Some((e.at, e.dir, false)));
    let inner = shape
        .inner_doors
        .iter()
        .map(|d| shown_inner(d, cut).then_some((d.at, d.dir, true)));
    let doors: Vec<Door> = (1..)
        .zip(outer.chain(inner))
        .take(MOST_NUMBERS)
        .filter_map(|(number, door)| {
            door.map(|(at, dir, inner)| Door {
                number,
                at,
                dir,
                inner,
            })
        })
        .collect();
    if doors.is_empty() {
        return String::new();
    }
    let labels = labels(&doors);
    // the lines first, so that no line crosses a number
    let mut marks = String::new();
    for label in &labels {
        if distance((label.x, label.z), label.door) > LEADER {
            push(
                &mut marks,
                format_args!(
                    "<line x1=\"{:.0}\" y1=\"{:.0}\" x2=\"{:.0}\" y2=\"{:.0}\"/>",
                    label.door.0 * 100.0,
                    -label.door.1 * 100.0,
                    label.x * 100.0,
                    -label.z * 100.0,
                ),
            );
        }
    }
    for label in &labels {
        let (x, y, half) = (label.x * 100.0, -label.z * 100.0, label.half * 100.0);
        push(
            &mut marks,
            format_args!(
                "<rect x=\"{:.0}\" y=\"{:.0}\" width=\"{:.0}\" height=\"{:.0}\" rx=\"{:.0}\"/>\
                 <text x=\"{x:.0}\" y=\"{y:.0}\" dy=\".35em\">{}</text>",
                x - half,
                y - BADGE * 100.0,
                2.0 * half,
                2.0 * BADGE * 100.0,
                BADGE * 100.0,
                label.text,
            ),
        );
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

/// The rows of a table of doors. With the cuts of the plans, an inner door that no cut goes through says so.
fn door_rows(
    entrances: &[Entrance],
    inner: &[InnerDoor],
    cuts: Option<&[f64]>,
) -> Vec<Vec<String>> {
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
        let kind = if cuts.is_some_and(|cuts| !cuts.iter().any(|cut| shown_inner(d, *cut))) {
            "Inner door (not on the plan)"
        } else {
            "Inner door"
        };
        [
            kind.to_string(),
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

fn doors(out: &mut String, building: &Building, cuts: &[f64]) {
    let shape = &building.shape;
    out.push_str("<h2>Doors and openings</h2>\n");
    let corrected = building.corrected.contains(&Field::Entrances);
    push(
        out,
        format_args!(
            "<p class=\"about\">Positions in metres from the zero of the author, along the axes of the model file. The direction of a door or an \
             opening points out of the building. {}</p>\n",
            if shape.enterable {
                "At least one way in leads to a floor."
            } else {
                "No way in leads to a floor."
            }
        ),
    );
    let rows = door_rows(&shape.entrances, &shape.inner_doors, Some(cuts));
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
        // the numbers of the plan are those of the table above
        let rows = door_rows(&computed.entrances, &computed.inner_doors, None);
        table(
            out,
            "computed-doors",
            "Computed doors and openings (not numbered on the plan)",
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
    out.push_str("<h2>Measurements</h2>\n");
    let origin = if centre_of(record).is_some() {
        "The model is centred: the values of its file count from its centre, and value + centre = value from the \
         zero of the author. The plan, the pictures, the doors and the building values count from the zero of the \
         author. <code>model info</code> counts from the centre."
    } else {
        "All values count from the zero of the author."
    };
    if record.measurement.is_some() || record.whole.is_some() {
        push(out, format_args!("<p class=\"about\">{origin}</p>\n"));
    }
    out.push_str("<dl class=\"facts\">\n");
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
    let centre = centre_of(record);
    let mesh = record.measurement.unwrap_or_default();
    let boxed = |bounds: Option<Bounds>, axes: bool| {
        bounds.map_or_else(
            || "none".to_string(),
            |b| format!("{}{}", sizes(b.size(), axes), boxes(b, centre)),
        )
    };
    if record.measurement.is_some() {
        let mut visible = boxed(mesh.visual, true);
        if mesh.visual.is_some() {
            visible.push_str("<br>H is from the lowest to the highest point of the mesh.");
        }
        fact(out, "Size", visible);
        fact(out, "Collision", boxed(mesh.collision, false));
    }
    if let Some(whole) = &record.whole {
        let mut value = boxed(whole.measurement.visual, false);
        if !whole.left_out.is_empty() {
            let names: Vec<String> = whole
                .left_out
                .iter()
                .take(MOST_ITEMS)
                .map(|m| text(m).to_string())
                .collect();
            push(
                &mut value,
                format_args!("<br>Not complete, left out: {}", names.join(", ")),
            );
        }
        if whole.cut {
            value.push_str("<br>Not complete: a limit cut the proxies.");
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

/// The centre that the values of the file count from; [`None`] when they count from the zero of the author.
fn centre_of(record: &ModelRecord) -> Option<[f32; 3]> {
    let centre = record.shape.as_ref()?.center?;
    centre.iter().any(|v| v.abs() > 0.005).then_some(centre)
}

/// A point of the file, counted from the zero of the author.
fn from_zero([x, y, z]: [f32; 3], [cx, cy, cz]: [f32; 3]) -> [f32; 3] {
    [x + cx, y + cy, z + cz]
}

const FROM_ZERO: &str = "From the zero of the author";
const FROM_CENTRE: &str = "From the centre, as <code>model info</code> gives it";

/// The corners of a box, from both origins when they differ.
fn boxes(bounds: Bounds, centre: Option<[f32; 3]>) -> String {
    let Some(centre) = centre else {
        return format!(", box from {} to {}", point(bounds.min), point(bounds.max));
    };
    format!(
        "<br>{FROM_ZERO}: box from {} to {}<br>{FROM_CENTRE}: box from {} to {}",
        point(from_zero(bounds.min, centre)),
        point(from_zero(bounds.max, centre)),
        point(bounds.min),
        point(bounds.max),
    )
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

/// The value, and the computed one when it differs. A value that differs and that the correction does not set
/// follows from one that it sets.
fn compared(value: &str, computed: &str, corrected: bool, from: &str) -> String {
    match (corrected, value != computed) {
        (true, true) => format!("{value} (corrected; computed: {computed})"),
        (true, false) => format!("{value} (corrected)"),
        (false, true) => {
            format!("{value} (follows from the corrected {from}; computed: {computed})")
        }
        (false, false) => value.to_string(),
    }
}

fn building_facts(out: &mut String, building: &Building) {
    let (shape, computed) = (&building.shape, &building.computed);
    out.push_str(
        "<h2>Building</h2>\n<p class=\"about\">Positions and heights in metres from the zero of the author.</p>\n\
         <dl class=\"facts\">\n",
    );
    let has = |wanted| building.corrected.contains(&wanted);
    // what a value that the correction does not set follows from
    let from: Vec<&str> = building.corrected.iter().map(|f| field(*f)).collect();
    let from = from.join(" and ");
    fact(
        out,
        "Category",
        compared(
            building.kind.category.key(),
            computed.kind.category.key(),
            has(Field::Category),
            &from,
        ),
    );
    fact(
        out,
        "Style",
        compared(
            building.kind.style.key(),
            computed.kind.style.key(),
            has(Field::Style),
            &from,
        ),
    );
    fact(
        out,
        "Storeys",
        compared(
            &building.kind.storeys.to_string(),
            &computed.kind.storeys.to_string(),
            has(Field::Storeys),
            &from,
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
    let mut outline = outline.join(" ");
    left_out(&mut outline, shape.outline.len());
    fact(out, "Outline", outline);
    fact(
        out,
        "Highest point",
        format_args!("{} m above the zero of the author", number(shape.height)),
    );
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

/// The Roadway heights, on one line for each origin.
fn roadway(out: &mut String, shape: Option<&ModelShape>, centre: Option<[f32; 3]>) {
    out.push_str("<h2>Roadway heights</h2>\n");
    let heights = shape.map_or(&[][..], |s| &s.roadway_heights);
    if heights.is_empty() {
        out.push_str("<p>None.</p>\n");
        return;
    }
    let line = |lift: f32| {
        let values: Vec<String> = heights
            .iter()
            .take(MOST_ITEMS)
            .map(|h| number(f64::from(h + lift)))
            .collect();
        format!("y = {} m", values.join(", "))
    };
    match centre {
        Some([_, lift, _]) => push(
            out,
            format_args!(
                "<p>{FROM_ZERO}: {}</p>\n<p>{FROM_CENTRE}: {}</p>\n",
                line(lift),
                line(0.0)
            ),
        ),
        None => push(out, format_args!("<p>{FROM_ZERO}: {}</p>\n", line(0.0))),
    }
    left_out(out, heights.len());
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
                text(&short(&class.display_name, MOST_TEXT)).to_string(),
                text(&short(&class.description, MOST_TEXT)).to_string(),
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
    let centre = centre_of(record);
    roadway(out, shape, centre);
    let points = shape.map_or_else(Vec::new, |s| {
        s.memory_points
            .iter()
            .map(|(name, at)| {
                let mut row = vec![text(name).to_string()];
                if let Some(centre) = centre {
                    let from: Vec<[f32; 3]> = at.iter().map(|&at| from_zero(at, centre)).collect();
                    row.push(points(&from));
                }
                row.push(points(at));
                row
            })
            .collect()
    });
    let heads: &[&str] = if centre.is_some() {
        &["Name", "From the zero of the author (x, y, z)", FROM_CENTRE]
    } else {
        &["Name", "Position from the zero of the author (x, y, z)"]
    };
    section(out, "memory", "Memory points", heads, points);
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

fn drawing_of(path: String, plan: &Plan, storey: Option<(usize, f64)>) -> Drawing {
    let ((west, south), (east, north)) = plan.bounds();
    Drawing {
        path,
        bounds: [west, north, east - west, north - south],
        storey,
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

/// The text with the characters of [`is_deceptive`], such as the bidirectional ones, as `\u{..}`.
fn visible(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if is_deceptive(c) {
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

/// The name of the file of a page: the file name with `[a-z0-9_]`, cut after [`SLUG_STEM`] characters, then `_` and
/// the 40 hex digits of the SHA-1 of the path in lower case. With `again` above 0, the SHA-1 is also of that
/// number, for a path whose name another page has.
fn slug(path: &str, again: usize) -> String {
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
    let hash = match again {
        0 => sha1_hex(lower.as_bytes()),
        _ => sha1_hex(format!("{lower}\0{again}").as_bytes()),
    };
    format!("{stem}_{hash}")
}

/// The first `most` characters of the text, with a note when there are more.
fn short(value: &str, most: usize) -> String {
    match value.char_indices().nth(most) {
        Some((cut, _)) => format!("{} (cut)", value.get(..cut).unwrap_or_default()),
        None => value.to_string(),
    }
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

/// Most points of one selection on the page of a model. A mod can have thousands of models, each with the most
/// points that a shape keeps.
const MOST_POINTS: usize = 20;

/// The points of a selection, `(x, y, z), (x, y, z)`, at most [`MOST_POINTS`] of them.
fn points(at: &[[f32; 3]]) -> String {
    let shown = at.len().min(MOST_POINTS);
    let mut text = at
        .iter()
        .take(shown)
        .map(|&at| point(at))
        .collect::<Vec<_>>()
        .join(", ");
    if shown < at.len() {
        text = format!("{text} ... {} more", at.len() - shown);
    }
    text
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
