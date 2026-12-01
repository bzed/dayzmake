# What Náves's 3D view needs from dayzmake-core Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add to `dayzmake-core` the game-data readers and indexes that Náves's 3D view, model browser and mod
support need, and release them in two steps: 0.5.0 (indexes: configs, stringtables, models of an install) and
0.6.0 (model geometry, material stages, raw PAA mipmaps).

**Architecture:** Part A moves the config index, the mod discovery and the Steam lookup from the `dayzmake` program
(`src/api/`) into the library behind a new additive feature `index`, adds stringtables and an index of the models
of an install, and keeps the CLI and the MCP server working unchanged on top of the moved code. Part B extends the
ODOL reader to decode LOD meshes (positions, normals, UVs, triangles, sections, proxies with transforms, selection
vertices), adds convenience accessors for the memory points and the Geometry/Roadway LODs, adds an `.rvmat` stage
reader with procedural-colour parsing, and exposes the PAA mipmaps as raw DXT blocks.

**Tech Stack:** Rust 1.99 (edition 2024), Cargo workspace, `serde`/`serde_json` (already used by the CLI), the
existing `pbo`, `config`, `odol`, `paa` and `warning` modules, `lzokay-native` (already a dependency).

**Spec:** Náves's design `docs/superpowers/specs/2026-12-01-3d-view-design.md`, section 5.0 (in the Náves
repository, branch `gui-3d-view`; worktree `/var/tmp/naves-3d/wt`). This plan copies what matters from it; the ODOL
layout is `docs/superpowers/specs/2026-11-16-odol-v56-layout.md` in this repository.

## Global Constraints

- All of `AGENTS.md` applies, in particular its **Library rules**: the core never prints and reads no environment
  variables (except in `binarize`); new parameters go into options structs; public types and enums are
  `#[non_exhaustive]` with constructors; no `HashMap`/`HashSet`/`LinkedHashMap` and **no third-party types** (for
  example `serde_json::Value`) in the public API; features stay additive (`cargo build -p dayzmake-core
  --no-default-features` and `make features` pass).
- Every reader is hostile-input safe: checked arithmetic, `TryFrom`, limits before allocation, depth limits; each new
  reader gets a fuzz target in `fuzz/fuzz_targets/` with seeds that also run in `crates/dayzmake-core/tests/fuzz_seeds.rs`.
- Test first; `make check` passes per commit; coverage ≥ 70 %. No game data in the repo: fixtures are synthetic
  (extend `crates/dayzmake-core/tests/support/odol_builder.rs` for meshes).
- Clean-room (no BI code). Náves (`/home/bzed/workspace/dayz/tools/naves`) has the same copyright holder: its code
  may be copied here and relicensed GPL-2.0-or-later (maintainer, 2026-12-02). A commit that copies Náves code says so
  in its message ("copied from Náves `<path>` at `<commit>`, relicensed GPL-2.0-or-later by the copyright holder").
  In particular `crates/naves-formats/src/odol.rs` (vertex positions, compressed arrays, faces, selections, memory
  points) and its tests `crates/naves-formats/tests/odol.rs` are the starting point for Tasks B1 and B2.
- Documentation (rustdoc, `crates/dayzmake-core/README.md`, the book where the CLI changes) in ASD-STE100.
- Temporary and build folders under `/tmp` or `/var/tmp`; heavy jobs with half the cores
  (`CARGO_BUILD_JOBS=12 nice -n 19 ionice -c 3 systemd-run --user --scope --quiet -p CPUQuota=1200% -p MemoryMax=16G`).
- Branch `feat/naves-3d-support` from `main` (b2b3275). One PR per part (A, then B), each ending in its release
  commit like `7791b44`; publishing to crates.io only after the maintainer says so.
- Same input, same output: indexes sort their output (`BTreeMap` or sorted `Vec`); mesh arrays keep file order.

## Review Focus

1. **The CLI and MCP output change after the move.** `dayzmake api …` and the MCP config tools must answer exactly as
   before; the existing snapshot tests (`tests/snapshots/`) must pass unchanged. Task A1, step 5.
2. **A mod whose `stringtable.csv` is malformed** (unbalanced quotes, a 10 MB cell, more columns than the header, a
   BOM, CRLF) stops the index. Expected: a warning to the sink and the file skipped. Task A2 tests
   `a_broken_stringtable_is_skipped_with_a_warning`.
3. **An ODOL LOD whose mesh cannot be decoded** (an unknown compressed normal format, an embedded material in the
   roadway LOD of the wooden bridges) fails the whole model. Expected: the listing reads, that LOD's `mesh` is `None`
   and `mesh_error` says why. Task B1 test `an_undecodable_mesh_keeps_the_listing`.
4. **A proxy chain that refers to itself** is the caller's problem, but a proxy transform with NaN or infinite values
   must not reach the caller as a valid matrix. Expected: an error for that LOD's mesh. Task B1 test
   `a_proxy_with_a_nan_transform_is_rejected`.
5. **A PBO with thousands of entries or an unsafe entry name** (`../x.p3d`) in a mod folder. Expected: the model index
   lists only safe names, bounded by a limit, with a warning for the rest. Task A3 test
   `unsafe_and_excess_entries_are_skipped_with_a_warning`.

---

## Part A: indexes (release 0.5.0)

### Task A1: the config index, mod discovery and Steam lookup in the core

**Files:**
- Create: `crates/dayzmake-core/src/index/mod.rs`, `index/config.rs` (from `src/api/config_index.rs`),
  `index/mods.rs` (the mod parts of `src/api/source.rs`), `index/steam.rs` (from `src/api/steam.rs`),
  `index/cache.rs` (the generic parts of `src/api/cache.rs` and `InputStamp` from `src/api/model.rs`)
- Modify: `crates/dayzmake-core/Cargo.toml` (feature `index = ["dep:serde", "dep:serde_json"]`, not default
  **[designer's call: not in `default`, so existing users get nothing new]**), `crates/dayzmake-core/src/lib.rs`,
  `src/api/*.rs` (use the core), `Cargo.toml` of the root crate (enable `dayzmake-core/index`)
- Test: `crates/dayzmake-core/tests/index_config.rs`; the existing `tests/api_config.rs`, `tests/mcp.rs` and snapshots

**Interfaces:**
- Produces (all `#[non_exhaustive]`, behind `cfg(feature = "index")`):
  - `index::config::{ConfigLayer, ConfigNode, Prop, PropValue, PboRef, BaseChange, ConfigSource, CONFIG_FORMAT}` as
    today, except `Prop::value: PropValue` with `pub enum PropValue { String(String), Number(f64), Array(Vec<PropValue>) }`
    (serde-compatible with the current cache JSON, so `CONFIG_FORMAT` stays 3 if the JSON is byte-identical, else 4);
    `build_source(...)`, `merge_sources(...)`, `vanilla_config_pbos(game: &Path)` with the current behaviour; any
    parameter the CLI took from the environment comes in an options struct.
  - `index::mods::{ModSpec, ModSource, InstalledMod, parse_mods, resolve_mod, installed_mods, match_installed,
    installed_source}`: the mod selection and discovery, without the script parts (those stay in `src/api/source.rs`).
  - `index::steam::{Branch, AppInstall, SteamOptions, steam_roots(&SteamOptions) -> Vec<PathBuf>, libraries,
    find_app, find_game, workshop_dir}`; `SteamOptions { steam_root: Option<PathBuf>, home: Option<PathBuf> }`
    replaces the `STEAM_ROOT`/`HOME`/Windows-variable reads (the CLI fills it from the environment).
  - `index::cache::{InputStamp, stamps, cached, CacheOptions}`; `CacheOptions { dir: PathBuf, tool_version: String }`
    replaces `cache_dir()`'s environment read (the CLI keeps `cache_dir()` and passes the result).

- [ ] **Step 1: Write the failing test** `index_config.rs`: `merged_classes_follow_required_addons` builds two
  synthetic sources (vanilla with `CfgPatches.A`, a mod with `CfgPatches.B { requiredAddons[] = {"A"}; }` that
  redefines `CfgVehicles/House` with `displayName = "$STR_house"` and `model = "\x\house.p3d"`), merges them, and
  asserts that `cfgvehicles/house` has both properties from the mod and `PropValue::String("$STR_house")`.
  `steam_roots_use_only_the_options` asserts that with `SteamOptions { steam_root: Some(tmp), home: None }` the result
  is `[tmp]` whatever `STEAM_ROOT` is set to.
- [ ] **Step 2:** `cargo test -p dayzmake-core --features index --test index_config` → FAIL (no module `index`).
- [ ] **Step 3:** move the code (`git mv` where a file moves whole, so history follows), replace `serde_json::Value`
  in the public types by `PropValue`, thread the options structs through, and make `src/api/` call the core.
- [ ] **Step 4:** run the new tests → PASS.
- [ ] **Step 5:** `make check` → PASS with the snapshots unchanged (`cargo insta` must show no pending snapshot).
- [ ] **Step 6: Commit** `refactor: the config index, mod discovery and Steam lookup move into dayzmake-core`.

### Task A2: stringtables

**Files:**
- Create: `crates/dayzmake-core/src/index/stringtable.rs`, `fuzz/fuzz_targets/stringtable_read.rs`
- Modify: `index/mod.rs`, `fuzz/Cargo.toml`, `crates/dayzmake-core/tests/fuzz_seeds.rs`
- Test: `crates/dayzmake-core/tests/index_stringtable.rs`

**Interfaces:**
- Produces: `pub struct Stringtable` with `Stringtable::read_csv<R: Read>(input: R, warnings: &mut dyn WarningSink)
  -> Result<Stringtable, Error>`, `Stringtable::merge(&mut self, later: Stringtable)` (later wins, as load order),
  `Stringtable::lookup(&self, key: &str, language: &str) -> Option<&str>` (key with or without `$`, case-insensitive;
  falls back to `english`, then `original`), `pub fn resolve<'a>(table: &'a Stringtable, text: &'a str, language: &str)
  -> &'a str` (returns `text` unchanged unless it is a `$STR_` key that is found); `index::mods`/`index::config` get
  `stringtable_files(source) -> Vec<(PboRef, String)>` listing `stringtable.csv` entries in load order.

- [ ] **Step 1: Write the failing tests**: `english_is_found_by_key_without_dollar` (header
  `"Language","original","english","german"`, row `"STR_house","Haus orig","House","Haus"` → `lookup("$str_HOUSE",
  "english") == Some("House")`, `lookup("STR_house", "czech") == Some("House")`); `a_later_table_wins`;
  `quoted_cells_with_commas_and_doubled_quotes_read`; `a_broken_stringtable_is_skipped_with_a_warning` (unbalanced
  quote, a cell over the cell limit, a row with more cells than the header → `Err` for the file, and in the index
  build a warning and the other files still merged); `bom_and_crlf_are_accepted`.
- [ ] **Step 2:** run → FAIL.
- [ ] **Step 3:** implement. Before writing a CSV parser, review the `csv` crate (AGENTS.md *Dependencies*); use it
  if it passes, and record the review in the commit message. Limits: 64 KiB per cell, 64 columns, 1 000 000 rows.
- [ ] **Step 4:** run → PASS; add the fuzz target and two seeds.
- [ ] **Step 5: Commit** `feat: dayzmake-core reads stringtables`.

### Task A3: the model index of an install or a mod

**Files:**
- Create: `crates/dayzmake-core/src/index/models.rs`
- Test: `crates/dayzmake-core/tests/index_models.rs`

**Interfaces:**
- Produces: `pub struct ModelEntry { pub path: String /* prefix + path inside the PBO, `\`-separated, as the game
  names it, case kept */, pub pbo: PboRef }`, `pub struct ModelIndexOptions { pub max_entries: usize /* default
  2_000_000 */ }` with `Default`, `pub fn models(root: &Path, source: &str, options: &ModelIndexOptions, warnings:
  &mut dyn WarningSink) -> Result<Vec<ModelEntry>, Error>`: every `*.p3d` entry of every `*.pbo` below `root`
  (`addons` and nested addon folders such as `sakhal/addons`, folder names matched case-insensitively), sorted by
  `path` lowercased; and `pub fn read_entry(root: &Path, entry: &ModelEntry) -> Result<Vec<u8>, Error>` that reads
  one file out of its PBO (bounded by the existing PBO limits).

- [ ] **Step 1: Write the failing tests** with synthetic PBOs written by the core's own writer in a `TempDir`:
  `models_of_nested_addon_folders_are_listed_with_their_prefix`; `models_are_sorted_case_insensitively`;
  `unsafe_and_excess_entries_are_skipped_with_a_warning` (an entry `../x.p3d` and `max_entries = 2` with three
  models → two entries, two warnings); `read_entry_returns_the_bytes`.
- [ ] **Step 2:** run → FAIL. **Step 3:** implement on `pbo`'s header reading (no full read of the archive).
- [ ] **Step 4:** run → PASS. **Step 5: Commit** `feat: dayzmake-core lists the models of an install`.

### Task A4: release 0.5.0

- [ ] **Step 1:** `crates/dayzmake-core/README.md` documents the `index` feature (STE); `make check` and
  `make features` pass.
- [ ] **Step 2:** version `0.5.0` in `crates/dayzmake-core/Cargo.toml`, the CLI's dependency and the lock files, as in
  `7791b44`; CLI version bump only if the CLI's behaviour changed (it should not).
- [ ] **Step 3: Commit** `release: dayzmake-core 0.5.0`; open the PR for Part A. Publish after the maintainer's go.

## Part B: models, materials, textures (release 0.6.0)

### Task B1: decode LOD meshes

**Files:**
- Modify: `crates/dayzmake-core/src/odol.rs`, `crates/dayzmake-core/tests/support/odol_builder.rs` (write vertex
  tables, sections and proxy matrices with chosen values), `fuzz/fuzz_targets/odol_read.rs` (read with meshes)
- Modify: `docs/superpowers/specs/2026-11-16-odol-v56-layout.md` (what was learned about the vertex tables)
- Test: `crates/dayzmake-core/tests/odol_mesh.rs`

**Interfaces:**
- Produces:
  - `pub struct ReadOptions { pub meshes: MeshLods }` (`#[non_exhaustive]`, `Default` = `MeshLods::None`, builder
    `ReadOptions::new().meshes(MeshLods::All)`), `pub enum MeshLods { None, All, Resolutions(Vec<f32>) }`;
    `Odol::read_with<R: Read + Seek>(input: &mut R, options: &ReadOptions) -> Result<Odol, Error>`; `Odol::read`
    stays and equals `read_with` with the default.
  - New fields of `OdolLod`: `pub mesh: Option<OdolMesh>`, `pub mesh_error: Option<String>`.
  - `pub struct OdolMesh { pub positions: Vec<[f32; 3]>, pub normals: Vec<[f32; 3]>, pub uvs: Vec<[f32; 2]> /* UV set
    0, empty if the LOD has none */, pub triangles: Vec<[u32; 3]>, pub sections: Vec<OdolSection>, pub proxies:
    Vec<OdolProxy>, pub selections: Vec<OdolSelection> }`;
    `pub struct OdolSection { pub first_triangle: u32, pub triangle_count: u32, pub texture: Option<u32> /* index into
    OdolLod::textures */, pub material: Option<u32> /* index into OdolLod::materials */ }`;
    `pub struct OdolProxy { pub model: String, pub transform: [[f32; 4]; 3] /* rows of a 3×4 matrix, model space */,
    pub selection: u32 }`; `pub struct OdolSelection { pub name: String, pub vertices: Vec<u32> }`.
  - Triangles: a quad `a b c d` becomes `a b c` and `a c d`, in file order, and the sections' triangle ranges count
    triangles after that split.

- [ ] **Step 1: Write the failing tests** in `odol_mesh.rs` on models from the extended builder:
  `positions_normals_and_uvs_round_trip` (values written by the builder come back within 1e-3 after the format's
  packing); `a_quad_becomes_two_triangles_and_sections_count_them`; `proxies_carry_their_transform`;
  `selections_list_their_vertices`; `only_the_asked_lods_get_meshes` (`Resolutions(vec![1.0])` → LOD 0 has `mesh`,
  LOD 1 has `None` and no `mesh_error`); `an_undecodable_mesh_keeps_the_listing` (corrupt a vertex table →
  `Odol::read_with` is `Ok`, that LOD's `mesh` is `None`, `mesh_error` is `Some`); `a_proxy_with_a_nan_transform_is_rejected`;
  `an_index_past_the_vertices_is_an_error_not_a_panic`. Port the Náves tests in `crates/naves-formats/tests/odol.rs`
  that cover vertices, faces and selections, adapted to this API.
- [ ] **Step 2:** run → FAIL.
- [ ] **Step 3:** implement after the existing `properties` read: frames, the vertex table (point flags, UV sets —
  set 0 kept, others skipped —, positions, normals, the remaining per-vertex arrays skipped), using the existing
  `Rd` helpers and compressed-array handling; take what Náves's `odol.rs` already decodes (UV sets, positions,
  faces, selection vertices, the compressed and condensed arrays) rather than working it out again. Normals and UVs are stored packed in v56; work out the packing from the
  public `bis-file-formats` layout and observation of game files on the maintainer's machine (no game data in the
  repo), and write it into the layout spec. Limits: at most 4 000 000 vertices and 8 000 000 triangles per LOD.
- [ ] **Step 4:** run → PASS; `cargo test` of the existing `odol.rs` tests unchanged.
- [ ] **Step 5:** manual check (not a test): read every `.p3d` of the vanilla server install with `MeshLods::All`
  through a scratch example under `/var/tmp`; report how many LODs decode and the `mesh_error` kinds of the rest in
  the PR description. Target: every visual and Geometry LOD of `structures_*.pbo` and `plants*.pbo` decodes.
- [ ] **Step 6: Commit** `feat: dayzmake-core decodes ODOL LOD meshes`.

### Task B2: memory points, Geometry and Roadway LOD accessors

**Files:** Modify `crates/dayzmake-core/src/odol.rs`; Test `crates/dayzmake-core/tests/odol_mesh.rs`

**Interfaces:**
- Consumes: B1's `OdolMesh`.
- Produces (methods on `Odol`, from Náves's `naves-formats::odol` reader where it fits):
  `memory_points(&self) -> Vec<(String, Vec<[f32; 3]>)>` (the memory LOD, resolution 1e15, selection names
  lower-cased, sorted by name; empty without a memory LOD), `geometry(&self) -> Option<&OdolMesh>` (resolution 1e13
  exactly), `roadway(&self) -> Option<&OdolMesh>` (3e15), `geometry_properties(&self) -> Vec<(String, String)>` (named
  properties of the LODs with resolution ≥ 1e13, the first LOD that sets a key wins, sorted by key). Constants
  `RESOLUTION_GEOMETRY`, `RESOLUTION_MEMORY`, `RESOLUTION_ROADWAY` (`pub const f32`), compared with a relative
  tolerance, never `==`.

- [ ] **Step 1:** tests `memory_points_are_named_and_sorted`, `geometry_is_the_1e13_lod_only`,
  `first_property_wins` → FAIL. **Step 2:** implement. **Step 3:** PASS.
- [ ] **Step 4: Commit** `feat: memory points and the Geometry and Roadway LODs of an ODOL model`.

### Task B3: `.rvmat` stages and procedural colours

**Files:** Create `crates/dayzmake-core/src/rvmat.rs`, `fuzz/fuzz_targets/rvmat_read.rs`; Test
`crates/dayzmake-core/tests/rvmat.rs`

**Interfaces:**
- Produces: `pub struct Rvmat { pub stages: Vec<RvmatStage> }`, `pub struct RvmatStage { pub name: String /* Stage1,
  … in file order */, pub texture: String, pub uv_source: String }`, `Rvmat::read<R: Read + Seek>(input: &mut R) ->
  Result<Rvmat, Error>` (rapified or text, through `config`), `pub fn procedural_colour(texture: &str) ->
  Option<[f32; 4]>` for `#(argb,W,H,M)color(r,g,b,a[,tag])` (case-insensitive, spaces allowed; anything else `None`).

- [ ] **Step 1:** tests `stages_read_from_text_and_rapified` (the same synthetic rvmat both ways, two stages with
  `texture` and `uvSource`), `procedural_colour_parses_rgba` (`"#(argb,8,8,3)color(0.5,0.5,0.5,1,CO)"` →
  `Some([0.5, 0.5, 0.5, 1.0])`), `other_procedurals_are_none` (`"#(ai,64,64,1)fresnel(1.3,7)"` → `None`) → FAIL.
- [ ] **Step 2:** implement; fuzz target with two seeds. **Step 3:** PASS.
- [ ] **Step 4: Commit** `feat: dayzmake-core reads rvmat stages`.

### Task B4: raw PAA mipmaps

**Files:** Modify `crates/dayzmake-core/src/paa.rs`; Test `crates/dayzmake-core/tests/paa_mipmaps.rs`

**Interfaces:**
- Produces: `pub struct MipmapData { pub width: u16, pub height: u16, pub bytes: Vec<u8> /* LZO undone; DXT blocks
  for DXT formats, packed pixels otherwise */ }`, `Paa::mipmap(&self, index: usize) -> Result<MipmapData, Error>`
  (index 0 is the largest), `Paa::mipmap_count` exists already; available without the `image` feature.

- [ ] **Step 1:** tests `dxt1_mipmap_bytes_are_the_blocks` (a PAA written by `Paa::from_dynamic_image` with DXT1 from
  an 8×8 image: mipmap 0 has 32 bytes and equals `texpresso`'s BC1 encoding of the same pixels),
  `lzo_compressed_mipmaps_come_back_uncompressed`, `an_index_past_the_mipmaps_is_an_error` → FAIL.
- [ ] **Step 2:** implement on the existing `decompress_mipmap`. **Step 3:** PASS (also with `--no-default-features`).
- [ ] **Step 4: Commit** `feat: raw PAA mipmaps`.

### Task B5: release 0.6.0

- [ ] As Task A4 with `0.6.0`; README documents meshes, rvmat and mipmaps; PR for Part B.
