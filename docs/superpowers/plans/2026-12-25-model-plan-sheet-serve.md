# Model Plan, Sheet and Serve Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** dayzmake draws floor plans with real entrances (#200), writes a catalogue of the buildings or of all models, and serves it read-only and always current.

**Architecture:** `dayzmake-core` finds, measures, corrects and draws, and gives plain data. The CLI turns the data into static pages in versions. A separate HTTP part serves only the files that the manifest of the finished version names.

**Tech Stack:** Rust 1.99; existing `image`, `serde`, `sha1`, `regex`; new after review: `toml` (core, `index`), `toml_edit` (dev), `hyper` + `hyper-util` + `tokio` (CLI), a crate for the free disk space (CLI). Static HTML, CSS and script without a framework.

**Spec:** `docs/superpowers/specs/2026-12-25-model-plan-sheet-serve-design.md`

## Global Constraints

- All rules of `AGENTS.md`: test first, no panics on file content, crate review in the commit message, documentation in the same commit (STE), `make check` before each push.
- At most 4 jobs or threads at one time on this machine, all commands together. One `CARGO_TARGET_DIR` for each worktree, below `/var/tmp`.
- No game data in the repository. No local path in a generated file.
- New public types are `#[non_exhaustive]` with constructors; core never prints; no `HashMap` in the public API; the same bytes for each number of threads.
- Lengths are metres in `f64`; a point of the plane is `(x, z)`; axes are those of the model file; heights count from the zero of the author.
- Defaults: cut 1.2 m, PNG 1024 px, sheet pictures 400 px, `--listen 127.0.0.1:8765`, `--interval 60` (at least 5), `--threads` 4 or the processors when fewer.
- Náves source: the repository of Náves (a checkout beside this one), commit `9daecc34`; read it with `git show 9daecc34:<path>`, never from the worktree, which has changes. The commit that adds copied code names this commit and says that the copyright holder relicenses it under GPL-2.0-or-later. Remove the SPDX lines.
- Each part is one branch and one pull request with `Part of #200` (the last: `Closes #200`).

## Review Focus

1. Two models whose names differ only in case or in special characters, and Windows names (`con.p3d`): each has its own page (Task 12, `file_names_never_collide`).
2. Steam replaces a PBO while pictures are drawn: no mix of old and new is kept (Task 9, `a_file_that_changes_while_drawing_is_not_kept`).
3. A browser has a page of the last version open when a new one arrives: its pictures still load (Task 15, `the_last_version_stays_served`).
4. The port is in use: an error at once, not after minutes of drawing (Task 15, `a_used_port_is_an_error_before_any_work`).
5. An install without texture PBOs (DayZ Server): plans and sizes are there, pictures are grey or have a reason, the run ends well (Task 13, `an_install_without_textures_still_gives_a_sheet`).

## File Structure

| File | Responsibility |
|---|---|
| core `src/building/{mod,plane,meshes,shape,grid,entrances,openings,rules,filter}.rs` | from a model to a building |
| core `src/building/corrections.rs`, `data/building-corrections.toml` | shipped corrections, fingerprints |
| core `src/plan.rs`, `src/render/plan.rs` | plan as SVG, plan as PNG |
| core `src/index/load.rs` | from folders to a catalogue |
| core `src/sheet/{mod,select,record,pictures}.rs` | the data of a sheet |
| `src/commands/{model_plan,model_sheet,model_serve}.rs` | the commands |
| `src/sheet/{mod,pages,store}.rs`, `src/sheet/page.{html,css,js}` | pages, versions on disk |
| `src/serve/{mod,answer}.rs` | HTTP |
| `examples/building-corrections/{main,work}.rs`, `docs/building-corrections.md` | upkeep of the corrections |

---

## Part 1: buildings in core

### Task 1: outline and entrances

**Files:** Create core `src/building/{mod,plane,meshes,shape,grid,entrances,openings}.rs`, `tests/building.rs`, `fuzz/fuzz_targets/building_shape.rs`, `fuzz/corpus/building_shape/*`; modify core `lib.rs`, `fuzz/Cargo.toml`, core `tests/fuzz_seeds.rs`, `Makefile` (`fuzz`), `AGENTS.md` (layout).

Copy from Náves `crates/naves-export/src/building_catalog/{shape,grid,entrances,openings}.rs`; from `crates/naves-core/src/flat.rs` only `Point`, `Rect` with `corners`, `dot`, `hull`, `segment_distance`, `smallest_rect`; the types of `naves-core/src/buildings.rs`; `sane` and `MAX_COORDINATE_M` (1000) of `naves-core/src/catalog/shape.rs`; the tests of `crates/naves-export/tests/building_catalog.rs` up to `a_part_with_very_many_corners_is_given_up`; the four seeds.

**Produces:**

```rust
pub type Point = (f64, f64);
pub struct Rect { pub centre: Point, pub along: Point, pub half: (f64, f64) }
pub enum EntranceKind { Door, Opening }
pub struct Entrance { pub at: Point, pub dir: Point, pub width: f64, pub sill: f64, pub stairs: bool, pub kind: EntranceKind }
pub struct BuildingShape { pub rect: Rect, pub outline: Vec<Point>, pub height: f64, pub depth: f64, pub floor: Option<f64>, pub entrances: Vec<Entrance>, pub enterable: bool }
pub struct Selection { pub name: String, pub vertices: Vec<u32>, pub triangles: Vec<u32> }
pub struct Mesh { pub positions: Vec<[f32; 3]>, pub triangles: Vec<[u32; 3]>, pub selections: Vec<Selection> }
pub struct Meshes { pub collision: Mesh, pub roadway: Option<Mesh>, pub lift: f32 }
impl Meshes { pub fn of_odol(model: &Odol) -> Result<Option<Self>, Error>; pub fn read(bytes: &[u8]) -> Result<Option<Self>, Error>; }
pub fn building_shape(meshes: &Meshes) -> Result<Option<BuildingShape>, Error>;   // too much work is an error
```

- [ ] **Step 1:** Port the tests to `tests/building.rs`. Build models with `support/odol_builder.rs` (`build_lods`) in place of `SyntheticMesh`. Add `a_mesh_error_names_the_lod` and `an_index_past_the_mesh_is_an_error`.
- [ ] **Step 2:** `cargo test -p dayzmake-core --no-default-features --test building` fails: no module `building`.
- [ ] **Step 3:** Port the code. Replace `thiserror` with the `error!` macro. The limits and constants stay as they are.
- [ ] **Step 4:** The tests pass. `cargo +nightly fuzz run building_shape -- -max_total_time=60` finds nothing.
- [ ] **Step 5:** Commit `feat(core): outline and entrances of building models (#200)`.

### Task 2: inner doors and MLOD models

**Files:** Modify core `src/building/{mod,meshes,shape,entrances}.rs`; test `tests/building.rs`.

**Produces:**

```rust
pub struct InnerDoor { pub at: Point, pub dir: Point, pub width: f64, pub sill: f64, pub top: f64 }  // dir: unit vector across the leaf
// BuildingShape gets: pub inner_doors: Vec<InnerDoor>
impl Meshes { pub fn of_mlod(model: &P3D) -> Result<Option<Self>, Error>; }   // `read` takes both formats
```

- [ ] **Step 1:** Failing tests:
  - `an_inner_door_is_listed_and_is_no_entrance`: the house of `an_inner_door_is_no_entrance` gives one `InnerDoor` with the place, width, sill and top of its leaf within 0.01.
  - `double_leaves_are_one_inner_door`: `doors1`, `doors2`, `doorstwin1` with the leaves of both give one inner door as wide as both.
  - `an_outside_door_is_not_listed_twice`; `a_door_in_no_wall_upstairs_is_listed_with_its_sill`.
  - `an_mlod_house_has_the_shape_of_its_odol`: the same walls, doors and floors as MLOD (quads and triangles, `Component01`, `doors1` as selections) and as ODOL give an equal `BuildingShape`.
  - `an_mlod_without_a_geometry_lod_is_none`; `a_damaged_mlod_selection_is_an_error`.
- [ ] **Step 2:** Run (FAIL). Implement: inner doors are the merged leaves that the finder rejects because less than 0.6 of their places are outside. An MLOD has lift 0; a face `a b c d` is `a b c` and `a c d`; a selection holds the points and faces whose weight byte is not 0.
- [ ] **Step 3:** Run (PASS). Commit `feat(core): inner doors, and buildings of MLOD models (#200)`.

### Task 3: which models are buildings, and of which kind

**Files:** Create core `src/building/{rules,filter}.rs`; test `tests/building.rs`. Copy from Náves `building_catalog/{category,filter}.rs` and the tests in them.

**Produces:**

```rust
pub enum Category { House, RowHouse, /* the 23 of Náves, in its order */ Special }  // Category::ALL, fn key(self) -> &'static str ("row_house")
pub enum Style { City, Village, Rural, Any }
pub struct BuildingFilter { pub roots: Vec<String> }        // Default: [r"dz\structures"], a prefix of the first folders
impl BuildingFilter {
    pub fn with_roots(self, roots: Vec<String>) -> Self;
    pub fn accepts(&self, path: &str) -> bool;              // game: roots, folders, parts, words, variants
    pub fn accepts_name(path: &str) -> bool;                // mods: parts, words and variants of the file name only
}
pub struct Kind { pub category: Category, pub style: Style, pub storeys: u8 }
pub struct KindOptions { pub map: Option<String>, pub usage: Vec<String>, pub storeys: Option<u8> }
pub fn kind(path: &str, shape: &BuildingShape, options: &KindOptions) -> Kind;  // storeys: a known number, else by rule
```

- [ ] **Step 1:** Port the tests; add `sakhal_and_nasdara_are_accepted_by_default` (`dz\structures_sakhal\...`, `dz\structures_takistan\...`), `roots_limit_the_filter`, `a_mod_house_below_a_data_folder_is_accepted_by_name`, `a_mod_wall_is_not` (`x\big_wall_1.p3d`), `known_storeys_decide_about_apartments`.
- [ ] **Step 2:** Run (FAIL), implement, run (PASS).
- [ ] **Step 3:** Update the core README (*Changes*, module list), `lib.rs`, `library.md`. `make check`. Commit `feat(core): category, style and storeys of buildings (#200)`. Open the pull request of part 1.

## Part 2: the plan

### Task 4: the plan as SVG

**Files:** Create core `src/plan.rs`, `tests/plan.rs`, `tests/fixtures/plan/*.svg`.

**Consumes:** `Meshes`, `BuildingShape` (Tasks 1, 2).

**Produces:**

```rust
pub enum MarkKind { Door, Opening, InnerDoor }
pub struct Mark { pub at: Point, pub dir: Point, pub width: f64, pub sill: f64, pub kind: MarkKind }
pub struct PlanOptions { pub cut: f64, pub floors: bool, pub edges: bool, pub walls: bool, pub rect: bool, pub zero: bool, pub marks: bool }  // Default: 1.2, all true
pub struct Plan { /* layers as polygons and lines in metres */ }
impl Plan {
    pub fn new(meshes: &Meshes, rect: Option<&Rect>, marks: &[Mark], options: &PlanOptions) -> Result<Self, Error>;
    pub fn bounds(&self) -> (Point, Point);                  // with 2.5 m of margin; always has the zero
    pub fn to_svg(&self) -> String;
}
pub fn marks_of(shape: &BuildingShape, cut: f64) -> Vec<Mark>;   // all entrances; inner doors with sill < cut < top
```

SVG: units are whole centimetres, y is -z, `viewBox` from `bounds`, `width` and `height` at 12 px for 1 m, classes `floor edges walls rect zero door opening inner`, an own `<style>` with light and dark colours (`prefers-color-scheme`), values from the Náves `page.css`. Each line is there once, in sorted order. Door: solid bar 5 px, filled arrow 1.6 m. Opening: bar dashed `3 2`, hollow arrow. Inner door: solid bar 3 px, with a thin tick of 0.7 m across the wall at each of its two ends. The sill is a text with two decimals beyond the arrow.

- [ ] **Step 1:** Failing tests: `the_cut_is_at_its_height` (a window from 1.0 to 1.4 m is a gap at 1.2 and a wall at 0.5), `an_auto_centred_model_has_the_same_plan`, `the_three_marks_differ_in_form` (paths compared, not colours), `layers_can_be_off`, `floors_over_two_metres_are_left_out`, `marks_of_the_caller_are_all_drawn`, `an_inner_door_upstairs_has_no_mark`, `the_same_model_gives_the_same_bytes`, `a_cut_that_is_not_finite_is_an_error`, `too_many_lines_are_an_error` (over 2,000,000), snapshots `house.svg` and `carport.svg`.
- [ ] **Step 2:** Run `cargo test -p dayzmake-core --no-default-features --test plan` (FAIL), implement, run (PASS), look at both snapshots.
- [ ] **Step 3:** Commit `feat(core): floor plans of models as SVG (#200)`.

### Task 5: the plan as a picture

**Files:** Create core `src/render/plan.rs`; modify `src/render/{mod,sheet,glyphs}.rs`; test core `tests/render_plan.rs`, `tests/fixtures/render/plan_*.png`; `Makefile` (`features`).

**Produces:** `pub fn render_plan(plan: &Plan, options: &RenderOptions) -> Result<RgbaImage, Error>`: width, height, theme, background and decorations (a 10 m bar) count; a view or a turn is an error.

- [ ] **Step 1:** Review `tiny-skia` for lines and polygons against the primitives of `render::sheet`. The output must have the same bytes on each machine. Put the result into the commit message.
- [ ] **Step 2:** Failing tests: `the_plan_fits_and_keeps_its_proportions` (a 10 x 5 m house at 400 x 400), `north_is_up_and_east_is_right`, `themes_and_background`, `a_turn_is_an_error`, golden `plan_house.png`.
- [ ] **Step 3:** Implement, run (PASS), commit `feat(core): floor plans as pictures (#200)`.

### Task 6: `model plan` and `model_plan`

**Files:** Create `src/commands/model_plan.rs`; modify `src/run.rs`, `src/commands/mod.rs`, `src/mcp.rs`; test `tests/model_cli.rs`, `tests/mcp.rs`, `tests/golden_mcp.rs`; docs `README.md`, `reference/{model,mcp}.md`.

**Consumes:** `Plan`, `marks_of`, `render_plan`; `load_catalogue`, `is_loose` and the name lookup of `src/commands/model.rs` (make them `pub(super)`).

Usage: `dayzmake model plan [-v] [-f] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--cut <m>] [--size <px>] [--background <colour>] <name> <target>`

- [ ] **Step 1:** Failing tests: `plan_writes_svg_and_png_by_extension`, `another_extension_is_an_error` (`the target must end in .svg or .png`), `size_with_svg_is_an_error`, `plan_of_a_class_a_path_and_a_loose_file`, `an_mlod_file_has_a_plan`, `no_geometry_lod_is_an_error` (`<model> has no Geometry LOD, so it has no plan`), `an_existing_target_needs_force`, `a_bad_cut_is_an_error` (`abc`, `NaN`, over 1000), MCP `model_plan_gives_a_png` and `model_plan_writes_a_target`, the schema snapshot.
- [ ] **Step 2:** Run (FAIL), implement. A model that is no building has a plan without entrances and rectangle. MCP follows `model_render_call`.
- [ ] **Step 3:** Run (PASS). Draw `House_2W03`, `HouseBlock_1F1` and `City_Hospital` of the install and compare them with the Náves sheet by eye.
- [ ] **Step 4:** `make check`, commit `feat: model plan draws the floor plan of a model (#200)`. Open the pull request of part 2.

## Part 3: the data of a sheet in core

### Task 7: one call from folders to the catalogue

**Files:** Create core `src/index/load.rs`; modify `src/api/models.rs` (keeps only the choice of game and mods), `src/api/mod.rs` (`config_of`); test core `tests/index_load.rs`.

**Produces:**

```rust
pub struct LoadOptions { pub cache: CacheOptions, pub branch: Branch, pub build: String, pub language: String, pub refresh: bool, pub verbose: bool }
pub struct Loaded { pub catalogue: Catalogue, pub sources: Vec<SourceInfo>, pub files: FileLookup, pub roots: BTreeMap<String, PathBuf>, pub config: ConfigLayer, pub inputs: Inputs }
pub struct Inputs;  // moved from the CLI: add, stamps, unchanged
pub fn load(game: &Path, mods: &[ModSource], options: &LoadOptions, warnings: &mut dyn WarningSink) -> Result<Loaded, Error>;
```

- [ ] **Step 1:** Failing tests: `a_game_and_a_mod_load_with_one_call`, `a_second_load_uses_the_cache`, `a_bad_mod_is_a_warning`, `loaded_can_be_shared_by_threads` (a `fn is_sync<T: Sync>()` check), and the moved test of `Inputs`.
- [ ] **Step 2:** Run (FAIL). Move the code. The cache keys stay the same, so that no user builds the index again.
- [ ] **Step 3:** All tests of `make test` pass with no changed snapshot. Commit `refactor(core): index::load gives the catalogue of folders (#200)`.

### Task 8: selection and records

**Files:** Create core `src/sheet/{mod,select,record}.rs`; modify core `Cargo.toml` (no new feature: `cfg(all(feature = "index", feature = "render"))`), `lib.rs`; test core `tests/sheet.rs`.

**Produces:**

```rust
pub enum Selection { Buildings(BuildingFilter), All, Names(Vec<String>) }
pub fn select(loaded: &Loaded, selection: &Selection) -> Result<Vec<String>, Error>;   // model paths, sorted, each once
pub struct ClassUse { pub class: String, pub source: String, pub placeable: bool, pub reversed: bool }
pub struct Building { pub shape: BuildingShape, pub kind: Kind }
pub struct Place { pub method: Placement, pub anchor: Anchor, pub y: f32 }
pub struct ModelRecord {
    pub model: String, pub source: String, pub classes: Vec<ClassUse>,
    pub shape: Option<ModelShape>, pub measurement: Option<Measurement>, pub whole: Option<Whole>, pub places: Vec<Place>,
    pub building: Option<Building>, pub plan: Option<Plan>, pub pictures: Vec<Picture>, pub problems: Vec<String>,
}
pub struct SheetOptions { pub threads: usize, pub plan: PlanOptions, pub pictures: Option<PictureOptions> }
pub fn sheet(loaded: &Loaded, models: &[String], options: &SheetOptions, each: &mut dyn FnMut(ModelRecord) -> Result<(), Error>, warnings: &mut dyn WarningSink) -> Result<(), Error>;
```

`each` runs on the thread of the caller, in the order of `models`. `problems` names game paths only.

- [ ] **Step 1:** Failing tests on a synthetic install (`support/mod.rs`, `odol_builder.rs`): `the_default_selection_is_the_buildings`, `a_small_or_flat_model_is_no_building`, `a_mod_model_needs_a_placeable_house_class` (chain `HouseNoDestruct : House`), `a_name_is_a_class_then_a_path_then_a_regex`, `a_name_without_a_match_is_an_error_that_names_it`, `the_placement_heights_are_those_of_placement_height`, `a_damaged_model_has_a_problem_and_the_rest_goes_on`, `one_and_four_threads_give_the_same_records_and_warnings`, `an_error_of_the_callback_ends_the_run`, `problems_have_no_local_path`.
- [ ] **Step 2:** Run (FAIL). Implement with `std::thread::scope` and a queue bounded to twice the threads. For `Buildings`, a candidate without a `BuildingShape`, or longer than 150 m, gives no record.
- [ ] **Step 3:** Run (PASS). Commit `feat(core): the records of a sheet of models (#200)`.

### Task 9: pictures that are drawn again only when needed

**Files:** Create core `src/sheet/pictures.rs`; test core `tests/sheet_pictures.rs`.

**Produces:**

```rust
pub struct Shot { pub name: &'static str, pub view: View, pub turn: Turn }   // Shot::SIX: front, right, back, left (Front at 0, 90, 180, 270), angled, angled_back (0, 180)
pub struct PictureOptions { pub dir: PathBuf, pub tool_version: String, pub shots: Vec<Shot>, pub render: RenderOptions, pub refresh: bool }
pub struct Picture { pub shot: &'static str, pub file: PathBuf, pub sha1: String }
```

For each model `dir` has a JSON file with the options, the versions and the list of files asked for: game path, and either the PBO with size, time, offset and length, or "not found". Files are named by the SHA-1 of their content.

- [ ] **Step 1:** Measure 50 building models of the install: PNG against lossless WebP, size and time, in under a minute. Use WebP when it saves 20 % or more. Put the numbers into the commit message.
- [ ] **Step 2:** Failing tests: `a_second_run_draws_nothing` (count with an `Assets` that counts reads), `a_changed_pbo_draws_only_its_models`, `a_texture_that_appears_draws_its_model_again`, `a_mod_that_replaces_a_texture_draws_again`, `a_file_that_changes_while_drawing_is_not_kept`, `a_damaged_list_or_picture_is_drawn_again`, `textures_come_from_the_first_placeable_class`, `all_parts_and_the_axes_of_the_file` (no start values, not reversed).
- [ ] **Step 3:** Run (FAIL). Implement: an `Assets` wrapper records each `read` over `LookupAssets`; the scene is made once for the six shots; write a temporary file, then rename.
- [ ] **Step 4:** Run (PASS). `make check`; docs as in Task 3, plus an example in the module documentation. Commit `feat(core): pictures of a sheet with their inputs (#200)`. Open the pull request of part 3.

## Part 4: corrections

### Task 10: shipped corrections with fingerprints

**Files:** Create core `src/building/corrections.rs`, `data/building-corrections.toml`; modify core `Cargo.toml` (`include` gets `data/**/*`; `toml` in `index`), `src/sheet/record.rs`; test core `tests/building_corrections.rs`; fuzz target `corrections_parse`.

**Produces:**

```rust
pub struct Fingerprint(/* "1:" and the SHA-1 in hex digits */);          // Display, FromStr
pub fn fingerprint(meshes: &Meshes) -> Fingerprint;                      // lift, then for both LODs: positions, triangles sorted, selections (name, sorted vertices, sorted corners of its triangles)
pub struct Correction { pub made_for: Vec<MadeFor>, pub category: Option<Category>, pub style: Option<Style>, pub storeys: Option<u8>, pub entrances: Option<Vec<Entrance>>, pub exclude: bool }
pub struct MadeFor { pub fingerprint: Fingerprint, pub build: String }
pub struct Corrections; impl Corrections { pub fn shipped() -> Result<Self, Error>; pub fn parse(text: &str) -> Result<Self, Error>; pub fn get(&self, path: &str) -> Option<&Correction>; pub fn reviewed(&self, path: &str) -> Option<&[MadeFor]>; }
pub enum CorrectionState { None, Current, Outdated }
// sheet::Building becomes:
pub struct Building { pub computed: Computed, pub shape: BuildingShape, pub kind: Kind, pub correction: CorrectionState, pub corrected: Vec<Field>, pub excluded: bool }
pub struct Computed { pub shape: BuildingShape, pub kind: Kind }
```

Data format: `[model.'dz\...\x.p3d']` as in Náves without `weight`, plus `made_for = [{ fingerprint = "1:…", build = "stable 27408730" }]`; `[reviewed]` with `'path' = [{ fingerprint, build }]`. `SheetOptions` gets `corrections: Option<Corrections>` (default: the shipped ones).

- [ ] **Step 1:** Compute the fingerprint of all building candidates from the client install and from the server install. Result: with the triangles in file order 359 of 660 buildings differ, with sorted triangles none; so the fingerprint does not count the order of the triangles.
- [ ] **Step 2:** Failing tests: `the_shipped_file_parses_and_each_entry_has_a_fingerprint`, `a_moved_wall_door_or_floor_changes_the_fingerprint`, `the_name_and_the_visible_mesh_do_not`, `a_current_correction_wins`, `an_outdated_correction_keeps_category_style_and_exclusion_only`, `computed_values_are_always_there`, `corrected_storeys_decide_about_the_category_without_a_corrected_one`, `an_empty_entrance_list_is_not_enterable`, `errors_name_the_line`, `limits_of_the_file` (1 MiB, 10,000 entries).
- [ ] **Step 3:** Run (FAIL). Review `toml`, implement, move the 102 entries (an entry with only `weight` is dropped) with their comments. Write the fingerprints of the install of 2026-12-25 (client build 27408730). If the install has another build by now, stop and ask.
- [ ] **Step 4:** Run (PASS). Compare with the Náves catalogue: for all its 334 models category, storeys and entrances are equal. Commit `feat(core): corrections of building models, tied to the version of the model (#200)`.

### Task 11: the tool and the instructions

**Files:** Create `examples/building-corrections/{main,work}.rs`, `tests/building_corrections.rs` (`#[path]` to `work.rs`), `docs/building-corrections.md`; modify `Cargo.toml` (`toml_edit` as dev-dependency), `AGENTS.md` (layout, *Releasing* step 1), `.github/pull_request_template.md`.

**Produces:** `cargo run --release --example building-corrections -- [--dayz <dir>] [--experimental] status [--json] | show <model> [<folder>] | accept <model>...`

- [ ] **Step 1:** Failing tests on a synthetic install:
  - `status_lists_each_kind_once`: outdated, missing model, without effect, not reviewed; exit status 1. With nothing to do: `0 to do`, exit status 0.
  - `accept_adds_the_fingerprint_and_keeps_every_other_byte`; `accept_of_a_model_without_a_correction_goes_to_reviewed`; `accept_of_an_unknown_model_changes_nothing`; `accept_without_a_model_is_an_error`; `accept_keeps_the_fingerprint_of_the_other_branch`.
  - `show_writes_the_plan_with_and_without_the_correction_and_six_pictures`.
- [ ] **Step 2:** Run (FAIL), review `toml_edit`, implement, run (PASS).
- [ ] **Step 3:** Write `docs/building-corrections.md` for an agent without context, in numbered steps:
  1. When: after a game update, before each release, after a change of the finder or the rules.
  2. Preparation: a current stable client install; how to read its build; never edit game files; a branch.
  3. `status --json`; what each kind means; the sequence: outdated, not reviewed, without effect, missing.
  4. For each model `show`; open both plans and the pictures; the questions to answer: does each arrow stand in a real way in and point outwards, is a way in missing, is the category right, is it rubble or a second copy.
  5. Measuring: x to the right and z up on the plan, `at` in the middle of the way in, `dir` outwards as a unit vector, `sill` over the zero of the author, `width` of the free gap; one worked example (`barn_metal_big`) from the plan to the entry.
  6. When not to correct: more than three models with one fault are a fault of the finder or of a rule. Add a synthetic test and fix the code, then run `status` again.
  7. Each entry needs a comment with the reason. Remove entries without effect. A model that is gone stays for one release, because the experimental branch can have it.
  8. `accept` only models that you looked at. Never write a fingerprint by hand. For more than 30 models, share them between agents and give each a list; one agent writes the file.
  9. Verify: `status` gives 0, `make test`, a `model sheet` of the changed models; commit `fix(core): corrections for DayZ build <n>` with the counts.
- [ ] **Step 4:** Give a fresh agent only the text of the document and one entry whose fingerprint you changed in a scratch copy. It must finish without a question. Correct the document where it does not.
- [ ] **Step 5:** `AGENTS.md`: layout row, and in *Releasing* "Run `building-corrections status` against the current stable build; follow `docs/building-corrections.md` when it lists work." The full review of Sakhal and Nasdara models is not part of this task: `status` shows them as not reviewed, and a new issue says so.
- [ ] **Step 6:** `make check`, commit `feat: a tool and instructions to update the building corrections (#200)`. Open the pull request of part 4.

## Part 5: the pages

### Task 12: the pages

**Files:** Create `src/sheet/{mod,pages}.rs`, `src/sheet/page.{html,css,js}`; test `tests/sheet_pages.rs`. Start from the Náves files `building_sheet/page.*` at `9daecc34`.

**Consumes:** `ModelRecord` (Tasks 8 to 10).

**Produces:**

```rust
pub struct PageOptions { pub title: String, pub game: String, pub mods: Vec<String>, pub per_page: usize /* 200 */ }
pub struct GeneratedFile { pub path: String, pub body: Vec<u8>, pub content_type: &'static str }
pub struct Pages; impl Pages { pub fn new(options: PageOptions) -> Self; pub fn add(&mut self, record: &ModelRecord) -> Result<Vec<GeneratedFile>, Error>; pub fn finish(self) -> Result<Vec<GeneratedFile>, Error>; }
```

`add` keeps only what the lists need, not the plan. Paths: `index.html`, `g/<group>[-n].html`, `m/<slug>.html`, `plan/<sha1>.svg`, `img/<sha1>.<ext>`, `a/<sha1>.{css,js}`. A slug is the file name with `[a-z0-9_]` and the first 10 hex digits of the SHA-1 of the lower-case path. The search index is a script file (`a/<sha1>.js`, `window.models = [...]`), because `file://` cannot fetch.

- [ ] **Step 1:** Run the skill `modern-web-guidance` before you write HTML.
- [ ] **Step 2:** Failing tests: `file_names_never_collide`, `the_list_has_plan_two_pictures_sizes_and_doors`, `the_model_page_has_six_pictures_and_every_measurement` (each label of `model info`), `the_door_table_has_place_direction_width_sill_steps_and_kind`, `corrected_and_outdated_values_are_marked`, `excluded_models_are_in_their_own_list`, `buildings_by_category_smallest_first_then_folders`, `a_large_group_has_more_pages`, `hostile_names_are_escaped` (`<script>`, quotes, `&`, `\u{202e}`), `all_links_are_relative_and_have_a_file`, `nothing_loads_from_a_network`, `there_is_no_inline_script_or_style`, `a_missing_picture_says_not_drawn_yet`, `the_same_records_give_the_same_bytes`.
- [ ] **Step 3:** Run (FAIL), implement, run (PASS).
- [ ] **Step 4:** Commit `feat: pages of a sheet of models (#200)`.

### Task 13: `model sheet`

**Files:** Create `src/sheet/store.rs`, `src/commands/model_sheet.rs`; modify `src/run.rs`, `src/commands/mod.rs`; test `tests/model_sheet.rs`; docs `README.md`, `reference/{model,warnings}.md`, `guides/model-catalogue.md` with `SUMMARY.md`.

**Produces:** `Store::open(dir, force) -> Result<Store, Error>`, `Store::write(&mut self, file: GeneratedFile)`, `Store::finish(self) -> Result<Manifest, Error>`; `Manifest { files: BTreeMap<String, ManifestFile { size: u64, sha1: String, content_type: String }> }` in `sheet.json`.

- [ ] **Step 1:** Failing tests: `a_sheet_of_the_buildings`, `names_select_exactly_these_models`, `all_with_a_name_is_an_error`, `a_folder_with_other_files_is_refused` (nothing changes in it, also with `-f`), `an_old_sheet_needs_force`, `force_deletes_only_files_of_the_old_manifest`, `the_manifest_is_written_last`, `an_install_without_textures_still_gives_a_sheet`, `no_generated_file_has_a_local_path` (searches all files for the temp dir, `HOME` and the user name), `two_runs_give_the_same_files`.
- [ ] **Step 2:** Run (FAIL), implement, run (PASS).
- [ ] **Step 3:** Make the sheet of the real install in `/var/tmp`. Open it from disk in light and dark mode and at phone width. Compare ten buildings with the Náves sheet. Correct the estimates of the specification with the measured time and size.
- [ ] **Step 4:** `make check`, commit `feat: model sheet writes a catalogue of models (#200)`. Open the pull request of part 5.

## Part 6: the server

### Task 14: the read-only HTTP part

**Files:** Create `src/serve/{mod,answer}.rs`; modify `Cargo.toml`; test `tests/serve.rs`.

**Produces:**

```rust
pub struct Version { /* URL path -> file, size, type, ETag */ }
impl Version { pub fn new(folder: &Path, manifest: &Manifest, previous: Option<&Version>) -> Self; }
pub struct Limits { pub connections: usize /* 128 */, pub head: usize /* 16 KiB */, pub head_time: Duration /* 10 s */, pub idle_time: Duration /* 30 s */ }
pub fn serve(listener: std::net::TcpListener, current: Arc<Mutex<Arc<Version>>>, limits: Limits) -> Result<Server, Error>;   // own thread; drop stops it
```

Headers on each answer: `Content-Type`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Content-Security-Policy: default-src 'none'; img-src 'self'; style-src 'self'; script-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`. `ETag` is the SHA-1. `Cache-Control`: `no-cache` for HTML, `public, max-age=31536000, immutable` for the others.

- [ ] **Step 1:** Review `hyper`, `hyper-util` and `tokio` by *Dependencies*. If one fails, stop and ask.
- [ ] **Step 2:** Failing tests with raw `TcpStream` requests on port 0 of loopback: `get_and_head`, `the_root_is_the_index`, `unknown_paths_are_404` (`/../x`, `/%2e%2e/x`, `//etc/passwd`, `/sheet.json`, `/a\..\x`, NUL, a query on a known path is 200), `other_methods_are_405` with `Allow: GET, HEAD`, `a_body_is_not_read`, `a_long_head_is_refused`, `a_slow_head_is_closed` (head time 50 ms in the test), `the_connection_limit_holds`, `an_etag_gives_304`, `every_answer_has_the_headers`, `a_deleted_file_is_404_and_the_server_goes_on`, `a_swap_during_a_download_does_not_break_it`, `serve_uses_no_other_part` (the sources in `src/serve/` name none of `api`, `commands`, `mcp`, `dayzmake_core::index`, `dayzmake_core::render`).
- [ ] **Step 3:** Run (FAIL). Implement: `hyper` HTTP/1 on a current-thread runtime. Bodies are streamed. Open the file from the table entry; no request text goes into a path.
- [ ] **Step 4:** Run (PASS), `make deny`, commit `feat: a read-only server of a finished sheet (#200)`.

### Task 15: `model serve`

**Files:** Create `src/commands/model_serve.rs`; modify `src/sheet/store.rs`, `src/api/cache.rs` (folder `sheet`), `src/run.rs`; test `tests/model_serve.rs`; docs `README.md`, `reference/{model,environment,warnings}.md`.

**Produces:** `enum Action { Nothing, Wait, Generate }`; `struct Watch; impl Watch { fn observe(&mut self, stamps: Option<Vec<InputStamp>>) -> Action }`: a difference gives `Wait`, the same new stamps once more give `Generate`; `None` (the game is not there) gives `Wait`.

The folder is `<cache>/sheet/<sha1 of game folder, branch, mods and selection>`, with a lock file (`File::try_lock`).

- [ ] **Step 1:** Failing tests: `watch_waits_until_the_files_are_still`, `watch_ignores_a_game_that_is_not_there`, `a_used_port_is_an_error_before_any_work`, `the_first_version_comes_before_the_pictures`, `a_changed_pbo_gives_a_new_version`, `a_failed_run_keeps_the_last_version`, `the_last_version_stays_served`, `files_of_no_version_are_deleted`, `a_second_serve_of_the_same_catalogue_is_an_error`, `too_little_disk_is_an_error_that_names_both_sizes`, `an_address_that_is_not_loopback_gives_a_note`, `a_short_interval_is_an_error`. Tests drive the loop by calls, not by time; the end-to-end test waits for lines on stdout.
- [ ] **Step 2:** Run (FAIL). Review a crate for the free disk space (`fs4`, `rustix`). Implement: bind first, then load. stdout gives `Serving http://127.0.0.1:8765/`, then one line for each version (`Version 2: 600 models, 1,200 of 3,600 pictures`). While pictures are missing, a new version comes at most once a minute.
- [ ] **Step 3:** Run (PASS), commit `feat: model serve keeps a catalogue current and serves it (#200)`.

### Task 16: publish guide and final check

**Files:** `docs/book/src/guides/model-catalogue.md`, `README.md`, core README, the design (status).

- [ ] **Step 1:** Guide: make, serve, publish with a reverse proxy (one nginx example with TLS and a path below the root), upload of a `sheet` folder, disk use, and the caution about the rights to the pictures of the models.
- [ ] **Step 2:** Real install: serve the buildings, then `--all`. Check the memory, the time, and that `touch` on a copied small mod PBO draws only its models. `strace -f -e trace=file -e status=successful` during 200 requests shows only files below the sheet folder.
- [ ] **Step 3:** Run the skill `security-audit` on `src/serve/` and `src/sheet/`. Fix what it finds.
- [ ] **Step 4:** `make check`, commit `docs: how to make, serve and publish a model catalogue (#200)`. Open the pull request of part 6 with `Closes #200`.
