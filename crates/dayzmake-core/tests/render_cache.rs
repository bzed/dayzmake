//! Tests of the cache of pictures.
#![cfg(all(feature = "render", feature = "index"))]
#![expect(clippy::expect_used, reason = "tests; a failure is the point")]

use std::cell::Cell;
use std::fs;
use std::io::Error;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use dayzmake_core::index::cache::InputStamp;
use dayzmake_core::render::{PictureCache, PictureKey, RenderOptions, View};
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
                Ok(png(self.draws.get(), 10))
            })
            .expect("a picture");
        assert!(warnings.warnings().is_empty(), "{:?}", warnings.warnings());
        found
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
                Ok(png(0, 1_000))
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

#[test]
fn a_picture_with_warnings_is_drawn_again() {
    let tmp = tempfile::tempdir().expect("tmp");
    let cache = Counted::new(tmp.path());
    for _ in 0..2 {
        let mut warnings = Warnings::new();
        let (path, bytes) = cache
            .cache
            .get_or_draw(&key("a"), false, &mut warnings, |w| {
                cache.draws.set(cache.draws.get() + 1);
                w.warn(Warning::new(Some("render-missing-texture"), "gone"));
                Ok(png(1, 10))
            })
            .expect("a picture");
        assert_eq!(warnings.warnings().len(), 1);
        assert_eq!(fs::read(path).expect("stored"), bytes);
    }
    assert_eq!(cache.draws.get(), 2);
    // and then one without a warning is kept
    cache.get(&key("a"), false);
    cache.get(&key("a"), false);
    assert_eq!(cache.draws.get(), 3);
}

#[test]
fn a_folder_that_cannot_be_written_is_a_warning() {
    let tmp = tempfile::tempdir().expect("tmp");
    fs::write(tmp.path().join("file"), b"").expect("write");
    let cache = PictureCache::new(tmp.path().join("file/pictures"), "1.0");
    let mut warnings = Warnings::new();
    let (path, bytes) = cache
        .get_or_draw(&key("a"), false, &mut warnings, |_| Ok(png(7, 10)))
        .expect("the picture is still drawn");
    assert_eq!(bytes, png(7, 10));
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
