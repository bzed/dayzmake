# MLOD 4: Edit and JSON Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** MLOD models can be changed from Rust, from the command line and, through JSON, from any script.

**Architecture:** `p3d/edit.rs` decodes all tags of a LOD, changes points, faces, corners and tags together, and writes them back only on success. `p3d/json.rs` (feature `p3d-json`) maps a model to JSON and back.

**Tech Stack:** Rust 1.99, edition 2024. No new crates unless a task names one.

**Spec:** `docs/superpowers/specs/2026-12-24-mlod-toolkit-design.md`

## Global Constraints

- Read `docs/superpowers/specs/2026-12-24-mlod-toolkit-design.md` before you start. Its tables are binding. The *Review Focus*
  list of this plan is binding too: a line there that belongs to your task needs a test.
- A `Some("kebab-case")` in the sources counts as the name of a warning in `tests/book_sources.rs`. Do not write one for
  anything else.
- `tests/fixtures/mlod/small.p3d` has UV sets of the wrong size on purpose. It is not a healthy model.
- `AGENTS.md` binds every task: test first, no panics on file data, checked arithmetic, no truncating casts, no
  `unsafe`, library code never prints, `#[expect(lint, reason)]` instead of `#[allow]`, docs in ASD-STE100.
- Public data types are `#[non_exhaustive]` and have a constructor. Every public item has rustdoc. No `HashMap` in the
  public API and no hash order in any output.
- API changes of `dayzmake-core` are additive. Do not change version numbers (that is a release step).
- Errors of the library: `std::io::Error` of kind `InvalidData` for bad file data and `InvalidInput` for bad arguments, with
  the LOD and the tag or face in the text. Names from files go through `error::printable` in messages.
- Build with `CARGO_TARGET_DIR=/var/tmp/dayzmake-target-mlod`, `-j4` and `-- --test-threads=4`. Never more than 4 jobs.
- Make slow checks finish sooner, without leaving any out: build once (`--no-run -j4`), then run independent test parts at the same
  time (for example `-p dayzmake-core` and `-p dayzmake`, each with `--test-threads=2`). The total stays at 4.
- Each task ends with: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -j4 -- -D warnings`,
  `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked -j4` and the tests that the task names, all clean.
- Docs belong to the task that makes them necessary: `README.md` (*Changes*, section `### Unreleased` at the top; make it
  if it is not there), `crates/dayzmake-core/README.md` (*Changes*), rustdoc, `USAGE` in `src/run.rs`, the book pages below
  `docs/book/src/`.
- Commits have a conventional prefix and end with a `Co-Authored-By` line for the model that wrote them.

## Review Focus

- UV sets are stored by corner: after `triangulate`, `make_double_sided` and a reflection, each corner keeps its own UV in every set.
- A LOD with an unknown `#…#` tag: edits that change the counts fail and change nothing; others work and keep the tag.
- `model edit` with the same file as source and target and `-f`: works, and a failure leaves the file as it was.
- JSON with wrong counts, unknown fields or a wrong format version: an error with the place, no panic.
- JSON numbers: every finite `f32` comes back with the same bits, also `-0.0`; NaN and infinities survive as text.

---

### Task 1: Edits of selections, properties, mass, points and faces

**Files:**
- Create: `crates/dayzmake-core/src/p3d/edit.rs`
- Modify: `crates/dayzmake-core/src/p3d.rs` (derive `Clone`, `PartialEq` for `Point`, `Vertex`, `Face`, `LOD`, `P3D`)
- Test: `crates/dayzmake-core/tests/p3d_edit.rs`

**Interfaces — Consumes:** plan 1. **Produces:**

```rust
impl LOD {
    pub fn set_selection(&mut self, name: &str, points: &[u32], faces: &[u32], weight: f32) -> Result<(), Error>; // replaces it
    pub fn remove_selection(&mut self, name: &str) -> bool;
    pub fn set_property(&mut self, name: &str, value: &str) -> Result<(), Error>;   // name without regard to case
    pub fn remove_property(&mut self, name: &str) -> bool;
    pub fn set_total_mass(&mut self, kg: f32) -> Result<(), Error>;                 // the same mass for each point
    pub fn remove_mass(&mut self) -> bool;
    pub fn set_memory_point(&mut self, name: &str, position: [f32; 3]) -> Result<u32, Error>; // index of the point
    pub fn triangulate(&mut self) -> Result<usize, Error>;                          // quads split (0,1,2) (0,2,3)
    pub fn make_double_sided(&mut self) -> Result<usize, Error>;                    // visual LODs only
}
// for Task 2, private to `p3d`:
struct Tags { /* every tag decoded, in order */ }
enum Touch { TagsOnly, Points, Corners, Counts }
impl Tags { fn read(lod: &LOD, touch: Touch) -> Result<Tags, Error>; fn write(self, lod: &mut LOD) -> Result<(), Error>; }
```

`Tags` keeps the original `Tagg` next to the decoded form, and `write` encodes only the tags that the edit changed; all others go back
byte for byte. It never decodes `#Property#` and inactive tags. It holds UV sets as one list for each face. `Touch` says what the edit
changes. `Points` (positions move): an `#Animation#` that does not decode is an error. `Corners` (their order changes): also a
`#UVSet#` that does not decode and an unknown active `#…#` tag. `Counts`: every tag that depends on the counts and does not decode, and
unknown active `#…#` tags. The errors name the tag. In all other cases such tags stay raw.

`set_*` replaces the first active tag of the name in its place and removes the other active ones; `remove_*` removes all active ones.
Inactive tags stay. Names of selections compare exactly. New points get mass 0, weight 0, and in an animation
frame their own position. A new tag goes before the first `#Property#`, `#Mass#` or `#UVSet#` (selections), after the last
`#Property#` or else the last selection (properties), and before the first `#UVSet#` (mass), else at the end.

`set_selection`: errors for an empty name, a name with `#` or NUL, an index out of range, or a weight that `Weights::byte` does not
take or that gives 0. `set_total_mass`: errors for a negative or non-finite mass and for a LOD without points.
`set_memory_point`: if the selection has a point that no face, no other selection and no sharp edge uses, the first such point
moves, also in every animation frame; else a new point is added. `#Selected#`, `#Lock#` and `#Hide#` do not count as a use, here and in Task 2.
The entry has weight 1. A position that is not finite is an error. After it, the selection holds this point only. `make_double_sided`: a twin for each face that is
not a proxy triangle, corners reversed, normals negated (an equal normal in the list is used again, found through an ordered map in which 0.0 equals -0.0), same flags, texture,
material, UVs and weights. A split quad keeps flags, texture, material and weights; `spare_vertex` is `None`. The
twins go after all existing faces, in their order; the two halves of a quad take its place. `triangulate` without a quad returns 0 before
it reads a tag.

- [ ] **Step 1:** Failing tests. A helper makes a LOD with a triangle, a quad, a proxy, two UV sets with a different value for every corner, masses, sharp edges, two selections with weights and an animation. After every edit a helper asserts that `write` accepts the model, that `diff(m, read(write(m)))` of plan 3 at tolerance 0 is empty, and that every active known tag decodes. Tests: one for each method and each error above; `every_corner_keeps_its_uv` for both face edits, compared through point index and face; `a_failed_edit_changes_nothing` (clone before, compare after); `an_unknown_tag_stops_only_edits_that_change_counts`; `a_shared_point_does_not_move`; `a_proxy_gets_no_twin`; `an_edit_keeps_the_bytes_of_other_tags` (a property value of 64 bytes, bytes after the NUL, an inactive tag); `duplicate_names_become_one`.
- [ ] **Step 2:** They fail. Implement. They pass.
- [ ] **Step 3:** Commit `feat(core): edit selections, properties, mass and faces of MLOD models`.

### Task 2: Edits of proxies, transform, Blender

**Files:**
- Modify: `crates/dayzmake-core/src/p3d/edit.rs`, `crates/dayzmake-core/src/p3d/proxy.rs`
- Test: `crates/dayzmake-core/tests/p3d_edit.rs`

**Interfaces — Consumes:** Task 1; `P3D::check` of plan 2; `engine_from_raw`, `frame_of`, `LOD::proxy` of plan 1. **Produces:**

```rust
#[derive(Debug, Clone, Copy, PartialEq)] #[non_exhaustive]
pub struct ProxyPlacement { pub position: [f32; 3], pub frame: [[f32; 3]; 3] /* raw rows */, pub size: f32 }
impl ProxyPlacement {
    pub fn raw(position: [f32; 3], frame: [[f32; 3]; 3]) -> Self;       // size 0.001
    pub fn engine(position: [f32; 3], frame: [[f32; 3]; 3]) -> Self;
    pub fn at(position: [f32; 3]) -> Self;                              // engine frame: the identity
    pub fn with_size(self, size: f32) -> Self;
}
impl LOD {
    pub fn add_proxy(&mut self, model: &str, index: u32, placement: &ProxyPlacement) -> Result<String, Error>; // selection name
    pub fn align_proxy(&mut self, selection: &str, placement: &ProxyPlacement) -> Result<(), Error>;
    pub fn remove_proxy(&mut self, selection: &str) -> Result<(), Error>;
}
impl P3D {
    pub fn transform(&mut self, matrix: &[[f64; 3]; 3]) -> Result<(), Error>;
    pub fn convert_from_blender(&mut self) -> Result<(), Error>;
}
```

The triangle of a proxy: `position`, `position + size·y`, `position + 2·size·z`, one normal of its own (row x of the raw frame), no
texture. The name is `proxy:<model>.<index as three digits>`. Errors: `model` empty, with a control character or with the ending
`.p3d`; index 0; a name that exists; a frame that is not a rotation within 1e-4; a size or position that is not finite or gives
a triangle without area as `f32`. `align_proxy` and `remove_proxy` need a well-formed proxy whose points no other face, selection
or sharp edge uses. `align_proxy` gives the three corners the normal row x: it overwrites the old entry if only this face uses it, else it
adds one. The rustdoc says that far from the origin the `f32` step limits a small triangle (0.4 % of size 0.001 at 50 m). `remove_proxy` removes the face, the three points and the selection, renumbers corners and sharp edges, and
leaves the normals.

`transform`: column vectors; the matrix must be a rotation or reflection times one scale (relative tolerance 1e-6). Points and
animation frames are mapped, normals are mapped and get length 1 (a zero normal stays). A negative determinant reverses the
corners of each face, with their UV sets. `convert_from_blender`: the rule of the spec, for points, normals and animation frames, with no
reversal and without a change of the length of normals. A matrix with a value that is not finite or with scale 0 is an error (write the
checks so that NaN fails them), and so is a result that is not finite from a finite input. Both prepare all LODs before they change the
first one.

- [ ] **Step 1:** Failing tests: `add_then_read_gives_the_placement` (three frames, raw and engine), `add_matches_the_fixture_of_binarize` (the proxies of the fixture of plan 1), `align`, `remove_renumbers`, each error, `a_reflection_keeps_parts_facing_in` (`P3D::check` finds no `model-part-inside-out` before and after), `a_blender_box_is_healthy_after_the_conversion` (outward faces and normals before; no winding or normal finding after), `transform_rejects_shear_nan_and_zero`, `a_reflection_with_a_bad_uv_set_fails_and_changes_nothing` (also with one good LOD before the bad one), `every_corner_keeps_its_uv` for a reflection.
- [ ] **Step 2:** They fail. Implement. They pass.
- [ ] **Step 3:** Commit `feat(core): place proxies, transform models and convert them from Blender`.

### Task 3: `model edit` and the MCP tool `model_edit`

**Files:**
- Create: `src/commands/model_edit.rs`, `docs/book/src/guides/edit-models.md` (in `SUMMARY.md`)
- Modify: `src/commands/mod.rs`, `src/run.rs`, `src/mcp.rs`, `docs/book/src/reference/model.md`, `docs/book/src/reference/mcp.md`, `README.md`, `crates/dayzmake-core/README.md`, `crates/dayzmake-core/src/lib.rs`
- Test: `tests/model_cli.rs`, `tests/mcp.rs`

Usage: `dayzmake model edit [-v] [-f] [--from-blender] [--remove-proxy <name>]... [--double-sided] [--triangulate] [--mass <kg>] [--memory-point <name=x,y,z>]... [--add-proxy <model=x,y,z>]... <source> <target>`.

The edits run in the order of the usage line, and the docs say so. `--remove-proxy`: every LOD that has it; an error if none has.
`--double-sided`: visual LODs. `--triangulate`: all LODs. `--mass`: the Geometry LOD, an error without one; also removes `#Mass#`
from the other LODs. `--memory-point`: the Memory LOD, made at the end of the model if there is none. `--add-proxy`: every visual
LOD, engine frame identity, the first index from 1 that is free in all visual LODs, the same in each; an error without a visual LOD. Split
`name=x,y,z` at the last `=`. Read the source with `measure::read_model_file`. Dispatch before the `else` branches of `run_model` and
`model_tool_call`. No edit given is an error. The result goes through `AtomicTarget`. Output:
one line for each edit, for example `mass: 25 kg on 8 points of LOD 1 (Geometry)`. MCP `model_edit`: `source`, `target`, `force`,
`from_blender`, `remove_proxies`, `double_sided`, `triangulate`, `mass`, `memory_points` (strings as on the command line), `add_proxies`.

- [ ] **Step 1:** Failing tests: one for each option, `edits_run_in_the_documented_order`, `edit_in_place_needs_force`, `a_failed_edit_leaves_the_target`, `edit_without_an_edit_fails`, `edit_rejects_a_binarized_model`, `mcp_model_edit`.
- [ ] **Step 2:** They fail. Implement. They pass, with `--test book_sources --test golden_cli --test golden_mcp`.
- [ ] **Step 3:** Commit `feat: model edit changes MLOD models from the command line`.

### Task 4: JSON in core

**Files:**
- Create: `crates/dayzmake-core/src/p3d/json.rs`, `fuzz/fuzz_targets/p3d_json.rs` with seeds in `fuzz/corpus/p3d_json/`
- Modify: `crates/dayzmake-core/Cargo.toml` (feature `p3d-json = ["dep:serde", "dep:serde_json"]`), root `Cargo.toml` (use it), `Makefile` (`features`), `.github/workflows/` where the features are listed, `fuzz/Cargo.toml`, `crates/dayzmake-core/src/lib.rs`, `crates/dayzmake-core/README.md`, `crates/dayzmake-core/tests/fuzz_seeds.rs`
- Test: `crates/dayzmake-core/tests/p3d_json.rs`

**Produces:** `dayzmake_core::p3d::json::{to_json(&P3D) -> Result<String, Error>, from_json(&str) -> Result<P3D, Error>}`.

```json
{"format": "dayzmake-mlod", "format_version": 1, "version": 257,
 "lods": [{"resolution": 1.0, "name": "Resolution 1", "version": [28, 256], "flags": 0,
   "points": [[0.0, 0.0, 0.0, 0], [1.0, 0.0, 0.0, 0], [0.0, 1.0, 0.0, 0]], "normals": [[0.0, 0.0, -1.0]],
   "faces": [{"corners": [[0, 0, 0.0, 0.0], [1, 0, 1.0, 0.0], [2, 0, 0.0, 1.0]], "flags": 0, "texture": "", "material": "", "spare": null}],
   "tags": [{"property": ["autocenter", "0"]}, {"mass": [1.0, 1.0, 1.0]}, {"sharp_edges": [[0, 1]]},
            {"uv_set": {"id": 0, "uvs": [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]}},
            {"animation": {"time": 0.0, "points": [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]}},
            {"selection": {"name": "Component01", "points": [[0, 1]], "faces": [[0, 1]]}},
            {"raw": {"name": "#X#", "active": 1, "hex": "00ff"}}]}]}
```

Points are x, y, z, flags; corners are point, normal, u, v; selection entries are index and weight byte (`#Selected#`, `#Lock#` and
`#Hide#` too). `name` of a LOD is only for the reader; import ignores it. A tag is written in its typed form only if that form
encodes to the same bytes and the tag has `active == 1`; else it is `raw`. A value that is not finite is the string
`"0x7fc00000"` (its bits). Unknown fields are errors. `from_json` checks with the same rules as `P3D::write`. Selections with an
index out of range or twice are errors. The output has one LOD on each line.

Import: only `name` and `spare` may be missing. A number that is not finite as `f32` (`1e39`) is an error; a hex string must be `0x` and 8
digits and must be a value that is not finite. A typed selection with a `#…` name other than those three is an error. `from_json` adds
up the size of the binary model with checked arithmetic before it allocates a selection; more than `measure::MAX_MODEL_BYTES` is an
error. `to_json` of a model that `write` refuses is an error. `LOD::validate` also refuses a tag named `#EndOfFile#`, because today
`write` accepts it and the file cannot be read (file this as a bug fix in *Changes*).

`p3d_json.rs` and the seed test have `#![cfg(feature = "p3d-json")]` or the same `cfg` on the test, and the module has the `docsrs`
attribute as the other gated modules. Add clippy and test lines for the feature to `make features` and to the workflow, and update
`fuzz/Cargo.lock`.

- [ ] **Step 1:** Failing tests: `the_round_trip_gives_the_same_bytes` for `tests/fixtures/mlod/small.p3d`, the BI fixture and a model with every tag kind, an inactive tag, garbage after the NUL of a property, and NaN; `a_million_floats_keep_their_bits` (seeded, in one `#Mass#`); one test for each error; `the_json_has_the_documented_shape` (the example above, compared as `serde_json::Value`, and one line for each LOD); `many_empty_selections_on_many_points_are_an_error` (run it below `prlimit --as=4294967296` until it passes); `a_number_too_large_for_f32_is_an_error`.
- [ ] **Step 2:** They fail. Implement. They pass. Run the fuzz target for 60 s with `-rss_limit_mb=4096`, and `make features`.
- [ ] **Step 3:** Commit `feat(core): convert MLOD models to JSON and back`.

### Task 5: `model export`, `model import` and the MCP tools

**Files:**
- Create: `src/commands/model_json.rs`
- Modify: `src/commands/mod.rs`, `src/run.rs` (`cmd_export`, `cmd_import`), `src/mcp.rs`, `docs/book/src/reference/model.md`, `docs/book/src/reference/mcp.md`, `docs/book/src/guides/edit-models.md` (a short Python example that you ran), `README.md`
- Test: `tests/model_cli.rs`, `tests/mcp.rs`

Usage: `dayzmake model export [-v] [-f] <source> [<target>]` (standard output without a target) and
`dayzmake model import [-v] [-f] <source> <target>`. MCP: `model_export` (`source`, `target`, `force`; without a target the JSON is the
result, and more than `MAX_OUTPUT` bytes are an error that says to give a `target`) and `model_import` (`source`, `target`, `force`). An import of more than 1 GiB of JSON is an error before it is read whole.

- [ ] **Step 1:** Failing tests: `export_then_import_gives_the_same_file`, `export_to_stdout`, `import_of_bad_json_names_the_place_and_writes_nothing`, `export_of_a_binarized_model_fails`, `mcp_export_and_import`.
- [ ] **Step 2:** They fail. Implement. They pass, with `--test book_sources --test golden_cli --test golden_mcp`.
- [ ] **Step 3:** Commit `feat: model export and import convert MLOD models to JSON and back`.
