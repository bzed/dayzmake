# Design: MLOD toolkit (tag data, check, diff, edit, JSON)

Reference: [willy92wins/py3d-dayz](https://github.com/willy92wins/py3d-dayz) 1.10.1 (commit `48a37f8`, MIT). It has five things
for editable (MLOD) models that dayzmake does not have. This design adds them. Where the reference has a known fault
(its `KNOWN-ISSUES.md`), dayzmake does not copy the fault.

Plans (in this order; each one gives working software):

1. `../plans/2026-12-24-mlod-1-tag-data.md`: typed tag data, proxies, more output of `inspect`
2. `../plans/2026-12-24-mlod-2-check.md`: `model check`, MCP `model_check`, `build --check-models`
3. `../plans/2026-12-24-mlod-3-diff.md`: `model diff`, MCP `model_diff`
4. `../plans/2026-12-24-mlod-4-edit-json.md`: editing in core, `model edit`, `model export`, `model import`

## Rules for all parts

- All logic is in `dayzmake-core`, below `p3d` (Náves links it with `default-features = false`). The CLI and MCP server
  only parse arguments and print.
- `LOD::taggs` stays the one source of truth. Nothing caches decoded tags.
- Changes to the public API are additive.
- `P3D::read` followed by `P3D::write` stays byte-identical, as today.
- A port of an algorithm from py3d keeps the MIT notice: `crates/dayzmake-core/src/p3d/LICENSE-py3d` holds the text of
  its `LICENSE` ("Copyright (c) 2017 Felix Wiegand"), the module doc names the source, and the README section
  *Third-party code* lists it. `include` in the crate's `Cargo.toml` already packs `src/**/*`.

## Facts about the format

Per LOD, with P points, F faces and C face corners (the sum of `face.vertices.len()`; the unused fourth vertex of a
triangle does not count):

| Tag | Data |
|---|---|
| `#Property#` | 128 bytes: name and value, 64 bytes each, padded with NUL |
| `#Mass#` | P × `f32` |
| `#SharpEdges#` | n × two `u32` point indices |
| `#UVSet#` | `u32` id, then C × (`f32`, `f32`), in the order of the faces and their corners |
| `#Animation#` | `f32` time, then P × 3 `f32` |
| `#Selected#`, `#Lock#`, `#Hide#`, and every name without `#` at the start | P + F weight bytes |

A weight byte: 0 is "not in the selection", 1 is weight 1.0, `b` from 2 to 255 is `1 - (b - 1) / 255`.

LOD numbers: 0 to below 1000 is a visual LOD; 1000, 1100 and 1200 are the gunner, pilot and cargo views; 1e4 to below
2e4 is a shadow volume; 1e13 Geometry; 1e15 Memory; 2e15 Land Contact; 3e15 Roadway; 4e15 Paths; 5e15 Hit-points; 6e15
View Geometry; 7e15 Fire Geometry.

**Winding.** In an MLOD, `cross(v1 - v0, v2 - v0)` points *into* a solid, and so do the stored normals.

**Proxy.** A selection `proxy:<path>.<index>` with one triangle. The corner with the largest angle is the anchor. The
corner with the middle angle lies in local +y, the one with the smallest angle in local +z. `x = y × z`, then
`z = x × y`. The rows (x, y, z) are the raw frame. The engine frame is `M · raw` with
`M = [[-1,0,0],[0,0,1],[0,1,0]]` (`M` is its own inverse). The rows of the engine frame are the local axes of the proxy in the
space of the parent, so they are the columns of the matrix that places it. The output of `binarize.exe` for an own model with
three proxies confirms this.

## Measurements on real models

Read on 2026-12-24 with py3d on the MLOD files of the maintainer's own machine: 435 files, 296 different ones, 217 to
218 of them below 1.5 MB and read in full. None of these files goes into the repository.

| Rule of py3d | Fires on | Decision here |
|---|---|---|
| `autocenter` missing | 176 of 217 | note, not a warning |
| `pos center` missing | 149 | note |
| winding unverifiable | 141 (LODs without faces) | dropped |
| winding mixed / low confidence / inverted (from the centre of the LOD, assumes a convex LOD) | 47 / 14 / 0 | replaced, see below |
| normals disagree with winding, 10 to 90 % | 22 | warning |
| neighbour faces disagree | 12 | warning |
| not watertight | 8 | warning, proxy triangles do not count |
| all other rules | 2 or less | as in py3d |

Signed volume of the closed parts of a LOD (a part is the faces that share corner positions):

| LOD | negative (faces point in) | positive |
|---|---|---|
| Geometry | 548 | 14 |
| View Geometry | 516 | 4 |
| Fire Geometry | 647 | 13 |
| visual | 623 | 3 |

So the sign of the volume of each closed part tells if the part is inside out. It needs no convex LOD and no reference
LOD. It replaces the three rules that guess from the centre. A visual part with a positive volume can be a room that
the player sees from inside, so it is only a note.

More results, from the review of the plans on all 296 files:

- 45 collision LODs in 17 files have one dummy vector for all normals. On visual LODs, most disagreeing faces have a twin on
  the same corners. So the rules for normals read visual LODs only, and faces with a twin do not vote.
- 47 of 132 Geometry LODs have solids that touch at an edge. An edge of such a part is used four times. So a part is closed
  when each edge is used equally often in both directions.
- `model-edge-direction` fires on 49 files by position and on 38 by point index. Sheets that only touch have no common
  direction, so the rule uses point indices.
- A second calibration on 296 different models: `model-edge-direction` fires on 14 % of them. In visual LODs, 92 % of
  these edges join two faces that both agree with their normals (sheets that share points), so they are no fault. The
  finding is a note in a visual LOD.
- An inside-out visual LOD (all closed parts positive) occurs in 2 files. It is the usual fault of a Blender export, so it is
  a warning.

Convexity (issue #181), on the 17,960 closed parts of components in 132 files. The distance is how far the worst point of a part
is in front of the plane of one of its triangles:

| Worst distance above | Parts | Files |
|---|---|---|
| 0.1 mm | 852 | 55 |
| 0.5 mm | 469 | 35 |
| 1 mm | 320 | 27 |
| 10 mm | 298 | 24 |
| 1 mm + 0.1 % of the size | 312 | 26 |

Few parts are between 1 mm and 10 mm, so 1 mm + 0.1 % of the diagonal of the part separates rounding from bent parts. The largest
part has 152 points. 15 of 18,666 components have more than one part. Of 303,229 triangles in collision LODs, 4 (in one file) have
an area below 1e-4 times the square of their longest edge.

A tag that cannot be decoded is a warning, and must not stop the check.

### Calibration of the finished check

Read with `dayzmake model check` on the same 296 files after plan 2 was done. 292 models have no error, and 225 have
notes only or no finding. The two fixtures of this repository with faults on purpose are in the counts. The table
leaves out the codes that no model has.

| Code | Severity | Models |
|---|---|---|
| `model-no-autocenter` | note | 224 (76 %) |
| `model-no-pos-center` | note | 167 (56 %) |
| `model-edge-direction` | note / warning | 38 (13 %) / 6 (2 %) |
| `model-normals-mixed` | warning | 27 (9 %) |
| `model-part-not-convex` | warning | 26 (9 %) |
| `model-part-inside-out` | note / warning | 21 (7 %) / 10 (3 %) |
| `model-open-edges` | warning | 14 (5 %) |
| `model-component-parts`, `model-normals-budget` | warning | 4 (1 %) each |
| `model-memory-faces` | warning | 3 (1 %) |
| `model-normals-against-winding`, `model-part-without-component` | error | 2 each |
| `model-face-without-component` | warning | 2 |
| `model-mass-outside-geometry` | error | 1 |
| `model-bad-tag`, `model-axis-without-selection`, `model-thin-face`, `model-absolute-path` | warning | 1 each |

No error or warning is above 10 %. All 435 files together take 3 seconds.

### Calibration of the rules of #206 to #210

Read with `dayzmake model check` on 307 different MLOD files on 2026-12-26. 301 models have no error, and 230 have notes
only or no finding. The table has the new codes, and `model-part-inside-out`, which tests each component alone now.

| Code | Severity | Models |
|---|---|---|
| `model-no-lod` | note | 137 (45 %) |
| `model-no-surface-material` | note / warning | 19 (6 %) / 13 (4 %) |
| `model-part-inside-out` | note / warning / error | 22 (7 %) / 12 (4 %) / 1 |
| `model-axis-no-direction` | note / warning | 0 / 0 |

No error or warning of any code is above 10 %. The largest is `model-normals-mixed` with 28 models (9 %). All files
together take 3 seconds. The profile `vehicle` has notes only, also for these models, of which most are no vehicles.

## Tag data (plan 1)

`TagData` is the one decoder and encoder for tags. Check, diff, edit and JSON all use it. `inspect` shows for MLOD
models also the mass, the proxies, the memory points and the point and face counts of the selections.

## Check (plan 2)

`P3D::check(&CheckOptions) -> Vec<Finding>`. A finding has a severity (`Error`, `Warning`, `Note`), a code, the LOD and a
message. The codes are the names of the warnings that `build --check-models` raises, so there is one vocabulary.

| Code | Severity | Rule |
|---|---|---|
| `model-inconsistent` | error | `P3D::write` would refuse the LOD (index out of range, selection of the wrong size). The other checks of this LOD do not run. |
| `model-bad-tag` | warning | a known tag other than a named selection cannot be decoded; one finding for a LOD, with the count and the first tag |
| `model-unknown-lod` | warning | the LOD number is not one of the list above |
| `model-mass-outside-geometry` | error | an active `#Mass#` in a LOD that is not Geometry |
| `model-long-property` | warning | the name or value of a property has 63 or 64 bytes (other tools cut there); one finding for a LOD, with the count and the first property |
| `model-normals-budget` | warning | more than 32768 normals (`CheckOptions::normals_budget`) |
| `model-absolute-path` | warning | a texture or material of a face starts with a drive letter (`P:\`) |
| `model-no-autocenter` | note | Geometry without the property `autocenter` |
| `model-no-component` | error | a collision LOD with faces and no selection that starts with `component` |
| `model-component-name` | warning | there are such selections, but none is `Component` and a number |
| `model-part-without-component` | error | a closed part with no face and no point in a component |
| `model-face-without-component` | warning | other faces, or points of faces, in no component |
| `model-open-edges` | warning | collision LOD: an edge that an odd number of faces use |
| `model-degenerate-face` | warning | collision LOD: a face without area |
| `model-part-inside-out` | error / warning / note | closed parts with a positive volume. Collision LOD: error if all closed parts have it, else warning. Visual LOD: warning if all closed parts have it, else note. Limit: the volume is a sum, so a turned box that touches a healthy one can cancel out. |
| `model-part-not-convex` | warning | a closed part of a component has a point more than 1 mm + 0.1 % of the diagonal of the box of the part in front of one of its triangles. The tolerance of a triangle grows with the rounding, and the work has a limit for the model (see below) |
| `model-component-parts` | warning | a component has more than one part |
| `model-thin-face` | warning | collision LOD: a triangle whose area is not zero, but below 1e-4 times the square of its longest edge. One report on DayZ 1.29 says that ray casts miss a component with such a face; not measured by us. |
| `model-normals-against-winding` | error | visual LOD: below 10 % of the faces agree with their normals |
| `model-normals-mixed` | warning | visual LOD: 10 to 90 % agree |
| `model-edge-direction` | warning / note | two faces that share two points run that edge the same way. Collision LOD: warning. Visual LOD: note, because sheets that share points do this without a fault. |
| `model-no-pos-center` | note | Memory without `pos center` |
| `model-box-placing` | warning | only one of `box_placing_min` and `box_placing_max` |
| `model-axis-points` | error | `flag_mast_axis` does not have two points |
| `model-axis-short` | warning | its points are less than 0.1 m apart in y |
| `model-memory-faces` | warning | Memory with faces |
| `model-axis-without-selection` | warning | Memory has `<name>_axis`, but no visual LOD has the selection `<name>`. py3d calls this an error, but `model.cfg` can give an axis any name. |
| `model-axis-empty-selection` | warning | that selection is in a visual LOD, but has no points |

Convex parts: a file holds f32 coordinates. A narrow triangle, such as one of three corners in a line, can have an area
only because of the rounding, and then its normal has no meaning. So the tolerance of each triangle also has
`4 * f32::EPSILON * reach * diagonal / height`: `reach` is the largest absolute coordinate of the part (at least 1),
`height` the smallest height of the triangle. The work (points times triangles) is at most 200,000,000 for the whole
model. After the first part above the limit no part is tested, and each LOD with such parts has a note.

Collision LODs are Geometry, View Geometry and Fire Geometry. Proxy triangles never count as faces of a LOD in a check.
Names compare without regard to case.

Not ported: `ERR_SELECTION_STALE`, `ERR_WEIGHT_RANGE` and `ERR_UNREADABLE_ROUNDTRIP`. They are about Python objects, and
the types and `P3D::write` of dayzmake exclude these states.

CLI: `dayzmake model check [--json] <model>...`. Each `<model>` is a file or a folder, which is searched for `.p3d` files.
The status is 1 when a model has an error, when a file cannot be read, and when nothing was checked (the reference
prints "ALL PASSED" then). In a folder, binarized models are counted and left out; as a named file they are an error. Notes
are always counted, and `-v` prints them, because most healthy models have some.

`build --check-models` is off by default. It raises errors and warnings (not notes) as warnings. A warning never stops
the build.

## Diff (plan 3)

Two models have no difference at tolerance 0 **if and only if** `P3D::write` gives the same bytes for both. The diff of
the reference says "equal" for models with different coordinates; this property excludes that. A tolerance applies to
coordinates, normals, UVs and masses.

## Edit (plan 4)

Methods on `LOD` and `P3D`. An edit that fails leaves the model as it was. An edit keeps every tag correct: weights,
masses, UV sets, sharp edges and animation frames follow the points, faces and corners. If a LOD has a tag that depends
on the counts and that dayzmake cannot decode, an edit that changes the counts is an error.

Differences from the reference: `make_double_sided` leaves proxy triangles alone; `set_memory_point` does not move a
point that something else uses; weights near zero clamp to byte 255.

Blender to DayZ: `(x, y, z)` becomes `(x, z, y)`, the order of the corners stays, and the normals are mapped and negated.

## JSON (plan 4)

`dayzmake model export` writes a model as JSON and `import` builds a model from it. The round trip gives the same bytes
for every model that `P3D::write` accepts (the JSON of the reference loses data). It is for scripts in any language.

## Not ported

- The recipe of the reference (`from_dict`: a model from a short description, with a mass from the density). Our JSON holds
  the whole model.
- `P3D.save` with a backup. The CLI and the MCP server write through `AtomicTarget`, which is atomic and keeps links and
  permissions. `P3D::write` refuses a bad model before it writes a byte. A library function has no user yet.
