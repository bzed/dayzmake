# MLOD 1: Tag Data Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** dayzmake decodes the tags and proxies of MLOD models, and `inspect` shows them.

**Architecture:** `p3d.rs` stays the parent module. `p3d/tags.rs` holds one decoder and encoder (`TagData`), `p3d/kind.rs` the LOD kinds, `p3d/proxy.rs` the proxy frame. The later plans build on these three.

**Tech Stack:** Rust 1.99, edition 2024. No new crates unless a task names one.

**Spec:** `docs/superpowers/specs/2026-12-24-mlod-toolkit-design.md`

## Global Constraints

- `AGENTS.md` binds every task: test first, no panics on file data, checked arithmetic, no truncating casts, no
  `unsafe`, library code never prints, `#[expect(lint, reason)]` instead of `#[allow]`, docs in ASD-STE100.
- Public data types are `#[non_exhaustive]` and have a constructor. Every public item has rustdoc. No `HashMap` in the
  public API and no hash order in any output.
- API changes of `dayzmake-core` are additive. Do not change version numbers (that is a release step).
- Errors of the library: `std::io::Error` of kind `InvalidData` for bad file data and `InvalidInput` for bad arguments, with
  the LOD and the tag or face in the text. Names from files go through `error::printable` in messages.
- Build with `CARGO_TARGET_DIR=/var/tmp/dayzmake-target-mlod`, `-j4` and `-- --test-threads=4`. Never more than 4 jobs.
- Each task ends with: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -j4 -- -D warnings`,
  `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked -j4` and the tests that the task names, all clean.
- Docs belong to the task that makes them necessary: `README.md` (*Changes*, section `### Unreleased` at the top; make it
  if it is not there), `crates/dayzmake-core/README.md` (*Changes*), rustdoc, `USAGE` in `src/run.rs`, the book pages below
  `docs/book/src/`.
- Commits have a conventional prefix and end with a `Co-Authored-By` line for the model that wrote them.

## Review Focus

- A tag of the wrong size in a real file: `LOD::decode` gives an error that names the tag, `inspect` still lists the model.
- A LOD without faces with a 4-byte `#UVSet#`: decodes to a set without values.
- Two selections with the same name: the first one counts, as in `measure.rs`.
- A `proxy:` selection with 3 points and no face weight, or with a quad: not a proxy; `LOD::proxies` leaves it out.
- NaN or infinite coordinates in a proxy triangle: an error from `LOD::proxy`, no panic and no NaN frame.

---

### Task 1: LOD kinds and `TagData`

**Files:**
- Create: `crates/dayzmake-core/src/p3d/kind.rs`, `crates/dayzmake-core/src/p3d/tags.rs`
- Modify: `crates/dayzmake-core/src/p3d.rs` (module lines, re-exports, `lod_name`)
- Test: `crates/dayzmake-core/tests/p3d_tags.rs`

**Interfaces — Produces** (all reachable as `dayzmake_core::p3d::…`):

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)] #[non_exhaustive]
pub enum LodKind { Visual, ViewGunner, ViewPilot, ViewCargo, ShadowVolume, Geometry, Memory, LandContact, Roadway,
    Paths, HitPoints, ViewGeometry, FireGeometry }
impl LodKind {
    pub fn of(resolution: f32) -> Option<LodKind>;   // table of the spec; special numbers within r * 1e-4
    pub fn is_collision(self) -> bool;               // Geometry, ViewGeometry, FireGeometry
}
impl LOD { pub fn kind(&self) -> Option<LodKind>; pub fn counts(&self) -> LodCounts;
           pub fn decode(&self, tagg: &Tagg) -> Result<TagData, Error>; }

#[derive(Debug, Clone, Copy, PartialEq, Eq)] #[non_exhaustive]
pub struct LodCounts { pub points: usize, pub faces: usize, pub corners: usize }
impl LodCounts { pub fn new(points: usize, faces: usize, corners: usize) -> Self; }

#[derive(Debug, Clone, PartialEq)] #[non_exhaustive]
pub enum TagData {
    Property { name: String, value: String },
    Mass(Vec<f32>),
    SharpEdges(Vec<[u32; 2]>),
    UvSet { id: u32, uvs: Vec<(f32, f32)> },
    Animation { time: f32, points: Vec<(f32, f32, f32)> },
    Weights(Weights),
    Other(Vec<u8>),
}
impl TagData {
    pub fn decode(tagg: &Tagg, counts: LodCounts) -> Result<TagData, Error>;
    pub fn encode(&self) -> Result<Vec<u8>, Error>;
}
#[derive(Debug, Clone, PartialEq, Eq, Default)] #[non_exhaustive]
pub struct Weights { pub points: Vec<u8>, pub faces: Vec<u8> }
impl Weights {
    pub fn new(points: Vec<u8>, faces: Vec<u8>) -> Self;
    pub fn point_indices(&self) -> impl Iterator<Item = usize> + '_;  // bytes that are not 0
    pub fn face_indices(&self) -> impl Iterator<Item = usize> + '_;
    pub fn weight(byte: u8) -> f32;              // 0 -> 0.0, 1 -> 1.0, b -> 1 - (b - 1) / 255
    pub fn byte(weight: f32) -> Option<u8>;      // None for NaN and outside 0..=1; 0.0 -> 0, 1.0 -> 1,
}                                                // else round((1 - w) * 255) + 1, clamped to 2..=255
```

Decode rules: an inactive tag (`active == 0`) and an unknown `#…#` name give `Other` with the raw bytes. A known tag whose
size does not fit the table of the spec is an error. `Property` reads both names up to the first NUL, lossy UTF-8, as
`Tagg::property`. `encode` of a `Property` is an error if a name or value contains NUL or has more than 63 bytes in UTF-8.

`LodKind::of` is negative or NaN safe: both give `None`. `lod_name` keeps its results for the numbers it knows today
(ODOL output uses it); do not make it return names for more numbers.

- [ ] **Step 1: Write the failing tests** in `p3d_tags.rs`, with LODs built through `LOD::new`, `Point::new`, `Face::new`:
  - `kinds_follow_the_table`: every number of the spec table; `10_010.0` is `ShadowVolume`; `2.0e13`, `-1.0`, `f32::NAN`, `2.0e4` are `None`; `999.0` is `Visual`.
  - `each_tag_decodes_and_encodes_to_the_same_bytes`: one LOD with 4 points, a triangle and a quad (7 corners); one tag of each variant; asserts the variant's values and `encode() == tagg.data`.
  - `a_tag_of_the_wrong_size_is_an_error_that_names_it`: `#Mass#` with 15 bytes, `#UVSet#` with 3 bytes, `#UVSet#` with one pair missing, `#SharpEdges#` with 12 bytes, `#Property#` with 127 bytes, a selection one byte short; each message contains the tag name.
  - `an_inactive_tag_is_other`; `a_lod_without_faces_has_an_empty_uv_set`.
  - `weights_convert_both_ways`: `Weights::byte(Weights::weight(b)) == Some(b)` for all 256 bytes; `byte(0.0001) == Some(255)`; `byte(-0.1)`, `byte(1.1)`, `byte(f32::NAN)` are `None`.
  - `a_long_or_nul_property_does_not_encode`: 64 bytes, and `"a\0b"`.
- [ ] **Step 2:** `cargo test -p dayzmake-core --test p3d_tags -j4` fails to compile (no `TagData`).
- [ ] **Step 3:** Implement `kind.rs` and `tags.rs` to the signatures above. Use `as_chunks`, `split_at_checked` and `from_le_bytes`.
- [ ] **Step 4:** The tests pass, and so do `cargo test -p dayzmake-core --test p3d_api --test measure -j4`.
- [ ] **Step 5:** Commit `feat(core): decode and encode the tags of MLOD models`.

### Task 2: Accessors of `LOD` and `P3D`

**Files:**
- Modify: `crates/dayzmake-core/src/p3d/tags.rs`
- Test: `crates/dayzmake-core/tests/p3d_tags.rs`

**Interfaces — Consumes:** Task 1. **Produces:**

```rust
impl LOD {
    pub fn selection(&self, name: &str) -> Result<Option<Weights>, Error>;   // first active one, exact name
    pub fn selected(&self) -> Result<Option<Weights>, Error>;                // `#Selected#`
    pub fn masses(&self) -> Result<Option<Vec<f32>>, Error>;                 // `#Mass#`
    pub fn total_mass(&self) -> Result<Option<f64>, Error>;                  // summed as f64
    pub fn sharp_edges(&self) -> Result<Vec<[u32; 2]>, Error>;               // empty without the tag
    pub fn uv_sets(&self) -> Result<Vec<(u32, Vec<(f32, f32)>)>, Error>;     // file order
}
impl P3D {
    pub fn lod(&self, kind: LodKind) -> Option<&LOD>;                        // first in the file
    /// As `Odol::memory_points`: the points of each selection of the Memory LOD, in file order of the selections.
    pub fn memory_points(&self) -> Result<Vec<(String, Vec<[f32; 3]>)>, Error>;
}
```

All of them ignore inactive tags. `memory_points` gives an empty list without a Memory LOD and leaves out a selection
without points.

- [ ] **Step 1:** Failing tests: `accessors_read_the_active_tag` (an inactive `#Mass#` before an active one), `the_first_selection_of_a_name_counts`, `a_bad_tag_is_an_error_and_a_missing_one_is_none`, `memory_points_have_their_coordinates` (two points in one selection, one in another, one selection empty), `total_mass_sums`.
- [ ] **Step 2:** Run them; they fail to compile.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** They pass.
- [ ] **Step 5:** Commit `feat(core): read selections, masses, UV sets and memory points of MLOD models`.

### Task 3: Proxies

**Files:**
- Create: `crates/dayzmake-core/src/p3d/proxy.rs`, `crates/dayzmake-core/src/p3d/LICENSE-py3d`, `tests/fixtures/bi/binarize/proxy/` (own input and BI output)
- Modify: `tests/fixtures/bi/README.md`, `README.md` (*Third-party code*)
- Test: `crates/dayzmake-core/tests/p3d_proxy.rs`

**Interfaces — Consumes:** Tasks 1 and 2; `proxy_path` and `without_number` in `measure.rs` (use them for the name; make them `pub(crate)`). **Produces:**

```rust
#[derive(Debug, Clone, PartialEq)] #[non_exhaustive]
pub struct Proxy {
    pub selection: String,          // the name of the selection
    pub model: String,              // the path without `proxy:` and without the number
    pub index: Option<u32>,         // the number after the last dot
    pub position: [f32; 3],         // the anchor corner
    pub frame: [[f32; 3]; 3],       // raw rows x, y, z
    pub size: f32,                  // anchor to the +y corner
    pub ambiguous: bool,            // the two smaller angles differ by less than 1 degree
}
impl Proxy { pub fn engine_frame(&self) -> [[f32; 3]; 3]; }
impl LOD {
    pub fn proxies(&self) -> Vec<Proxy>;                     // the well-formed ones, file order
    pub fn proxy(&self, selection: &str) -> Result<Proxy, Error>;   // the reason when it is not well-formed
}
pub(crate) fn engine_from_raw(frame: [[f64; 3]; 3]) -> [[f64; 3]; 3];  // its own inverse
pub(crate) fn frame_of(triangle: [[f64; 3]; 3]) -> Option<([usize; 3], [[f64; 3]; 3], bool)>;  // corner order, frame, ambiguous
pub(crate) fn proxy_faces(lod: &LOD) -> Vec<bool>;           // one flag per face: it is the triangle of a proxy
```

Well-formed: an active selection whose name `proxy_path` accepts, with exactly one face, a triangle, and as its points
exactly the three different points of that triangle, all finite, and an area above zero. `frame_of` uses the rule of the
spec, in `f64`, corners in the order of the face, and a stable sort on the angles. `None` for a triangle without area.

- [ ] **Step 1:** Make the fixture. Write `mkproxy.py` next to it (as `mkmlod.py`): one visual LOD with a small box, the property `autocenter = 0`, and three proxies made as anchor, anchor + s·y, anchor + 2·s·z of a raw frame: the identity, a yaw of 30° and a rotation of 25° around a tilted axis. Binarize it with `dayzmake build --proton-binarize` from this repo (DayZ Tools is installed on this machine; run it with `timeout 600`). Commit input, script and the ODOL output, and describe them in `tests/fixtures/bi/README.md`. If Proton does not work here, stop and report `NEEDS_CONTEXT`.
- [ ] **Step 2:** Failing tests: `the_engine_frame_is_the_one_binarize_writes` (reads both files; for each proxy, position and the 3×3 part of `OdolProxy::transform` agree with `position` and `engine_frame()` within 1e-3; `OdolProxy::transform` has rows of a matrix for column vectors, so find out and document in the test whether the frame is its rows or its columns), `the_order_of_the_corners_does_not_matter` (all 6 orders give one frame), `an_isosceles_triangle_is_ambiguous`, `a_malformed_proxy_has_a_reason` (quad, two faces, four points, NaN, no area), `proxies_leave_malformed_ones_out`.
- [ ] **Step 3:** They fail. Implement. If BI's matrix disagrees with `M · raw` of the spec, BI is right: change the spec and say so in the report.
- [ ] **Step 4:** They pass.
- [ ] **Step 5:** Commit `feat(core): read the proxies of MLOD models with their frames`.

### Task 4: `inspect` shows the new data

**Files:**
- Modify: `src/commands/p3d.rs`, `docs/book/src/reference/pbo.md`, `docs/book/src/guides/textures.md` if it shows the output, `README.md`, `crates/dayzmake-core/README.md`, `crates/dayzmake-core/src/lib.rs` (the `p3d` line of the module list)
- Test: `tests/p3d.rs`, golden files of `tests/golden_cli.rs` and `tests/golden_mcp.rs`

**Interfaces — Consumes:** Tasks 1 to 3.

New output for MLOD, after the existing sections and only when there is something to show, except that the selections line
gets counts:

```text
Selections:
- LOD 0 (Resolution 1): body (0p/0f), door (12p/8f)

Mass:
- LOD 1 (Geometry): 25

Proxies:
- LOD 0: \dz\weapons\x at (1, 0, 2)

Memory points:
- start: (0, 1, 0)
- axis: (0, 0, 0), (0, 1, 0)
```

A selection or tag that cannot be decoded shows `(unreadable)` in place of the counts or the value; `inspect` still ends
with status 0. Names go through `printable`.

- [ ] **Step 1:** Failing tests in `tests/p3d.rs`: `inspect_lists_mass_proxies_and_memory_points`, `inspect_survives_a_bad_tag`.
- [ ] **Step 2:** Implement, run `cargo test --test p3d --test golden_cli --test golden_mcp --test book_sources -j4`, and update the golden files after you read their diff.
- [ ] **Step 3:** Update the docs, with output that you ran.
- [ ] **Step 4:** Commit `feat: inspect shows the mass, proxies and memory points of MLOD models`.
