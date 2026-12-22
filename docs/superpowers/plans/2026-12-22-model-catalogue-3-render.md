# Model Catalogue, Part 3: Draw — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `dayzmake model render` and the MCP tool `model_render` draw a model with textures, scale and ground line, on the processor.

**Architecture:** A pure module `render` in core draws a `Scene` (triangles and images in memory) into an image and knows no files. `render::scene` builds a scene from a model through a trait
`Assets`. The CLI implements `Assets` over the game and the mods, applies the class and keeps the pictures.

**Tech Stack:** Rust 1.99; the existing `image` crate (PNG). `base64` for MCP after the crate review. The rasteriser is ours unless the review in Task 1 finds a fit.

**Spec:** `docs/superpowers/specs/2026-12-22-model-catalogue-design.md` (part 3). Needs part 2 merged.

## Global Constraints

- All rules of `AGENTS.md`, and the constraints of parts 1 and 2.
- New core feature `render = ["image"]`, off by default; add it to `make features` and to the feature tables.
- Same bytes on every machine: only `+ - * /` and `sqrt` on `f32`; no `sin`, `cos` or `powf` at run time, no threads that change the order of drawing.
- Limits: picture side 64 to 4,096 px (default sheet 1,024 x 1,024), 4,000,000 triangles, 512 MiB of decoded textures, proxy depth 4, 1,000 proxies for one picture.
- One picture takes under 2 s for a normal model.

## Review Focus

1. A flat model (a decal 0 m high) and a model of one point still give a picture (Task 1, `a_flat_model_is_drawn`).
2. A model of 100 m and one of 5 cm both get a readable grid (Task 1, `the_grid_step_follows_the_size`).
3. Missing or damaged textures give grey and one warning for each file, never a failed picture (Task 2, `a_missing_texture_is_grey_with_one_warning`).
4. A proxy that contains itself ends (Task 2, `a_proxy_loop_ends`).
5. The target file exists: refuse without `-f` as the other commands do, and leave the old file whole (Task 3, `an_existing_target_needs_force`).

---

### Task 1: the renderer

**Files:** Create `crates/dayzmake-core/src/render/{mod,raster,sheet,glyphs}.rs`, `crates/dayzmake-core/tests/render.rs`, `crates/dayzmake-core/tests/fixtures/render/*.png`; modify core `Cargo.toml`, `lib.rs`, `Makefile` (`features`)

**Interfaces — Produces:**

```rust
#[non_exhaustive] pub struct Triangle { pub positions: [[f32; 3]; 3], pub normals: [[f32; 3]; 3], pub uvs: [[f32; 2]; 3], pub surface: usize }
#[non_exhaustive] pub enum Surface { Colour([u8; 4]), Texture(RgbaImage) }
#[non_exhaustive] pub struct Scene { pub triangles: Vec<Triangle>, pub surfaces: Vec<Surface>, pub ground: Option<f32> } // author coordinates
#[non_exhaustive] pub enum View { Front, Side, Top, Angled }       // Front looks along z, Side along x
#[non_exhaustive] pub struct RenderOptions { pub width: u32, pub height: u32, pub view: Option<View> }  // None: the sheet of four
pub fn render(scene: &Scene, options: &RenderOptions) -> Result<RgbaImage, Error>;
```

- [ ] **Step 1:** Review the candidate crates (`euc`, `cubex`, `rast-graphics`, `pocket-raster`) against *Dependencies* in `AGENTS.md`. Put the result into the commit message.
- [ ] **Step 2:** Failing tests:
  - `the_nearer_triangle_wins` in both input orders; `uvs_repeat_and_v_points_down`; `alpha_below_half_is_not_drawn`; `both_sides_are_drawn`.
  - `front_side_and_top_share_one_scale`: a 2 x 1 x 4 m box; the measured pixel widths have the ratio 2 : 4 within 1 px.
  - `the_ground_line_is_at_the_authors_zero`; `the_grid_step_follows_the_size` (largest side 100 m: 10 m; 4 m: 0.5 m; 5 cm: 0.01 m; the step is printed); `a_flat_model_is_drawn`.
  - `limits_are_errors`: side 63 and 4,097, too many triangles. `values_that_are_not_finite_are_skipped`.
  - `golden_sheet_of_a_coloured_box` and `golden_view_of_a_textured_gate`: pixels equal to the committed PNG.
- [ ] **Step 3:** Run `cargo test -p dayzmake-core --features render --test render` (FAIL). Implement: edge-function raster with a depth buffer, bilinear texture reads, 2 x 2 supersampling; angled view with a constant matrix (30 degrees down,
  45 degrees round); light = 0.45 + 0.55 x max(0, n · l) with a constant l; grid steps 1, 2, 5 x 10^n that give 5 to 12 lines; labels from our own 5 x 7 glyph table (`0-9 . m x y z + -`).
- [ ] **Step 4:** Run again (PASS). Look at the golden pictures before you commit them.
- [ ] **Step 5:** Commit: `feat(core): draw models`.

### Task 2: from a model to a scene

**Files:** Create `crates/dayzmake-core/src/render/scene.rs`, `crates/dayzmake-core/tests/render_scene.rs`, `fuzz/fuzz_targets/render_model.rs`

**Interfaces — Consumes:** Task 1, `Odol::hidden_selections`, `Rvmat`, `Paa`, `procedural_colour`. **Produces:**

```rust
pub trait Assets { fn read(&mut self, path: &str) -> Option<Result<Vec<u8>, Error>>; } // None: no such file
#[non_exhaustive] #[derive(Default)] pub struct SceneOptions {
    pub hidden: BTreeSet<String>,                 // selections, lower case
    pub textures: BTreeMap<String, String>,       // selection -> texture of the class
    pub materials: BTreeMap<String, String>,      // selection -> material of the class
    pub skip_proxies: BTreeSet<String>,           // model keys of attachment slots
}
pub fn model_scene(model: &[u8], assets: &mut dyn Assets, options: &SceneOptions, warnings: &mut dyn WarningSink) -> Result<Scene, Error>;
```

- [ ] **Step 1:** Failing tests with a fake `Assets`: `sections_use_their_colour_texture`; `a_section_without_a_texture_uses_the_material` (first stage of the `.rvmat`, else grey); `a_procedural_texture_is_its_colour`;
  `a_class_texture_replaces_that_of_its_selection`; `a_hidden_selection_is_not_drawn`; `a_fixed_proxy_is_drawn_at_its_transform`; `a_slot_proxy_is_skipped`; `a_proxy_loop_ends`;
  `a_missing_texture_is_grey_with_one_warning` (warning name `render-missing-texture`, two sections, one warning); `a_missing_proxy_warns` (`render-missing-proxy`); `the_centre_is_added`; `an_mlod_is_drawn`; `the_texture_budget_is_a_warning_and_grey`.
- [ ] **Step 2:** Run `cargo test -p dayzmake-core --features render --test render_scene` (FAIL), implement, run again (PASS). Load each texture once, at the smallest mipmap that is at least 512 px wide.
- [ ] **Step 3:** Fuzz target `render_model`: any bytes as model with an `Assets` that returns the same bytes, 64 x 64 px. 60 s without a crash. Add seeds.
- [ ] **Step 4:** Commit: `feat(core): scenes from ODOL and MLOD models`.

### Task 3: command, MCP tool, picture cache, documentation

**Files:** Create `crates/dayzmake-core/src/render/cache.rs`, `crates/dayzmake-core/tests/render_cache.rs`; modify `src/commands/model.rs`, `src/run.rs`, `src/mcp.rs`, `Cargo.toml` (core feature `render`, `base64`), `tests/{model_cli,mcp}.rs`, snapshots, READMEs,
`docs/book/src/{reference/model.md,reference/mcp.md,reference/warnings.md,reference/environment.md,guides/place-objects.md}`

**Interfaces — Consumes:** `load_catalogue`, `start_values`, `slot_proxies` (part 2), `model_scene`, `render`. **Produces:**

```rust
// core, features render + index; the caller gives the folder, so a library user has the same cache
#[non_exhaustive] pub struct PictureCache { pub dir: PathBuf, pub max_bytes: u64, pub tool_version: String } // new(dir, version), 256 MiB
#[non_exhaustive] pub struct PictureKey { pub object: String, pub options: RenderOptions, pub inputs: Vec<InputStamp> }
impl PictureCache {
    pub fn get_or_draw(&self, key: &PictureKey, refresh: bool, warnings: &mut dyn WarningSink, draw: impl FnOnce(&mut dyn WarningSink) -> Result<Vec<u8>, Error>) -> Result<(PathBuf, Vec<u8>), Error>;
}
```

```
dayzmake model render [-v] [-f] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--view <view>] [--size <px>] <name> <target>
```

`<view>` is `front`, `side`, `top` or `angled`. MCP `model_render {name, target?, view?, size?, ...}` answers with the text (path, size, warnings) and a content item
`{"type": "image", "mimeType": "image/png", "data": <base64>}`. Tools return `ToolOutput { text: String, image: Option<Vec<u8>> }` inside `mcp.rs`; `From<String>` keeps the other tools as they are.

- [ ] **Step 1:** Failing tests: `render_writes_a_png` (PNG magic, 1,024 x 1,024); `two_runs_give_the_same_bytes`; `a_class_and_its_model_differ_in_colour` (`hiddenSelections` with `hiddenSelectionsTextures`);
  `an_existing_target_needs_force`; `an_unreadable_model_is_an_error_with_its_reason`; `a_picture_is_drawn_again_when_a_pbo_changes` (the PBO of the texture, not of the model); `a_picture_of_a_loose_file_follows_the_file`.
  In `tests/render_cache.rs`, with a counter of `draw` calls: `an_unchanged_picture_is_not_drawn_again`; `other_options_version_or_stamps_draw_again`; `refresh_draws_again`;
  `a_damaged_picture_is_drawn_again` (no PNG magic or no `IEND`); `the_oldest_pictures_are_dropped`; `a_folder_that_cannot_be_written_is_a_warning` (`api-cache`);
  in `tests/mcp.rs` `model_render_returns_an_image` (the decoded data equals the file).
- [ ] **Step 2:** Run `cargo test --test model_cli --test mcp` and `cargo test -p dayzmake-core --features render,index --test render_cache` (FAIL), implement, run again (PASS). Pictures are in `<cache>/pictures/<sha1>.png`, limit 256 MiB. The hash covers all of `PictureKey` and the version. `inputs` are the stamps of all PBOs of the
  selected sources, because a texture can come from any of them, plus the stamp of a loose model file. Writes are atomic. Without `target`, MCP names the cached file.
- [ ] **Step 3:** Pages, READMEs, USAGE. `cargo test --test book_sources` passes.
- [ ] **Step 4 (controller):** Draw 20 real models: house, gate, sign, tree, rock, wreck, weapon, clothing, a red and a green variant, a fence with build stages, five mod models. Measure the time. Show the sheets to the maintainer and wait for their yes. Do not commit them.
- [ ] **Step 5:** `CARGO_BUILD_JOBS=4 make check` passes. Commit: `feat: model render`. Open the pull request.
