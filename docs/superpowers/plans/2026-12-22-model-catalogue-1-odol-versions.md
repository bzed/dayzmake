# Model Catalogue, Part 1: ODOL v53 to v55 — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `dayzmake-core` reads the binarized models of mods (ODOL v53, v54, v55) as well as it reads v56, and gives the
centre offset, the visual box, the skeleton and the `hide` animations.

**Architecture:** The layout differences go into a facts-only spec first (Task 1). The reader in `odol.rs` stays one reader:
`Rd` gets the version, and the few version conditions stand at the field they concern. New data are new fields and one
new type; nothing public is removed.

**Tech Stack:** Rust 1.99, edition 2024. No new dependency.

**Spec:** `docs/superpowers/specs/2026-12-22-model-catalogue-design.md` (part 1), `docs/superpowers/specs/2026-11-16-odol-v56-layout.md`.
Parts 2 and 3: `2026-12-22-model-catalogue-2-measure-find.md`, `2026-12-22-model-catalogue-3-render.md`. One pull request each, in this order.

## Global Constraints

- All rules of `AGENTS.md`. In short: no panic on file data, checked arithmetic, limits before allocation, no `unsafe`, core never prints.
- Clean-room: facts only (field order, sizes, version conditions), never code, from public sources and observed files. No BI code.
- No game or mod data in the repo; test models come from `crates/dayzmake-core/tests/support/odol_builder.rs`.
- Additive API: do not remove a field, a method or a derive (`OdolAnimation` stays `Eq`, so it gets no float field).
- At most 4 jobs in total on this machine: `CARGO_BUILD_JOBS=4`, `--test-threads=4`, one heavy command at a time.
- Docs in ASD-STE100 (about 80 %). Commits: conventional prefix, one change each, with tests and docs.

## Review Focus

1. A version outside 53 to 56 (for example 49, 52, 57) is refused with its number, not read as garbage (Task 3, `other_versions_are_refused`).
2. A v53 model that is truncated at any byte gives an error and no panic (Task 3, `every_truncation_of_an_old_version_is_an_error_or_ok`).
3. A v54 body behind a v56 version number (a mislabelled file) gives an error and no made-up sizes (Task 3, `a_mislabelled_version_is_an_error`).
4. Bones whose parents form a loop end the hide walk (Task 2, `a_bone_cycle_ends`).
5. A box or centre with NaN or infinity is an error, because later parts place objects with it (Task 2, `a_centre_that_is_not_finite_is_an_error`).

---

### Task 1 (controller): layout facts for v53, v54 and v55

**Files:** Create `docs/superpowers/specs/2026-12-22-odol-v53-v55-layout.md`

- [ ] **Step 1:** Collect the version conditions between 53 and 56 from public sources (the arma-tools repository that the v56 spec names, the
  Bohemia community wiki). Record source, commit and licence. Cover: file header, model info, skeleton, animations (the v56 reader does not
  accept them in v53 and v54), LOD tables, materials, vertex tables, the compression rule.
- [ ] **Step 2:** Check them with a throwaway reader in the scratchpad (copy of the crate) on the installed workshop mods: 4 threads, a
  sample that runs under one minute, then all mods once. Correct the facts until the files agree.
- [ ] **Step 3:** Write the spec as differences from the v56 spec, with *(verified)* and *(corrected)* marks and the counts for each version.
  Also state: is the bone index in the animations-to-bones blocks an index into the skeleton or into the bones of the LOD; what the
  phases and `hide_value` of a hide animation mean; which flag is `auto_center`.
- [ ] **Step 4:** Commit: `docs: layout of ODOL v53 to v55`.

Expected: at least 99 % of the v53 to v55 models with a valid header decode with all meshes. Below that, list the failures by cause and tell the maintainer
before Task 3.

### Task 2: centre, visual box, bones and hide animations (v56)

**Files:** Modify `crates/dayzmake-core/src/odol.rs` (`Odol`, `model_info`, `animations`), `tests/support/odol_builder.rs` (`Knobs`); test `crates/dayzmake-core/tests/odol.rs`

**Interfaces — Produces:**

```rust
// new fields of Odol
pub visual_min: [f32; 3], pub visual_max: [f32; 3],
pub bounding_center: [f32; 3],   // vertex + bounding_center = coordinates of the author
pub auto_center: bool,
pub bones: Vec<OdolBone>,
pub hides: Vec<OdolHide>,

#[non_exhaustive] pub struct OdolBone { pub name: String, pub parent: String }
#[non_exhaustive] pub struct OdolHide {
    pub animation: usize,        // index into Odol::animations
    pub bones: Vec<String>,      // lower case, sorted, over all LODs
    pub min_phase: f32, pub max_phase: f32, pub min_value: f32, pub max_value: f32,
    pub source_address: u32,     // 0 clamp, 1 loop, 2 mirror
    pub hide_value: f32,
}
impl Odol {
    /// Lower-case selections hidden when each source has the value `value(source)`; includes child bones.
    pub fn hidden_selections(&self, value: &dyn Fn(&str) -> f32) -> BTreeSet<String>;
}
```

- [ ] **Step 1:** Add builder knobs for these fields. Write the failing tests:
  - `reads_the_centre_the_visual_box_and_the_bones`: centre `[0.0, 0.18, 0.0]`, visual box and two bones (`gate`, child `handle`) come back exactly, `auto_center` is true.
  - `a_hide_animation_hides_its_bone_and_the_children`: hide on `gate` with `hide_value` 0.5: value 1.0 gives `{"gate", "handle"}`, value 0.0 gives the empty set.
  - `hide_limits_loop_and_mirror`: limits -1..0 with mirror and `hide_value` 0.5: hidden at 0.0, shown at 1.0; limits 0..1 with loop and 0.5: shown at 1.25, hidden at 1.75; limits 1..0 with clamp and 0.5: hidden at 0.0, shown at 1.0;
    limits 1..1 with `hide_value` 0.01: shown at 0.0, hidden at 1.0; a source value of NaN shows the part.
  - `a_bone_cycle_ends`: `a` has parent `b`, `b` has parent `a`; the hide on `a` gives `{"a", "b"}`.
  - `a_centre_that_is_not_finite_is_an_error`: NaN in the centre, then infinity in the visual box; both `is_err()`.
- [ ] **Step 2:** Run `cargo test -p dayzmake-core --test odol`. Expected: does not compile (missing fields).
- [ ] **Step 3:** Implement. Follow the section *When a hide animation hides* of `docs/superpowers/specs/2026-12-22-odol-v53-v55-layout.md` exactly.
- [ ] **Step 4:** Run the same command, then `--test odol_mesh`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(core): the centre, visual box, bones and hide animations of ODOL models`.

### Task 3: read v53, v54 and v55

**Files:** Modify `crates/dayzmake-core/src/odol.rs`, `tests/support/odol_builder.rs` (`Knobs::version: u32`, default 56); test `tests/odol.rs`, `tests/odol_mesh.rs`

**Interfaces — Consumes:** the layout spec of Task 1, the fields of Task 2. **Produces:** `Odol::read` and `read_with` accept 53 to 56; `Odol::version` is the version of the file.

- [ ] **Step 1:** Teach the builder to write each version from the layout spec. Write the failing tests:
  - `every_supported_version_reads_the_same_model`: for 53, 54, 55 and 56 the listing, positions, triangles, centre and hides are equal apart from `version`.
  - `every_truncation_of_an_old_version_is_an_error_or_ok`: all prefixes of a v53, v54 and v55 model.
  - `a_mislabelled_version_is_an_error`: a v54 body with version 56 in the header.
  - `material_versions_15_and_16_read`: a v53 model with each; a material version 17 is an error that names it (`only 15, 16 and 20 are supported`).
  - `other_versions_are_refused` (exists): 49, 52, 57; text `ODOL version 52 is not supported, only 53 to 56`.
- [ ] **Step 2:** Run `cargo test -p dayzmake-core --test odol --test odol_mesh`. Expected: FAIL, version not supported.
- [ ] **Step 3:** Implement: `version: u32` in `Rd`, conditions as in the layout spec, `OLDEST_VERSION = 53`, `NEWEST_VERSION = 56`.
- [ ] **Step 4:** Run again. Expected: PASS. Then run `cargo +nightly fuzz run odol_read -- -max_total_time=60`. Expected: no crash.
- [ ] **Step 5:** Add one built model of each version to the fuzz seeds of `odol_read`; `cargo test -p dayzmake-core --test fuzz_seeds` passes.
- [ ] **Step 6:** Commit: `feat(core): read ODOL v53, v54 and v55`.

### Task 4: inspect, documentation, proof on real mods

**Files:** Modify `src/commands/p3d.rs`, `src/mcp.rs` (text of `pbo_inspect`), `src/run.rs` (USAGE), `tests/p3d.rs`, snapshots, `README.md`, `crates/dayzmake-core/README.md`,
`crates/dayzmake-core/src/{lib,odol,p3d}.rs` (docs), `docs/book/src/reference/{pbo,mcp,library}.md`

- [ ] **Step 1:** Write the failing test `inspect_lists_an_old_odol_version` in `tests/p3d.rs`: the output has `Version: 54`, `LODs:` and the new line
  `Centre:  (0, 0.18, 0)` after the bounding box.
- [ ] **Step 2:** Run it (FAIL), implement in `write_odol`, run it (PASS). Review each changed snapshot by eye.
- [ ] **Step 3:** Replace every "v56 only" text that is now wrong: `rg -n 'v56|version 56' README.md crates/*/README.md docs/book/src src crates/*/src`. Add *Changes* entries to both READMEs.
- [ ] **Step 4 (controller):** Run the real check on the game and on all installed mods with the released-profile build, 4 threads. Expected: 10,623 of 10,623 game models;
  for the mods the counts of Task 1. Put the table (before and after) into the design document.
- [ ] **Step 5:** `CARGO_BUILD_JOBS=4 make check` passes. Commit: `feat: inspect lists ODOL v53 to v55`. Open the pull request as `AGENTS.md` says.
