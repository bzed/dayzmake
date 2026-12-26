//! `dayzmake model plan`: the floor plan of one model as SVG or PNG. The plan and its picture come from
//! `dayzmake-core`; this module finds the model and checks the options. A model of the game or of a mod has its
//! shipped correction, a loose file has none.

use std::io::{Cursor, Error};
use std::path::Path;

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
    /// The height of the cut in metres; 1.2 without it.
    pub cut: Option<&'a str>,
    /// The width and height of a PNG in pixels.
    pub size: Option<&'a str>,
    /// The background of a PNG, `light` or `dark`; light without it.
    pub background: Option<&'a str>,
}

/// The checked options of a plan.
#[derive(Debug, Clone)]
pub struct Request {
    plan: PlanOptions,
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
        let mut plan = PlanOptions::default();
        if let Some(cut) = args.cut {
            // NaN is not in the range
            let metres = cut
                .parse::<f64>()
                .ok()
                .filter(|metres| metres.abs() <= MAX_CUT_M)
                .ok_or_else(|| {
                    error!(
                        "the cut must be a number of metres from -{MAX_CUT_M} to {MAX_CUT_M}, not \"{}\"",
                        printable(cut)
                    )
                })?;
            plan = plan.with_cut(metres);
        }
        let side = picture_side(args.size)?;
        let picture =
            RenderOptions::new(side, side, None).with_theme(background_theme(args.background)?);
        picture.check()?;
        Ok(Self { plan, picture, svg })
    }
}

/// The plan of a model.
pub struct Drawn {
    plan: Plan,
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

    /// The bytes of the target: SVG or PNG, as its extension says.
    ///
    /// # Errors
    ///
    /// The errors of [`Drawn::png`].
    pub fn file(&self) -> Result<Vec<u8>, Error> {
        if self.request.svg {
            Ok(self.plan.to_svg().into_bytes())
        } else {
            self.png()
        }
    }

    /// The plan as a PNG picture.
    ///
    /// # Errors
    ///
    /// Returns an error when the plan has too much to draw.
    pub fn png(&self) -> Result<Vec<u8>, Error> {
        let picture = render_plan(&self.plan, &self.request.picture)
            .map_err(|why| error!("cannot draw the plan of {}: {why}", printable(&self.model)))?;
        let mut png = Cursor::new(Vec::new());
        picture
            .write_to(&mut png, ImageFormat::Png)
            .map_err(|why| error!("cannot encode the picture: {why}"))?;
        Ok(png.into_inner())
    }

    /// The lines of the text answer.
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

/// The plan of the model in `bytes`, with the entrances and the rectangle when it is a building, else with why it
/// has none. With `corrections`, the building has the correction of `model`, by the rule of a sheet. The second
/// value is the lines that say this.
fn plan_of(
    bytes: &[u8],
    model: &str,
    options: &PlanOptions,
    corrections: Option<&Corrections>,
) -> Result<(Plan, Vec<String>), Error> {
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
    let marks = shape
        .as_ref()
        .map_or_else(Vec::new, |shape| marks_of(shape, options.cut));
    let rect = shape.as_ref().map(|shape| &shape.rect);
    let plan = Plan::new(&meshes, rect, &marks, options).map_err(failed)?;
    if shape.is_none() {
        let why = if meshes.collision.has_components() {
            NO_BUILDING
        } else {
            NO_COMPONENTS
        };
        notes.push(why.to_string());
    }
    Ok((plan, notes))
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
    let (plan, lines) = plan_of(&bytes, &model, &request.plan, corrections.as_ref())?;
    Ok(Drawn {
        plan,
        lines,
        request: request.clone(),
        model,
        header,
        reversed,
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
        let (plan, notes) = plan_of(&bytes, MODEL, &PlanOptions::default(), corrections).unwrap();
        (plan.to_svg(), notes)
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
