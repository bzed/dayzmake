//! PAA conversion commands.

use std::io::{Cursor, Error, Write};
use std::path::Path;

use crate::cli_io::{AtomicTarget, existing_target, open_failure, open_input};
use dayzmake_core::error;
use dayzmake_core::error::ErrorExt;
use dayzmake_core::paa::{Paa, PaaFormat};

/// Converts a PAA file to a standard image format.
///
/// # Errors
///
/// Returns an error if the input cannot be read or converted, or the target exists.
pub fn cmd_paa2img(input_path: &Path, output_path: &Path, force: bool) -> Result<(), Error> {
    let target = image_target(output_path, force)?;

    let mut file = open_input(input_path, "input PAA file")?;
    let paa = Paa::read(&mut file).prepend_error("Failed to read PAA file:")?;
    let img = paa
        .to_dynamic_image()
        .prepend_error("Failed to convert PAA to image:")?;

    // the image format comes from the target's extension, which a temp file name would hide: encode first
    let format = image::ImageFormat::from_path(output_path)
        .map_err(|e| error!("{}", e))
        .prepend_error("Failed to save output image:")?;
    let mut encoded = Cursor::new(Vec::new());
    img.write_to(&mut encoded, format)
        .map_err(|e| error!("{}", e))
        .prepend_error("Failed to save output image:")?;
    let mut file = target()?;
    file.write_all(encoded.get_ref())
        .prepend_error("Failed to save output image:")?;
    file.commit()?;

    Ok(())
}

/// The target of the image of `paa2img`: fails for a file that is there without `force`, before the input is
/// read; the returned function makes the target.
fn image_target(
    path: &Path,
    force: bool,
) -> Result<impl FnOnce() -> std::io::Result<AtomicTarget>, Error> {
    if !force && path.exists() {
        return Err(existing_target(path));
    }
    let path = path.to_path_buf();
    Ok(move || AtomicTarget::create_with(&path, force, false, "Failed to save output image:"))
}

/// Converts a standard image file to PAA. With `compress`, mipmaps wider than 128 pixels are LZO
/// compressed (DXT only; `Paa::from_dynamic_image` already does that, so the output is the same).
///
/// # Errors
///
/// Returns an error if the input cannot be read or converted, or the target exists.
pub fn cmd_img2paa(
    input_path: &Path,
    output_path: &Path,
    paa_type: &str,
    compress: bool,
    force: bool,
) -> Result<(), Error> {
    if !force && output_path.exists() {
        return Err(error!(
            "Target file \"{}\" already exists. Use --force to overwrite.",
            output_path.display()
        ));
    }

    let img = image::open(input_path)
        .map_err(|e| error!("{}", e))
        .prepend_error(open_failure(input_path, "input image file"))?;
    let mut paa = paa_type
        .parse::<PaaFormat>()
        .and_then(|format| Paa::from_dynamic_image(&img, format))
        .prepend_error("Failed to convert image to PAA:")?;
    if compress {
        paa.lzo_compress()
            .prepend_error("Failed to compress the PAA mipmaps:")?;
    }

    let mut file = AtomicTarget::create_with(
        output_path,
        force,
        false,
        "Failed to create output PAA file:",
    )?;
    paa.write(&mut file)
        .prepend_error("Failed to write PAA file:")?;
    file.commit()?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `paa2img` cannot be raced from outside: its input must be a file that can seek.
    #[test]
    fn the_image_target_does_not_replace_a_file_that_comes_later() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.png");
        let target = image_target(&path, false).unwrap()().unwrap();
        std::fs::write(&path, b"theirs").unwrap();
        let text = target.commit().unwrap_err().to_string();
        assert!(text.contains("already exists. Use --force"), "{text}");
        assert_eq!(std::fs::read(&path).unwrap(), b"theirs");
    }
}
