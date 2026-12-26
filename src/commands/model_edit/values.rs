//! The values of the options of `model edit`, as text.

use std::io::Error;

use dayzmake_core::error;
use dayzmake_core::error::printable;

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
