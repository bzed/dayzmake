# Model Catalogue, Part 2: Measure and Find — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `dayzmake model info` and `dayzmake model find`, with the MCP tools `model_info` and `model_find`, over the game and the selected mods.

**Architecture:** Core turns a model into a `ModelShape`: boxes for each group of vertices that is hidden together. The shape is small, needs no
config and is cached for each source. `measure` applies the start state of a class to a shape. The catalogue joins shapes, merged config and stringtable
into entries; `find` filters entries. The CLI and MCP only load, call and print.

**Tech Stack:** Rust 1.99; existing `serde`, `regex`, `index::{files,config,stringtable,cache}`. No new dependency.

**Spec:** `docs/superpowers/specs/2026-12-22-model-catalogue-design.md` (part 2). Needs part 1 merged.

## Global Constraints

- All rules of `AGENTS.md`, and the constraints of part 1 (4 jobs, synthetic fixtures, additive API, STE docs).
- Never invent a value: unreadable is `unreadable: <reason>`, missing is `none`. Metres everywhere, y is up.
- Same input, same output: sorted results, no `HashMap` order.
- Cache: one file for each source through `index::cache::cached`, which compares path, size and modification time of every PBO, the format and the program version before each use.
  Only what comes from the PBOs of that one source goes into its file; everything that depends on the selection of mods (class names, start states, which file wins) is computed at each run.
  A loose `.p3d` file is always read, never cached.
- `To place` is shown only for a placement method that Task 4 verified.
- The main user is Náves, which links core with `default-features = false`: `measure` needs no feature, all logic is in core, and core stays
  compatible with 0.6. No API name or text mentions Náves. JSON output has `"schema": 1`.
- Source options as for `api`: `--dayz`, `--experimental`, `-m`, `--refresh`, `--max`, `--json`. Default `--max` is 120 as in `api`.

## Review Focus

1. A class whose `model` has no `.p3d` extension, a leading `\\` or `/` separators finds its file (Task 3, `a_class_model_path_is_normalised`).
2. A class whose model file does not exist (a mod dependency is not selected) is listed as `unreadable: model not found` (Task 3, `a_missing_model_is_listed`).
3. A mod that replaces a game model: `info` shows the box of the mod's file (Task 3, `a_mod_model_replaces_the_game_model`).
4. A search with only a size limit and no words works, and one with neither is a clear error (Task 5, `a_search_needs_a_word_or_a_limit`).
5. A model without a visual mesh (only Geometry or Memory LODs) shows `none` and not a zero size (Task 1, `no_visual_lod_is_none_not_zero`).

---

### Task 1: `measure`: shapes and measurements in core

**Files:** Create `crates/dayzmake-core/src/measure.rs`, `crates/dayzmake-core/tests/measure.rs`; modify `src/lib.rs` of core, `fuzz/fuzz_targets/odol_read.rs`

**Interfaces — Consumes:** `Odol::{hides, bones, bounding_center, hidden_selections}` (part 1), `P3D`. **Produces:**

```rust
#[non_exhaustive] pub struct Bounds { pub min: [f32; 3], pub max: [f32; 3] }  // new(min, max), size() -> [f32; 3], union(self, Self) -> Self
#[non_exhaustive] pub struct ShapePart { pub hides: Vec<usize>, pub bounds: Bounds } // hidden when any of these Odol::hides is hidden
#[non_exhaustive] pub struct ShapeHide { pub source: String, pub source_address: u32, pub min_phase: f32, pub max_phase: f32, pub min_value: f32, pub max_value: f32, pub hide_value: f32 }
#[non_exhaustive] pub struct ModelShape {
    pub format: ModelFormat,              // Odol(u32) | Mlod
    pub visual: Vec<ShapePart>, pub collision: Vec<ShapePart>,
    pub center: Option<[f32; 3]>,         // None for MLOD
    pub hides: Vec<ShapeHide>,
    pub land_contact: bool, pub roadway_heights: Vec<f32>, // at most 32, 1 cm steps, ascending
    pub memory_points: Vec<(String, [f32; 3])>,            // first vertex of each
    pub proxies: Vec<ShapeProxy>, pub animations: Vec<(String, String)>,
    pub properties: Vec<(String, String)>,
}
impl ModelShape { pub fn of_odol(&Odol) -> Result<Self, Error>; pub fn of_mlod(&P3D) -> Self; pub fn read(bytes: &[u8]) -> Result<Self, Error>; }
#[non_exhaustive] pub struct ShapeProxy { pub model: String, pub transform: Option<[[f32; 4]; 3]>, pub hides: Vec<usize> } // None for MLOD
#[non_exhaustive] pub enum Ground { Offset(f32), CanSink { depth: f32, follows_slope: bool } }  // Offset: author's zero minus lowest point
#[non_exhaustive] pub struct Measurement { pub visual: Option<Bounds>, pub collision: Option<Bounds>, pub ground: Option<Ground> }
pub fn measure(shape: &ModelShape, value: &dyn Fn(&str) -> f32) -> Measurement;
#[non_exhaustive] pub enum Placement { WorldFile, ClassName, ModelPath }   // by the engine call, not by the tool
#[non_exhaustive] pub enum Anchor { AuthorZero, LowestPoint }          // what stands on the ground
/// Height above the ground for the position that `method` writes; None: method not verified, no centre, or no visual mesh.
pub fn placement_height(shape: &ModelShape, measurement: &Measurement, method: Placement, anchor: Anchor, scale: f32) -> Option<f32>;
```

All types derive `Serialize`/`Deserialize` under feature `index`. The module itself needs no feature.

- [ ] **Step 1:** Write the failing tests with `odol_builder`:
  - `the_first_visual_lod_gives_the_size`: LODs 1 and 2 with different boxes; the size is that of LOD 1; Geometry gives `collision`.
  - `the_wooden_gate_can_sink_one_metre`: y box -1.18 to 1.18, centre y 0.18, `placement = slopelandcontact`: `CanSink { depth: 1.0, follows_slope: true }` within 1e-4.
  - `a_lamp_built_around_its_centre_only_has_an_offset`: same box, no property and no Land Contact LOD: `Offset(1.0)`.
  - `land_contact_or_class_house_allows_sinking`: each sign alone gives `CanSink` with `follows_slope: false`.
  - `a_zero_at_or_below_the_lowest_point_never_sinks`: `Offset(0.0)` and `Offset(-0.81)` also with `class = house`.
  - `a_hidden_part_does_not_count`: a 3 m part hidden at value 1; size with 0 includes it, with 1 not.
  - `no_visual_lod_is_none_not_zero`; `an_mlod_has_no_centre` (with the MLOD fixture in `tests/fixtures/mlod`; `center` and `ground` are `None`).
  - `read_rejects_what_is_not_a_model`: bytes `//*int` give the error `not a model`.
  - `a_method_that_is_not_verified_gives_no_height`: `placement_height` is `None` for all four methods until Task 4.
- [ ] **Step 2:** Run `cargo test -p dayzmake-core --test measure`. Expected: does not compile.
- [ ] **Step 3:** Implement. Proxy triangles do not count: leave out the vertices of selections that begin with `proxy:`. Group the vertices by the set of hides that own them.
- [ ] **Step 4:** Run again: PASS. Call `ModelShape::read` and `measure` in the fuzz target; 60 s without a crash.
- [ ] **Step 5:** Commit: `feat(core): measure models`.

### Task 2: config lookup in core

**Files:** Create `crates/dayzmake-core/src/index/config_query.rs` (moved from `src/api/config_query.rs` without the text and JSON rendering, which stay in the CLI); modify
`index/mod.rs`, `src/api/{mod,config_query}.rs`; test `crates/dayzmake-core/tests/index_config.rs`

**Interfaces — Produces:** `index::config_query::lookup(&ConfigLayer, &str) -> Result<ConfigAnswer, Error>` with its result types made `#[non_exhaustive]`, and

```rust
pub struct ClassView<'a>;                       // one resolver for many classes
impl<'a> ClassView<'a> {
    pub fn new(layer: &'a ConfigLayer) -> Self;
    pub fn property(&mut self, class: &str, name: &str) -> Option<PropValue>;       // own or inherited
    pub fn children(&mut self, class: &str) -> Vec<String>;                         // keys, own and inherited, sorted, nearest wins
}
```

- [ ] **Step 1:** Failing tests: `property_is_inherited`, `children_include_those_of_the_base` (`AnimationSources/Door` defined only in the base), `a_cycle_gives_none`.
- [ ] **Step 2:** Run `cargo test -p dayzmake-core --features index --test index_config` (FAIL), move and implement, run again (PASS).
- [ ] **Step 3:** `cargo test --test api_config --test golden_cli --test golden_mcp` passes with **no** snapshot change.
- [ ] **Step 4:** Commit: `refactor: the config lookup is in dayzmake-core`.

### Task 3: the catalogue

**Files:** Create `crates/dayzmake-core/src/index/catalogue.rs`, `crates/dayzmake-core/tests/index_catalogue.rs`; modify `index/mod.rs`

**Interfaces — Consumes:** Tasks 1 and 2, `index::files::{files, read_entries, FileLookup}`, `Stringtable`, `Cacheable`. **Produces:**

```rust
#[non_exhaustive] pub struct ShapeIndex { format, version, source, inputs, pub models: Vec<ShapeEntry>, pub not_models: u64 } // Cacheable, SHAPES_FORMAT = 1
#[non_exhaustive] pub struct ShapeEntry { pub file: FileEntry, pub shape: Result<ModelShape, String> }
impl ShapeIndex { pub fn build(root: &Path, source: &str, options: &ShapeOptions, warnings: &mut dyn WarningSink) -> Result<Self, Error>; }
#[non_exhaustive] pub struct ShapeOptions { pub threads: usize /* 4 */, pub max_models: usize }
#[non_exhaustive] pub struct CatalogueEntry {
    pub class: Option<String>,           // path as written, for example CfgVehicles/Land_Wall_Gate_Wood1
    pub display_name: String, pub description: String,
    pub model: String, pub source: String, pub placeable: bool, // scope is not 0
    pub tags: Vec<String>,               // values of the model properties class and map
    pub measurement: Result<Measurement, String>,
}
pub struct Catalogue;                    // new(lookup: &FileLookup, shapes: Vec<ShapeIndex>, config: &ConfigLayer, table: &Stringtable, language: &str)
impl Catalogue { pub fn entries(&self) -> &[CatalogueEntry]; pub fn resolve(&self, name: &str) -> Result<Vec<&CatalogueEntry>, Error>; pub fn shape(&self, model: &str) -> Option<&ModelShape>; }
pub fn model_key(model: &str) -> String; // lookup_key plus ".p3d" when it has no extension
pub fn start_values(view: &mut ClassView<'_>, class: &str) -> BTreeMap<String, f32>; // AnimationSources/<source>/initPhase, lower case
pub fn slot_proxies(view: &mut ClassView<'_>) -> BTreeSet<String>; // model keys of CfgNonAIVehicles classes with an inventorySlot
```

Rules: classes come from every top-level class with children that have a non-empty string `model`. A model gets an entry without a class when no placeable class uses it. A source without
`initPhase` has the value 0. A serialized `Result` is `{"Ok": ..}` or `{"Err": ..}` (serde default).

- [ ] **Step 1:** Failing tests on a synthetic install and mod (PBO helpers of `tests/index_files.rs`, models of `odol_builder`):
  - `one_entry_for_each_class_and_each_unused_model`; `scope_zero_is_not_placeable`; `names_come_from_the_stringtable`.
  - `a_class_model_path_is_normalised`: `\\dz\\x\\gate`, `dz/x/gate.p3d` and `DZ\\X\\Gate.p3d` find one file.
  - `a_missing_model_is_listed`: `Err("model not found")`. `a_damaged_model_is_listed_with_its_reason`.
  - `a_file_that_is_not_a_model_is_counted_not_listed`: `not_models == 1`, no entry.
  - `a_mod_model_replaces_the_game_model`; `init_phase_hides_a_part_of_the_class_only` (the bare model keeps the full size).
  - `resolve_prefers_cfgvehicles_and_accepts_a_root`: `Gate`, `CfgWeapons/Gate`, and a model path that lists all its classes; an unknown name is an error with up to 5 suggestions.
  - `threads_do_not_change_the_result`: 1 and 4 threads give equal JSON.
  - Cache, each with a counter of `build` calls: `an_unchanged_source_is_not_read_again`; `a_changed_pbo_is_read_again` (other size; and same size with a newer time);
    `an_added_or_removed_pbo_is_noticed`; `a_change_in_one_mod_does_not_rebuild_the_others`; `another_version_or_format_rebuilds`; `a_damaged_cache_file_is_replaced`; `refresh_always_rebuilds`.
- [ ] **Step 2:** Run `cargo test -p dayzmake-core --features index --test index_catalogue` (FAIL), implement (batches of 40 entries for each worker, results put back in file order), run again (PASS).
- [ ] **Step 3:** Commit: `feat(core): a catalogue of models and classes`.

### Task 4 (controller): the game check

**Files:** Modify the design document (new section *Result of the game check*), `crates/dayzmake-core/src/measure.rs`, `crates/dayzmake-core/tests/measure.rs`

- [ ] **Step 1 (world file, a must):** Make a small flat world as in `docs/formats/binarize-world.md` of the Náves repository, with the objects of Step 2 written as `8WVR` objects at known
  positions, each at scale 1 and some at 0.5 and 2. Binarize it, load it on the local test server, find the objects by a script and log the values of Step 2. Work in `/var/tmp`; change nothing in the Náves checkout.
- [ ] **Step 2 (script):** Build a throwaway test mod in `/var/tmp` that spawns at least 20 objects at known positions on a local server (non-default port, full mission copy): with and without `auto_center`,
  with and without Land Contact LOD, one mod model, one MLOD and its binarized copy, one class with `initPhase`. Log `GetPosition`, `ModelToWorld("0 0 0")`, `ClippingInfo`, `GetCollisionBox`.
- [ ] **Step 3:** Place the same objects by object spawner JSON, and by a DayZ Editor `.dze` file if a loader mod is installed. Log the same values.
- [ ] **Step 4:** Compare with `measure`. Expected: boxes and origin within 1 cm. Record for each method the point that it moves, the server build and the date. A method that was not tested is recorded as not verified.
- [ ] **Step 5:** Fill in `placement_height` for the verified methods, test first: `the_gate_in_a_world_file` with the measured heights of the gate at scale 1 and 2 for both anchors, and one such test for each other verified method.
- [ ] **Step 6:** Remove links and test folders. Commit: `feat(core): the height at which to place a model`. When the facts contradict Task 1, fix Task 1 first.

### Task 5: `find` in core

**Files:** Create `crates/dayzmake-core/src/index/find.rs`; test `crates/dayzmake-core/tests/index_find.rs`

**Interfaces — Produces:**

```rust
#[non_exhaustive] #[derive(Default)] pub struct Query { pub words: Vec<String>, pub regex: Option<String>, pub min_size: [Option<f32>; 3], pub max_size: [Option<f32>; 3], pub source: Option<String>, pub all: bool, pub max: usize }
#[non_exhaustive] pub struct Found<'a> { pub hits: Vec<&'a CatalogueEntry>, pub left_out: usize, pub without_size: usize }
pub fn find<'a>(entries: &'a [CatalogueEntry], query: &Query) -> Result<Found<'a>, Error>;
pub fn parse_size(text: &str) -> Result<[Option<f32>; 3], Error>;   // "3x2x5", "x2x", W x H x L
```

- [ ] **Step 1:** Failing tests: `all_words_must_match_somewhere` (one in the folder, one in the description); `words_ignore_case_and_match_parts`;
  `class_and_file_names_come_first` (order: class or file name, in-game name, folder, description or tag; ties by class or model name); `a_turned_object_matches` (4.1 x 0.3 matches a limit of 0.5 x 5);
  `an_unreadable_model_is_found_by_name_but_not_by_size` (`without_size == 1`); `base_classes_need_all`; `the_cap_says_how_many_are_left`;
  `a_search_needs_a_word_or_a_limit`; `a_bad_size_or_regex_is_an_error` (`"3x2"`, `"axbxc"`, `"-1xx"`, `"NaNxx"`, `"("`).
- [ ] **Step 2:** Run `cargo test -p dayzmake-core --features index --test index_find` (FAIL), implement, run again (PASS).
- [ ] **Step 3:** Commit: `feat(core): search the model catalogue`.

### Task 6: commands, MCP tools and documentation

**Files:** Create `src/api/models.rs` (loading), `src/commands/model.rs` (text and JSON), `tests/model_cli.rs`; modify `src/api/mod.rs`, `src/run.rs`, `src/mcp.rs`, `tests/{mcp,golden_mcp}.rs` and snapshots,
`Makefile` (nothing new unless `make features` needs it), READMEs, `docs/book/src/{SUMMARY.md,reference/model.md,reference/mcp.md,reference/warnings.md,guides/place-objects.md}`

**Interfaces — Produces:** `api::models::load_catalogue(ctx: &ApiContext, language: &str, lines: &mut Vec<String>, warnings: &mut dyn WarningSink) -> Result<Catalogue, Error>` (cache keys `shapes-vanilla-<branch>`, `shapes-<mod key>`), and:

```
dayzmake model info [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--json] <name>
dayzmake model find [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--json] [--all] [--regex <regex>] [--min-size <WxHxL>] [--max-size <WxHxL>] [--source <name>] [<word>]...
```

MCP: `model_info {name, ...}`, `model_find {words: string, regex, min_size, max_size, source, all, ...}`, with the common arguments of `api_config`.

- [ ] **Step 1:** Failing tests in `tests/model_cli.rs` (temp HOME and XDG): `info_prints_the_layout_of_the_design` (exact text for the gate fixture: `Size:`, `Collision:`, `Origin:`, `Ground:` and, for verified methods, `To place:`);
  `info_reads_a_loose_file_without_an_install`; `info_json_has_unrounded_metres_and_a_schema`; `info_shows_with_parts_for_fixed_proxies_only` (a slot proxy is left out); `info_lists_the_classes_of_a_model`;
  `find_prints_size_and_depth`; `find_says_how_many_have_no_size`; `not_models_are_named_with_v`; and the two MCP calls in `tests/mcp.rs`.
- [ ] **Step 2:** Run `cargo test --test model_cli --test mcp` (FAIL), implement, run again (PASS). `With parts` unions the boxes of fixed proxies through their transform, to depth 4 and at most 1,000 proxies.
  `To place` comes from `placement_height` at scale 1, with one line for each distinct rule and the methods it is for.
- [ ] **Step 3:** Write the pages. The guide shows both uses: a known object and a search. `cargo test --test book_sources` passes.
- [ ] **Step 4 (controller):** Real runs. Vanilla: first `find` under 10 s, second under 2 s. Compare with the `objects.full.json` of the site: leave out 2.5 x 2.5 x 2.5, list differences over 5 cm and explain them in the design document.
  Then `-m` with three large mods.
- [ ] **Step 5:** `CARGO_BUILD_JOBS=4 make check` passes. Commit: `feat: model info and model find`. Open the pull request.
