//! The turn of the camera around the vertical axis.

use std::io::Error;

use super::raster::Vector;

/// A turn of the camera around the vertical axis, in degrees. It is clockwise, seen from above, as the heading of
/// an object in the game.
///
/// The value is from 0 up to, but not including, 360. Equal angles are equal values: 360 and -0.0 are 0, and -90
/// is 270.
///
/// ```
/// use dayzmake_core::render::Turn;
///
/// # fn main() -> std::io::Result<()> {
/// assert_eq!(Turn::from_degrees(-90.0)?, Turn::from_degrees(270.0)?);
/// assert_eq!(Turn::from_degrees(360.0)?, Turn::default());
/// assert!(Turn::from_degrees(f64::NAN).is_err());
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turn(f64);

// The value is never NaN, so each turn is equal to itself.
impl Eq for Turn {}

impl Turn {
    /// The turn by an angle in degrees, modulo 360.
    ///
    /// # Errors
    ///
    /// Returns an error for an angle that is not finite.
    pub fn from_degrees(degrees: f64) -> Result<Self, Error> {
        if !degrees.is_finite() {
            return Err(error!(
                "The turn must be a finite number of degrees, not {degrees}."
            ));
        }
        let turned = degrees.rem_euclid(360.0);
        // A small negative angle is rounded to 360.
        Ok(Self(if turned >= 360.0 {
            0.0
        } else {
            turned + 0.0 // no -0.0
        }))
    }

    /// A turn of a literal number of degrees from 0 up to, but not including, 360.
    #[cfg_attr(
        not(feature = "index"),
        expect(dead_code, reason = "the shots of a sheet use it")
    )]
    pub(crate) const fn exact(degrees: f64) -> Self {
        Self(degrees)
    }

    /// The angle in degrees, from 0 up to, but not including, 360.
    #[must_use]
    pub fn degrees(self) -> f64 {
        self.0
    }

    /// Whether the turn is 0, 90, 180 or 270 degrees.
    #[must_use]
    pub fn is_quarter(self) -> bool {
        self.0 % 90.0 <= 0.0
    }

    /// The vector after the turn. Quarter turns are exact.
    pub(super) fn apply(self, [mut x, y, mut z]: Vector) -> Vector {
        let mut rest = self.0;
        while rest >= 90.0 {
            rest -= 90.0;
            (x, z) = (z, -x);
        }
        if rest > 0.0 {
            // Not `f64::sin_cos`: its result is not the same on every machine.
            let (sin, cos) = libm::sincos(rest.to_radians());
            (x, z) = (x * cos + z * sin, z * cos - x * sin);
        }
        [x + 0.0, y, z + 0.0]
    }
}
