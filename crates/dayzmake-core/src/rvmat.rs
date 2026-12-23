//! Reading `.rvmat` materials: the stages of a material and the colour of a procedural texture.
//!
//! [`Rvmat::read`] reads a material, in text form or rapified, through the config
//! reader. The root entries whose name starts with `Stage` are the stages of the material, in file order.
//! Each stage gives its `texture`, its `uvSource` and its `uvTransform`. A stage that has no `uvSource` or
//! `uvTransform` of its own takes it from the `TexGen` class that its `texGen` names, or from a class that
//! this one inherits. [`Rvmat::pixel_shader`] is the `PixelShaderID`.
//! [`procedural_colour`] gives the colour that a procedural texture such as
//! `#(argb,8,8,3)color(0.5,0.5,0.5,1,CO)` names.
//!
//! The input is untrusted. The limits of the config readers apply (nesting depth, entry budget, size of the
//! input) and a material above the size limit of this module is refused before it is read. A text material
//! never reaches the file system: an `#include` is an error, not a file access.
//!
//! # Example
//!
//! ```
//! use std::io::Cursor;
//!
//! use dayzmake_core::rvmat::{Rvmat, procedural_colour};
//!
//! let text = "class Stage1 { texture = \"a.paa\"; uvSource = \"tex\"; };";
//! let rvmat = Rvmat::read(&mut Cursor::new(text.as_bytes()))?;
//! assert_eq!(rvmat.stages.len(), 1);
//! assert_eq!(rvmat.stages[0].texture, "a.paa");
//! assert_eq!(
//!     procedural_colour("#(argb,8,8,3)color(0.5,0.5,0.5,1,CO)"),
//!     Some([0.5, 0.5, 0.5, 1.0])
//! );
//! # Ok::<(), std::io::Error>(())
//! ```

use std::io::{Error, Read, Seek, SeekFrom};

use crate::config::{Config, ConfigArrayElement, ConfigClass, ConfigEntry};
use crate::error::ErrorExt;
use crate::preprocess::{IncludeFolders, MemoryIncludes};
use crate::warning::Warnings;

/// Largest material file that is read. A material of the game files is a few kilobytes.
const MAX_RVMAT_BYTES: u64 = 1024 * 1024;

/// Start of the name of a stage class, compared without case.
const STAGE: &str = "Stage";

/// Name of the entry that holds the texture of a stage.
const TEXTURE: &str = "texture";

/// Name of the entry that holds the UV source of a stage.
const UV_SOURCE: &str = "uvSource";

/// Name of the entry that holds the pixel shader.
const PIXEL_SHADER: &str = "PixelShaderID";

/// Name of the entry of a stage that names its `TexGen` class.
const TEX_GEN: &str = "texGen";

/// Name of the class that holds the UV transform.
const UV_TRANSFORM: &str = "uvTransform";

/// Most classes of a `TexGen` that are looked at: its own and those it inherits.
const MAX_TEX_GEN_DEPTH: usize = 8;

/// Format tag of a procedural colour texture.
const ARGB: &str = "argb";

/// Name of a procedural colour texture.
const COLOR: &str = "color";

/// How a stage maps a UV set onto its texture: the matrix of `uvTransform`.
///
/// The texture coordinates are `u' = aside[0] u + up[0] v + pos[0]` and
/// `v' = aside[1] u + up[1] v + pos[1]`. The vector `dir` multiplies a third coordinate, which is 0.
///
/// Two transforms are equal when their values have the same bits.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct UvTransform {
    /// The image of the u axis.
    pub aside: [f32; 3],
    /// The image of the v axis.
    pub up: [f32; 3],
    /// The image of the third axis.
    pub dir: [f32; 3],
    /// The offset.
    pub pos: [f32; 3],
}

impl UvTransform {
    /// The transform that changes nothing.
    pub const IDENTITY: UvTransform = UvTransform {
        aside: [1.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        dir: [0.0, 0.0, 1.0],
        pos: [0.0, 0.0, 0.0],
    };

    /// The transform of these four vectors.
    #[must_use]
    pub fn new(aside: [f32; 3], up: [f32; 3], dir: [f32; 3], pos: [f32; 3]) -> Self {
        UvTransform {
            aside,
            up,
            dir,
            pos,
        }
    }

    pub(crate) fn bits(&self) -> [u32; 12] {
        let mut bits = [0; 12];
        let values = [self.aside, self.up, self.dir, self.pos];
        for (bit, value) in bits.iter_mut().zip(values.iter().flatten()) {
            *bit = value.to_bits();
        }
        bits
    }
}

impl Default for UvTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl PartialEq for UvTransform {
    fn eq(&self, other: &Self) -> bool {
        self.bits() == other.bits()
    }
}

impl Eq for UvTransform {}

/// A material: the stages it runs, in file order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Rvmat {
    /// The stages of the material, in file order: the `Stage1`, `Stage2`, … classes.
    pub stages: Vec<RvmatStage>,
    /// The `PixelShaderID`, for example `Super` or `Multi`; empty if the file has none.
    pub pixel_shader: String,
}

impl Rvmat {
    /// A material with no stages.
    #[must_use]
    pub fn new() -> Self {
        Rvmat {
            stages: Vec::new(),
            pixel_shader: String::new(),
        }
    }

    /// Reads a material from `input`, in text form or rapified.
    ///
    /// A text material is preprocessed the way a config is, so macros work. An `#include` is an error: the
    /// reader never opens a file for it.
    ///
    /// # Errors
    ///
    /// Fails for input that is neither a text nor a rapified config, for a file above the size limit and for
    /// every syntax, nesting or limit error of the config readers.
    pub fn read<R: Read + Seek>(input: &mut R) -> Result<Rvmat, Error> {
        let start = input.stream_position()?;
        let end = input.seek(SeekFrom::End(0))?;
        let len = end.saturating_sub(start);
        if len > MAX_RVMAT_BYTES {
            return Err(error!(
                "The material is {len} bytes long; the limit is {MAX_RVMAT_BYTES}."
            ));
        }
        input.seek(SeekFrom::Start(start))?;

        // An empty in-memory include source: an `#include` fails instead of opening a file.
        let folders = IncludeFolders::new(Vec::new()).with_memory(MemoryIncludes::default());
        // The preprocessor warns about for example an unterminated comment. This interface returns no
        // warnings, so they stay in this local sink.
        let mut warnings = Warnings::new();
        let config = Config::read_in(input, None, &folders, &mut warnings)
            .prepend_error("Failed to read the material:")?;

        let mut stages = Vec::new();
        for (name, entry) in config.root().entries() {
            let ConfigEntry::ClassEntry(class) = entry else {
                continue;
            };
            let is_stage = name
                .get(..STAGE.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(STAGE));
            if is_stage {
                let chain = tex_gen_chain(config.root(), class);
                let classes = || std::iter::once(class).chain(chain.iter().copied());
                let uv_source = classes()
                    .map(|class| string_field(class, UV_SOURCE))
                    .find(|source| !source.is_empty())
                    .unwrap_or_default();
                let transform = classes().find_map(uv_transform).unwrap_or_default();
                let mut stage = RvmatStage::new(name, string_field(class, TEXTURE), uv_source);
                stage.transform = transform;
                stages.push(stage);
            }
        }
        Ok(Rvmat {
            stages,
            pixel_shader: string_field(config.root(), PIXEL_SHADER),
        })
    }
}

/// One stage of a material.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct RvmatStage {
    /// Name of the class in the file, for example `Stage1`.
    pub name: String,
    /// The texture of the stage: a file name or a procedural texture; empty if the stage has none.
    pub texture: String,
    /// The UV source of the stage, for example `tex` or `tex1`, from the stage or its `texGen`; empty if
    /// neither has one.
    pub uv_source: String,
    /// The UV transform of the stage, from the stage or its `texGen`.
    pub transform: UvTransform,
}

impl RvmatStage {
    /// The stage `name`, with the texture `texture` and the UV source `uv_source`.
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        texture: impl Into<String>,
        uv_source: impl Into<String>,
    ) -> Self {
        RvmatStage {
            name: name.into(),
            texture: texture.into(),
            uv_source: uv_source.into(),
            transform: UvTransform::IDENTITY,
        }
    }
}

/// The text of the string entry `name` of `class`, or an empty string if the class has no such entry.
fn string_field(class: &ConfigClass, name: &str) -> String {
    match class.get(name) {
        Some(ConfigEntry::StringEntry(text)) => text.clone(),
        _ => String::new(),
    }
}

/// The `TexGen` class that `stage` names, then the classes that it inherits.
fn tex_gen_chain<'a>(root: &'a ConfigClass, stage: &ConfigClass) -> Vec<&'a ConfigClass> {
    let number = match stage.get(TEX_GEN) {
        Some(ConfigEntry::IntEntry(number)) => number.to_string(),
        Some(ConfigEntry::StringEntry(text)) => text.trim().to_owned(),
        _ => return Vec::new(),
    };
    let mut name = format!("TexGen{number}");
    let mut chain = Vec::new();
    while chain.len() < MAX_TEX_GEN_DEPTH {
        let Some(ConfigEntry::ClassEntry(class)) = root.get(&name) else {
            break;
        };
        chain.push(class);
        let Some(parent) = class.parent() else {
            break;
        };
        parent.clone_into(&mut name);
    }
    chain
}

/// The `uvTransform` of `class`; a vector that is missing or is not three finite numbers is that of the
/// identity.
fn uv_transform(class: &ConfigClass) -> Option<UvTransform> {
    let Some(ConfigEntry::ClassEntry(class)) = class.get(UV_TRANSFORM) else {
        return None;
    };
    let identity = UvTransform::IDENTITY;
    let vector = |name: &str, other: [f32; 3]| vector_field(class, name).unwrap_or(other);
    Some(UvTransform::new(
        vector("aside", identity.aside),
        vector("up", identity.up),
        vector("dir", identity.dir),
        vector("pos", identity.pos),
    ))
}

/// The array `name` of `class` as three finite numbers.
fn vector_field(class: &ConfigClass, name: &str) -> Option<[f32; 3]> {
    let Some(ConfigEntry::ArrayEntry(array)) = class.get(name) else {
        return None;
    };
    let [first, second, third] = array.elements() else {
        return None;
    };
    let number = |element: &ConfigArrayElement| match element {
        ConfigArrayElement::FloatElement(value) => value.is_finite().then_some(*value),
        ConfigArrayElement::IntElement(value) => value.to_string().parse().ok(),
        ConfigArrayElement::StringElement(text) => finite_number(text),
        _ => None,
    };
    Some([number(first)?, number(second)?, number(third)?])
}

/// The colour of the procedural texture `texture`, if it is `#(argb,W,H,M)color(r,g,b,a[,tag])`.
///
/// The format, the name of the function, the tag after the four values and the spaces between the parts
/// do not matter. The width, the height and the mipmap count do not change the colour.
///
/// Returns [`None`] for a value that is missing or is not a finite number and for every other procedural
/// texture, for example `#(ai,64,64,1)fresnel(1.3,7)`.
///
/// # Example
///
/// ```
/// use dayzmake_core::rvmat::procedural_colour;
///
/// assert_eq!(
///     procedural_colour("#(argb,8,8,3)color(0.5,0.5,0.5,1,CO)"),
///     Some([0.5, 0.5, 0.5, 1.0])
/// );
/// assert_eq!(procedural_colour("#(ai,64,64,1)fresnel(1.3,7)"), None);
/// ```
#[must_use]
pub fn procedural_colour(texture: &str) -> Option<[f32; 4]> {
    let rest = texture.trim().strip_prefix('#')?.trim_start();
    let rest = rest.strip_prefix('(')?;
    // The four header fields. Width, height and mipmap count are not used, but all four are needed.
    let close = rest.find(')')?;
    let mut fields = rest.get(..close)?.split(',');
    if !fields.next()?.trim().eq_ignore_ascii_case(ARGB) {
        return None;
    }
    for _ in 0..3 {
        if fields.next()?.trim().is_empty() {
            return None;
        }
    }
    if fields.next().is_some() {
        return None;
    }
    let rest = rest.get(close + 1..)?.trim_start();
    if !rest.get(..COLOR.len())?.eq_ignore_ascii_case(COLOR) {
        return None;
    }
    let rest = rest.get(COLOR.len()..)?.trim_start().strip_prefix('(')?;
    let close = rest.find(')')?;
    let mut values = rest.get(..close)?.split(',');
    let mut colour = [0.0_f32; 4];
    for component in &mut colour {
        *component = finite_number(values.next()?)?;
    }
    // An optional tag follows the four values, and nothing else does.
    match values.next() {
        Some(tag) if !tag.trim().is_empty() => {}
        Some(_) => return None,
        None => {}
    }
    if values.next().is_some() {
        return None;
    }
    if !rest.get(close + 1..)?.trim().is_empty() {
        return None;
    }
    Some(colour)
}

/// The finite number that `text` holds.
fn finite_number(text: &str) -> Option<f32> {
    let value: f32 = text.trim().parse().ok()?;
    value.is_finite().then_some(value)
}
