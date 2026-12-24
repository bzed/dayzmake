//! The `index` feature: the file index of an install or a mod.
#![cfg(feature = "index")]
#![expect(clippy::expect_used, reason = "a failing expect is a failing test")]

use std::cell::Cell;
use std::fs;
use std::path::Path;

use dayzmake_core::binarize::GameFiles;
use dayzmake_core::index::cache::{CacheOptions, cached};
use dayzmake_core::index::catalogue::{ShapeIndex, ShapeOptions};
use dayzmake_core::index::config::PboRef;
use dayzmake_core::index::files::{
    FILES_FORMAT, FileEntry, FileIndex, FileIndexOptions, FileLookup, LookupFiles,
    ReadEntriesOptions, files, pbo_files, pbo_files_with, read_entries, read_entry,
};
use dayzmake_core::index::models::{ModelIndexOptions, models};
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
fn paths(listed: &[FileEntry]) -> Vec<&str> {
    listed.iter().map(|entry| entry.path.as_str()).collect()
}

/// A game root with two PBOs: `addons/a.pbo` (prefix `dz\plants`) and `addons/b.pbo` (prefix `dz\gear`).
fn plant_root(root: &Path) {
    write_pbo(
        &root.join("addons"),
        "a.pbo",
        "dz\\plants",
        &[
            ("tree\\t.p3d", b"model"),
            ("tree\\data\\t_co.paa", b"texture"),
            ("tree\\data\\t.rvmat", b"material"),
        ],
    );
    write_pbo(
        &root.join("addons"),
        "b.pbo",
        "dz\\gear",
        &[("bag.p3d", b"bag")],
    );
}

/// Every entry of every PBO of every addons folder below the root is listed, with the prefix of its PBO in
/// front of its path. The same call on a mod folder lists its entries with the name of the mod.
#[test]
fn files_without_filter_lists_every_entry() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    plant_root(root);
    let mut warnings = Warnings::new();

    let listed = files(root, "vanilla", &FileIndexOptions::default(), &mut warnings)
        .expect("the index builds");

    assert_eq!(
        paths(&listed),
        [
            "dz\\gear\\bag.p3d",
            "dz\\plants\\tree\\data\\t.rvmat",
            "dz\\plants\\tree\\data\\t_co.paa",
            "dz\\plants\\tree\\t.p3d",
        ]
    );
    let pbos: Vec<(&str, &str)> = listed
        .iter()
        .map(|entry| (entry.pbo.source.as_str(), entry.pbo.pbo.as_str()))
        .collect();
    assert_eq!(
        pbos,
        [
            ("vanilla", "addons/b.pbo"),
            ("vanilla", "addons/a.pbo"),
            ("vanilla", "addons/a.pbo"),
            ("vanilla", "addons/a.pbo"),
        ]
    );
    assert_eq!(
        listed
            .iter()
            .map(|entry| entry.prefix.as_str())
            .collect::<Vec<_>>(),
        ["dz\\gear", "dz\\plants", "dz\\plants", "dz\\plants"],
        "every entry carries the prefix of its PBO"
    );
    assert_eq!(warnings.warnings(), []);

    let mod_root = tmp.path().join("@m");
    write_pbo(
        &mod_root.join("addons"),
        "m.pbo",
        "mymod",
        &[("x.paa", b"paa")],
    );
    let listed = files(
        &mod_root,
        "@m",
        &FileIndexOptions::default(),
        &mut Warnings::new(),
    )
    .expect("the index builds");
    assert_eq!(paths(&listed), ["mymod\\x.paa"]);
    assert!(
        listed
            .first()
            .is_some_and(|entry| entry.pbo.source == "@m" && entry.pbo.pbo == "addons/m.pbo"),
        "the entry names its source and its PBO: {listed:?}"
    );
}

/// A filter of extensions lists only the entries with one of those extensions.
#[test]
fn files_filter_selects_extensions() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    plant_root(root);

    let listed = files(
        root,
        "vanilla",
        &FileIndexOptions::default().with_extensions(["paa", "rvmat"]),
        &mut Warnings::new(),
    )
    .expect("the index builds");

    assert_eq!(
        paths(&listed),
        [
            "dz\\plants\\tree\\data\\t.rvmat",
            "dz\\plants\\tree\\data\\t_co.paa",
        ]
    );
}

/// The filter ignores the case of the extension and a leading dot.
#[test]
fn files_filter_ignores_case_and_dot() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    plant_root(root);

    let listed = files(
        root,
        "vanilla",
        &FileIndexOptions::default().with_extensions([".PAA"]),
        &mut Warnings::new(),
    )
    .expect("the index builds");

    assert_eq!(paths(&listed), ["dz\\plants\\tree\\data\\t_co.paa"]);
}

/// An entry whose path is not safe is skipped, and so is every entry past the limit. Each kind warns once,
/// with the names of the file index.
#[test]
fn files_skips_unsafe_and_caps() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    let addons = root.join("addons");
    write_pbo(
        &addons,
        "b_files.pbo",
        "x",
        &[
            ("a.paa", b"a"),
            ("b.paa", b"b"),
            ("c.paa", b"c"),
            ("readme.txt", b"text"),
        ],
    );
    // `PBO::insert_entry` refuses an unsafe name, so this PBO comes from hand-built bytes
    fs::write(
        addons.join("a_unsafe.pbo"),
        support::raw_pbo(&[("x\\..\\x.paa", b"x")], &[("prefix", "x")]),
    )
    .expect("the PBO file is created");
    let mut warnings = Warnings::new();

    let listed =
        files(root, "mod", &FileIndexOptions::new(1), &mut warnings).expect("the index builds");

    assert_eq!(paths(&listed), ["x\\a.paa"]);
    let raised = warnings.warnings();
    let names: Vec<Option<&str>> = raised.iter().map(|warning| warning.name).collect();
    assert_eq!(names, [Some("api-unsafe-file"), Some("api-files-capped")]);
    assert!(
        raised
            .first()
            .is_some_and(|warning| warning.message.contains("..\\x.paa")),
        "the warning names the unsafe entry: {raised:?}"
    );
}

/// `read_entry` reads the bytes of one listed entry out of its PBO, and refuses a path that is not safe and an
/// entry that its PBO does not hold.
#[test]
fn files_read_entry_returns_bytes() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    write_pbo(
        &root.join("addons"),
        "files.pbo",
        "dz",
        &[("tree\\a.paa", b"a data"), ("tree\\b.paa", b"b data")],
    );
    let listed = files(
        root,
        "mod",
        &FileIndexOptions::default(),
        &mut Warnings::new(),
    )
    .expect("the index builds");
    assert_eq!(paths(&listed), ["dz\\tree\\a.paa", "dz\\tree\\b.paa"]);

    assert_eq!(
        read_entry(root, &listed[0]).expect("the entry reads"),
        b"a data"
    );
    assert_eq!(
        read_entry(root, &listed[1]).expect("the entry reads"),
        b"b data"
    );

    let unsafe_pbo = FileEntry::new("dz\\tree\\a.paa", PboRef::new("mod", "../evil.pbo"));
    assert!(read_entry(root, &unsafe_pbo).is_err());

    let missing = FileEntry::new("dz\\tree\\gone.paa", PboRef::new("mod", "addons/files.pbo"));
    let error = read_entry(root, &missing).expect_err("the PBO does not hold the entry");
    assert!(
        error.to_string().contains("gone.paa"),
        "the error names the entry: {error}"
    );
}

/// The model index is the file index with the `p3d` filter, so both give the same paths and PBOs.
#[test]
fn models_equals_files_with_p3d_filter() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    plant_root(root);

    let listed = models(
        root,
        "vanilla",
        &ModelIndexOptions::default(),
        &mut Warnings::new(),
    )
    .expect("the index builds");
    let every = files(
        root,
        "vanilla",
        &FileIndexOptions::default().with_extensions(["p3d"]),
        &mut Warnings::new(),
    )
    .expect("the index builds");

    let models: Vec<(&str, &str, &str)> = listed
        .iter()
        .map(|entry| {
            (
                entry.path.as_str(),
                entry.pbo.source.as_str(),
                entry.pbo.pbo.as_str(),
            )
        })
        .collect();
    let files: Vec<(&str, &str, &str)> = every
        .iter()
        .map(|entry| {
            (
                entry.path.as_str(),
                entry.pbo.source.as_str(),
                entry.pbo.pbo.as_str(),
            )
        })
        .collect();
    assert_eq!(models, files);
    assert_eq!(
        models,
        [
            ("dz\\gear\\bag.p3d", "vanilla", "addons/b.pbo"),
            ("dz\\plants\\tree\\t.p3d", "vanilla", "addons/a.pbo"),
        ]
    );
}

/// `pbo_files` lists the PBO files of the walk, and not a PBO outside an addons folder.
#[test]
fn pbo_files_lists_the_walked_pbos() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    plant_root(root);
    write_pbo(root, "loose.pbo", "loose", &[("loose.paa", b"loose")]);

    let listed = pbo_files(root, &mut Warnings::new()).expect("the walk reads the folders");

    assert_eq!(
        listed,
        [root.join("addons/a.pbo"), root.join("addons/b.pbo")]
    );
}

/// `read_entries` reads the entries of two PBOs in one call, gives one result per input entry in input order, and
/// reports an entry that its PBO does not hold.
#[test]
fn read_entries_reads_many_entries_of_two_pbos() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    let addons = root.join("addons");
    write_pbo(
        &addons,
        "a.pbo",
        "dz\\a",
        &[("one.paa", b"one"), ("two.paa", b"two")],
    );
    write_pbo(&addons, "b.pbo", "dz\\b", &[("three.paa", b"three")]);
    let entries = [
        FileEntry::new("dz\\a\\two.paa", PboRef::new("mod", "addons/a.pbo")),
        FileEntry::new("dz\\b\\three.paa", PboRef::new("mod", "addons/b.pbo")),
        FileEntry::new("dz\\a\\one.paa", PboRef::new("mod", "addons/a.pbo")),
        FileEntry::new("dz\\a\\gone.paa", PboRef::new("mod", "addons/a.pbo")),
    ];

    let results = read_entries(root, &entries, &ReadEntriesOptions::default());

    let order: Vec<&str> = results
        .iter()
        .map(|(entry, _)| entry.path.as_str())
        .collect();
    assert_eq!(
        order,
        [
            "dz\\a\\two.paa",
            "dz\\b\\three.paa",
            "dz\\a\\one.paa",
            "dz\\a\\gone.paa",
        ]
    );
    assert_eq!(
        results[0].1.as_ref().expect("the entry reads"),
        b"two",
        "in input order"
    );
    assert_eq!(results[1].1.as_ref().expect("the entry reads"), b"three");
    assert_eq!(results[2].1.as_ref().expect("the entry reads"), b"one");
    let error = results[3]
        .1
        .as_ref()
        .expect_err("the PBO does not hold the entry");
    assert!(
        error.to_string().contains("gone.paa"),
        "the error names the entry: {error}"
    );
}

/// `read_entries` keeps the input order, and a PBO path that is not safe or a PBO that is missing is an error for
/// the entries of that PBO only.
#[test]
fn read_entries_keeps_order_and_isolates_errors() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    let addons = root.join("addons");
    write_pbo(&addons, "a.pbo", "dz\\a", &[("one.paa", b"one")]);
    write_pbo(&addons, "b.pbo", "dz\\b", &[("two.paa", b"two")]);
    let entries = [
        FileEntry::new("dz\\a\\one.paa", PboRef::new("mod", "addons/a.pbo")),
        FileEntry::new("dz\\a\\one.paa", PboRef::new("mod", "../x.pbo")),
        FileEntry::new("dz\\a\\one.paa", PboRef::new("mod", "addons/missing.pbo")),
        FileEntry::new("dz\\b\\two.paa", PboRef::new("mod", "addons/b.pbo")),
    ];

    let results = read_entries(root, &entries, &ReadEntriesOptions::default());

    let kinds: Vec<bool> = results.iter().map(|(_, data)| data.is_ok()).collect();
    assert_eq!(kinds, [true, false, false, true], "{results:?}");
    assert_eq!(results[0].1.as_ref().expect("the entry reads"), b"one");
    assert_eq!(results[3].1.as_ref().expect("the entry reads"), b"two");
    let unsafe_pbo = results[1]
        .1
        .as_ref()
        .expect_err("the path of the PBO is not safe");
    assert!(
        unsafe_pbo.to_string().contains("../x.pbo"),
        "the error names the PBO: {unsafe_pbo}"
    );
    let missing = results[2].1.as_ref().expect_err("the PBO does not exist");
    assert!(
        missing.to_string().contains("missing.pbo"),
        "the error names the PBO: {missing}"
    );
}

/// The bytes that `read_entries` reads for one PBO stop at `max_bytes_per_pbo`; the entries past the limit are
/// errors and the rest of the call still gives its results.
#[test]
fn read_entries_bounds_bytes_per_pbo() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    write_pbo(
        &root.join("addons"),
        "big.pbo",
        "dz",
        &[
            ("a.bin", b"aaaaaaaaaa"),
            ("b.bin", b"bbbbbbbbbb"),
            ("c.bin", b"cccccccccc"),
        ],
    );
    let entries = [
        FileEntry::new("dz\\a.bin", PboRef::new("mod", "addons/big.pbo")),
        FileEntry::new("dz\\b.bin", PboRef::new("mod", "addons/big.pbo")),
        FileEntry::new("dz\\c.bin", PboRef::new("mod", "addons/big.pbo")),
    ];

    let results = read_entries(root, &entries, &ReadEntriesOptions::new(15));

    assert_eq!(
        results[0].1.as_ref().expect("the first entry reads"),
        b"aaaaaaaaaa"
    );
    let second = results[1].1.as_ref().expect_err("the limit skips it");
    assert!(
        second.to_string().contains("byte limit"),
        "the error gives the reason: {second}"
    );
    assert!(
        results[2].1.is_err(),
        "the entry after it is not read either"
    );
}

/// One entry of `pbo` in `source`: the path as the game names it, and the prefix of its PBO.
fn source_entry(path: &str, prefix: &str, source: &str, pbo: &str) -> FileEntry {
    FileEntry::new(path, PboRef::new(source, pbo)).with_prefix(prefix)
}

/// The source of the PBO that holds `path`.
fn found<P: AsRef<str>>(lookup: &FileLookup, path: P) -> Option<String> {
    lookup
        .get(path.as_ref())
        .map(|entry| entry.pbo.source.clone())
}

/// A lookup finds a path whatever its case and its separators, and it does not find a path that no PBO holds.
#[test]
fn lookup_normalises_case_and_separators() {
    let vanilla = vec![
        source_entry(
            "dz\\plants\\tree\\data\\x_co.paa",
            "dz\\plants",
            "vanilla",
            "addons/a.pbo",
        ),
        source_entry("dz\\plants\\Ä.paa", "dz\\plants", "vanilla", "addons/a.pbo"),
    ];

    let lookup = FileLookup::new([vanilla]);

    assert_eq!(
        found(&lookup, "DZ/Plants/Tree/Data/X_co.paa").as_deref(),
        Some("vanilla"),
        "the case and the separators do not matter"
    );
    assert_eq!(
        found(&lookup, "\\dz\\plants\\tree\\data\\X_CO.PAA").as_deref(),
        Some("vanilla"),
        "a leading separator does not matter"
    );
    assert_eq!(
        found(&lookup, "DZ/Plants/Ä.PAA").as_deref(),
        Some("vanilla"),
        "a letter outside ASCII has a case too"
    );
    assert!(lookup.get("dz/plants/x.paa").is_none());
    assert_eq!(lookup.len(), 2);
    assert!(!lookup.is_empty());
    let listed: Vec<(&str, &str)> = lookup
        .iter()
        .map(|entry| (entry.path.as_str(), entry.prefix.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            ("dz\\plants\\tree\\data\\x_co.paa", "dz\\plants"),
            ("dz\\plants\\Ä.paa", "dz\\plants"),
        ],
        "the entries come sorted by the key of their path"
    );
    assert!(FileLookup::default().is_empty());
}

/// The later source wins, because the engine mounts the mods in load order.
#[test]
fn lookup_later_source_wins() {
    let vanilla: Vec<FileEntry> = Vec::new();
    let a = vec![source_entry(
        "dzm_dup\\probe.txt",
        "dzm_dup",
        "@a",
        "addons/dup.pbo",
    )];
    let b = vec![source_entry(
        "dzm_dup\\probe.txt",
        "dzm_dup",
        "@b",
        "addons/dup.pbo",
    )];

    let lookup = FileLookup::new([vanilla.clone(), a.clone(), b.clone()]);
    assert_eq!(found(&lookup, "dzm_dup\\probe.txt").as_deref(), Some("@b"));

    let lookup = FileLookup::new([vanilla, b, a]);
    assert_eq!(found(&lookup, "dzm_dup\\probe.txt").as_deref(), Some("@a"));
}

/// The PBO of the later source owns the prefix, so the file of the other PBO is gone, not merged.
#[test]
fn lookup_same_prefix_hides_the_other_pbo() {
    let vanilla = vec![
        source_entry(
            "DZ\\animals\\animconfig\\config.xml",
            "DZ\\animals",
            "vanilla",
            "addons/animals.pbo",
        ),
        source_entry(
            "DZ\\animals\\animconfig\\config_def.xml",
            "DZ\\animals",
            "vanilla",
            "addons/animals.pbo",
        ),
    ];
    let a = vec![source_entry(
        "dz\\animals\\animconfig\\config_def.xml",
        "dz\\animals",
        "@a",
        "addons/animals.pbo",
    )];

    let lookup = FileLookup::new([vanilla, a]);

    assert_eq!(
        found(&lookup, "dz\\animals\\animconfig\\config_def.xml").as_deref(),
        Some("@a")
    );
    assert!(
        lookup.get("dz\\animals\\animconfig\\config.xml").is_none(),
        "the second PBO with the prefix is not mounted"
    );
}

/// Inside one source, the first PBO of the walk owns the prefix, so the other one has no files.
#[test]
fn lookup_same_prefix_in_one_source() {
    let one = vec![
        source_entry("dzm_dup\\probe.txt", "dzm_dup", "@m", "addons/dup.pbo"),
        source_entry("dzm_dup\\probe2.txt", "dzm_dup", "@m", "addons/dup2.pbo"),
    ];

    let lookup = FileLookup::new([one]);

    assert_eq!(
        lookup
            .get("dzm_dup\\probe.txt")
            .map(|entry| entry.pbo.pbo.as_str()),
        Some("addons/dup.pbo")
    );
    assert!(
        lookup.get("dzm_dup\\probe2.txt").is_none(),
        "the second PBO with the prefix is not mounted"
    );
}

/// A later source wins also when its prefix is nested in the prefix of a PBO of an earlier source.
#[test]
fn lookup_nested_prefix_later_source_wins() {
    let outer = vec![source_entry(
        "m\\sub\\w.txt",
        "m",
        "vanilla",
        "addons/m.pbo",
    )];
    let inner = vec![source_entry(
        "m\\sub\\w.txt",
        "m\\sub",
        "@a",
        "addons/sub.pbo",
    )];

    let lookup = FileLookup::new([outer, inner]);
    assert_eq!(found(&lookup, "m\\sub\\w.txt").as_deref(), Some("@a"));

    // the same pair of PBOs the other way round: the `m` PBO is in the mod, the `m\sub` PBO in the game
    let outer = vec![source_entry("m\\sub\\w.txt", "m", "@a", "addons/m.pbo")];
    let inner = vec![source_entry(
        "m\\sub\\w.txt",
        "m\\sub",
        "vanilla",
        "addons/sub.pbo",
    )];
    let lookup = FileLookup::new([inner, outer]);
    assert_eq!(
        found(&lookup, "m\\sub\\w.txt").as_deref(),
        Some("@a"),
        "the later source wins either way round"
    );
}

/// Inside one source, the first PBO of the walk keeps its file when two prefixes overlap.
#[test]
fn lookup_duplicate_inside_one_source() {
    let one = vec![
        source_entry("m\\sub\\w.txt", "m\\sub", "@m", "addons/a_inner.pbo"),
        source_entry("m\\sub\\w.txt", "m", "@m", "addons/b_outer.pbo"),
        source_entry("m\\y.txt", "m", "@m", "addons/b_outer.pbo"),
    ];

    let lookup = FileLookup::new([one]);

    assert_eq!(
        lookup
            .get("m\\sub\\w.txt")
            .map(|entry| entry.pbo.pbo.as_str()),
        Some("addons/a_inner.pbo")
    );
    assert_eq!(
        lookup.get("m\\y.txt").map(|entry| entry.pbo.pbo.as_str()),
        Some("addons/b_outer.pbo")
    );
}

/// The cache builds the file index once, and builds it again when a PBO changes.
#[test]
fn file_index_is_cached_and_rebuilt() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path().join("game");
    plant_root(&root);
    let cache = tmp.path().join("cache");
    fs::create_dir_all(&cache).expect("the cache folder is created");
    let mut warnings = Warnings::new();
    let inputs = pbo_files(&root, &mut warnings).expect("the PBO files of the game");
    let options = CacheOptions::new(cache, "test");
    let builds = Cell::new(0usize);

    let first = cached(
        &options,
        "files-vanilla",
        &inputs,
        false,
        &mut warnings,
        |w| {
            builds.set(builds.get() + 1);
            FileIndex::build(&root, "vanilla", &FileIndexOptions::default(), w)
        },
    )
    .expect("the first index");
    assert_eq!(builds.get(), 1, "the first call builds the index");
    assert_eq!(first.format, FILES_FORMAT);
    assert_eq!(first.source, "vanilla");
    assert_eq!(first.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(first.inputs.len(), inputs.len());
    assert_eq!(
        paths(&first.files),
        [
            "dz\\gear\\bag.p3d",
            "dz\\plants\\tree\\data\\t.rvmat",
            "dz\\plants\\tree\\data\\t_co.paa",
            "dz\\plants\\tree\\t.p3d",
        ]
    );

    let second = cached(
        &options,
        "files-vanilla",
        &inputs,
        false,
        &mut warnings,
        |w| {
            builds.set(builds.get() + 1);
            FileIndex::build(&root, "vanilla", &FileIndexOptions::default(), w)
        },
    )
    .expect("the cached index");
    assert_eq!(builds.get(), 1, "the second call reads the cache");
    assert_eq!(second, first);

    // a.pbo gets another entry: the cache is stale
    write_pbo(
        &root.join("addons"),
        "a.pbo",
        "dz\\plants",
        &[
            ("tree\\t.p3d", b"model"),
            ("tree\\data\\new_co.paa", b"new"),
        ],
    );
    let third = cached(
        &options,
        "files-vanilla",
        &inputs,
        false,
        &mut warnings,
        |w| {
            builds.set(builds.get() + 1);
            FileIndex::build(&root, "vanilla", &FileIndexOptions::default(), w)
        },
    )
    .expect("the rebuilt index");
    assert_eq!(builds.get(), 2, "a changed PBO rebuilds the index");
    assert!(
        paths(&third.files).contains(&"dz\\plants\\tree\\data\\new_co.paa"),
        "the new entry is listed: {:?}",
        paths(&third.files)
    );
}

/// Sets the mode of `path` to `000`, and reports whether that stops this process: one that runs as root reads
/// the path anyway, and a test that needs the failure skips itself.
#[cfg(unix)]
fn lock(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(0o000)).expect("the mode is set");
    if path.is_dir() {
        fs::read_dir(path).is_err()
    } else {
        fs::File::open(path).is_err()
    }
}

/// Gives the owner the rights back that [`lock`] took.
#[cfg(unix)]
fn unlock(path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("the mode is restored");
}

/// A PBO without a prefix lists its entries under their own name, and `read_entry` reads one of them.
#[test]
fn files_lists_a_pbo_without_a_prefix() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    write_pbo(
        &root.join("addons"),
        "plain.pbo",
        "",
        &[("tree/a.paa", b"a data")],
    );
    let mut warnings = Warnings::new();

    let listed =
        files(root, "mod", &FileIndexOptions::default(), &mut warnings).expect("the index builds");

    assert_eq!(paths(&listed), ["tree\\a.paa"], "no prefix, no separator");
    assert_eq!(
        listed.first().map(|entry| entry.prefix.as_str()),
        Some(""),
        "the entry has no prefix"
    );
    assert_eq!(warnings.warnings(), []);
    assert_eq!(
        read_entry(root, &listed[0]).expect("the entry reads"),
        b"a data",
        "an entry of a PBO without a prefix reads by its own name"
    );
}

/// An entry name that is not a safe relative path is refused by `read_entry`, and `read_entries` reports it for
/// that entry only.
#[test]
fn unsafe_entry_names_are_refused_by_the_readers() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    let addons = root.join("addons");
    write_pbo(&addons, "ok.pbo", "dz", &[("a.paa", b"a")]);
    // `PBO::insert_entry` refuses an unsafe name, so this PBO comes from hand-built bytes
    fs::write(
        addons.join("unsafe.pbo"),
        support::raw_pbo(&[("..\\x.paa", b"x")], &[("prefix", "x")]),
    )
    .expect("the PBO file is created");
    let entry = FileEntry::new("x\\..\\x.paa", PboRef::new("mod", "addons/unsafe.pbo"));

    let error = read_entry(root, &entry).expect_err("the name inside the PBO is not safe");
    assert!(
        error.to_string().contains("Unsafe name"),
        "the error says what is wrong: {error}"
    );

    let results = read_entries(root, &[entry], &ReadEntriesOptions::default());
    let error = results
        .first()
        .expect("one result per entry")
        .1
        .as_ref()
        .expect_err("the name inside the PBO is not safe");
    assert!(
        error.to_string().contains("Unsafe name"),
        "the result of the entry says what is wrong: {error}"
    );
}

/// `read_entries` reports an entry whose path does not start with the prefix of its PBO and a PBO whose header
/// block cannot be read, and the entries of the other PBOs still read.
#[test]
fn read_entries_reports_an_entry_outside_the_prefix_and_an_unreadable_pbo() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    let addons = root.join("addons");
    write_pbo(&addons, "a.pbo", "dz\\a", &[("one.paa", b"one")]);
    fs::write(addons.join("b_junk.pbo"), b"not a PBO").expect("the junk file is created");
    let entries = [
        FileEntry::new("other\\one.paa", PboRef::new("mod", "addons/a.pbo")),
        FileEntry::new("dz\\a\\one.paa", PboRef::new("mod", "addons/b_junk.pbo")),
        FileEntry::new("dz\\a\\one.paa", PboRef::new("mod", "addons/a.pbo")),
    ];

    let results = read_entries(root, &entries, &ReadEntriesOptions::default());

    let outside = results[0]
        .1
        .as_ref()
        .expect_err("the path is not below the prefix of the PBO");
    assert!(
        outside
            .to_string()
            .contains("does not start with the prefix"),
        "the error says what is wrong: {outside}"
    );
    let unreadable = results[1].1.as_ref().expect_err("the PBO cannot be read");
    assert!(
        unreadable.to_string().contains("b_junk.pbo"),
        "the error names the PBO: {unreadable}"
    );
    assert_eq!(
        results[2].1.as_ref().expect("the entry reads"),
        b"one",
        "the entries of the other PBOs still read"
    );
}

/// A folder of the walk that cannot be listed is a warning: the caller gets what the other folders hold.
#[cfg(unix)]
#[test]
fn files_warns_on_a_folder_of_the_walk_it_cannot_list() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    let addons = root.join("addons");
    write_pbo(&addons, "a.pbo", "dz", &[("a.paa", b"a")]);
    if !lock(&addons) {
        unlock(&addons);
        // the process reads the folder anyway (it runs as root), so it cannot hold a folder it cannot list
        return;
    }

    let mut warnings = Warnings::new();
    let listed = files(root, "mod", &FileIndexOptions::default(), &mut warnings)
        .expect("the walk of the root still runs");
    unlock(&addons);

    assert!(listed.is_empty(), "{listed:?}");
    // one warning, which names the folder
    let [warning] = warnings.warnings() else {
        panic!("one warning: {:?}", warnings.warnings());
    };
    assert_eq!(warning.name, Some("api-files-capped"));
    assert!(
        warning.message.contains(&addons.display().to_string()),
        "{}",
        warning.message
    );
}

/// A PBO that the walk cannot open is a warning, and the other PBOs of the folder are still listed.
#[cfg(unix)]
#[test]
fn files_warns_about_a_pbo_it_cannot_open() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    let addons = root.join("addons");
    write_pbo(&addons, "a_locked.pbo", "x", &[("a.paa", b"a")]);
    write_pbo(&addons, "b_open.pbo", "y", &[("b.paa", b"b")]);
    let locked = addons.join("a_locked.pbo");
    if !lock(&locked) {
        unlock(&locked);
        // the process opens the PBO anyway (it runs as root), so it cannot hold a PBO it cannot open
        return;
    }

    let mut warnings = Warnings::new();
    let listed = files(root, "mod", &FileIndexOptions::default(), &mut warnings)
        .expect("the walk of the root still runs");
    unlock(&locked);

    assert_eq!(paths(&listed), ["y\\b.paa"]);
    let raised = warnings.warnings();
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert_eq!(
        raised.first().and_then(|warning| warning.name),
        Some("api-bad-pbo")
    );
    assert!(
        raised
            .first()
            .and_then(|warning| warning.file.as_deref())
            .is_some_and(|file| file.contains("a_locked.pbo")),
        "the warning names the PBO: {raised:?}"
    );
}

/// `pbo_files` gives the same error as `files` for a root whose folder cannot be listed.
#[test]
fn pbo_files_rejects_a_missing_root() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let missing = tmp.path().join("not-there");

    assert!(pbo_files(&missing, &mut Warnings::new()).is_err());
}

/// A filter of one empty extension lists nothing, because no entry has an empty extension.
#[test]
fn files_filter_of_an_empty_extension_lists_nothing() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path();
    plant_root(root);

    let listed = files(
        root,
        "vanilla",
        &FileIndexOptions::default().with_extensions([""]),
        &mut Warnings::new(),
    )
    .expect("the index builds");

    assert!(listed.is_empty(), "{listed:?}");
}

/// A game folder can hold mods, in folders whose names start with `@` or `!`. Only the game folder leaves them
/// out: the root of a mod can have such a name, and other callers list everything.
#[test]
fn the_mod_folders_of_a_game_folder_are_left_out_on_request() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path().join("@Game");
    plant_root(&root);
    // SteamCMD can put the workshop items of a server into the server folder (#166)
    let mods = [
        "@Mod/addons",
        "!dzsl/@Other/addons",
        "steamapps/workshop/content/221100/1/addons",
    ];
    for folder in mods {
        write_pbo(
            &root.join(folder),
            "m.pbo",
            "dz\\mod",
            &[("m.p3d", b"model")],
        );
    }
    write_pbo(
        &root.join("sakhal/addons"),
        "map.pbo",
        "dz\\sakhal",
        &[("rock.p3d", b"model")],
    );
    let mut warnings = Warnings::new();
    let all = FileIndexOptions::default();
    let game = FileIndexOptions::default().without_mod_folders();

    let listed = files(&root, "vanilla", &all, &mut warnings).expect("the index builds");
    assert_eq!(
        listed.iter().filter(|e| e.path == "dz\\mod\\m.p3d").count(),
        3
    );
    let listed = files(&root, "vanilla", &game, &mut warnings).expect("the index builds");
    assert!(
        !paths(&listed).contains(&"dz\\mod\\m.p3d"),
        "{:?}",
        paths(&listed)
    );
    assert!(paths(&listed).contains(&"dz\\sakhal\\rock.p3d"));

    assert_eq!(pbo_files(&root, &mut warnings).expect("listed").len(), 6);
    assert_eq!(
        pbo_files_with(&root, &game, &mut warnings)
            .expect("listed")
            .len(),
        3
    );
    let shapes = ShapeIndex::build(
        &root,
        "vanilla",
        &ShapeOptions::default().without_mod_folders(),
        &mut warnings,
    )
    .expect("the shapes build");
    // the three models of the game are no models, so they are counted
    assert_eq!(shapes.not_models, 3);
}

/// Threads that use one key of one cache folder all get the index, and leave one whole file.
#[test]
fn threads_share_a_cached_index() {
    let tmp = tempfile::tempdir().expect("a temporary directory");
    let root = tmp.path().join("game");
    plant_root(&root);
    let dir = tmp.path().join("cache");
    fs::create_dir_all(&dir).expect("the cache folder is created");
    let index = |refresh| {
        let mut warnings = Warnings::new();
        let inputs = pbo_files(&root, &mut warnings).expect("the PBO files of the game");
        let options = CacheOptions::new(dir.clone(), "test");
        let found = cached(&options, "files", &inputs, refresh, &mut warnings, |w| {
            FileIndex::build(&root, "vanilla", &FileIndexOptions::default(), w)
        })
        .expect("the index");
        assert!(warnings.warnings().is_empty(), "{:?}", warnings.warnings());
        paths(&found.files).join("\n")
    };
    let want = index(false);
    fs::remove_file(dir.join("files.json")).expect("remove");
    std::thread::scope(|scope| {
        for thread in 0..4 {
            let (index, want) = (&index, &want);
            scope.spawn(move || {
                for i in 0..20 {
                    assert_eq!(&index((i + thread) % 3 == 0), want);
                }
            });
        }
    });
    let names: Vec<_> = fs::read_dir(&dir)
        .expect("dir")
        .map(|entry| entry.expect("an entry").file_name())
        .collect();
    assert_eq!(names, ["files.json"]);
    assert_eq!(index(false), want);
}

/// #185: the files for `binarize.exe` come from the PBO that the game takes, in any case of the path.
#[test]
fn lookup_files_reads_the_file_that_the_game_takes() {
    let dir = tempfile::tempdir().unwrap();
    let (game, a) = (dir.path().join("game"), dir.path().join("@a"));
    write_pbo(
        &game.join("addons"),
        "x.pbo",
        "dz\\data",
        &[("a.rvmat", b"game"), ("b.rvmat", b"base")],
    );
    write_pbo(
        &a.join("addons"),
        "x.pbo",
        "dz\\data",
        &[("a.rvmat", b"mod")],
    );
    let mut warnings = Warnings::new();
    let list = |root: &Path, source: &str, warnings: &mut Warnings| {
        files(root, source, &FileIndexOptions::default(), warnings).unwrap()
    };
    let vanilla = list(&game, "vanilla", &mut warnings);
    let of_mod = list(&a, "@a", &mut warnings);

    let mut alone = LookupFiles::new(
        FileLookup::new([vanilla.clone()]),
        [("vanilla".to_string(), game.clone())],
    );
    let mut read = |path: &str| alone.read(path, &mut warnings).map(Result::unwrap);
    assert_eq!(read("DZ/Data/B.rvmat").as_deref(), Some(&b"base"[..]));
    assert_eq!(read("dz\\data\\a.rvmat").as_deref(), Some(&b"game"[..]));
    assert_eq!(read("dz\\data\\c.rvmat"), None);

    let mut both = LookupFiles::new(FileLookup::new([vanilla, of_mod]), [("@a".to_string(), a)]);
    let data = both.read("dz\\data\\a.rvmat", &mut warnings);
    assert_eq!(data.unwrap().unwrap(), b"mod");
    // a source without a folder is an error, not a missing file
    let mut unknown =
        LookupFiles::new(FileLookup::new([list(&game, "vanilla", &mut warnings)]), []);
    assert!(
        unknown
            .read("dz\\data\\b.rvmat", &mut warnings)
            .unwrap()
            .is_err()
    );
}
