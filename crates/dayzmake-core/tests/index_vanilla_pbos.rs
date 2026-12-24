//! The `index` feature: a `dta` or `addons` folder of the game that cannot be read gives `api-config-limit` (#195).
#![cfg(all(feature = "index", unix))]
#![expect(clippy::expect_used, reason = "a failing expect is a failing test")]

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use dayzmake_core::index::config::vanilla_config_pbos_with_warnings;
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

fn folder(dir: &Path, pbo: &str) {
    fs::create_dir_all(dir).expect("the folder is created");
    fs::write(dir.join(pbo), b"listed only").expect("the file is written");
}

/// Locks `locked` and checks that the list has the PBOs `rest`, with a warning that has the reason.
fn check(game: &Path, locked: &Path, mode: u32, rest: &[&str]) {
    let Some(_lock) = Locked::new(locked, mode) else {
        return;
    };
    let mut warnings = Warnings::new();
    let pbos = vanilla_config_pbos_with_warnings(game, &mut warnings).expect("some PBOs");
    let names: Vec<&str> = pbos.iter().map(|(_, name)| name.as_str()).collect();
    let case = format!("{} {mode:o}: {:?}", locked.display(), warnings.warnings());
    assert_eq!(names, rest, "{case}");
    assert!(!warnings.warnings().is_empty(), "{case}");
    for warning in warnings.warnings() {
        assert_eq!(warning.name, Some("api-config-limit"), "{case}");
        assert!(warning.message.contains("Permission denied"), "{case}");
    }
}

#[test]
fn an_unreadable_dta_or_addons_folder_gives_a_warning() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let game = tmp.path().join("game");
    folder(&game.join("dta"), "a.pbo");
    folder(&game.join("addons"), "b.pbo");
    for mode in [0o000, 0o600] {
        check(&game, &game.join("dta"), mode, &["addons/b.pbo"]);
        check(&game, &game.join("addons"), mode, &["dta/a.pbo"]);
    }
}

/// The walk of the map folders does not follow a link, so only the look at the folder by name can tell.
#[test]
fn an_unreadable_linked_folder_gives_a_warning() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let game = tmp.path().join("game");
    folder(&game.join("addons"), "b.pbo");
    let target = tmp.path().join("elsewhere/dta");
    folder(&target, "a.pbo");
    symlink(&target, game.join("dta")).expect("the link is made");
    check(&game, &target, 0o000, &["addons/b.pbo"]);
    check(&game, &target, 0o600, &["addons/b.pbo"]);
    check(
        &game,
        &tmp.path().join("elsewhere"),
        0o000,
        &["addons/b.pbo"],
    );
}

/// Locks `locked` and checks the list and that there is exactly one warning, which names `named`.
fn one_warning(game: &Path, locked: &Path, mode: u32, in_message: &Path, kept: &[&str]) {
    let Some(_lock) = Locked::new(locked, mode) else {
        return;
    };
    let mut warnings = Warnings::new();
    let pbos = vanilla_config_pbos_with_warnings(game, &mut warnings).expect("some PBOs");
    let names: Vec<&str> = pbos.iter().map(|(_, name)| name.as_str()).collect();
    let case = format!("{} {mode:o}: {:?}", locked.display(), warnings.warnings());
    assert_eq!(names, kept, "{case}");
    assert_eq!(warnings.warnings().len(), 1, "one warning: {case}");
    let warning = warnings.warnings().first().expect("a warning");
    assert_eq!(warning.name, Some("api-config-limit"), "{case}");
    assert!(
        warning.message.contains(&in_message.display().to_string())
            && warning.message.contains("Permission denied"),
        "{case}"
    );
}

#[test]
fn an_unreadable_folder_gives_one_warning_that_names_it() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let game = tmp.path().join("game");
    folder(&game.join("dta"), "a.pbo");
    folder(&game.join("addons"), "b.pbo");
    folder(&game.join("map/addons"), "m.pbo");
    let all = ["addons/b.pbo", "dta/a.pbo", "map/addons/m.pbo"];
    for mode in [0o000, 0o600] {
        one_warning(
            &game,
            &game.join("dta"),
            mode,
            &game.join("dta"),
            &[all[0], all[2]],
        );
        one_warning(
            &game,
            &game.join("addons"),
            mode,
            &game.join("addons"),
            &all[1..],
        );
        let maps = game.join("map/addons");
        one_warning(&game, &maps, mode, &maps, &all[..2]);
    }
    // the folder of the map itself: its entries cannot be read
    one_warning(
        &game,
        &game.join("map"),
        0o000,
        &game.join("map"),
        &all[..2],
    );
    one_warning(
        &game,
        &game.join("map"),
        0o600,
        &game.join("map/addons"),
        &all[..2],
    );
}
