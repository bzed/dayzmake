//! Tests of the files that a scene reads from the PBOs of the game and the mods.
#![cfg(all(feature = "render", feature = "index"))]
#![expect(clippy::expect_used, reason = "tests; a failure is the point")]

mod support;

use std::fs::{self, File};
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

use dayzmake_core::index::files::{FileIndexOptions, FileLookup, files};
use dayzmake_core::render::{Assets, LookupAssets};
use dayzmake_core::warning::Warnings;

/// A PBO with the prefix `dz\x` and `entries` in `<root>/addons/a.pbo`.
fn write_pbo(root: &Path, entries: &[(&str, &[u8])]) {
    fs::create_dir_all(root.join("addons")).expect("folder");
    let bytes = support::raw_pbo(entries, &[("prefix", "dz\\x")]);
    fs::write(root.join("addons/a.pbo"), bytes).expect("writes");
}

fn lookup(root: &Path) -> FileLookup {
    let list = files(
        root,
        "vanilla",
        &FileIndexOptions::default(),
        &mut Warnings::new(),
    )
    .expect("files");
    FileLookup::new(vec![list])
}

fn assets<'a>(lookup: &'a FileLookup, root: &Path) -> LookupAssets<'a> {
    LookupAssets::new(lookup, [("vanilla".to_owned(), root.to_path_buf())])
}

fn read(assets: &mut LookupAssets<'_>, path: &str) -> Vec<u8> {
    assets.read(path).expect("there").expect("reads")
}

/// The header of a PBO is read once: the reader keeps the places of its files while the file of the PBO has
/// the same length and time.
#[test]
fn the_header_of_a_pbo_is_read_once() {
    let tmp = tempfile::tempdir().expect("temp");
    write_pbo(tmp.path(), &[("a.txt", b"first"), ("b.txt", b"second")]);
    let lookup = lookup(tmp.path());
    let mut assets = assets(&lookup, tmp.path());
    assert_eq!(read(&mut assets, "dz\\x\\a.txt"), b"first");

    // damage the start of the header and keep the length and the time
    let path = tmp.path().join("addons/a.pbo");
    let time = fs::metadata(&path)
        .and_then(|metadata| metadata.modified())
        .expect("time");
    let mut file = File::options().write(true).open(&path).expect("opens");
    file.seek(SeekFrom::Start(0)).expect("seeks");
    file.write_all(&[0xff; 24]).expect("writes");
    file.set_modified(time).expect("time");
    drop(file);

    assert_eq!(read(&mut assets, "dz/x/b.txt"), b"second");
}

#[test]
fn a_pbo_that_changes_is_read_again() {
    let tmp = tempfile::tempdir().expect("temp");
    write_pbo(tmp.path(), &[("a.txt", b"first"), ("b.txt", b"second")]);
    let lookup = lookup(tmp.path());
    let mut assets = assets(&lookup, tmp.path());
    assert_eq!(read(&mut assets, "dz\\x\\a.txt"), b"first");

    write_pbo(tmp.path(), &[("b.txt", b"another text")]);
    assert_eq!(read(&mut assets, "dz\\x\\b.txt"), b"another text");
    let gone = assets.read("dz\\x\\a.txt").expect("in the lookup");
    let why = gone.expect_err("not in the PBO").to_string();
    assert!(why.contains("does not hold"), "{why}");
}

#[test]
fn a_compressed_entry_and_a_missing_path_are_read() {
    let tmp = tempfile::tempdir().expect("temp");
    let data = b"packed packed packed";
    let stored = support::lzss_literals(data);
    let original = u32::try_from(data.len()).expect("small");
    fs::create_dir_all(tmp.path().join("addons")).expect("folder");
    let bytes = support::raw_pbo_with_headers(
        &[("a.txt", &stored, support::CPRS, original)],
        &[("prefix", "dz\\x")],
    );
    fs::write(tmp.path().join("addons/a.pbo"), bytes).expect("writes");
    let lookup = lookup(tmp.path());
    let mut assets = assets(&lookup, tmp.path());
    assert_eq!(read(&mut assets, "dz\\x\\a.txt"), data);
    assert!(assets.read("dz\\x\\none.txt").is_none());
}

#[test]
fn a_truncated_entry_is_an_error() {
    let tmp = tempfile::tempdir().expect("temp");
    write_pbo(tmp.path(), &[("a.txt", b"first"), ("b.txt", &[7; 100])]);
    let lookup = lookup(tmp.path());
    let path = tmp.path().join("addons/a.pbo");
    let length = fs::metadata(&path).expect("metadata").len();
    let file = File::options().write(true).open(&path).expect("opens");
    // the checksum of the PBO and the end of the last entry
    file.set_len(length - 60).expect("cuts");
    drop(file);
    let mut assets = assets(&lookup, tmp.path());
    assert_eq!(read(&mut assets, "dz\\x\\a.txt"), b"first");
    let cut = assets.read("dz\\x\\b.txt").expect("there");
    let why = cut.expect_err("truncated").to_string();
    assert!(why.contains("truncated"), "{why}");
}
