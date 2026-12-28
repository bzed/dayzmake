//! The values of the options of `model edit`, as text.

use std::io::Error;

use dayzmake_core::error;
use dayzmake_core::error::printable;
use dayzmake_core::p3d::{LodKind, Movement};

/// The longest name and the longest value of a property that `model edit` sets.
///
/// The field of the file has 64 bytes and keeps the last one for the end of the text. Core accepts
/// 63 bytes, but other tools cut them, so the command refuses a longer one before the edit. The
/// check rule `model-long-property` of core `p3d::check::names` finds such a property in a model.
pub(super) const PROPERTY_LIMIT: usize = 62;

/// A name with a position.
pub(super) type Placed<'a> = (&'a str, [f32; 3]);

/// A number that is finite as an `f32`.
pub(super) fn number(value: &str) -> Option<f32> {
    value.trim().parse::<f32>().ok().filter(|n| n.is_finite())
}

/// Three numbers `x,y,z`, in metres.
pub(super) fn position(value: &str) -> Option<[f32; 3]> {
    let mut numbers = value.split(',').map(number);
    let position = [numbers.next()??, numbers.next()??, numbers.next()??];
    numbers.next().is_none().then_some(position)
}

/// Splits `name=x,y,z` at the last `=`.
pub(super) fn placed<'a>(value: &'a str, argument: &str) -> Result<Placed<'a>, Error> {
    value
        .rsplit_once('=')
        .and_then(|(name, position_text)| position(position_text).map(|p| (name, p)))
        .ok_or_else(|| {
            error!(
                "{argument} must be a name, \"=\" and three numbers x,y,z, not \"{}\"",
                printable(value)
            )
        })
}

/// A name with the position of each of its points.
pub(super) type Points<'a> = (&'a str, Vec<[f32; 3]>);

/// Splits `name=x,y,z[;x,y,z]...` at the last `=`.
pub(super) fn placed_points<'a>(value: &'a str, argument: &str) -> Result<Points<'a>, Error> {
    value
        .rsplit_once('=')
        .and_then(|(name, rest)| {
            let positions = rest.split(';').map(position).collect::<Option<Vec<_>>>()?;
            Some((name, positions))
        })
        .ok_or_else(|| {
            error!(
                "{argument} must be a name, \"=\" and the positions x,y,z, separated by \";\", not \"{}\"",
                printable(value)
            )
        })
}

/// The two directions of an attached model: forward and up, each `x,y,z`.
pub(super) type Directions = ([f32; 3], [f32; 3]);

/// Two directions `fx,fy,fz;ux,uy,uz`.
fn directions(value: &str) -> Option<Directions> {
    let (forward, up) = value.split_once(';')?;
    Some((position(forward)?, position(up)?))
}

/// The name and the two directions of `--turn-proxy`, split at the last `=`.
pub(super) fn turned<'a>(value: &'a str, argument: &str) -> Result<(&'a str, Directions), Error> {
    value
        .rsplit_once('=')
        .and_then(|(name, text)| directions(text).map(|found| (name, found)))
        .ok_or_else(|| {
            error!(
                "{argument} must be a name, \"=\" and two directions fx,fy,fz;ux,uy,uz, not \"{}\"",
                printable(value)
            )
        })
}

/// The name, the position and the directions of `--add-proxy`, split at the last `=`.
///
/// The value is a name, `=` and a position `x,y,z`, or the position and the two directions
/// `x,y,z;fx,fy,fz;ux,uy,uz`. [`None`] without the directions.
pub(super) fn added(value: &str) -> Result<(&str, [f32; 3], Option<Directions>), Error> {
    let fault = || {
        error!(
            "--add-proxy must be a name, \"=\" and a position x,y,z, and optionally two directions \
             fx,fy,fz;ux,uy,uz, not \"{}\"",
            printable(value)
        )
    };
    let (name, text) = value.rsplit_once('=').ok_or_else(fault)?;
    let parts: Vec<&str> = text.split(';').collect();
    let at = parts
        .first()
        .and_then(|first| position(first))
        .ok_or_else(fault)?;
    match parts.as_slice() {
        [_] => Ok((name, at, None)),
        [_, forward, up] => {
            let direction = |text: &str| position(text).ok_or_else(fault);
            Ok((name, at, Some((direction(forward)?, direction(up)?))))
        }
        _ => Err(fault()),
    }
}

/// The name and the value of `--property`, split at the first `=`.
pub(super) fn property(value: &str) -> Result<(&str, &str), Error> {
    let (name, text) = value
        .split_once('=')
        .filter(|(name, _)| !name.is_empty())
        .ok_or_else(|| {
            error!(
                "--property must be a name, \"=\" and a value, not \"{}\"",
                printable(value)
            )
        })?;
    for (what, text) in [("name", name), ("value", text)] {
        if text.len() > PROPERTY_LIMIT {
            return Err(error!(
                "--property: the {what} has {} bytes; other tools cut a name or a value of more \
                 than {PROPERTY_LIMIT}",
                text.len()
            ));
        }
    }
    Ok((name, text))
}

/// The name of `--remove-property`.
pub(super) fn property_name(value: &str) -> Result<&str, Error> {
    (!value.is_empty())
        .then_some(value)
        .ok_or_else(|| error!("--remove-property must be a name, not an empty text"))
}

/// The LOD of a new box, and where its corners come from.
pub(super) struct BoxEdit {
    /// The kind of the LOD that gets the box: Geometry, View Geometry or Fire Geometry.
    pub kind: LodKind,
    /// The corners, or the box of the first visual LOD.
    pub corners: Corners,
}

/// Where the corners of a new box come from.
pub(super) enum Corners {
    /// The box of the faces of the first visual LOD, at the time of the edit.
    Visual,
    /// Two opposite corners, in metres.
    At([f32; 3], [f32; 3]),
}

/// The error of a value of `--add-box` that is not a LOD and two corners.
fn box_error(value: &str) -> Error {
    error!(
        "--add-box must be a LOD, \"=\" and two corners x,y,z;x,y,z, or \"visual\", not \"{}\"",
        printable(value)
    )
}

/// `--add-box`: `lod=x,y,z;x,y,z` or `lod=visual`. The value splits at the first `=`, and the two
/// corners at `;`.
pub(super) fn box_edit(value: &str) -> Result<BoxEdit, Error> {
    let (lod, corners) = value.split_once('=').ok_or_else(|| box_error(value))?;
    let kind = LodKind::from_name(lod)
        .filter(|kind| kind.is_collision())
        .ok_or_else(|| {
            error!(
                "--add-box: \"{}\" is not a collision LOD; give geometry, view-geometry or \
                 fire-geometry",
                printable(lod)
            )
        })?;
    let corners = if corners.trim().eq_ignore_ascii_case("visual") {
        Corners::Visual
    } else {
        let (a, b) = corners.split_once(';').ok_or_else(|| box_error(value))?;
        let at = |corner: &str| position(corner).ok_or_else(|| box_error(value));
        Corners::At(at(a)?, at(b)?)
    };
    Ok(BoxEdit { kind, corners })
}

/// The kinds of the LOD that a copy reads and of the LOD that takes the copy.
pub(super) struct CopyEdit {
    /// The kind of the LOD that is copied.
    pub source: LodKind,
    /// The kind of the LOD that takes the copy.
    pub target: LodKind,
}

/// The error of a value of `--copy-lod` that is not two LOD kinds.
fn copy_error(value: &str) -> Error {
    error!(
        "--copy-lod must be a source LOD, \"=\" and a target LOD, for example \
         geometry=fire-geometry, not \"{}\"",
        printable(value)
    )
}

/// The kind of a collision LOD of `--copy-lod`.
fn copy_kind(name: &str, which: &str) -> Result<LodKind, Error> {
    LodKind::from_name(name.trim())
        .filter(|kind| kind.is_collision())
        .ok_or_else(|| {
            error!(
                "--copy-lod: \"{}\" is not a collision LOD, so it cannot be the {which}; give \
                 geometry, view-geometry or fire-geometry",
                printable(name)
            )
        })
}

/// `--copy-lod`: `source=target`. The value splits at the first `=`.
pub(super) fn copy_edit(value: &str) -> Result<CopyEdit, Error> {
    let (source, target) = value.split_once('=').ok_or_else(|| copy_error(value))?;
    let source_kind = copy_kind(source, "source")?;
    let target_kind = copy_kind(target, "target")?;
    if source_kind == target_kind {
        return Err(error!(
            "--copy-lod: \"{}\" is the source and the target; they must differ",
            printable(source.trim())
        ));
    }
    Ok(CopyEdit {
        source: source_kind,
        target: target_kind,
    })
}

/// The turn of one `--rotate`: the matrix of the turn and the line of the command for it.
pub(super) struct Turn {
    /// The matrix of the turn, in the axes of the model.
    pub matrix: [[f64; 3]; 3],
    /// The line of the value, which names the axis and the degrees after the reduction.
    pub line: String,
}

/// The scale of `--scale`, which is a finite number above 0.
fn scale_of(value: &str) -> Result<f64, Error> {
    value
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|scale| scale.is_finite() && *scale > 0.0)
        .ok_or_else(|| {
            error!(
                "--scale must be a finite number above 0, not \"{}\"",
                printable(value)
            )
        })
}

/// The error of a value of `--rotate` that is not an axis and a number of degrees.
fn rotate_error(value: &str) -> Error {
    error!(
        "--rotate must be an axis x, y or z, \"=\" and a finite number of degrees, not \"{}\"",
        printable(value)
    )
}

/// The sine and the cosine of `degrees`, which is from 0 to below 360.
///
/// A multiple of 90 degrees gets the exact values 0, 1 and -1. The other values go through
/// `libm`, so that each machine gives the same bits.
fn sine_cosine(degrees: f64) -> (f64, f64) {
    let quarters = degrees / 90.0;
    let exact = [
        (0.0, 0.0, 1.0),
        (1.0, 1.0, 0.0),
        (2.0, 0.0, -1.0),
        (3.0, -1.0, 0.0),
    ];
    for (quarter, sin, cos) in exact {
        if (quarters - quarter).abs() < 1.0e-9 {
            return (sin, cos);
        }
    }
    let radians = degrees.to_radians();
    (libm::sin(radians), libm::cos(radians))
}

/// The turn of one `--rotate`, `axis=degrees`.
///
/// The axes are those of the model: x to the right, y up and z forward. `y=90` takes +z to +x,
/// `x=90` takes +y to +z and `z=90` takes +x to +y. The degrees are finite, and the turn reduces
/// them modulo 360.
pub(super) fn turn(value: &str) -> Result<Turn, Error> {
    let (axis, degrees) = value.split_once('=').ok_or_else(|| rotate_error(value))?;
    let degrees = degrees
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|degrees| degrees.is_finite())
        .ok_or_else(|| rotate_error(value))?;
    // a tiny negative value can round up to 360, and a full negative turn gives -0
    let degrees = degrees.rem_euclid(360.0);
    let degrees = if degrees > 0.0 && degrees < 360.0 {
        degrees
    } else {
        0.0
    };
    let (sin, cos) = sine_cosine(degrees);
    let axis = axis.trim().to_ascii_lowercase();
    let matrix = match axis.as_str() {
        "x" => [[1.0, 0.0, 0.0], [0.0, cos, -sin], [0.0, sin, cos]],
        "y" => [[cos, 0.0, sin], [0.0, 1.0, 0.0], [-sin, 0.0, cos]],
        "z" => [[cos, -sin, 0.0], [sin, cos, 0.0], [0.0, 0.0, 1.0]],
        _ => return Err(rotate_error(value)),
    };
    Ok(Turn {
        matrix,
        line: format!("rotate: {degrees} degrees around {axis}"),
    })
}

/// The dot product of two vectors.
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// The column `index` of `matrix`.
fn column(matrix: &[[f64; 3]; 3], index: usize) -> [f64; 3] {
    std::array::from_fn(|row| {
        matrix
            .get(row)
            .and_then(|line| line.get(index))
            .copied()
            .unwrap_or_default()
    })
}

/// The matrix `left * right`.
fn multiply(left: &[[f64; 3]; 3], right: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    std::array::from_fn(|row| {
        let line = left.get(row).copied().unwrap_or_default();
        std::array::from_fn(|index| dot(line, column(right, index)))
    })
}

/// The movement of `--scale`, `--rotate` and `--move`, in this order, and one line for each value
/// that the user gives. The movement is around the zero of the model.
pub(super) fn movement(
    factor: Option<&str>,
    rotations: &[String],
    offset: Option<&str>,
) -> Result<(Movement, Vec<String>), Error> {
    let mut matrix = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let mut lines = Vec::new();
    if let Some(value) = factor {
        let factor = scale_of(value)?;
        matrix = matrix.map(|row| row.map(|value| value * factor));
        lines.push(format!("scale: {factor}"));
    }
    for value in rotations {
        let turn = turn(value)?;
        matrix = multiply(&turn.matrix, &matrix);
        lines.push(turn.line);
    }
    let mut moved = [0.0f64; 3];
    if let Some(value) = offset {
        let at = position(value).ok_or_else(|| {
            error!(
                "--move must be three numbers x,y,z, not \"{}\"",
                printable(value)
            )
        })?;
        moved = at.map(f64::from);
        let [x, y, z] = at;
        lines.push(format!("move: ({x}, {y}, {z})"));
    }
    Ok((Movement::new(matrix, moved), lines))
}
