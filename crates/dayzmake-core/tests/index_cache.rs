//! The `index` feature: a cached index gives the warnings of its build again (#192).
#![cfg(feature = "index")]
#![expect(clippy::unwrap_used, reason = "tests; a failure is the point")]

use std::cell::Cell;
use std::fs;
use std::path::PathBuf;

use dayzmake_core::index::cache::{CacheOptions, Cacheable, InputStamp, cached};
use dayzmake_core::warning::{Warning, WarningKind, WarningSink, Warnings};
use serde::{Deserialize, Serialize};

/// The smallest index that the cache can store.
#[derive(Serialize, Deserialize)]
struct Index {
    inputs: Vec<InputStamp>,
}

impl Cacheable for Index {
    fn is_current(&self, want: &[InputStamp], _tool_version: &str) -> bool {
        self.inputs == want
    }

    fn set_inputs(&mut self, inputs: Vec<InputStamp>) {
        self.inputs = inputs;
    }
}

struct Cache {
    dir: tempfile::TempDir,
    options: CacheOptions,
    builds: Cell<usize>,
}

impl Cache {
    fn new() -> Cache {
        let dir = tempfile::tempdir().unwrap();
        let options = CacheOptions::new(dir.path().to_path_buf(), "test");
        Cache {
            dir,
            options,
            builds: Cell::new(0),
        }
    }

    fn file(&self) -> PathBuf {
        self.dir.path().join("k.json")
    }

    /// One call of `cached` whose build raises `raise`.
    fn load(&self, sink: &mut dyn WarningSink, raise: &[Warning]) {
        cached(&self.options, "k", &[], false, sink, |w| {
            self.builds.set(self.builds.get() + 1);
            for warning in raise {
                w.warn(warning.clone());
            }
            Ok(Index { inputs: Vec::new() })
        })
        .unwrap();
    }

    fn call(&self, raise: &[Warning]) -> Vec<Warning> {
        let mut warnings = unlimited();
        self.load(&mut warnings, raise);
        warnings.into_warnings()
    }
}

fn unlimited() -> Warnings {
    let mut warnings = Warnings::new();
    warnings.unlimited();
    warnings
}

fn named(name: &'static str, message: &str) -> Warning {
    Warning::new(Some(name), message)
}

#[test]
fn a_hit_gives_the_warnings_of_the_build_in_their_order() {
    let cache = Cache::new();
    let raise = [
        named("api-bad-config", "one").in_file("a.pbo").at_line(3),
        Warning::note("a note"),
        Warning::new(None, "no name").in_file("b"),
        named("api-bad-pbo", "two"),
        named("api-bad-config", "three"),
    ];
    let first = cache.call(&raise);
    let second = cache.call(&[]);
    assert_eq!(cache.builds.get(), 1);
    assert_eq!(first, raise);
    assert_eq!(second, raise);
    assert_eq!(second[1].kind, WarningKind::Note);
}

#[test]
fn a_muted_warning_is_stored_for_the_next_caller() {
    let cache = Cache::new();
    let mut muted = Warnings::new();
    muted.mute("api-bad-config");
    cache.load(&mut muted, &[named("api-bad-config", "broken")]);
    assert_eq!(muted.warnings(), []);
    assert_eq!(cache.call(&[]), [named("api-bad-config", "broken")]);
    assert_eq!(cache.builds.get(), 1);
}

/// A build that skips the work for a suppressed warning (as the config parser does) still gives it to the cache.
#[test]
fn a_build_is_not_told_that_a_muted_warning_is_suppressed() {
    let cache = Cache::new();
    let mut muted = Warnings::new();
    muted.mute("api-bad-config");
    cached(&cache.options, "k", &[], false, &mut muted, |w| {
        assert!(!w.is_suppressed(Some("api-bad-config")));
        for at in 0..101 {
            w.warn(named("api-bad-config", &at.to_string()));
        }
        assert!(w.is_suppressed(Some("api-bad-config")));
        assert!(!w.is_suppressed(Some("api-bad-pbo")));
        Ok(Index { inputs: Vec::new() })
    })
    .unwrap();
}

#[test]
fn the_cache_keeps_100_warnings_of_a_name_and_says_when_there_were_more() {
    let cache = Cache::new();
    let mut raise: Vec<Warning> = (0..100)
        .map(|at| named("api-bad-pbo", &at.to_string()))
        .collect();
    // notes and warnings without a name are one group
    raise.extend((0..60).map(|at| Warning::note(at.to_string())));
    raise.extend((0..60).map(|at| Warning::new(None, at.to_string())));
    raise.extend((0..103).map(|at| named("api-bad-config", &at.to_string())));
    let first = cache.call(&raise);
    assert_eq!(first, raise);
    let second = cache.call(&[]);
    assert_eq!(cache.builds.get(), 1);
    let of = |name: Option<&str>| -> Vec<&Warning> {
        second.iter().filter(|w| w.name == name).collect()
    };
    // exactly 100 is not more than 100
    assert_eq!(of(Some("api-bad-pbo")).len(), 100);
    assert_eq!(of(Some("api-bad-config")).len(), 101);
    assert_eq!(of(None).len(), 101);
    for name in [Some("api-bad-config"), None] {
        let last = of(name)[100];
        assert!(
            last.message.contains("the cache does not keep them"),
            "{last}"
        );
    }
}

#[test]
fn a_build_with_an_unknown_warning_name_is_not_stored() {
    let cache = Cache::new();
    // an older index of the key must not come back
    cache.call(&[]);
    fs::write(cache.file(), b"old").unwrap();
    let raise = [named("x-of-the-program", "mine")];
    for builds in [2, 3] {
        let got = cache.call(&raise);
        assert_eq!(cache.builds.get(), builds);
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!(got[0], raise[0]);
        assert_eq!(got[1].name, Some("api-cache"));
        assert!(got[1].message.contains("x-of-the-program"), "{}", got[1]);
        assert!(!cache.file().exists());
    }
}

#[test]
fn the_program_adds_its_warning_names() {
    let mut cache = Cache::new();
    cache.options = cache
        .options
        .clone()
        .with_warning_names(&["x-of-the-program"]);
    let raise = [named("x-of-the-program", "mine")];
    assert_eq!(cache.call(&raise), raise);
    assert_eq!(cache.call(&[]), raise);
    assert_eq!(cache.builds.get(), 1);
    // a program that does not know the name builds again
    cache.options = CacheOptions::new(cache.dir.path().to_path_buf(), "test");
    cache.call(&[]);
    assert_eq!(cache.builds.get(), 2);
}

#[test]
fn the_warning_of_the_cache_itself_is_not_stored() {
    let cache = Cache::new();
    cache.call(&[named("api-cache", "no folder")]);
    assert_eq!(cache.call(&[]), []);
    assert_eq!(cache.builds.get(), 1);
}

#[test]
fn an_old_or_damaged_file_is_built_again() {
    for bytes in [&b"{\"inputs\":[]}"[..], b"{\"warnings\":[", b"", b"[]"] {
        let cache = Cache::new();
        fs::write(cache.file(), bytes).unwrap();
        cache.call(&[]);
        cache.call(&[]);
        assert_eq!(cache.builds.get(), 1, "{bytes:?}");
        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(cache.file()).unwrap()).unwrap();
        assert_eq!(json["warnings"], serde_json::json!([]));
        assert_eq!(json["index"]["inputs"], serde_json::json!([]));
    }
}

/// The codes of the model check are warning names of the library too: a build that checks models is stored.
#[test]
fn a_code_of_the_model_check_is_a_known_name() {
    let cache = Cache::new();
    let raise: Vec<Warning> = dayzmake_core::p3d::check::codes()
        .iter()
        .map(|code| Warning::new(Some(code), *code))
        .collect();
    assert!(raise.len() > 20);
    assert_eq!(cache.call(&raise), raise);
    assert_eq!(cache.call(&[]), raise);
    assert_eq!(cache.builds.get(), 1);
}
