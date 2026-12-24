//! Tests of the cache of pictures.
#![cfg(all(feature = "render", feature = "index"))]
#![expect(clippy::expect_used, reason = "tests; a failure is the point")]

use std::cell::Cell;
use std::fs;
use std::io::Error;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use dayzmake_core::index::cache::InputStamp;
use dayzmake_core::render::{Drawing, PictureCache, PictureKey, RenderOptions, View};
use dayzmake_core::warning::{Warning, Warnings};

/// Bytes that look like a whole PNG: the magic, `fill` and the end chunk.
fn png(fill: u8, len: usize) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend(std::iter::repeat_n(fill, len));
    bytes.extend_from_slice(b"\0\0\0\0IEND\xae\x42\x60\x82");
    bytes
}

fn key(object: &str) -> PictureKey {
    PictureKey::new(
        object,
        RenderOptions::default(),
        vec![InputStamp::new(PathBuf::from("/a.pbo"), 1, 2)],
    )
}

/// A drawing with `png(fill, len)`.
fn drawing(fill: u8, len: usize) -> Drawing {
    Drawing::new(png(fill, len), 0)
}

/// A cache and the number of the calls of `draw`.
struct Counted {
    cache: PictureCache,
    draws: Cell<u8>,
}

impl Counted {
    fn new(dir: &Path) -> Self {
        Counted {
            cache: PictureCache::new(dir.join("pictures"), "1.0"),
            draws: Cell::new(0),
        }
    }

    fn get(&self, key: &PictureKey, refresh: bool) -> (PathBuf, Vec<u8>) {
        let mut warnings = Warnings::new();
        let found = self
            .cache
            .get_or_draw(key, refresh, &mut warnings, |_| {
                self.draws.set(self.draws.get() + 1);
                Ok(drawing(self.draws.get(), 10))
            })
            .expect("a picture");
        assert!(warnings.warnings().is_empty(), "{:?}", warnings.warnings());
        (found.0, found.1.png)
    }
}

#[test]
fn an_unchanged_picture_is_not_drawn_again() {
    let tmp = tempfile::tempdir().expect("tmp");
    let cache = Counted::new(tmp.path());
    let (path, bytes) = cache.get(&key("a"), false);
    assert_eq!(fs::read(&path).expect("stored"), bytes);
    let name = path.file_name().and_then(|n| n.to_str()).expect("name");
    let (stem, extension) = name.split_once('.').expect("extension");
    assert_eq!((stem.len(), extension), (40, "png"));
    assert!(stem.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(cache.get(&key("a"), false), (path, bytes));
    assert_eq!(cache.draws.get(), 1);
}

#[test]
fn other_options_version_or_stamps_draw_again() {
    let tmp = tempfile::tempdir().expect("tmp");
    let mut cache = Counted::new(tmp.path());
    let first = key("a");
    let mut paths = vec![cache.get(&first, false).0];
    paths.push(cache.get(&key("b"), false).0);
    let mut size = first.clone();
    size.options = RenderOptions::new(512, 1024, None);
    paths.push(cache.get(&size, false).0);
    let mut view = first.clone();
    view.options.view = Some(View::Top);
    paths.push(cache.get(&view, false).0);
    for options in [
        first.options.without_decorations(),
        first.options.with_background([1, 2, 3, 0]),
    ] {
        let mut other = first.clone();
        other.options = options;
        paths.push(cache.get(&other, false).0);
    }
    for stamp in [
        InputStamp::new(PathBuf::from("/b.pbo"), 1, 2),
        InputStamp::new(PathBuf::from("/a.pbo"), 3, 2),
        InputStamp::new(PathBuf::from("/a.pbo"), 1, 3),
    ] {
        let mut other = first.clone();
        other.inputs = vec![stamp];
        paths.push(cache.get(&other, false).0);
    }
    // the order of the inputs: a later mod wins
    let two = [
        InputStamp::new(PathBuf::from("/a.pbo"), 1, 2),
        InputStamp::new(PathBuf::from("/c.pbo"), 1, 2),
    ];
    for inputs in [two.to_vec(), two.iter().rev().cloned().collect()] {
        let mut other = first.clone();
        other.inputs = inputs;
        paths.push(cache.get(&other, false).0);
    }
    cache.cache.tool_version = "1.1".to_string();
    paths.push(cache.get(&first, false).0);
    assert_eq!(usize::from(cache.draws.get()), paths.len());
    paths.sort();
    paths.dedup();
    assert_eq!(usize::from(cache.draws.get()), paths.len());
}

#[test]
fn refresh_draws_again() {
    let tmp = tempfile::tempdir().expect("tmp");
    let cache = Counted::new(tmp.path());
    let first = cache.get(&key("a"), false);
    let second = cache.get(&key("a"), true);
    assert_eq!(cache.draws.get(), 2);
    assert_eq!(first.0, second.0);
    assert_ne!(first.1, second.1);
    assert_eq!(fs::read(second.0).expect("stored"), second.1);
}

#[test]
fn a_damaged_picture_is_drawn_again() {
    let tmp = tempfile::tempdir().expect("tmp");
    let cache = Counted::new(tmp.path());
    let (path, whole) = cache.get(&key("a"), false);
    for damaged in [
        b"not a picture".to_vec(),
        whole[..whole.len() - 1].to_vec(),
        whole[1..].to_vec(),
        Vec::new(),
    ] {
        fs::write(&path, damaged).expect("write");
        let (_, again) = cache.get(&key("a"), false);
        assert_eq!(fs::read(&path).expect("stored"), again);
    }
    assert_eq!(cache.draws.get(), 5);
}

#[test]
fn the_oldest_pictures_are_dropped() {
    let tmp = tempfile::tempdir().expect("tmp");
    let mut cache = Counted::new(tmp.path());
    // room for two pictures of 1,000 bytes and some more
    cache.cache.max_bytes = 2_500;
    let draw = |cache: &Counted, object: &str| {
        cache
            .cache
            .get_or_draw(&key(object), false, &mut Warnings::new(), |_| {
                Ok(drawing(0, 1_000))
            })
            .expect("a picture")
            .0
    };
    let age = |path: &Path, seconds: u64| {
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
        fs::File::options()
            .write(true)
            .open(path)
            .and_then(|file| file.set_modified(time))
            .expect("the time");
    };
    let first = draw(&cache, "a");
    let second = draw(&cache, "b");
    age(&first, 2_000);
    age(&second, 1_000);
    // a file that is not a picture of the cache stays
    let other = first.with_file_name("notes.png");
    fs::write(&other, png(0, 5_000)).expect("write");
    age(&other, 1);
    let third = draw(&cache, "c");
    assert!(first.exists(), "newer than the second");
    assert!(!second.exists(), "the oldest");
    assert!(third.exists());
    assert!(other.exists(), "not a picture of the cache");
    // a picture that is larger than the limit stays until the next one
    cache.cache.max_bytes = 10;
    let fourth = draw(&cache, "d");
    assert!(fourth.exists());
    assert!(!first.exists() && !third.exists());
}

/// Gets the picture "a"; the drawing gives `warning` and 3 empty slots. Returns the answer and the
/// warnings of the call.
fn get_warned(cache: &Counted, warning: &Warning) -> (PathBuf, Drawing, Vec<Warning>) {
    let mut warnings = Warnings::new();
    let (path, found) = cache
        .cache
        .get_or_draw(&key("a"), false, &mut warnings, |w| {
            cache.draws.set(cache.draws.get() + 1);
            w.warn(warning.clone());
            Ok(Drawing::new(png(1, 10), 3))
        })
        .expect("a picture");
    (path, found, warnings.warnings().to_vec())
}

#[test]
fn a_stored_picture_keeps_its_warnings() {
    let tmp = tempfile::tempdir().expect("tmp");
    let cache = Counted::new(tmp.path());
    let warning = Warning::new(Some("render-missing-texture"), "gone")
        .in_file("a.p3d")
        .at_line(7);
    let first = get_warned(&cache, &warning);
    assert_eq!(first.2, std::slice::from_ref(&warning));
    assert_eq!(get_warned(&cache, &warning), first);
    assert_eq!(cache.draws.get(), 1);
    // the file is the picture alone
    assert_eq!(fs::read(&first.0).expect("stored"), first.1.png);
}

#[test]
fn a_picture_whose_notes_are_not_its_own_is_drawn_again() {
    let tmp = tempfile::tempdir().expect("tmp");
    let cache = Counted::new(tmp.path());
    let warning = Warning::new(Some("render-missing-proxy"), "gone");
    let (path, ..) = get_warned(&cache, &warning);
    let notes = path.with_extension("json");
    let whole = fs::read(&notes).expect("the notes");
    let mut draws = 1;
    let mut again = |what: &str| {
        draws += 1;
        assert_eq!(
            get_warned(&cache, &warning).2,
            std::slice::from_ref(&warning),
            "{what}"
        );
        assert_eq!(cache.draws.get(), draws, "{what}");
    };
    fs::remove_file(&notes).expect("remove");
    again("no notes");
    fs::write(&notes, &whole[..whole.len() - 1]).expect("write");
    again("cut notes");
    let mut huge = whole.clone();
    huge.resize(1024 * 1024, b' ');
    fs::write(&notes, huge).expect("write");
    again("huge notes");
    // the picture of another writer
    fs::write(&path, png(9, 10)).expect("write");
    again("another picture");
}

#[test]
fn a_warning_that_cannot_be_stored_draws_again() {
    let tmp = tempfile::tempdir().expect("tmp");
    let cache = Counted::new(tmp.path());
    let unknown = Warning::new(Some("api-bad-pbo"), "no");
    let long = Warning::new(Some("render-missing-texture"), "x".repeat(100_000));
    for warning in [unknown, long] {
        cache.draws.set(0);
        assert_eq!(get_warned(&cache, &warning).2.len(), 1);
        assert_eq!(get_warned(&cache, &warning).2.len(), 1);
        assert_eq!(cache.draws.get(), 2);
    }
}

#[test]
fn a_picture_that_is_not_to_be_kept_is_not_stored() {
    let tmp = tempfile::tempdir().expect("tmp");
    let cache = Counted::new(tmp.path());
    let (path, _) = cache.get(&key("a"), false);
    // the inputs changed while the picture was drawn again
    let (_, found) = cache
        .cache
        .get_or_draw(&key("a"), true, &mut Warnings::new(), |_| {
            let mut found = drawing(5, 10);
            found.keep = false;
            Ok(found)
        })
        .expect("a picture");
    assert_eq!(found.png, png(5, 10));
    assert!(!path.exists(), "the old picture of the key is gone");
    assert!(!path.with_extension("json").exists());
    cache.get(&key("a"), false);
    assert_eq!(cache.draws.get(), 2);
}

#[test]
fn old_files_that_a_killed_process_left_are_removed() {
    let tmp = tempfile::tempdir().expect("tmp");
    let cache = Counted::new(tmp.path());
    let (path, _) = cache.get(&key("a"), false);
    let dir = path.parent().expect("parent");
    let name = "0123456789012345678901234567890123456789";
    let file = |name: String, old: bool| {
        let path = dir.join(name);
        fs::write(&path, b"part").expect("write");
        if old {
            fs::File::options()
                .write(true)
                .open(&path)
                .and_then(|file| file.set_modified(SystemTime::UNIX_EPOCH))
                .expect("the time");
        }
        path
    };
    let gone = [
        file(format!(".{name}.png.12.345.tmp"), true),
        file(format!(".{name}.json.12.345.tmp"), true),
        // notes without their picture
        file(format!("{name}.json"), false),
    ];
    let stay = [
        file(format!(".{name}.png.13.345.tmp"), false),
        file(format!(".{name}.txt.12.345.tmp"), true),
        file(".notes.png.12.345.tmp".to_string(), true),
        file("other.tmp".to_string(), true),
        file("other.json".to_string(), true),
    ];
    // a new cache scans the folder at its first store
    Counted::new(tmp.path()).get(&key("b"), false);
    assert_eq!(gone.map(|path| path.exists()), [false; 3]);
    assert_eq!(stay.map(|path| path.exists()), [true; 5]);
}

/// Stores a picture of 1,000 bytes and some more for `object`.
fn put(cache: &PictureCache, object: &str) {
    cache
        .get_or_draw(&key(object), false, &mut Warnings::new(), |_| {
            Ok(drawing(0, 1_000))
        })
        .expect("a picture");
}

/// Plants notes without a picture in the folder of `cache`. A scan of the folder removes them.
fn plant(cache: &PictureCache) -> PathBuf {
    fs::create_dir_all(&cache.dir).expect("dir");
    let path = cache
        .dir
        .join("0123456789012345678901234567890123456789.json");
    fs::write(&path, b"planted").expect("write");
    path
}

/// The total size of the files in `dir`.
fn total(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .expect("dir")
        .map(|entry| entry.and_then(|e| e.metadata()).expect("a file").len())
        .sum()
}

#[test]
fn a_folder_below_the_limit_is_scanned_once() {
    let tmp = tempfile::tempdir().expect("tmp");
    let cache = Counted::new(tmp.path()).cache;
    let planted = plant(&cache);
    put(&cache, "first");
    assert!(!planted.exists(), "the first store scans");
    let planted = plant(&cache);
    for i in 0..300 {
        put(&cache, &i.to_string());
    }
    assert!(planted.exists(), "no store below the limit scans");
}

#[test]
fn a_full_folder_is_not_scanned_at_each_store() {
    const STORES: usize = 500;
    let tmp = tempfile::tempdir().expect("tmp");
    let mut cache = Counted::new(tmp.path()).cache;
    put(&cache, "first");
    // all pictures have the same size; room for 100 of them
    let one = total(&cache.dir);
    cache.max_bytes = 100 * one;
    let mut scans = 0;
    for i in 0..STORES {
        let planted = plant(&cache);
        // the planted notes are not there for the check of the size
        put(&cache, &i.to_string());
        if planted.exists() {
            fs::remove_file(planted).expect("remove");
        } else {
            scans += 1;
        }
        assert!(total(&cache.dir) <= cache.max_bytes, "store {i}");
    }
    // A scan leaves at most 90 pictures, so the next one is at least 11 stores later.
    assert!(scans > 0, "the folder was full");
    assert!(scans <= STORES / 11 + 1, "{scans} scans");
}

#[test]
fn another_folder_is_scanned_and_a_clone_shares_the_size() {
    let tmp = tempfile::tempdir().expect("tmp");
    let cache = Counted::new(tmp.path()).cache;
    put(&cache, "a");
    let mut other = cache.clone();
    assert_eq!(other, cache);
    let planted = plant(&other);
    put(&other, "b");
    assert!(planted.exists(), "a clone does not scan again");
    other.dir = tmp.path().join("other");
    let planted = plant(&other);
    put(&other, "c");
    assert!(!planted.exists(), "the new folder is scanned");
}

#[test]
fn a_folder_that_cannot_be_written_is_a_warning() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("file"), b"").expect("write");
    let cache = PictureCache::new(tmp.path().join("file/pictures"), "1.0");
    let mut warnings = Warnings::new();
    let (path, bytes) = cache
        .get_or_draw(&key("a"), false, &mut warnings, |_| Ok(drawing(7, 10)))
        .expect("the picture is still drawn");
    assert_eq!(bytes, drawing(7, 10));
    assert!(!path.exists());
    let names: Vec<_> = warnings.warnings().iter().map(|w| w.name).collect();
    assert_eq!(names, [Some("api-cache")]);
}

#[test]
fn an_error_of_the_drawing_is_the_answer() {
    let tmp = tempfile::tempdir().expect("tmp");
    let cache = PictureCache::new(tmp.path().to_path_buf(), "1.0");
    let error = cache
        .get_or_draw(&key("a"), false, &mut Warnings::new(), |_| {
            Err(Error::other("no"))
        })
        .expect_err("an error");
    assert_eq!(error.to_string(), "no");
    assert_eq!(fs::read_dir(tmp.path()).expect("dir").count(), 0);
}
