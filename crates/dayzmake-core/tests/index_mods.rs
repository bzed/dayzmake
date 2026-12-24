//! The `index` feature: a mod folder that cannot be read is an error, not a mod without PBOs.
#![cfg(all(feature = "index", unix))]
#![expect(clippy::expect_used, reason = "a failing expect is a failing test")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use dayzmake_core::index::mods::{ModSpec, installed_mods, resolve_mod};
use dayzmake_core::index::steam::Branch;
use dayzmake_core::warning::Warnings;

/// A path with less rights than usual; drop gives them back, so that the folder can be removed.
struct Locked(PathBuf);

impl Locked {
    /// `None` when the rights do not stop this process (it runs as root): the test has nothing to show then.
    fn new(path: &Path, mode: u32) -> Option<Locked> {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("the mode is set");
        let locked = Locked(path.to_path_buf());
        let open = fs::read_dir(path)
            .and_then(|mut entries| entries.try_for_each(|e| fs::metadata(e?.path()).map(drop)));
        open.is_err().then_some(locked)
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755)).expect("restored");
    }
}

/// `<root>/<name>/addons/a.pbo`.
fn mod_dir(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    fs::create_dir_all(dir.join("addons")).expect("the folders are created");
    fs::write(dir.join("addons/a.pbo"), b"not a PBO").expect("the file is written");
    dir.canonicalize().expect("the folder exists")
}

fn resolve(dir: &Path) -> Result<usize, String> {
    resolve_mod(&ModSpec::Dir(dir.to_path_buf()), Branch::Stable, &[])
        .map(|source| source.pbos.len())
        .map_err(|e| e.to_string())
}

#[test]
fn resolve_mod_names_the_folder_that_cannot_be_read() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    for (name, locked, mode) in [
        ("@nolist", "addons", 0o000),
        // the list works, the entries cannot be read
        ("@noentry", "addons", 0o600),
        ("@nomod", "", 0o000),
    ] {
        let dir = mod_dir(tmp.path(), name);
        let path = if locked.is_empty() {
            dir.clone()
        } else {
            dir.join(locked)
        };
        let Some(_lock) = Locked::new(&path, mode) else {
            return;
        };
        let err = resolve(&dir).expect_err(name);
        assert!(err.contains(&path.display().to_string()), "{name}: {err}");
        assert!(err.contains("Permission denied"), "{name}: {err}");
    }
}

#[test]
fn resolve_mod_without_an_addons_folder_has_no_pbos() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let dir = tmp.path().join("@empty");
    fs::create_dir(&dir).expect("the folder is created");
    assert_eq!(resolve(&dir), Ok(0));
    fs::write(dir.join("addons"), b"a file").expect("the file is written");
    assert_eq!(resolve(&dir), Ok(0));
    fs::remove_file(dir.join("addons")).expect("the file is removed");
    std::os::unix::fs::symlink("nowhere", dir.join("addons")).expect("the link is made");
    assert_eq!(resolve(&dir), Ok(0));
}

#[test]
fn installed_mods_warns_about_a_mod_that_cannot_be_read() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let dir = mod_dir(tmp.path(), "@locked");
    let Some(_lock) = Locked::new(&dir.join("addons"), 0o000) else {
        return;
    };
    let mut warnings = Warnings::new();
    let mods = installed_mods(Branch::Stable, &[], Some(tmp.path()), &mut warnings);
    assert_eq!(mods.len(), 1);
    assert!(!mods[0].has_scripts);
    let [warning] = warnings.warnings() else {
        panic!("one warning: {:?}", warnings.warnings());
    };
    assert_eq!(warning.name, Some("api-bad-mod"));
    assert!(
        warning.message.contains("addons") && warning.message.contains("Permission denied"),
        "{}",
        warning.message
    );
}

// ---- the folders that hold the mods (#195) ----

/// A Steam library with the client app of the stable branch. Returns the library and the workshop content folder.
fn library(root: &Path) -> (PathBuf, PathBuf) {
    let lib = root.join("lib");
    let content = lib.join("steamapps/workshop/content/221100");
    fs::create_dir_all(&content).expect("the folders are created");
    fs::write(lib.join("steamapps/appmanifest_221100.acf"), b"").expect("the manifest is written");
    (lib, content)
}

fn listed(lib: &Path, game: &Path) -> (Vec<String>, Vec<String>) {
    let mut warnings = Warnings::new();
    let mods = installed_mods(
        Branch::Stable,
        &[lib.to_path_buf()],
        Some(game),
        &mut warnings,
    );
    (
        mods.into_iter().map(|m| m.name).collect(),
        // the PBOs of these mods are not PBOs, which is another warning
        warnings
            .warnings()
            .iter()
            .filter(|w| w.name != Some("api-bad-pbo"))
            .inspect(|w| assert_eq!(w.name, Some("api-bad-mod"), "{}", w.message))
            .map(|w| w.message.clone())
            .collect(),
    )
}

#[test]
fn installed_mods_warns_about_a_folder_that_cannot_be_listed() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let (lib, content) = library(tmp.path());
    mod_dir(&content, "1234");
    let game = tmp.path().join("game");
    mod_dir(&game, "@linked");
    let workshop = lib.join("steamapps/workshop");
    for (locked, mode, others) in [
        (&content, 0o000, "@linked"),
        // the list works, the entries cannot be read
        (&content, 0o600, "@linked"),
        (&workshop, 0o000, "@linked"),
        (&game, 0o000, "1234"),
        (&game, 0o600, "1234"),
    ] {
        let Some(_lock) = Locked::new(locked, mode) else {
            return;
        };
        let (names, warnings) = listed(&lib, &game);
        let case = format!("{} {mode:o}: {warnings:?}", locked.display());
        assert_eq!(names, [others], "{case}");
        assert_eq!(warnings.len(), 1, "{case}");
        assert!(
            warnings[0].contains(&locked.display().to_string())
                && warnings[0].contains("Permission denied"),
            "{case}"
        );
    }
}

#[test]
fn installed_mods_is_silent_about_folders_that_do_not_exist() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let (lib, content) = library(tmp.path());
    let none = (Vec::new(), Vec::new());
    assert_eq!(listed(&lib, &tmp.path().join("no-game")), none);
    fs::remove_dir(&content).expect("removed");
    fs::write(tmp.path().join("file"), b"").expect("written");
    assert_eq!(listed(&lib, &tmp.path().join("file")), none);
    assert_eq!(
        listed(&tmp.path().join("no-lib"), &tmp.path().join("file/below")),
        none
    );
}

#[test]
fn one_entry_that_cannot_be_read_does_not_hide_the_others() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let game = tmp.path().join("game");
    mod_dir(&game, "@good");
    let elsewhere = tmp.path().join("elsewhere");
    mod_dir(&elsewhere, "@far");
    std::os::unix::fs::symlink(elsewhere.join("@far"), game.join("@far"))
        .expect("the link is made");
    std::os::unix::fs::symlink("nowhere", game.join("@dangling")).expect("the link is made");
    let Some(_lock) = Locked::new(&elsewhere, 0o000) else {
        return;
    };
    let (names, warnings) = listed(&tmp.path().join("no-lib"), &game);
    assert_eq!(names, ["@good"]);
    let [warning] = warnings.as_slice() else {
        panic!("one warning: {warnings:?}");
    };
    assert!(
        warning.contains("@far") && warning.contains("Permission denied"),
        "{warning}"
    );
}

#[test]
fn a_workshop_mod_that_cannot_be_read_is_not_called_not_installed() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let (lib, content) = library(tmp.path());
    mod_dir(&content, "1234");
    let resolve = |id| {
        resolve_mod(
            &ModSpec::Workshop(id),
            Branch::Stable,
            std::slice::from_ref(&lib),
        )
    };
    let absent = resolve(999).expect_err("not installed");
    assert_eq!(absent.kind(), std::io::ErrorKind::NotFound);
    assert!(absent.to_string().contains("not installed"), "{absent}");
    let workshop = lib.join("steamapps/workshop");
    for (locked, mode) in [(&content, 0o000), (&content, 0o600), (&workshop, 0o000)] {
        let Some(_lock) = Locked::new(locked, mode) else {
            return;
        };
        let error = resolve(1234).expect_err("unreadable");
        let text = error.to_string();
        assert_ne!(error.kind(), std::io::ErrorKind::NotFound, "{text}");
        assert!(
            text.contains(&content.display().to_string()) && text.contains("Permission denied"),
            "{mode:o}: {text}"
        );
        assert!(!text.contains("not installed"), "{text}");
    }
}

// ---- a link loop in `addons` (#193) ----

/// `<root>/<name>/addons` with a PBO, two links that form a loop, a link to itself and a link through one.
fn mod_with_loops(root: &Path, name: &str) -> PathBuf {
    let dir = mod_dir(root, name);
    let addons = dir.join("addons");
    for (link, target) in [
        ("self.pbo", "self.pbo"),
        ("one.pbo", "two.pbo"),
        ("two.pbo", "one.pbo"),
        // a loop in a folder of the target
        ("cycle", "cycle"),
        ("far.pbo", "cycle/far.pbo"),
    ] {
        std::os::unix::fs::symlink(target, addons.join(link)).expect("the link is made");
    }
    dir
}

#[test]
fn a_link_loop_in_addons_leaves_the_other_pbos() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let dir = mod_with_loops(tmp.path(), "@loop");
    assert_eq!(resolve(&dir), Ok(1));

    let mut warnings = Warnings::new();
    let mods = installed_mods(Branch::Stable, &[], Some(tmp.path()), &mut warnings);
    assert_eq!(mods.len(), 1);
    assert!(
        warnings
            .warnings()
            .iter()
            .all(|w| w.name != Some("api-bad-mod")),
        "{:?}",
        warnings.warnings()
    );
}

/// Each error that is not a loop stays an error. A name that is too long stands for a stale network mount here.
#[test]
fn a_link_in_addons_that_fails_for_another_reason_is_an_error() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let dir = mod_dir(tmp.path(), "@stale");
    std::os::unix::fs::symlink("x".repeat(300), dir.join("addons/b.pbo"))
        .expect("the link is made");
    let err = resolve(&dir).expect_err("unreadable");
    assert!(err.contains("b.pbo"), "{err:?}");
}

#[test]
fn a_link_in_addons_to_a_file_that_cannot_be_read_is_an_error() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let dir = mod_dir(tmp.path(), "@far");
    let elsewhere = tmp.path().join("elsewhere");
    fs::create_dir(&elsewhere).expect("the folder is created");
    fs::write(elsewhere.join("b.pbo"), b"x").expect("the file is written");
    std::os::unix::fs::symlink(elsewhere.join("b.pbo"), dir.join("addons/b.pbo"))
        .expect("the link is made");
    let Some(_lock) = Locked::new(&elsewhere, 0o000) else {
        return;
    };
    let err = resolve(&dir).expect_err("unreadable");
    assert!(
        err.contains("b.pbo") && err.contains("Permission denied"),
        "{err}"
    );
}
