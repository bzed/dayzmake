//! The `index` feature: one call gives the catalogue of a game folder and of mod folders.
#![cfg(feature = "index")]
#![expect(clippy::unwrap_used, reason = "tests; a failure is the point")]

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use dayzmake_core::index::cache::CacheOptions;
use dayzmake_core::index::load::{LoadOptions, Loaded, load, load_config};
use dayzmake_core::index::mods::{ModSource, ModSpec, resolve_mod};
use dayzmake_core::index::steam::Branch;
use dayzmake_core::pbo::PBO;
use dayzmake_core::warning::Warnings;
use tempfile::TempDir;

fn write_pbo(root: &Path, name: &str, prefix: &str, entries: &[(&str, &[u8])]) {
    let mut pbo = PBO::new();
    pbo.set_header_extension("prefix", prefix);
    for (entry, data) in entries {
        pbo.insert_entry(*entry, data.to_vec()).unwrap();
    }
    let dir = root.join("addons");
    fs::create_dir_all(&dir).unwrap();
    pbo.write(&mut File::create(dir.join(name)).unwrap())
        .unwrap();
}

struct Install {
    tmp: TempDir,
    game: PathBuf,
}

impl Install {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        write_pbo(
            &game,
            "config.pbo",
            "dz\\cfg",
            &[(
                "config.cpp",
                b"class CfgVehicles { class House { model = \"\\dz\\x\\a.p3d\"; }; };",
            )],
        );
        write_pbo(&game, "models.pbo", "dz\\x", &[("a.p3d", b"not a model")]);
        fs::create_dir_all(tmp.path().join("cache")).unwrap();
        Install { tmp, game }
    }

    fn mod_source(&self, name: &str, class: &str) -> ModSource {
        let dir = self.tmp.path().join(name);
        let config = format!("class CfgVehicles {{ class {class} {{}}; }};");
        write_pbo(
            &dir,
            "m.pbo",
            "my\\mod",
            &[("config.cpp", config.as_bytes())],
        );
        resolve_mod(&ModSpec::Dir(dir), Branch::Stable, &[]).unwrap()
    }

    fn options(&self) -> LoadOptions {
        let cache = CacheOptions::new(self.tmp.path().join("cache"), "test");
        LoadOptions::new(cache, Branch::Stable, "test build")
    }

    fn load(&self, mods: &[ModSource]) -> (Loaded, Warnings) {
        let mut warnings = Warnings::new();
        let loaded = load(&self.game, mods, &self.options(), &mut warnings).unwrap();
        (loaded, warnings)
    }

    fn cache_files(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.tmp.path().join("cache"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

fn messages(warnings: &Warnings) -> Vec<String> {
    warnings
        .warnings()
        .iter()
        .map(|w| w.message.clone())
        .collect()
}

#[test]
fn a_game_and_a_mod_load_with_one_call() {
    let install = Install::new();
    let one = install.mod_source("@one", "ModClass");
    let (loaded, _) = install.load(std::slice::from_ref(&one));
    let names: Vec<&str> = loaded.sources.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["vanilla", "_one"]);
    assert_eq!(loaded.sources[0].build.as_deref(), Some("test build"));
    assert_eq!(loaded.sources[0].classes, Some(2));
    assert_eq!(loaded.sources[1].classes, Some(2));
    assert!(loaded.sources.iter().all(|s| s.models.is_some()));
    assert_eq!(loaded.roots["vanilla"], install.game);
    assert_eq!(loaded.roots["_one"], one.dir);
    assert!(loaded.files.get("dz\\x\\a.p3d").is_some());
    assert!(loaded.config.live("cfgvehicles/modclass").is_some());
    assert_eq!(loaded.catalogue.resolve("House").unwrap().len(), 1);
    assert!(loaded.inputs.unchanged());
    assert_eq!(loaded.inputs.stamps().len(), 6);
}

#[test]
fn a_second_load_uses_the_cache() {
    let install = Install::new();
    let one = install.mod_source("@one", "ModClass");
    let (_, first) = install.load(std::slice::from_ref(&one));
    let hash = dayzmake_core::index::cache::dir_hash(&one.dir);
    assert_eq!(
        install.cache_files(),
        [
            format!("config-mod-_one-stable-{hash}.json"),
            "config-vanilla-stable.json".to_string(),
            format!("shapes-mod-_one-stable-{hash}.json"),
            "shapes-vanilla-stable.json".to_string(),
        ]
    );
    // a file that is used again keeps the build of the first load
    let mut warnings = Warnings::new();
    let cache = CacheOptions::new(install.tmp.path().join("cache"), "test");
    let options = LoadOptions::new(cache, Branch::Stable, "another build");
    let again = load(&install.game, &[one], &options, &mut warnings).unwrap();
    assert_eq!(again.sources[0].build.as_deref(), Some("test build"));
    assert_eq!(messages(&warnings), messages(&first));
}

#[test]
fn a_load_without_a_cache_folder_warns_and_goes_on() {
    let install = Install::new();
    let cache = CacheOptions::without_dir("no folder", "test");
    let options = LoadOptions::new(cache, Branch::Stable, "test build");
    let mut warnings = Warnings::new();
    let loaded = load(&install.game, &[], &options, &mut warnings).unwrap();
    assert_eq!(loaded.catalogue.resolve("House").unwrap().len(), 1);
    let cache_warnings: Vec<String> = messages(&warnings)
        .into_iter()
        .filter(|m| m.starts_with("no folder"))
        .collect();
    assert_eq!(
        cache_warnings,
        vec!["no folder; the index is built without a cache".to_string(); 2]
    );
    assert_eq!(install.cache_files(), Vec::<String>::new());
}

#[test]
fn mods_of_one_name_get_names_of_their_own() {
    let install = Install::new();
    let one = install.mod_source("a/@one", "A");
    let two = install.mod_source("b/@one", "B");
    let (loaded, _) = install.load(&[one, two]);
    let names: Vec<&str> = loaded.sources.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["vanilla", "_one", "_one-2"]);
    assert_eq!(loaded.roots.len(), 3);
}

#[test]
#[cfg(unix)]
fn a_bad_mod_is_a_warning() {
    use std::os::unix::fs::PermissionsExt;
    let install = Install::new();
    let bad = install.mod_source("@bad", "BadClass");
    let mode = |m| fs::set_permissions(&bad.dir, fs::Permissions::from_mode(m)).unwrap();
    // the folder can be passed through and not be listed
    mode(0o100);
    let listed = fs::read_dir(&bad.dir).is_ok();
    let mut warnings = Warnings::new();
    let loaded = load(
        &install.game,
        std::slice::from_ref(&bad),
        &install.options(),
        &mut warnings,
    );
    mode(0o700);
    if listed {
        // the user can list every folder (root)
        return;
    }
    let loaded = loaded.unwrap();
    assert!(
        messages(&warnings)
            .iter()
            .any(|m| m.starts_with("skipping the models of mod _bad: ")),
        "{:?}",
        messages(&warnings)
    );
    assert!(!loaded.roots.contains_key("_bad"));
    assert_eq!(loaded.sources[1].models, None);
    assert_eq!(loaded.sources[1].classes, None);
    assert!(
        messages(&warnings)
            .iter()
            .any(|m| m.starts_with("skipping mod _bad: cannot read "))
    );
}

#[test]
fn the_config_loads_alone() {
    let install = Install::new();
    let one = install.mod_source("@one", "ModClass");
    let mut warnings = Warnings::new();
    let (config, sources) =
        load_config(&install.game, &[one], &install.options(), &mut warnings).unwrap();
    assert!(config.live("cfgvehicles/modclass").is_some());
    assert_eq!(sources.len(), 2);
    assert!(sources.iter().all(|s| s.models.is_none()));
    assert!(
        install
            .cache_files()
            .iter()
            .all(|name| name.starts_with("config-"))
    );
}

#[test]
fn loaded_can_be_shared_by_threads() {
    fn is_sync<T: Sync + Send>() {}
    is_sync::<Loaded>();
}

/// Writes a PBO with one config class into the mod at `dir`.
fn add_class(dir: &Path, pbo: &str, class: &str) {
    let config = format!("class CfgVehicles {{ class {class} {{}}; }};");
    let model = format!("{class}.p3d");
    write_pbo(
        dir,
        pbo,
        &format!("my\\{class}"),
        &[("config.cpp", config.as_bytes()), (&model, b"not a model")],
    );
}

#[test]
fn a_pbo_that_is_added_after_the_mod_was_resolved_is_loaded() {
    let install = Install::new();
    let one = install.mod_source("@one", "One");
    add_class(&one.dir, "two.pbo", "Two");
    let (loaded, _) = install.load(std::slice::from_ref(&one));
    assert!(loaded.files.get("my\\Two\\Two.p3d").is_some());
    assert!(loaded.config.live("cfgvehicles/two").is_some());
    assert!(loaded.inputs.unchanged());
    add_class(&one.dir, "three.pbo", "Three");
    assert!(!loaded.inputs.unchanged());

    let mut warnings = Warnings::new();
    let (config, _) =
        load_config(&install.game, &[one], &install.options(), &mut warnings).unwrap();
    assert!(config.live("cfgvehicles/three").is_some());
}

#[test]
fn a_pbo_that_is_removed_after_the_mod_was_resolved_is_left_out() {
    let install = Install::new();
    let dir = install.tmp.path().join("@one");
    add_class(&dir, "one.pbo", "One");
    add_class(&dir, "two.pbo", "Two");
    let one = resolve_mod(&ModSpec::Dir(dir), Branch::Stable, &[]).unwrap();
    fs::remove_file(one.dir.join("addons/two.pbo")).unwrap();
    let (loaded, _) = install.load(std::slice::from_ref(&one));
    assert!(loaded.config.live("cfgvehicles/one").is_some());
    assert!(loaded.config.live("cfgvehicles/two").is_none());
    assert!(loaded.inputs.unchanged());

    let mut warnings = Warnings::new();
    let (config, _) =
        load_config(&install.game, &[one], &install.options(), &mut warnings).unwrap();
    assert!(config.live("cfgvehicles/two").is_none());
}

#[test]
fn the_stamps_of_now_can_be_compared_with_those_of_the_load() {
    let install = Install::new();
    let one = install.mod_source("@one", "One");
    let (loaded, _) = install.load(std::slice::from_ref(&one));
    let taken = loaded.inputs.stamps();
    assert_eq!(loaded.inputs.current().unwrap(), taken);

    add_class(&one.dir, "two.pbo", "Two");
    let more = loaded.inputs.current().unwrap();
    // each PBO is in the list of the config and in the list of the folder
    assert_eq!(more.len(), taken.len() + 2);

    fs::remove_file(one.dir.join("addons/two.pbo")).unwrap();
    fs::remove_file(one.dir.join("addons/m.pbo")).unwrap();
    assert_eq!(loaded.inputs.current().unwrap().len(), taken.len() - 2);

    fs::remove_dir_all(&install.game).unwrap();
    assert!(loaded.inputs.current().is_err());
}

#[test]
fn a_refresh_builds_the_indexes_again() {
    let install = Install::new();
    install.load(&[]);
    let cache = CacheOptions::new(install.tmp.path().join("cache"), "test");
    let options = LoadOptions::new(cache, Branch::Stable, "another build").with_refresh(true);
    let loaded = load(&install.game, &[], &options, &mut Warnings::new()).unwrap();
    assert_eq!(loaded.sources[0].build.as_deref(), Some("another build"));
}
