//! The `index` feature: the model index of an install or a mod.
#![cfg(feature = "index")]
#![expect(clippy::expect_used, reason = "a failing expect is a failing test")]

use std::fs;
use std::path::Path;

use dayzmake_core::index::config::PboRef;
use dayzmake_core::index::models::{ModelEntry, ModelIndexOptions, models, read_entry};
use dayzmake_core::pbo::PBO;
use dayzmake_core::warning::Warnings;

#[path = "support/mod.rs"]
mod support;

/// Writes a PBO with `prefix` and `entries` (name, data) into `dir`, built by the PBO writer of the library.
fn write_pbo(dir: &Path, name: &str, prefix: &str, entries: &[(&str, &[u8])]) {
    let mut pbo = PBO::new();
    if !prefix.is_empty() {
        pbo.set_header_extension("prefix", prefix);
    }
    for (entry, data) in entries {
        pbo.insert_entry(*entry, data.to_vec())
            .expect("the test uses safe entry names");
    }
    fs::create_dir_all(dir).expect("the folder of the PBO is created");
    let mut file = fs::File::create(dir.join(name)).expect("the PBO file is created");
    pbo.write(&mut file).expect("the PBO is written");
}

/// The paths of `listed`, in order.
fn paths(listed: &[ModelEntry]) -> Vec<&str> {
    listed.iter().map(|entry| entry.path.as_str()).collect()
}

/// Every `*.p3d` entry of every PBO of every addons folder below the root is listed, with the prefix of its
/// PBO in front of its path. A folder name matches without regard to case.
#[test]
fn models_of_nested_addon_folders_are_listed_with_their_prefix() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    write_pbo(
        &root.join("addons"),
        "dayz.pbo",
        "structures",
        &[("house.p3d", b"house"), ("readme.txt", b"text")],
    );
    write_pbo(
        &root.join("sakhal/Addons"),
        "sakhal.pbo",
        "sakhal",
        &[("maps\\livonia.p3d", b"map")],
    );
    // a PBO outside an addons folder is not a mod PBO
    write_pbo(root, "loose.pbo", "loose", &[("loose.p3d", b"loose")]);
    let mut warnings = Warnings::new();

    let listed = models(
        root,
        "vanilla",
        &ModelIndexOptions::default(),
        &mut warnings,
    )
    .expect("the index builds");

    assert_eq!(
        paths(&listed),
        ["sakhal\\maps\\livonia.p3d", "structures\\house.p3d"]
    );
    let pbos: Vec<(&str, &str)> = listed
        .iter()
        .map(|entry| (entry.pbo.source.as_str(), entry.pbo.pbo.as_str()))
        .collect();
    assert_eq!(
        pbos,
        [
            ("vanilla", "sakhal/Addons/sakhal.pbo"),
            ("vanilla", "addons/dayz.pbo"),
        ]
    );
    assert_eq!(warnings.warnings(), []);
}

/// The models are sorted by their path in lowercase, and a tie breaks by the path and then by the PBO, so the
/// order does not depend on the order of the folders.
#[test]
fn models_are_sorted_case_insensitively() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    let addons = root.join("addons");
    write_pbo(
        &addons,
        "a_upper.pbo",
        "DZ",
        &[("b.p3d", b"b"), ("x.p3d", b"x"), ("X.p3d", b"x")],
    );
    write_pbo(&addons, "b_lower.pbo", "dz", &[("A.p3d", b"a")]);

    let listed = models(
        root,
        "mod",
        &ModelIndexOptions::default(),
        &mut Warnings::new(),
    )
    .expect("the index builds");

    assert_eq!(
        paths(&listed),
        ["dz\\A.p3d", "DZ\\b.p3d", "DZ\\X.p3d", "DZ\\x.p3d",]
    );
}

/// An entry whose path is not safe is skipped, and so is every model past the limit. Each kind warns once.
#[test]
fn unsafe_and_excess_entries_are_skipped_with_a_warning() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    let addons = root.join("addons");
    write_pbo(
        &addons,
        "b_models.pbo",
        "x",
        &[("a.p3d", b"a"), ("b.p3d", b"b"), ("c.p3d", b"c")],
    );
    // `PBO::insert_entry` refuses an unsafe name, so this PBO comes from hand-built bytes
    fs::write(
        addons.join("a_unsafe.pbo"),
        support::raw_pbo(&[("..\\x.p3d", b"x")], &[("prefix", "x")]),
    )
    .expect("the PBO file is created");
    let mut warnings = Warnings::new();

    let listed =
        models(root, "mod", &ModelIndexOptions::new(2), &mut warnings).expect("the index builds");

    assert_eq!(paths(&listed), ["x\\a.p3d", "x\\b.p3d"]);
    let raised = warnings.warnings();
    let names: Vec<Option<&str>> = raised.iter().map(|warning| warning.name).collect();
    assert_eq!(names, [Some("api-unsafe-model"), Some("api-models-capped")]);
    assert!(
        raised
            .first()
            .is_some_and(|warning| warning.message.contains("..\\x.p3d")),
        "the warning names the unsafe entry: {raised:?}"
    );
}

/// `read_entry` reads the bytes of one listed model out of its PBO.
#[test]
fn read_entry_returns_the_bytes() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    write_pbo(
        &root.join("addons"),
        "models.pbo",
        "dz",
        &[
            ("structures\\house.p3d", b"P3D data"),
            ("structures\\shed.p3d", b"shed data"),
        ],
    );
    let listed = models(
        root,
        "mod",
        &ModelIndexOptions::default(),
        &mut Warnings::new(),
    )
    .expect("the index builds");
    assert_eq!(
        paths(&listed),
        ["dz\\structures\\house.p3d", "dz\\structures\\shed.p3d"]
    );

    assert_eq!(
        read_entry(root, &listed[0]).expect("the model reads"),
        b"P3D data"
    );
    assert_eq!(
        read_entry(root, &listed[1]).expect("the model reads"),
        b"shed data"
    );
}

/// `read_entry` refuses a path that is not safe, a model that its PBO does not hold, and a file that is not a
/// PBO.
#[test]
fn read_entry_rejects_what_it_cannot_read() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    write_pbo(
        &root.join("addons"),
        "models.pbo",
        "dz",
        &[("house.p3d", b"P3D data")],
    );
    let junk = root.join("addons/junk.pbo");
    fs::write(&junk, b"not a PBO").expect("the junk file is created");

    let unsafe_pbo = ModelEntry::new("dz\\house.p3d", PboRef::new("mod", "../evil.pbo"));
    assert!(read_entry(root, &unsafe_pbo).is_err());

    let missing = ModelEntry::new("dz\\barn.p3d", PboRef::new("mod", "addons/models.pbo"));
    let error = read_entry(root, &missing).expect_err("the PBO does not hold the model");
    assert!(
        error.to_string().contains("barn.p3d"),
        "the error names the model: {error}"
    );

    let other_prefix = ModelEntry::new("xx\\house.p3d", PboRef::new("mod", "addons/models.pbo"));
    assert!(read_entry(root, &other_prefix).is_err());

    let not_a_pbo = ModelEntry::new("dz\\house.p3d", PboRef::new("mod", "addons/junk.pbo"));
    assert!(read_entry(root, &not_a_pbo).is_err());
}

/// A PBO that cannot be read is skipped with a warning, and the other PBOs are still listed.
#[test]
fn an_unreadable_pbo_is_skipped_with_a_warning() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    let addons = root.join("addons");
    fs::create_dir_all(&addons).expect("the folder is created");
    fs::write(addons.join("a_junk.pbo"), b"not a PBO").expect("the junk file is created");
    write_pbo(&addons, "b_models.pbo", "x", &[("a.p3d", b"a")]);
    let mut warnings = Warnings::new();

    let listed = models(root, "mod", &ModelIndexOptions::default(), &mut warnings)
        .expect("the index builds");

    assert_eq!(paths(&listed), ["x\\a.p3d"]);
    let raised = warnings.warnings();
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert_eq!(
        raised.first().expect("the warning").name,
        Some("api-bad-pbo")
    );
}

/// The walk reads the addons folders up to the depth limit and no deeper.
#[test]
fn a_folder_below_the_depth_limit_is_not_read() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    write_pbo(
        &root.join("a/b/c/d/e/addons"),
        "reached.pbo",
        "x",
        &[("reached.p3d", b"reached")],
    );
    write_pbo(
        &root.join("a/b/c/d/e/f/addons"),
        "deep.pbo",
        "x",
        &[("deep.p3d", b"deep")],
    );

    let listed = models(
        root,
        "mod",
        &ModelIndexOptions::default(),
        &mut Warnings::new(),
    )
    .expect("the index builds");

    assert_eq!(paths(&listed), ["x\\reached.p3d"]);
}

/// A symbolic link to a folder is not walked, so a link loop cannot keep the index running.
#[cfg(unix)]
#[test]
fn a_symlinked_folder_is_not_walked() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    write_pbo(&root.join("addons"), "models.pbo", "x", &[("a.p3d", b"a")]);
    std::os::unix::fs::symlink(root, root.join("loop")).expect("the link is created");

    let listed = models(
        root,
        "mod",
        &ModelIndexOptions::default(),
        &mut Warnings::new(),
    )
    .expect("the index builds");

    assert_eq!(paths(&listed), ["x\\a.p3d"]);
}

/// A root that cannot be listed is an error.
#[test]
fn a_missing_root_is_an_error() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let missing = tmp.path().join("not-there");
    assert!(
        models(
            &missing,
            "mod",
            &ModelIndexOptions::default(),
            &mut Warnings::new()
        )
        .is_err()
    );
}
