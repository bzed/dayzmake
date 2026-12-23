//! The labels of the pictures: our own 5 x 7 glyphs for numbers, the unit and the axis names.

use image::{Rgba, RgbaImage};

/// The width of a glyph before scaling.
const WIDTH: u32 = 5;
/// The height of a glyph before scaling.
pub(super) const HEIGHT: u32 = 7;

/// The rows of a glyph, top row first; bit 4 is the left column. A character without a glyph is
/// blank.
fn rows(glyph: char) -> [u8; 7] {
    match glyph {
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        'm' => [0x00, 0x00, 0x1A, 0x15, 0x15, 0x15, 0x15],
        'x' => [0x00, 0x00, 0x11, 0x0A, 0x04, 0x0A, 0x11],
        'y' => [0x00, 0x00, 0x11, 0x11, 0x0F, 0x01, 0x0E],
        'z' => [0x00, 0x00, 0x1F, 0x02, 0x04, 0x08, 0x1F],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        _ => [0; 7],
    }
}

/// The width of a text in pixels.
pub(super) fn width(text: &str, scale: u32) -> u32 {
    let count = u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
    // One empty column between two glyphs.
    count
        .saturating_mul(WIDTH + 1)
        .saturating_sub(1)
        .saturating_mul(scale)
}

/// Draws a text with its top left corner at `(x, y)`. Pixels outside the picture are left out.
pub(super) fn draw(
    picture: &mut RgbaImage,
    (x, y): (i64, i64),
    text: &str,
    scale: u32,
    colour: Rgba<u8>,
) {
    let mut left = x;
    for glyph in text.chars() {
        for (row, bits) in (0_u32..).zip(rows(glyph)) {
            for column in 0..WIDTH {
                if bits & (0x10 >> column) == 0 {
                    continue;
                }
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = left + i64::from(column * scale + dx);
                        let py = y + i64::from(row * scale + dy);
                        super::put(picture, px, py, colour);
                    }
                }
            }
        }
        left += i64::from((WIDTH + 1) * scale);
    }
}
