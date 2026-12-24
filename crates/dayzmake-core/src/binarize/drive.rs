//! The folder that is drive `P:` of the sandbox: the linked addon and the files of the game.
//!
//! `binarize.exe` opens the materials that a model names, and the textures of the model and of its materials, below
//! `P:`. [`stage_references`] puts the files that the addon does not have on the drive.
//!
//! The addon is a link to the folder of the user. Nothing is ever written through a link: a link on the way to a new
//! file is first replaced by a real folder with a link for each entry ([`open_link`]). Wine ignores the case of a
//! name, so each search here does it too.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, create_dir, read_dir, remove_file};
use std::io::{BufReader, Error, Write};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use super::GameFiles;
use crate::error;
use crate::error::{ErrorExt, printable};
use crate::p3d::P3D;
use crate::pbo::safe_relative_path;
use crate::rvmat::Rvmat;
use crate::warning::{Warning, WarningSink};

/// The warning of a file of the game that `binarize.exe` does not get.
const MISSING_FILE: &str = "binarize-missing-file";
/// Most files of the game on one drive.
const MAX_FILES: usize = 4096;
/// Most bytes of the files of the game on one drive.
const MAX_BYTES: u64 = 2 << 30;

/// What is known about the files of one drive.
#[derive(Debug, Default)]
pub(super) struct Staged {
    /// The paths that were looked for.
    seen: BTreeMap<String, Lookup>,
    files: usize,
    bytes: u64,
    /// The warning of the limit was given.
    limited: bool,
}

impl Staged {
    /// Forgets what is not on the drive: a new addon can have it.
    pub(super) fn addon_added(&mut self) {
        self.seen.clear();
    }
}

/// The entry `name` of `folder`, without regard to case. An entry with the exact name wins.
fn child(folder: &Path, name: &str) -> Result<Option<PathBuf>, Error> {
    let exact = folder.join(name);
    if exact.symlink_metadata().is_ok() {
        return Ok(Some(exact));
    }
    Ok(entries(folder)?.remove(&name.to_lowercase()))
}

/// The entries of `folder` by their lower-case names. The first name in the order of the bytes wins.
fn entries(folder: &Path) -> Result<BTreeMap<String, PathBuf>, Error> {
    let mut names = Vec::new();
    for entry in read_dir(folder)? {
        names.push(entry?.file_name());
    }
    names.sort();
    let mut found = BTreeMap::new();
    for name in names {
        found
            .entry(name.to_string_lossy().to_lowercase())
            .or_insert_with(|| folder.join(&name));
    }
    Ok(found)
}

/// Whether `path` itself, not the target of a link, is a folder.
fn is_real_folder(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|meta| meta.is_dir())
}

/// Links each entry of `source` into the real folder `folder`. An entry of the source hides a file of the game with
/// the same name; two folders with the same name are joined.
fn link_entries(source: &Path, folder: &Path) -> Result<(), Error> {
    let present = entries(folder)?;
    for (key, entry) in entries(source)? {
        let Some(name) = entry.file_name() else {
            continue;
        };
        match present.get(&key) {
            None => symlink(&entry, folder.join(name))?,
            Some(there) if is_real_folder(there) => {
                if entry.is_dir() {
                    link_entries(&entry, there)?;
                }
            }
            // a link belongs to an addon that is already there
            Some(there) if there.is_symlink() => {}
            Some(there) => {
                remove_file(there)?;
                symlink(&entry, folder.join(name))?;
            }
        }
    }
    Ok(())
}

/// Makes the folder `path` of the drive a real one. A link becomes a folder with a link for each entry of its target;
/// the target does not change.
fn open_link(path: &Path) -> Result<(), Error> {
    if path.is_symlink() {
        let target = path.canonicalize()?;
        if target.is_dir() {
            // this removes the link in the sandbox, not its target
            remove_file(path)?;
            create_dir(path)?;
            return link_entries(&target, path);
        }
    }
    if is_real_folder(path) {
        Ok(())
    } else {
        Err(error!(
            "\"{}\" is not a folder.",
            printable(&path.display().to_string())
        ))
    }
}

/// The real folder `parts` below `drive`; it is made when it is not there.
fn real_folder(drive: &Path, parts: &[String]) -> Result<PathBuf, Error> {
    let mut folder = drive.to_path_buf();
    for part in parts {
        folder = if let Some(there) = child(&folder, part)? {
            open_link(&there)?;
            there
        } else {
            let new = folder.join(part);
            create_dir(&new)?;
            new
        };
    }
    Ok(folder)
}

/// Links the folder `addon` at `parts` below `drive`. A folder that is already there, such as the drive itself for an
/// empty prefix, gets a link for each entry of the addon. A link that is already there stays.
pub(super) fn link_addon(drive: &Path, parts: &[String], addon: &Path) -> Result<(), Error> {
    let addon = addon.canonicalize()?;
    let Some((name, parents)) = parts.split_last() else {
        return link_entries(&addon, drive);
    };
    let parent = real_folder(drive, parents)?;
    match child(&parent, name)? {
        None => symlink(addon, parent.join(name)),
        Some(there) if is_real_folder(&there) => link_entries(&addon, &there),
        Some(_) => Ok(()),
    }
}

/// The parts of a game path as a safe relative path, in lower case; [`None`] for a path that is not safe.
fn parts_of(path: &str) -> Option<Vec<String>> {
    let path = path.to_lowercase();
    safe_relative_path(path.trim_matches(['\\', '/']))?
        .iter()
        .map(|part| part.to_str().map(String::from))
        .collect()
}

/// The file `parts` below `drive`, through links too.
fn find(drive: &Path, parts: &[String]) -> Option<PathBuf> {
    let mut path = drive.to_path_buf();
    for part in parts {
        path = child(&path, part).ok().flatten()?;
    }
    path.is_file().then_some(path)
}

/// Whether the addon has something in the place of the file `parts` that is not the file: a link without a target, a
/// folder with the name of the file, or a file on the way to it.
fn is_blocked(drive: &Path, parts: &[String]) -> bool {
    let mut path = drive.to_path_buf();
    for part in parts {
        if !path.is_dir() {
            return true;
        }
        match child(&path, part) {
            Ok(Some(there)) => path = there,
            Ok(None) => return false,
            Err(_) => return true,
        }
    }
    true
}

/// Writes the new file `parts` below `drive`. An entry that is already there is an error, also a link: a write through
/// a link would change the folder of the user.
fn write_new(drive: &Path, parts: &[String], data: &[u8]) -> Result<PathBuf, Error> {
    let (name, parents) = parts
        .split_last()
        .ok_or_else(|| error!("the path is empty"))?;
    let target = real_folder(drive, parents)?.join(name);
    File::create_new(&target)?.write_all(data)?;
    Ok(target)
}

/// What [`Stage::file`] found.
#[derive(Debug, Clone)]
enum Lookup {
    /// The file on the drive.
    Found(PathBuf),
    /// Neither the addon nor the game has the file.
    Missing,
    /// The file is not on the drive, and a warning gave the reason.
    Named,
}

/// A drive while the files of one model are put on it.
struct Stage<'a> {
    drive: &'a Path,
    files: Option<&'a mut (dyn GameFiles + Send + Sync + 'static)>,
    staged: &'a mut Staged,
    model: &'a str,
    warnings: &'a mut dyn WarningSink,
}

impl Stage<'_> {
    fn warn(&mut self, message: String) {
        self.warnings
            .warn(Warning::new(Some(MISSING_FILE), message).in_file(self.model));
    }

    /// The file at `path` on the drive. A file that is not there comes from the game.
    ///
    /// The second value is true when this call is the first one for the path.
    fn file(&mut self, path: &str) -> Result<(Lookup, bool), Error> {
        let Some(parts) = parts_of(path) else {
            return Ok((Lookup::Missing, true));
        };
        let key = parts.join("\\");
        if let Some(known) = self.staged.seen.get(&key) {
            return Ok((known.clone(), false));
        }
        let found = match find(self.drive, &parts) {
            Some(file) => Lookup::Found(file),
            None => self.stage_game_file(&key, &parts)?,
        };
        self.staged.seen.insert(key, found.clone());
        Ok((found, true))
    }

    /// Puts a file of the game on the drive, within the limits of the drive.
    fn stage_game_file(&mut self, key: &str, parts: &[String]) -> Result<Lookup, Error> {
        if self.staged.limited {
            return Ok(Lookup::Named);
        }
        if is_blocked(self.drive, parts) {
            self.warn(format!(
                "The addon has an entry in the place of \"{}\" that does not read, so binarize.exe does not get \
                 this file.",
                printable(key)
            ));
            return Ok(Lookup::Named);
        }
        let read = self
            .files
            .as_mut()
            .and_then(|files| files.read(key, self.warnings));
        let data = match read {
            None => return Ok(Lookup::Missing),
            Some(Ok(data)) => data,
            Some(Err(error)) => {
                self.warn(format!(
                    "The file \"{}\" of the game cannot be read: {}",
                    printable(key),
                    printable(&error.to_string())
                ));
                return Ok(Lookup::Named);
            }
        };
        let bytes = u64::try_from(data.len())
            .unwrap_or(u64::MAX)
            .saturating_add(self.staged.bytes);
        if self.staged.files >= MAX_FILES || bytes > MAX_BYTES {
            self.staged.limited = true;
            self.warn(format!(
                "The models need more than {MAX_FILES} files or {MAX_BYTES} bytes of the game; \
                 binarize.exe does not get the others."
            ));
            return Ok(Lookup::Named);
        }
        let target = write_new(self.drive, parts, &data)
            .prepend_error(format!("Failed to write \"{}\":", printable(key)))?;
        self.staged.files += 1;
        self.staged.bytes = bytes;
        Ok(Lookup::Found(target))
    }

    /// Puts the textures of the material file on the drive. A material that does not read is left to
    /// `binarize.exe`.
    fn textures_of(&mut self, material: &Path) -> Result<(), Error> {
        let read = File::open(material).and_then(|mut file| Rvmat::read(&mut file));
        let Ok(rvmat) = read else {
            return Ok(());
        };
        for stage in &rvmat.stages {
            self.texture(&stage.texture)?;
        }
        Ok(())
    }

    fn texture(&mut self, path: &str) -> Result<(), Error> {
        if !path.is_empty() && !path.starts_with('#') {
            self.file(path)?;
        }
        Ok(())
    }
}

/// Puts the files that the MLOD model `input` needs from the game on the drive: its materials, their textures and its
/// own textures. A material that is not found gives a warning.
///
/// A file that is not a readable MLOD model is left to `binarize.exe`.
///
/// # Errors
///
/// Returns an error if a file cannot be written to the sandbox.
pub(super) fn stage_references(
    drive: &Path,
    input: &Path,
    files: Option<&mut (dyn GameFiles + Send + Sync + 'static)>,
    staged: &mut Staged,
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    let is_model = input
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("p3d"));
    if !is_model {
        return Ok(());
    }
    let read = File::open(input).and_then(|file| P3D::read(&mut BufReader::new(file)));
    let Ok(model) = read else {
        return Ok(());
    };
    let name = input
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut stage = Stage {
        drive,
        files,
        staged,
        model: &name,
        warnings,
    };
    let mut named = BTreeSet::new();
    for material in model.materials().into_keys() {
        if material.starts_with('#') {
            continue;
        }
        match stage.file(material)? {
            (Lookup::Found(file), true) => stage.textures_of(&file)?,
            (Lookup::Missing, _) if named.insert(material.to_lowercase()) => {
                stage.warn(format!(
                    "The material \"{}\" was not found in the addon or in the game. The binarized model loses the \
                     data of the material, such as the surface for bullets.",
                    printable(material)
                ));
            }
            _ => {}
        }
    }
    for texture in model.textures().into_keys() {
        stage.texture(texture)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::p3d::{Face, LOD, Point, Vertex};
    use crate::warning::Warnings;
    use std::fs;

    const WOOD: &str = "dz\\data\\data\\penetration\\wood.rvmat";

    /// The files of a game in memory; it notes each read.
    #[derive(Default)]
    struct Memory {
        files: BTreeMap<String, Vec<u8>>,
        reads: Vec<String>,
    }

    impl GameFiles for Memory {
        fn read(&mut self, path: &str, _: &mut dyn WarningSink) -> Option<Result<Vec<u8>, Error>> {
            self.reads.push(path.to_string());
            let data = self.files.get(path)?.clone();
            Some(if data == b"broken" {
                Err(error!("it is damaged"))
            } else {
                Ok(data)
            })
        }
    }

    fn game(files: &[(&str, &str)]) -> Memory {
        Memory {
            files: files
                .iter()
                .map(|(path, data)| ((*path).to_string(), data.as_bytes().to_vec()))
                .collect(),
            reads: Vec::new(),
        }
    }

    struct Setup {
        tmp: tempfile::TempDir,
        staged: Staged,
    }

    impl Setup {
        fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            fs::create_dir_all(tmp.path().join("P")).unwrap();
            fs::create_dir_all(tmp.path().join("addon")).unwrap();
            Setup {
                tmp,
                staged: Staged::default(),
            }
        }

        fn drive(&self) -> PathBuf {
            self.tmp.path().join("P")
        }

        fn addon(&self) -> PathBuf {
            self.tmp.path().join("addon")
        }

        fn add(&self, path: &str, data: &str) {
            let path = self.addon().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }

        /// A model of the addon whose faces have these (texture, material).
        fn model(&self, faces: &[(&str, &str)]) -> PathBuf {
            let mut lod = LOD::new(1.0);
            lod.points.push(Point::default());
            lod.face_normals.push((0.0, 1.0, 0.0));
            for (texture, material) in faces {
                let mut face = Face::new();
                (*texture).clone_into(&mut face.texture);
                (*material).clone_into(&mut face.material);
                face.vertices = vec![Vertex::default(); 3];
                lod.faces.push(face);
            }
            let mut model = P3D::new(257);
            model.lods.push(lod);
            let path = self.addon().join("m.p3d");
            model.write(&mut File::create(&path).unwrap()).unwrap();
            path
        }

        fn stage(&mut self, model: &Path, game: Option<&mut Memory>) -> Vec<String> {
            let drive = self.drive();
            let mut warnings = Warnings::new();
            let result = match game {
                Some(game) => {
                    stage_references(&drive, model, Some(game), &mut self.staged, &mut warnings)
                }
                None => stage_references(&drive, model, None, &mut self.staged, &mut warnings),
            };
            result.unwrap();
            warnings
                .warnings()
                .iter()
                .map(|warning| {
                    assert_eq!(warning.name, Some(MISSING_FILE));
                    warning.message.clone()
                })
                .collect()
        }

        fn text(&self, path: &str) -> Option<String> {
            fs::read_to_string(self.drive().join(path)).ok()
        }
    }

    fn parts(prefix: &str) -> Vec<String> {
        prefix
            .split('\\')
            .filter(|part| !part.is_empty())
            .map(String::from)
            .collect()
    }

    /// Each entry below `folder` with the target of a link or the bytes of a file.
    fn snapshot(folder: &Path) -> Vec<String> {
        let mut all = Vec::new();
        for (_, path) in entries(folder).unwrap() {
            if is_real_folder(&path) {
                all.push(path.display().to_string());
                all.extend(snapshot(&path));
            } else {
                all.push(format!("{} {:?}", path.display(), fs::read(&path).unwrap()));
            }
        }
        all
    }

    #[test]
    fn a_material_of_the_game_and_its_textures_are_on_the_drive() {
        let mut setup = Setup::new();
        let rvmat = "class Stage1 { texture = \"DZ\\Data\\a_nohq.paa\"; };\n\
                     class Stage2 { texture = \"#(argb,8,8,3)color(1,1,1,1,CO)\"; };";
        let mut game = game(&[
            (WOOD, rvmat),
            ("dz\\data\\a_nohq.paa", "normal"),
            ("dz\\data\\b_ca.paa", "colour"),
        ]);
        link_addon(&setup.drive(), &parts("my\\mod"), &setup.addon()).unwrap();
        let model = setup.model(&[
            (
                "\\dz\\data\\B_ca.paa",
                "DZ\\data\\data\\penetration\\Wood.rvmat",
            ),
            ("#(argb,8,8,3)color(0,0,0,1,CO)", ""),
        ]);
        assert_eq!(setup.stage(&model, Some(&mut game)), [""; 0]);
        assert_eq!(
            setup.text("dz/data/data/penetration/wood.rvmat").as_deref(),
            Some(rvmat)
        );
        assert_eq!(setup.text("dz/data/a_nohq.paa").as_deref(), Some("normal"));
        assert_eq!(setup.text("dz/data/b_ca.paa").as_deref(), Some("colour"));
        // a second model does not read them again
        let reads = game.reads.len();
        assert_eq!(reads, 3);
        setup.stage(&model, Some(&mut game));
        assert_eq!(game.reads.len(), reads);
    }

    /// The textures of a material of the addon come from the game too.
    #[test]
    fn the_file_of_the_addon_wins() {
        let mut setup = Setup::new();
        setup.add("w.rvmat", "class Stage1 { texture = \"dz\\n.paa\"; };");
        setup.add("Own.paa", "mine");
        let mut game = game(&[("dz\\n.paa", "normal"), ("my\\mod\\own.paa", "theirs")]);
        link_addon(&setup.drive(), &parts("My\\Mod"), &setup.addon()).unwrap();
        let model = setup.model(&[("my\\mod\\own.paa", "my\\mod\\w.rvmat")]);
        assert_eq!(setup.stage(&model, Some(&mut game)), [""; 0]);
        assert_eq!(game.reads, ["dz\\n.paa"]);
        assert_eq!(setup.text("dz/n.paa").as_deref(), Some("normal"));
    }

    /// The addon is a link to the folder of the user: a file of the game below its prefix must not get there.
    #[test]
    fn the_source_folder_does_not_change() {
        for prefix in ["dz", "DZ\\data", "dz\\data\\data", ""] {
            let mut setup = Setup::new();
            setup.add("data/data/keep.txt", "keep");
            setup.add("data/penetration/keep.txt", "keep");
            setup.add("penetration/keep.txt", "keep");
            setup.add("dz/data/data/keep.txt", "keep");
            let model = setup.model(&[("", WOOD)]);
            let before = snapshot(&setup.addon());
            link_addon(&setup.drive(), &parts(prefix), &setup.addon()).unwrap();
            let mut game = game(&[(WOOD, "x = 1;")]);
            assert_eq!(setup.stage(&model, Some(&mut game)), [""; 0]);
            assert_eq!(snapshot(&setup.addon()), before, "{prefix}");
            let wood = find(&setup.drive(), &parts(WOOD)).expect("staged");
            assert_eq!(fs::read_to_string(wood).unwrap(), "x = 1;", "{prefix}");
            // the addon is still complete
            let mut own = parts(prefix);
            own.extend(parts("data\\data\\keep.txt"));
            assert!(find(&setup.drive(), &own).is_some(), "{prefix}");
        }
    }

    #[test]
    fn an_addon_joins_a_folder_that_has_files_of_the_game() {
        let mut setup = Setup::new();
        let model = setup.model(&[("", WOOD), ("dz\\data\\t.paa", "")]);
        let mut game = game(&[(WOOD, "x = 1;"), ("dz\\data\\t.paa", "theirs")]);
        setup.stage(&model, Some(&mut game));
        setup.add("T.paa", "mine");
        setup.add("data/own.txt", "own");
        link_addon(&setup.drive(), &parts("dz\\data"), &setup.addon()).unwrap();
        assert_eq!(setup.text("dz/data/T.paa").as_deref(), Some("mine"));
        assert_eq!(setup.text("dz/data/t.paa"), None);
        assert_eq!(setup.text("dz/data/data/own.txt").as_deref(), Some("own"));
        assert!(setup.text("dz/data/data/penetration/wood.rvmat").is_some());
    }

    #[test]
    fn a_missing_material_is_named_for_each_model() {
        let mut setup = Setup::new();
        link_addon(&setup.drive(), &parts("my"), &setup.addon()).unwrap();
        let model = setup.model(&[
            ("dz\\gone.paa", WOOD),
            ("", "my\\gone.rvmat"),
            ("", "..\\..\\evil.rvmat"),
        ]);
        let mut game = game(&[]);
        for _ in 0..2 {
            let found = setup.stage(&model, Some(&mut game));
            assert_eq!(found.len(), 3, "{found:?}");
            assert!(found[0].contains("evil.rvmat"), "{found:?}");
            assert!(found[1].contains("wood.rvmat"), "{found:?}");
            assert!(found[2].contains("my\\gone.rvmat"), "{found:?}");
        }
        assert!(!game.reads.iter().any(|path| path.contains("evil")));
        setup.staged = Staged::default();
        assert_eq!(setup.stage(&model, None).len(), 3);
        assert_eq!(entries(&setup.drive()).unwrap().len(), 1, "only the addon");
    }

    #[test]
    fn a_file_that_does_not_read_is_named() {
        let mut setup = Setup::new();
        let model = setup.model(&[("", WOOD)]);
        let mut game = game(&[(WOOD, "broken")]);
        let found = setup.stage(&model, Some(&mut game));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("it is damaged"), "{found:?}");
    }

    #[test]
    fn the_files_of_the_game_have_a_limit() {
        let mut setup = Setup::new();
        setup.staged.bytes = MAX_BYTES - 2;
        let model = setup.model(&[("dz\\a.paa", ""), ("dz\\b.paa", ""), ("dz\\c.paa", "")]);
        let mut game = game(&[("dz\\a.paa", "12"), ("dz\\b.paa", "3"), ("dz\\c.paa", "4")]);
        let found = setup.stage(&model, Some(&mut game));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(setup.text("dz/a.paa").is_some());
        assert!(setup.text("dz/b.paa").is_none());
        // a material after the limit is not named as missing
        let next = setup.model(&[("", WOOD)]);
        assert_eq!(setup.stage(&next, Some(&mut game)), [""; 0]);
        assert_eq!(game.reads, ["dz\\a.paa", "dz\\b.paa"]);
    }

    /// A write through a link of the addon would make a file outside the sandbox.
    #[test]
    fn a_link_without_a_target_stays_one() {
        for prefix in ["dz\\data", "dz\\data\\data\\penetration", "DZ", ""] {
            for name in ["wood.rvmat", "Wood.RVMAT"] {
                let mut setup = Setup::new();
                let outside = setup.tmp.path().join("created.rvmat");
                let own = parts(&prefix.to_lowercase());
                let wood = parts(WOOD);
                let (_, folders) = wood[own.len()..].split_last().unwrap();
                let folder = setup.addon().join(folders.join("/"));
                fs::create_dir_all(&folder).unwrap();
                symlink(&outside, folder.join(name)).unwrap();
                let model = setup.model(&[("", WOOD)]);
                link_addon(&setup.drive(), &parts(prefix), &setup.addon()).unwrap();
                let found = setup.stage(&model, Some(&mut game(&[(WOOD, "x = 1;")])));
                assert!(outside.symlink_metadata().is_err(), "{prefix} {name}");
                assert_eq!(found.len(), 1, "{found:?}");
                assert!(found[0].contains("does not read"), "{found:?}");
            }
        }
    }

    /// An entry of the addon in the way of a file of the game does not stop the build.
    #[test]
    fn an_entry_in_the_way_gives_a_warning() {
        type Make = fn(&Path);
        let cases: [Make; 3] = [
            |addon| symlink("/nonexistent/target", addon.join("data")).unwrap(),
            |addon| fs::write(addon.join("data"), "a file").unwrap(),
            |addon| fs::create_dir_all(addon.join("data/data/penetration/wood.rvmat")).unwrap(),
        ];
        for (index, make) in cases.iter().enumerate() {
            let mut setup = Setup::new();
            make(&setup.addon());
            let model = setup.model(&[("", WOOD)]);
            link_addon(&setup.drive(), &parts("dz"), &setup.addon()).unwrap();
            let found = setup.stage(&model, Some(&mut game(&[(WOOD, "x = 1;")])));
            assert_eq!(found.len(), 1, "{index}: {found:?}");
            assert!(found[0].contains("does not read"), "{index}: {found:?}");
        }
    }
}
