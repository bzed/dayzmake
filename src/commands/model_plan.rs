//! `dayzmake model plan`: the floor plan of one model as SVG or PNG, or one plan for each of its storeys. The plans
//! and their pictures come from `dayzmake-core`; this module finds the model and checks the options. A model of the
//! game or of a mod has its shipped correction, a loose file has none.

use std::io::{Cursor, Error};
use std::path::{Path, PathBuf};

use super::model::{
    LANGUAGE, background_theme, is_loose, names_class, picture_side, resolve, several_classes,
};
use crate::api::ApiContext;
use crate::api::models::{Loaded, load_catalogue};
use dayzmake_core::building::{
    Building, CorrectionOptions, CorrectionState, Corrections, Field, Meshes, apply_correction,
    building_shape, fingerprint,
};
use dayzmake_core::error;
use dayzmake_core::error::printable;
use dayzmake_core::image::ImageFormat;
use dayzmake_core::index::catalogue::model_key;
use dayzmake_core::measure::read_model_file;
use dayzmake_core::plan::{Plan, PlanOptions, marks_of};
use dayzmake_core::render::{Assets, LookupAssets, RenderOptions, render_plan};
use dayzmake_core::warning::WarningSink;

/// A cut farther from the zero than this is a mistake, in metres.
const MAX_CUT_M: f64 = 1000.0;

/// The notes of a plan without doors. The numbers are those of `building_shape`.
const NO_COMPONENTS: &str = "No doors:   the Geometry LOD has no selections Component01, Component02, ... with \
     faces, so doors are not searched.";
const NO_BUILDING: &str = "No doors:   no building, so doors are not searched. A building has a body of at least \
     9 m2 between 0.3 and 2.5 m over the zero, reaches 1.8 m over the zero and is at most 300 m long, wide and high.";

/// The options of a plan as the user gives them.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlanArgs<'a> {
    /// The height of the cut in metres, or `all` for one plan for each storey; the lowest storey without it.
    pub cut: Option<&'a str>,
    /// The width and height of a PNG in pixels.
    pub size: Option<&'a str>,
    /// The background of a PNG, `light` or `dark`; light without it.
    pub background: Option<&'a str>,
}

/// Which storeys get a plan.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Cut {
    /// One plan, at the first storey of the model: 1.2 m over its lowest floor.
    Lowest,
    /// One plan, at this height over the zero.
    At(f64),
    /// One plan for each storey of the model.
    All,
}

/// The checked options of a plan.
#[derive(Debug, Clone)]
pub struct Request {
    /// The layers drawn, and the cut of a model without a floor.
    plan: PlanOptions,
    cut: Cut,
    picture: RenderOptions,
    /// The target is an SVG file.
    svg: bool,
}

impl Request {
    /// Checks the options for a plan that goes into `target`. Without a target, the plan is a PNG picture.
    ///
    /// # Errors
    ///
    /// Returns an error for a target that does not end in `.svg` or `.png`, a bad cut, size or background, and a
    /// size or background for an SVG target.
    pub fn new(target: Option<&Path>, args: PlanArgs<'_>) -> Result<Self, Error> {
        let svg = match target {
            None => false,
            Some(target) => {
                let is = |wanted| {
                    target
                        .extension()
                        .is_some_and(|extension| extension.eq_ignore_ascii_case(wanted))
                };
                if !is("svg") && !is("png") {
                    return Err(error!("the target must end in .svg or .png"));
                }
                is("svg")
            }
        };
        if svg && (args.size.is_some() || args.background.is_some()) {
            return Err(error!(
                "the size and the background are for a .png target only"
            ));
        }
        let plan = PlanOptions::default();
        let cut = match args.cut {
            None => Cut::Lowest,
            Some(cut) if cut.eq_ignore_ascii_case("all") => Cut::All,
            Some(cut) => {
                // NaN is not in the range
                let metres = cut
                    .parse::<f64>()
                    .ok()
                    .filter(|metres| metres.abs() <= MAX_CUT_M)
                    .ok_or_else(|| {
                        error!(
                            "the cut must be \"all\" or a number of metres from -{MAX_CUT_M} to {MAX_CUT_M}, \
                             not \"{}\"",
                            printable(cut)
                        )
                    })?;
                Cut::At(metres)
            }
        };
        let side = picture_side(args.size)?;
        let picture =
            RenderOptions::new(side, side, None).with_theme(background_theme(args.background)?);
        picture.check()?;
        Ok(Self {
            plan,
            cut,
            picture,
            svg,
        })
    }
}

/// The plan of one storey: the height of its cut and the plan.
struct Storey {
    cut: f64,
    plan: Plan,
}

/// The plans of a model and what the answer says about them.
struct Plans {
    /// The plans, the lowest storey first.
    storeys: Vec<Storey>,
    /// The cuts of all storeys of the model, also of those without a plan.
    cuts: Vec<f64>,
    /// The lines about the correction of the model, and about a plan without doors and rectangle.
    notes: Vec<String>,
}

/// The plan of a model, or the plans of its storeys.
pub struct Drawn {
    /// The plans, the lowest storey first.
    storeys: Vec<Storey>,
    /// The cuts of all storeys of the model, also of those without a plan.
    cuts: Vec<f64>,
    request: Request,
    /// The model: its path in the game or the mod, or the name of a loose file.
    pub model: String,
    /// What was read, one line for each source, as for `-v`.
    pub header: Vec<String>,
    /// The game turns the named class by 180 degrees.
    reversed: bool,
    /// The lines about the correction of the model, and why the plan has no doors and no rectangle.
    lines: Vec<String>,
}

impl Drawn {
    /// The width and height of [`Drawn::png`] in pixels.
    #[must_use]
    pub fn side(&self) -> u32 {
        self.request.picture.width
    }

    /// True when the target is an SVG file.
    #[must_use]
    pub fn is_svg(&self) -> bool {
        self.request.svg
    }

    /// The number of plans: one for each storey with `--cut all`, and one otherwise.
    #[must_use]
    pub fn storeys(&self) -> usize {
        self.storeys.len()
    }

    /// The height at which the walls of the plan at `at` are cut, the lowest storey first.
    #[must_use]
    pub fn cut(&self, at: usize) -> Option<f64> {
        self.storeys.get(at).map(|storey| storey.cut)
    }

    /// The bytes of the plan at `at`: SVG or PNG, as the target says.
    ///
    /// # Errors
    ///
    /// The errors of [`Drawn::png`], and one when the answer has no plan at `at`.
    pub fn file(&self, at: usize) -> Result<Vec<u8>, Error> {
        if self.request.svg {
            let storey = self
                .storeys
                .get(at)
                .ok_or_else(|| error!("the answer has no plan {at}"))?;
            Ok(storey.plan.to_svg().into_bytes())
        } else {
            self.png(at)
        }
    }

    /// The plan at `at` as a PNG picture.
    ///
    /// # Errors
    ///
    /// Returns an error when the plan has too much to draw, and one when the answer has no plan at `at`.
    pub fn png(&self, at: usize) -> Result<Vec<u8>, Error> {
        let storey = self
            .storeys
            .get(at)
            .ok_or_else(|| error!("the answer has no plan {at}"))?;
        let picture = render_plan(&storey.plan, &self.request.picture)
            .map_err(|why| error!("cannot draw the plan of {}: {why}", printable(&self.model)))?;
        let mut png = Cursor::new(Vec::new());
        picture
            .write_to(&mut png, ImageFormat::Png)
            .map_err(|why| error!("cannot encode the picture: {why}"))?;
        Ok(png.into_inner())
    }

    /// The path of the plan at `at`, when the target is `target`: the target itself for one plan, else
    /// `<stem>-storey-<number>.<extension>` next to it.
    #[must_use]
    pub fn path(&self, target: &Path, at: usize) -> PathBuf {
        if self.storeys.len() < 2 {
            return target.to_path_buf();
        }
        let stem = target
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("plan");
        let extension = target
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("svg");
        target.with_file_name(format!(
            "{stem}-storey-{}.{extension}",
            at.saturating_add(1)
        ))
    }

    /// The lines of the text answer: the turned class, the correction and the plans without doors, then the
    /// storeys of the model.
    #[must_use]
    pub fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.reversed {
            notes.extend([
                "Turned:     placed by class name, the game turns it by 180 degrees (reversed = 1)."
                    .to_string(),
                "            The plan has the axes of the model file, not those of the game."
                    .to_string(),
            ]);
        }
        notes.extend(self.lines.iter().cloned());
        if self.cuts.len() > 1 {
            let cuts: Vec<String> = self.cuts.iter().map(|cut| format!("{cut:.2} m")).collect();
            let list = match cuts.split_last() {
                Some((end, rest)) if !rest.is_empty() => format!("{} and {end}", rest.join(", ")),
                _ => cuts.join(", "),
            };
            notes.push(format!(
                "Storeys:    {}, the walls cut at {list}",
                self.cuts.len()
            ));
        }
        notes
    }
}

/// The path of the one model that `name` names, and whether `name` is a class that the game turns.
fn model_of(loaded: &Loaded, name: &str) -> Result<(String, bool), Error> {
    let found = resolve(loaded, name)?;
    let first = found.first().ok_or_else(|| error!("nothing found"))?;
    let model = model_key(&first.model);
    if found.iter().any(|entry| model_key(&entry.model) != model) {
        return Err(several_classes(name, &found));
    }
    let turned = found.iter().all(|entry| names_class(name, entry))
        && found.iter().any(|entry| entry.reversed);
    Ok((first.model.clone(), turned))
}

/// The plans of the model in `bytes`, with the entrances and the rectangle when it is a building, else with why it
/// has none. With `corrections`, the building has the correction of `model`, by the rule of a sheet. The notes say
/// this, and how many storeys the model has.
fn plan_of(
    bytes: &[u8],
    model: &str,
    request: &Request,
    corrections: Option<&Corrections>,
) -> Result<Plans, Error> {
    let shown = printable(model);
    let failed = |why: Error| error!("cannot draw the plan of {shown}: {why}");
    let meshes = Meshes::read(bytes)
        .map_err(failed)?
        .ok_or_else(|| error!("{shown} has no Geometry LOD, so it has no plan"))?;
    let shape = building_shape(&meshes).map_err(failed)?;
    let mut notes = Vec::new();
    let shape = shape.map(|shape| {
        let Some(correction) = corrections.and_then(|all| all.get(model)) else {
            return shape;
        };
        let applied =
            CorrectionOptions::default().with_correction(correction, fingerprint(&meshes));
        let building = apply_correction(model, shape, &applied);
        notes.push(corrected(&building));
        building.shape
    });
    // one plan for each storey that the cut asks for: 1.2 m over the floor of a storey
    let cuts = request.plan.storey_cuts(&meshes, shape.as_ref());
    let drawn = match request.cut {
        Cut::All => cuts.clone(),
        Cut::At(at) => vec![at],
        Cut::Lowest => cuts.first().copied().map_or_else(Vec::new, |cut| vec![cut]),
    };
    let rect = shape.as_ref().map(|shape| &shape.rect);
    let mut storeys: Vec<Storey> = Vec::with_capacity(drawn.len());
    for cut in drawn {
        let marks = shape
            .as_ref()
            .map_or_else(Vec::new, |shape| marks_of(shape, cut));
        let options = request.plan.clone().with_cut(cut);
        let plan = Plan::new(&meshes, rect, &marks, &options).map_err(failed)?;
        storeys.push(Storey { cut, plan });
    }
    if shape.is_none() {
        let why = if meshes.collision.has_components() {
            NO_BUILDING
        } else {
            NO_COMPONENTS
        };
        notes.push(why.to_string());
    }
    Ok(Plans {
        storeys,
        cuts,
        notes,
    })
}

/// The line about the correction of a building.
fn corrected(building: &Building) -> String {
    let fields: Vec<&str> = building
        .corrected
        .iter()
        .map(|field| match field {
            Field::Category => "category",
            Field::Style => "style",
            Field::Storeys => "storeys",
            Field::Entrances => "entrances",
            Field::Exclusion => "exclusion",
            _ => "another value",
        })
        .collect();
    let fields = if fields.is_empty() {
        "nothing".to_string()
    } else {
        fields.join(", ")
    };
    if building.correction == CorrectionState::Outdated {
        format!(
            "Corrected:  {fields}. The shipped correction is for another version of the model: its \
             entrances and storeys do not count."
        )
    } else {
        format!("Corrected:  {fields} (shipped correction).")
    }
}

/// `dayzmake model plan`: the plan of a class, a model path or a loose `.p3d` file. A loose file needs no
/// DayZ install.
///
/// # Errors
///
/// Returns an error for an unknown name, a model that does not read or has no Geometry LOD, and when the
/// catalogue cannot be loaded.
pub fn plan(
    ctx: &ApiContext,
    name: &str,
    request: &Request,
    verbose: bool,
    warnings: &mut dyn WarningSink,
) -> Result<Drawn, Error> {
    let mut header = Vec::new();
    // a loose file is not a model of the game, whatever its name is
    let mut corrections = None;
    let (model, bytes, reversed) = if is_loose(name) {
        let bytes =
            read_model_file(Path::new(name)).map_err(|why| error!("{}: {why}", printable(name)))?;
        (name.to_string(), bytes, false)
    } else {
        let loaded = load_catalogue(ctx, LANGUAGE, verbose, &mut header, warnings)?;
        let (model, reversed) = model_of(&loaded, name)?;
        let bytes = LookupAssets::new(&loaded.files, loaded.roots.clone())
            .read(&model)
            .unwrap_or_else(|| Err(error!("model not found")))
            .map_err(|why| error!("cannot draw the plan of {}: {why}", printable(&model)))?;
        corrections = Some(Corrections::shipped()?);
        (model, bytes, reversed)
    };
    let Plans {
        storeys,
        cuts,
        notes,
    } = plan_of(&bytes, &model, request, corrections.as_ref())?;
    Ok(Drawn {
        storeys,
        cuts,
        request: request.clone(),
        model,
        header,
        reversed,
        lines: notes,
    })
}

#[cfg(test)]
#[path = "../../crates/dayzmake-core/tests/support/house.rs"]
mod house;
#[cfg(test)]
#[path = "../../crates/dayzmake-core/tests/support/house_mlod.rs"]
mod house_mlod;

#[cfg(test)]
mod tests {
    use super::*;

    const MODEL: &str = r"dz\structures\residential\houses\a.p3d";

    fn corrections(version: &str, lines: &str) -> Corrections {
        Corrections::parse(&format!(
            "[model.'{MODEL}']\nmade_for = [{{ fingerprint = \"{version}\", build = \"b\" }}]\n{lines}\n"
        ))
        .unwrap()
    }

    /// The SVG and the notes of the synthetic house with `corrections`.
    fn planned(corrections: Option<&Corrections>) -> (String, Vec<String>) {
        let bytes = super::house_mlod::mlod(&super::house::house());
        let request = Request::new(None, PlanArgs::default()).unwrap();
        let plans = plan_of(&bytes, MODEL, &request, corrections).unwrap();
        let first = plans
            .storeys
            .first()
            .expect("the plan of the ground storey");
        (first.plan.to_svg(), plans.notes)
    }

    #[test]
    fn a_correction_of_the_catalogue_changes_the_plan() {
        let bytes = super::house_mlod::mlod(&super::house::house());
        let version = fingerprint(&Meshes::read(&bytes).unwrap().unwrap()).to_string();
        let lines = "entrances = [{ at = [0, 9], dir = [0, 1], width = 2, kind = \"opening\" }]";

        let (computed, notes) = planned(None);
        assert!(
            computed.contains("class=\"door\"") && notes.is_empty(),
            "{notes:?}"
        );

        let (current, notes) = planned(Some(&corrections(&version, lines)));
        assert!(!current.contains("class=\"door\""), "the door is gone");
        assert!(current.contains("class=\"opening\""));
        assert_eq!(notes, ["Corrected:  entrances (shipped correction)."]);

        let other = "1:0000000000000000000000000000000000000001";
        let (outdated, notes) = planned(Some(&corrections(other, lines)));
        assert_eq!(outdated, computed);
        assert_eq!(
            notes,
            [
                "Corrected:  nothing. The shipped correction is for another version of the model: \
              its entrances and storeys do not count."
            ]
        );

        let (excluded, notes) = planned(Some(&corrections(&version, "exclude = true")));
        assert_eq!(excluded, computed, "an excluded model is still drawn");
        assert_eq!(notes, ["Corrected:  exclusion (shipped correction)."]);
    }
}
