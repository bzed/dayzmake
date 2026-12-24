//! The files of the installed game for `binarize.exe` under Proton.

use std::io::Error;

use dayzmake_core::binarize::GameFiles;
use dayzmake_core::index::files::{FileIndexOptions, FileLookup, LookupFiles, files};
use dayzmake_core::warning::{Warning, WarningSink};

use super::steam::{Branch, find_game, libraries, steam_roots};

/// The files of the DayZ install in the Steam libraries: the stable branch, or the experimental one when there is no
/// other. The install is listed when a model first names a file that the addon does not have.
#[derive(Debug, Default)]
pub struct InstalledGame {
    /// The install was looked for.
    loaded: bool,
    /// The files; `None` without an install.
    files: Option<LookupFiles>,
}

/// Lists the files of the install. A missing install and a folder that does not list are notes: the build goes on.
fn load(warnings: &mut dyn WarningSink) -> Option<LookupFiles> {
    let libs = libraries(&steam_roots());
    let Some(game) =
        find_game(Branch::Stable, &libs).or_else(|| find_game(Branch::Experimental, &libs))
    else {
        warnings.warn(Warning::note(
            "No DayZ install found (set STEAM_ROOT): binarize.exe gets no materials and textures of the game.",
        ));
        return None;
    };
    let options = FileIndexOptions::default().without_mod_folders();
    match files(&game.dir, "vanilla", &options, warnings) {
        Ok(list) => Some(LookupFiles::new(
            FileLookup::new([list]),
            [("vanilla".to_string(), game.dir)],
        )),
        Err(why) => {
            warnings.warn(Warning::note(format!(
                "The DayZ install cannot be listed, so binarize.exe gets no materials and textures of the game: {why}"
            )));
            None
        }
    }
}

impl GameFiles for InstalledGame {
    fn read(
        &mut self,
        path: &str,
        warnings: &mut dyn WarningSink,
    ) -> Option<Result<Vec<u8>, Error>> {
        if !self.loaded {
            self.loaded = true;
            self.files = load(warnings);
        }
        self.files.as_mut()?.read(path, warnings)
    }
}
