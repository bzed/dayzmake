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
