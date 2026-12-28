# dayzmake-core

[![crates.io](https://img.shields.io/crates/v/dayzmake-core.svg)](https://crates.io/crates/dayzmake-core)
[![docs.rs](https://docs.rs/dayzmake-core/badge.svg)](https://docs.rs/dayzmake-core)

Readers and writers for the DayZ file formats: PBO archives, rapified configs (with the preprocessor and `__EVAL`), P3D
models (MLOD and ODOL), PAA textures, `.rvmat` materials, BI keys and signatures, and navigation meshes (`.nm`) with
their generator. It is the library behind the [`dayzmake`](https://crates.io/crates/dayzmake) command line tool, a
fork of armake2.

Every reader treats its input as hostile. It returns errors and does not panic. It uses checked arithmetic and
limits recursion.

## Features

| Feature | Default | Enables |
|---|---|---|
| `sign` | yes | the `sign` module (BI keys, `.bisign` creation and verification) |
| `image` | yes | `Paa::from_dynamic_image`, `Paa::to_dynamic_image` and the re-exported `image` crate |
| `navmesh` | yes | the `navmesh` module: the navmesh data-server client and wire format, captures (`.dzgeo`), the Recast/Detour tile builder and the `.nm` reader and writer (`navmesh::generate::generate`) |
| `navmesh-testing` | no | `navmesh::testing`: a fake navmesh data server (`FakeServer`, `Faults`) and the synthetic 3x3 world (`synthetic_world`), for tests of programs that call `navmesh::generate::generate` with `Source::Servers` |
| `no-replace` | with `navmesh` | the `persist` module: `persist::rename_new`, a rename that does not replace what is at the target (`tempfile`) |
| `render` | no | the `render` module: `render::render` draws a scene (triangles, textures, the height of the ground) into an image, with four views or one, on the processor. `render::render_plan` draws a floor plan of `plan`. `render::model_scene` builds a scene from a model. They read no files themselves. It enables `image`. With `index`, also `render::LookupAssets`, `render::entry_scene_options`, `render::PictureCache` and the `sheet` module |
| `p3d-json` | no | the `p3d::json` module: `to_json` writes an MLOD model as JSON and `from_json` reads it; the `p3d::glb` module: `to_glb` writes one LOD of a model as a GLB file (`serde` and `serde_json`) |
| `index` | no | the `index` module: the config index of an install and of mods (with a class lookup), the file index of an install or a mod (with a path lookup and the models of an install), the catalogue of models and classes with their sizes and its search, the stringtables, mod discovery and the Steam lookup, with their JSON cache (`serde`, `serde_json` and `csv`). It has the corrections of building models (`toml`). `index::load::load` gives the catalogue, the files and the config of a game folder and of mod folders in one call. It also gives the `serde` traits to the types of the filter, the shape and the kind of `building`, but not to the meshes and the corrections |

With `default-features = false`, the crate builds without `sign`, `image` and `navmesh`. You can still read and
write PBOs, configs, MLOD P3D models and PAA textures, read ODOL models and `.rvmat` materials, and measure
models (the `measure` module). You can also get the outline, the entrances and the kind of building models (the
`building` module). The `index` feature is off by default. It adds the config index, the file index, the
stringtables, mod discovery and the Steam lookup, with their JSON cache. The `render` and `p3d-json` features are off
by default too.

For MLOD models, the `p3d` module also reads the data of the tags: selections, masses, UV sets, memory points and
proxies. `p3d::P3D::check` finds faults in the structure, the names, the collision geometry, the normals, the vertices
of a visual LOD and the Memory LOD of such a model, and tells which LODs it does not have. With the profile of a kind
of model, it also tests the names of that kind and the slots of its wheels. `p3d::check::wheel_slots_from_config` reads
those slots from a vehicle config. The command `dayzmake model check` uses it.
`p3d::diff::diff` lists what is different between two such models. With the tolerance 0, the list is empty only if
both models give the same bytes.
Methods of `p3d::LOD` edit selections, properties, masses, memory points, faces, proxies and boxes. `p3d::P3D::transform`
turns, mirrors and scales a model, and `p3d::P3D::convert_from_blender` converts the axes of Blender to the axes of
DayZ. `p3d::P3D::apply_movement` does what a `p3d::Movement` says: it moves, turns and scales all LODs of a model,
some of them, or the points of a selection. `p3d::P3D::copy_lod` copies a collision LOD to another collision LOD:
Geometry, View Geometry or Fire Geometry. The copy has the tags of the source, without its mass and its property
`class`. A material can go on the faces of the copy that have none. An edit that fails changes nothing, and a tag
that an edit does not change keeps its bytes. The command `dayzmake model edit` uses these methods.

With the `p3d-json` feature, `p3d::json::to_json` writes an MLOD model as JSON, for scripts in any language.
`p3d::json::from_json` reads it again. For each model that `P3D::write` accepts and that is in the limits, the model
that comes back gives the same bytes. The limits are 256 MiB of MLOD data and 512 MiB of text
(`p3d::json::MAX_JSON_BYTES`). Both functions refuse a larger model or text, so `from_json` reads each text that
`to_json` gives. `from_json` stops as soon as the model is too large. The [API
documentation](https://docs.rs/dayzmake-core) of the module gives the format. The commands `dayzmake model export` and
`dayzmake model import` use these functions.

`p3d::json::to_json_with` writes the LODs and the proxies that a `p3d::json::ExportOptions` names, so a script can
read one LOD of a large model, or a model without its proxies. Such an export is partial: its text has
`"partial": true` and the `index` of each LOD, and `from_json` refuses it. `p3d::LOD::without_proxies` gives the copy
of a LOD without its well-formed proxies.

`p3d::glb::to_glb` writes one LOD of a model as a GLB file, which Blender and other 3D programs open. A
`p3d::glb::GlbOptions` names the LOD and says whether the proxies are in the file. The file has one mesh with the
triangles of the LOD, its normals and its textures as materials, and no selection, no other LOD and no LOD
number. The axes change: x is mirrored, so the faces point out as glTF needs, and y and z of each normal turn
round. A LOD can have at most 10 000 different pairs of texture and material, and the whole file at most 4 GiB.

## Pictures of models

The `render` feature draws a `render::Scene` into an image. Without a view, the picture is a sheet of four: front,
side, top and an angled view. The first three have one scale and a grid in metres. Front and side show the height of
the ground. The same scene gives the same bytes on every machine. The [API documentation](https://docs.rs/dayzmake-core)
of the module gives the directions of the views and the limits.

`RenderOptions::without_decorations` gives a picture of the model alone, without the grid, the labels and the ground
line. `RenderOptions::with_background` sets the colour behind the model; it can be transparent.
`RenderOptions::with_turn` turns the camera around the vertical axis, for example by 180 degrees to show the back.
`RenderOptions::with_theme(Theme::Dark)` gives a black page with white labels, for models with white parts.

`render::model_scene` makes the scene from the bytes of an ODOL or MLOD model. It takes the textures, the materials
and the proxy models from your `render::Assets`. It shows the triangles that `measure::measure` counts, and the
fixed proxies.

With the `index` feature, `render::LookupAssets` reads these files from the game and the mods.
`render::entry_scene_options` gives the options of an entry of the catalogue, so that the picture shows what the
catalogue measures. `render::PictureCache` keeps the pictures in a folder that you name, with the warnings of each one.
`render::Scene::empty_slots` says how many attachments the picture leaves out; seats are empty too and do not count.
A class that the game turns is drawn turned (`SceneOptions::reversed`). Macro maps of `Multi` materials are not
applied, so some vehicle parts look white.

## Buildings

The `building` module needs no feature. It tells which models are buildings and what they are like.

- `building::BuildingFilter` selects models by their path. `accepts` is for the models of the game. Its roots are
  `dz\structures` by default, which also has `dz\structures_sakhal` and the other maps. `accepts_name` is for the
  models of mods. It looks only at the file name. A word of the name such as `wall`, `ruins` or `data` also leaves
  a model out. A name with the word `station` can have the word `rail`.
- `building::Meshes` reads the collision mesh and the floors of an MLOD or binarized model.
- `building::building_shape` gets the outline near the ground, the height, the foundation, the floor, the entrances
  and the inner doors. It gives no shape for a model under 9 m2 or 1.8 m high.
- `building::kind` gives the category, the style and the number of storeys by rules. `building::KindOptions` has what
  you know besides the path and the shape, for example a number of storeys.
- The `map` of `KindOptions` is the property `map` of the model. For a binarized model,
  `odol::Odol::geometry_properties` gives it. For an MLOD model, it is in a `#Property#` tag of the Geometry LOD, which
  `p3d::Tagg::property` reads.
- A model does not contain the loot usages. Without them, the style comes from the path only.

With the `index` feature, these types have the `serde` traits, but not the meshes (`Meshes`, `Mesh` and `Selection`).
The types of the corrections have no `serde` traits.

The rules are not always right. With the `index` feature, `building::Corrections` has what a person corrects for a
model: the category, the style, the storeys, the entrances, or that the model is left out.

- `Corrections::shipped` gives the corrections of this crate for models of the game. `Corrections::parse` reads a file
  of the same format.
- `building::fingerprint` is a hash of what the finder reads of a model. A correction names the fingerprints of the
  versions that it was made for. The order of the triangles and the textures do not change a fingerprint.
- For a changed model, only the category, the style and the exclusion of a correction count.
- `building::apply_correction` is this rule. It takes the path, the computed shape and
  `building::CorrectionOptions`: the `KindOptions`, for example with loot usages, and the correction with the
  fingerprint. It gives a `building::Building` with the computed and the corrected values.

The [API documentation](https://docs.rs/dayzmake-core) of the module has an example.

The `plan` module draws the floor plan of a model as SVG, also without a feature. `plan::Plan` shows the floors, the
edges and the cut walls of the collision mesh, the rectangle, the zero and your marks of doors and openings.
`plan::marks_of` gives the marks of a building shape.

One cut shows one storey. `plan::PlanOptions::storey_cuts` gives the heights of the cuts of a model, the lowest
storey first: 1.2 m over the floor of each storey. Two floors are of one storey when the higher one is less than
1.8 m over the lower one. The floors of a plan lie up to 2 m over the floor of the storey of its cut.

The usual way is `plan::Plan::of_building`. It takes the meshes and the options, and it gives the plan with the marks
and the rectangle, and the building shape. A model that is no building gives a plan without them.

With the `render` feature, `render::render_plan` draws the same plan into an image, with north up. It uses the width,
the height, the theme and the background of `render::RenderOptions`. The decorations are a bar of 10 m. A view or a
turn is an error.

## Sheets of models

The `sheet` module needs the features `index` and `render`. It gives the data of a catalogue of models.

- `sheet::select` gives the model paths of a selection: the buildings, all models, or named models. A name is a
  class, a model path or a regular expression on the model path. `SelectOptions` has the number of threads.
- `sheet::sheet` reads each model and gives one `ModelRecord` to a callback, in the order of the paths. The record
  has the classes that use the model, the measurements, the placement heights, the proxies, the building shape and
  kind, and the floor plan of each storey (`ModelRecord::storeys`, with `ModelRecord::plan` for the lowest one). The
  building shape and kind have the shipped corrections
  (`SheetOptions::corrections`), and `Building::computed` has the values without them.
  `ModelRecord::is_building` says whether the model is one of the buildings.
  `SheetOptions` has the number of threads, the options of the plan and the filter of the buildings.

A model that cannot be read has a record that says why, and the warning `sheet-model`.
A model file that changed after `index::load` also has such a record, without a plan, a building or pictures.

With `SheetOptions::pictures`, each record also has six pictures of its model: front, right, back, left and two
angled views, as lossless WebP files of 400 pixels in a folder of the caller (`PictureOptions`). The pictures show
all parts in the axes of the model file, with the textures of the first placeable class.

- A later run draws only the models whose inputs changed. A list for each model has the files that the drawing
  asked for, with their PBOs. The names that it did not find are in the list too.
- With `PictureOptions::draw` off, a run draws nothing and gives only the stored pictures.
- One folder is for one selection, one set of mods and one set of options.
- The drawing work has two limits: `PictureOptions::max_work` for one model, and `PictureOptions::max_mod_work` for
  all models of one mod together. Each model of the mod gets an equal part: the limit divided by the number of model
  files of the mod, which comes from the catalogue and not from the selection. A model of the game that draws a
  `.p3d` file of a mod has a quarter of `max_work` instead, which is enough for the models of the game. A model above a limit has no pictures, and its problem names the limit.
- A proxy model that many models use is read once for a whole run: the run keeps at most 64 MiB of proxy models,
  with at most 16 MiB for one file.
- The texts of the classes are shared: classes that inherit one name or one description hold one `Arc` of it.
- Call `sheet::remove_unused_pictures` only after a complete run. It removes the lists of other models and the
  pictures that no list names. Give it the SHA-1 of each picture that you still use (`UnusedOptions`). A picture
  that is younger than 10 minutes stays.

## The index

The `index` feature gives a program the indexes of an install and of the mods a user selected. The file index
(`index::files`) reads only the header block of each PBO, so a listing of a large install is cheap.

- `files` lists every entry of every PBO of every `addons` folder below a root. For a game folder, the option
  `without_mod_folders()` leaves out the mods inside it.
  `FileIndexOptions::with_extensions` keeps only the entries of some extensions.
- `read_entry` reads one entry. `read_entries` reads many entries and opens each PBO once.
- `FileIndex::build` makes the index of one source. `index::cache::cached` stores it and builds it again when a PBO
  changes. It also stores the warnings of the build and gives them again with the stored index.
- `FileLookup` gives the file that the game opens for a path, over the game and the mods in their load order.

The first PBO of a prefix owns that prefix, and the engine does not mount another PBO with the same prefix: the files
of that other PBO are gone, not merged. A path then goes to the first mounted PBO that holds it, so a later source
wins, also when its prefix is nested in the prefix of another PBO. This rule was observed on the DayZ server build
26871320 on 2026-12-05.

The catalogue (`index::catalogue`) lists the models and config classes with their sizes. `ShapeIndex::build` reads
all models of one source. `Catalogue::new` joins the indexes of the selected sources with the merged config.
`index::find::find` searches the entries of the catalogue by the size of the whole object.

## Usage

The [API documentation](https://docs.rs/dayzmake-core) shows the entry points and examples.

## Licence

GPL-2.0-or-later, from armake2 (KoffeinFlummi). Projects under AGPL or GPLv3 can link it. The licence of other
projects must be compatible with GPL-2.0-or-later.

All normal dependencies are compatible with GPL-3.0 and AGPL-3.0. The GPL-2.0-only crate `lzo1x` is a
dev-dependency for tests only. `make no-gpl2-only` checks this.

### Third-party code

The `navmesh` module contains Rust ports of [Recast and Detour](https://github.com/recastnavigation/recastnavigation)
by Mikko Mononen (zlib licence), altered for DayZ. The ported source files keep the original copyright line and the
zlib notice. They also say that they were ported to Rust, that they were altered and that they are not the original
software. The zlib licence is compatible with GPL-2.0-or-later.

The frame rule of MLOD proxies (`p3d::Proxy`), the rules of the model check (`p3d::check`) and the ideas for the
edits of MLOD models (double-sided faces, memory points and the conversion from Blender) come from
[py3d-dayz](https://github.com/willy92wins/py3d-dayz) (MIT licence, Copyright (c) 2017 Felix Wiegand). The file
`src/p3d/LICENSE-py3d` holds the licence text.

## Changes

### Unreleased

### 0.8.1

- The floor plans of a model are one plan for each storey: `plan::PlanOptions::storey_cuts` gives their cuts, the
  lowest storey first, and `sheet::ModelRecord::storeys` holds their plans (`ModelRecord::plan` is the lowest one).
  The floors of a plan lie up to 2 m over the floor of the storey of its cut (#243).
- `p3d::check` (#246): the new code `model-vertex-budget` finds a visual LOD with more than
  `p3d::check::CheckOptions::vertex_budget` distinct vertices (65535 by default). A vertex is a point with its normal
  and its UV.
- `p3d::check` (#246): the new function `p3d::check::wheel_slots_from_config` reads the selections of the slots of the
  wheels from a vehicle config. `p3d::check::CheckOptions::wheel_slots` adds the code `model-vehicle-wheel-slot`, which
  finds a slot whose selection has no face in a Fire Geometry LOD.
- `p3d::check` (#246): `model-thin-face` is an error, and a needle triangle below 1e-6 square metres is one too.
- `p3d::P3D::copy_lod` copies a collision LOD (Geometry, View Geometry or Fire Geometry) to another collision LOD.
  The copy has the points, the faces, the face normals and the tags of the source, except its `#Mass#` tags and its
  property `class`. A LOD of the target kind without a face takes the copy in place; else the copy goes to the end.
  An optional material goes on the faces that have none, except the triangle of a proxy. The copy adds no finding of
  `p3d::P3D::check` of its own: a face that it leaves without a material is a finding of that model (#240).
- `measure::MAX_MODEL_BYTES` is public: it is the largest size of one model file (256 MiB, stored or decompressed),
  and the readers of dayzmake accept no larger model (#233).
- `index::mods::installed_mod_folders` lists the folders of the installed mods, and `index::mods::ModFolder` is one
  of them. It opens no PBO, so `model serve` can ask it at each check of the files. `index::mods::installed_mods`
  uses it. `index::mods::match_mod_folder` finds a folder by name, as `index::mods::match_installed` finds a mod
  (#229).

### 0.8.0

**Breaking change:** `measure::ModelShape::memory_points` is now `Vec<(String, Vec<[f32; 3]>)>`. It was
`Vec<(String, [f32; 3])>`, which had only the first point of each selection (#204). A selection now has all its points,
in file order. If your code needs one point, use the first one of the list. Past 65,536 points together, each
selection keeps only its first point. `index::catalogue` keeps the new type.

- `sheet`: a list of pictures that cannot name its files records a hash of the PBOs with the name of their source and
  their path below it, and not their folder. So a game or a mod that moves keeps the list (#228).
- The module `building` has the same result on every machine. It calls `libm` for the lengths and angles of the
  shape, and not the functions of `f64` whose last bit Rust does not specify (#217).
- `building`: the height and the depth of a shape come from the corners of the triangles that count. A point that no
  face uses does not count, and a triangle of a `proxy:` selection counts nowhere: not in a component, not in the
  height, the depth or the grid, and not as a floor. `plan` draws no wall and no floor of a `proxy:` triangle (#201).
- `building::Mesh::has_components` follows the same rule: a selection without a triangle list has the triangles
  whose corners are all in its points, and the triangles of a `proxy:` selection are no part (#201).
- `p3d::glb::to_glb` (#215) writes one LOD of an MLOD model as a GLB file (binary glTF 2.0), which a 3D editor or a
  viewer opens. `p3d::glb::GlbOptions` names the LOD, and it leaves the proxies out. The file holds the triangles of
  the LOD with their normals and their textures as materials; it has no selection, no other LOD and no LOD number.
  The axes of an MLOD model change to the axes of glTF: x is mirrored, so the faces point out, and the y and z of
  the normals turn round.
- `p3d::LOD::without_proxies` (#216) gives a copy of a LOD without its well-formed proxies: their faces, their
  selections, and the points that nothing else uses. A point stays if another face, a sharp edge or another selection
  uses it, and the normals stay. `p3d::json::to_json_with` and the new
  `p3d::json::ExportOptions` write some LODs, or a model without its proxies, which is a partial export that
  `p3d::json::from_json` refuses.
- `measure::ModelShape::memory_points` is a breaking change: each selection now has all its points, in the order of
  the file, where it had the first one. When the selections of a model have
  more than 65,536 points together, each selection keeps only its first point.
- The shape index of a mod or of the game is built again once, because `index::catalogue::SHAPES_FORMAT` is 7.
- New: `p3d::LOD::set_memory_points` sets all points of a selection, such as the two points of an axis, and returns
  their indices. `p3d::LOD::set_memory_point` calls it with one position.
- `p3d::LOD::set_memory_point` is a breaking change: it refuses a selection with more than one point, where it
  dropped the other points before.
- `p3d::ProxyPlacement::facing` (#211) gives the placement of a proxy from two directions of the attached model:
  the forward direction becomes its z axis, and its y axis is as near to the up direction as possible. It refuses a
  direction that is not finite or has no length, and two directions with an angle below 0.1 degree or above 179.9
  degrees. `p3d::Proxy::placement` gives the position, the raw frame and the size of a proxy, for
  `p3d::LOD::align_proxy`.
- `p3d::P3D::apply_movement` (#212) moves, turns and scales the LODs of a `p3d::Movement`: all LODs, some of them,
  or the points of a selection. `Movement` holds the matrix, the offset, the indices of the LODs and the name of the
  selection, and whether a point goes the share of its weight of the way. A normal turns by the rotation of the
  matrix without its scale and keeps the length that it had; a movement that only scales or moves does not change a
  normal at all. The method returns the number of the points that moved.
- `p3d::LOD::add_box` (#214) adds a box between two opposite corners as a component of a collision LOD, and gives
  its name. Its eight points and six quads point into the solid, and a new selection `Component` and a number holds
  them. The method refuses a box that the game cannot use: a side of 1 mm or less, a side below 1/1000 of the
  longest side, and a box that the rounding of the file makes flat. `p3d::LOD::face_box` gives the box of the faces
  of a LOD, without the triangles of the proxies.
- `p3d::check` (#210): the new enum `p3d::check::Profile` tells which kind of model the check tests, and
  `p3d::check::CheckOptions::profile` adds the rules of that kind. The profile `Profile::Vehicle` adds the codes
  `model-vehicle-class`, `model-vehicle-get-in` and `model-vehicle-seat`, which are notes about the names of a
  vehicle, and it makes an axle `wheel_<n>_<n>_axis` with fewer than two points a warning.
  Without a profile the findings do not change.
- `p3d::check` (#209): the new code `model-no-surface-material` finds faces of a collision LOD without a material.
  In a Fire Geometry LOD this is a warning. In a Geometry LOD or a View Geometry LOD it is a note, and only when no
  Fire Geometry LOD of the model has a face.
- `p3d::check` (#208): the new code `model-no-lod` tells which LODs a model does not have. A missing visual
  LOD, Geometry LOD or Memory LOD is a note for the model, and it comes before the findings of the LODs.
  `p3d::check::CheckOptions::required_lods` names the LODs that a model must have, and a missing one of them is an error.
- `p3d`: find LODs by name (#208). `p3d::LodKind::from_name` gives the kind of a name: "visual",
  "Geometry" or "view-geometry", without regard to case. `p3d::LodKind::resolution` gives the number
  of a named LOD. `p3d::P3D::find_lods` gives the LODs of a model with an index, a name or a kind,
  in file order.
- `p3d::check` (#207): the new code `model-axis-no-direction` finds an axis of the Memory LOD without a direction.
  Fewer than two points is a note, and all points of the axis at one place are a warning. The axis `flag_mast_axis`
  keeps its own rules.
- `p3d::check` (#206): a collision LOD tests each closed part of a component alone for the direction of its faces,
  and each closed part that no component holds. Before, the volume of the whole mesh hid a turned part that touches a
  healthy one. The finding `model-part-inside-out` names the component of the first turned part.
- New: `sheet::PictureOptions::max_work`, the limit of work for all pictures of one model. A model above it has no
  pictures. The models of one mod have a second limit together, `sheet::PictureOptions::max_mod_work`.
- New: `sheet::PictureOptions::max_mod_work`, the limit of work for all models of one mod together. Each model of
  the mod gets an equal part: the limit divided by the number of model files that the source of the model wins in the
  catalogue. The part does not depend on the number of threads, on the selection or on the stored pictures, so the
  same inputs give the same pictures. A mod that gets one model more draws a model that it had only when the smaller
  part changes whether that model has pictures. The
  work of a model for this limit is the work of its shots and the bytes of its `.p3d` files, and the bytes alone stop
  the reading of more proxy models. A model above its part has no pictures, and its problem says so. The stored
  lists are made again, because `LIST_FORMAT` is 2.
- A model of the game that draws a `.p3d` file of a mod has a quarter of `sheet::PictureOptions::max_work` instead of
  a part of the limit of the mod. The quarter is enough for the models of the game. The problem names this limit,
  and not the mod.
- `sheet::ClassUse::display_name` and `sheet::ClassUse::description` are `Arc<str>`, a breaking change: a run keeps
  one copy of each text, so classes that inherit one text share it. `ClassUse::with_texts` takes
  `impl Into<Arc<str>>`.
- `sheet` reads the bytes of a proxy model once for all models of one run, also with several threads. A run keeps at
  most 64 MiB, with at most 16 MiB for one file, and the file that was used longest ago leaves first. A hit gives the
  same bytes as a reading, so it changes no picture and no list.
- `error::printable` also escapes the bidirectional control characters, the line and paragraph separators and the
  characters without a width, so that a name from a mod cannot turn or hide text on a terminal. New:
  `error::is_deceptive`, the list of these characters.
- `render::LookupAssets`: in 0.7.3, the files of a PBO whose header did not fit any more in the 256 MiB of the kept
  headers were errors. Now the headers that were used longest ago are dropped to make room.
- New module `index::load` (#200):
  - `load` gives the catalogue of a game folder and of mod folders, with the files, the config, the folder of each
    source and the stamps of the PBOs (`Inputs`, with `current` for the stamps of now). `LoadOptions` has the
    cache, the branch and the language.
  - `load_config` gives only the merged config.
- New: `index::mods::unique_names` and `index::mods::ModSource::cache_key`.
- New: `index::cache::CacheOptions::without_dir`, for a program that finds no cache directory.
- New module `building` (no feature; with `index`, the types of the filter, the shape and the kind have the `serde`
  traits, but not the meshes and the corrections), for #200:
  - `Meshes` and `building_shape`: the outline, height, foundation, floor, entrances and inner doors of an MLOD or
    binarized building model.
  - `BuildingFilter`: which models are buildings, by their path.
  - `kind`: the category, style and number of storeys of a building, by rules.
- New module `plan` (no feature, #200): `Plan` is the floor plan of a model, with `to_svg`. `marks_of` gives the
  marks of the doors and openings of a building shape. `Plan::of_building` makes the plan of a model with the marks
  and the rectangle of its building shape.
- New: `building::Mesh::has_components`, whether a collision mesh has the parts that `building_shape` reads.
- New in `render`: `render_plan` draws a `plan::Plan` into an image, with the layers, forms and colours of the SVG (#200).
- New module `sheet` (features `index` and `render`, #200): `select` gives the models of a catalogue (the
  buildings, all models or named models), and `sheet` gives one record for each model, with its measurements,
  classes, building shape and floor plan.
- `sheet::SheetOptions::pictures` and `sheet::ModelRecord::pictures` (#200): lossless WebP pictures of each model
  (`PictureOptions`, `Shot`, `Picture`), which are drawn again only when an input differs, and
  `sheet::remove_unused_pictures` (`UnusedOptions`).
- `sheet::ModelRecord::picture_state` (`PictureState`) says why a record has no pictures, and
  `sheet::ModelRecord::no_collision_mesh` that a model has no plan because it has no Geometry LOD.
- New warning `sheet-model`: a part of the record of a model is missing.
- New in `building` (feature `index`, #200): `Corrections`, the corrections of building models, with the 102
  entries of `data/building-corrections.toml`, and `fingerprint`, which ties an entry to a version of its model.
  `apply_correction` gives a `Building` with the computed values, the corrected values and the state of the
  correction. `sheet` calls it (`SheetOptions::corrections`).
- New: `sheet::PictureOptions::max_mod_work` (builder `with_max_mod_work`), the limit of work for the models of one
  mod together (#225). A run reads each proxy model once for all its models.
- A moved game or mod keeps its stored pictures and lists: the digest of `index::load::Inputs` has the paths below the
  folder of each source, and not the folders of the machine (#228).
- The building finder gives the same bits on every platform. It uses `libm`, which is now a dependency in all
  builds (#217).
- Bug fix: points that no face uses and the triangle of a proxy no longer make a building taller or deeper. A part of
  a collision mesh that lists its points and no face counts (#201).
- New: `p3d::LOD::set_memory_points` sets all points of a selection (#203). **Change of behaviour:**
  `p3d::LOD::set_memory_point` is now an error for a selection with more than one point.
- New: `p3d::Movement` and `p3d::P3D::apply_movement` scale, turn and move a model, LODs or a selection (#212).
  `p3d::LodKind::from_name`, `p3d::LodKind::resolution` and `p3d::P3D::find_lods` find LODs by index, name or kind.
- New: `p3d::ProxyPlacement::facing` and `p3d::Proxy::placement`, to move and turn a proxy (#211).
- New: `p3d::LOD::add_box` adds a box as a collision component, and `p3d::LOD::face_box` gives the box of the faces
  (#214).
- New module `p3d::glb` (feature `p3d-json`): `to_glb` writes one LOD of an MLOD model as binary glTF 2.0, with
  `GlbOptions` (#215).
- New: `p3d::json::to_json_with` and `ExportOptions` write some LODs, or the model without proxies (#216).
  `p3d::json::from_json` refuses such a partial text. New: `p3d::LOD::without_proxies`.
- New: `p3d::check::CheckOptions::profile` (`Profile::Vehicle`) and `CheckOptions::required_lods` (#208, #210).
- `p3d::P3D::check` has new findings: missing LODs, axes without a direction, faces of a collision LOD without a
  material and the parts of a vehicle. It tests each closed part of a component for faces that are inside out
  (#206, #207, #208, #209, #210).

### 0.7.3

- New feature `no-replace` (the feature `navmesh` enables it; it adds the dependency `tempfile`): the module `persist`
  with `rename_new`, a rename that does not replace what is at the target.
- New: `navmesh::detour::NavMeshSet::write_new`, which writes a mesh only to a free path (#194).
- New: `navmesh::generate::GenerateOptions::keep_existing`. With it, the first checkpoint does not replace a file, and
  the recording must not exist. `GenerateReport::checkpoint_file` is the identity of the last checkpoint of the
  run. The option is off by default.
- Bug fix: without `force`, `extract::extract` does not replace a target folder that another process made during
  the run, and `pbo::unpack` does not replace such a file. Each gives an error (#196).
- Bug fix: `index::mods::resolve_mod` gives an error when the mod folder, its `addons` folder or a PBO entry there
  cannot be read (#193). `installed_mods` gives the warning `api-bad-mod` for such a mod.
- Bug fix: `index::mods::installed_mods` gives the warning `api-bad-mod` for a workshop or game folder that it cannot
  list, and for an entry that it cannot read (#195). `resolve_mod` gives an error with the reason for a workshop mod
  that it cannot reach. For a mod that is not installed, the error now has the kind `NotFound`.
- Bug fix: `index::config::vanilla_config_pbos_with_warnings` gives `api-config-limit` also for a `dta` or `addons`
  folder that is a link, or whose entries it cannot read (#195).
- Bug fix: the folder walk of the indexes skips an addons folder whose entries it cannot read, with a warning.
  `index::config::vanilla_config_pbos_with_warnings` listed the PBOs of such a folder of a map (#197). The warnings
  about folders name the folder, and one unreadable addons folder gives one warning.
- Bug fix: an index whose build gives `api-bad-mod` can be stored in the cache.
- Bug fix: `index::cache::cached` gives the warnings of the build again when it uses a cache file (#192). If your
  program stores these warnings itself, remove that code, or you get each warning two times. A cache file is now
  `{"warnings": [...], "index": {...}}`, and an old file is built again one time. The codes of `p3d::check` are
  known warning names, so an index whose build checks models is stored.
- New: `index::catalogue::ShapeOptions::folder_warnings` and `without_folder_warnings` leave out the warnings about
  folders that cannot be read. Use it if your program stores the index and gets these warnings from
  `index::files::files`.
- `measure::ModelShape::of_mlod` takes no properties from a LOD that has an inactive tag, because `binarize.exe` loses
  them.
- New: `CacheOptions::warning_names` and `CacheOptions::with_warning_names` for the warning names of your program.
  An index whose build gave an unknown name is not stored.
- New: `measure::ModelShape::binarized_center`, the bounding centre of an MLOD model as `binarize.exe` computes it
  (#191). `measure::placement_height` now answers for MLOD models. `index::catalogue::SHAPES_FORMAT` is 6.

### 0.7.2

- New feature `p3d-json` (off by default; it adds the dependencies `serde` and `serde_json`): `p3d::json::to_json`
  and `p3d::json::from_json` convert an MLOD model to JSON and back. `write` gives the same bytes before and after.
  `p3d::json::MAX_JSON_BYTES` (512 MiB) is the limit of the text.
- New: `p3d::LOD` edits MLOD models (`set_selection`, `remove_selection`, `set_property`, `remove_property`,
  `set_total_mass`, `remove_mass`, `set_memory_point`, `triangulate`, `make_double_sided`). An edit that fails changes
  nothing. `p3d::P3D`, `p3d::LOD`, `p3d::Face`, `p3d::Vertex` and `p3d::Point` are `Clone` and `PartialEq`.
- New: `p3d::LOD::add_proxy`, `align_proxy` and `remove_proxy` place proxies, with `p3d::ProxyPlacement`.
- New: `p3d::P3D::transform` turns, mirrors and scales an MLOD model, and `p3d::P3D::convert_from_blender` converts
  a model with the axes of Blender.
- Bug fix: `p3d::P3D::write` refuses a tag with the name `#EndOfFile#`, also an inactive one (#182). The reader stops
  at this name, so the tags after it were lost.
- Bug fix: `odol::OdolProxy::transform` is not transposed (#180). Its first three columns are the local axes of the
  proxy, as its documentation says. The size with the parts and the pictures of turned proxies change. If your code
  transposed this transform to correct it, remove that step.
- New: `render::model_scene` and the size with the parts (`index::catalogue`) use the proxies of MLOD models (#183).
- Bug fix: `paa::Paa::from_dynamic_image` writes the tags `CGVA`, `CXAM` and `GALF` (average colour, maximum colour,
  kind of alpha) as `ImageToPAA.exe` does (#184).
- New: `binarize::Binarizer::with_game_files` gives `binarize.exe` under Proton the materials and textures of the game
  that a model names (#185). `binarize::GameFiles` is the source of these files, and `index::files::LookupFiles` reads
  them from the PBO files of a `FileLookup`. Without a source, a material that is not in the addon gives the warning
  `binarize-missing-file`.
- Bug fix: `binarize::Binarizer` works with an addon that has an empty prefix.
- `index::catalogue::SHAPES_FORMAT` is 5, and the names of the pictures in `render::PictureCache` change.
- New: `p3d::TagData` decodes and encodes the data of the tags of MLOD models, with `p3d::LodCounts`,
  `p3d::Weights` and `p3d::LOD::decode`.
- New: `p3d::LodKind` and `p3d::LOD::kind` tell what a LOD is for.
- New: `p3d::LOD` reads selections, masses, sharp edges and UV sets (`selection`, `selected`, `masses`,
  `total_mass`, `sharp_edges`, `uv_sets`). `p3d::P3D::lod` finds a LOD by its kind, and
  `p3d::P3D::memory_points` gives the memory points of an MLOD model.
- New: `p3d::LOD::proxies` and `p3d::LOD::proxy` read the proxies of MLOD models as `p3d::Proxy`, with their frames.
- New: `p3d::P3D::check` (module `p3d::check`) finds faults in the structure and the names of MLOD models.
- New: `p3d::P3D::check` also checks the collision geometry: components, open edges, faces without area and parts
  that are inside out.
- New: `p3d::P3D::check` also checks the normals of the visual LODs, the direction of the edges and the points and
  axes of the Memory LOD.
- New: `p3d::P3D::check` finds collision components that are not convex (#181) or have more than one part, and very
  thin triangles.
- New: `pbo::PackOptions::check_models` gives the errors and warnings of `p3d::P3D::check` for the MLOD models of an
  addon to the warning sink. The PBO does not change.
- New: `p3d::diff` compares two MLOD models. `p3d::diff::diff` gives a `p3d::diff::Difference` for each thing that
  is different.
- New in `render`: `RenderOptions::turn` with the builder `with_turn`, and the type `Turn` (#174). It turns the camera
  around the vertical axis, clockwise seen from above. `RenderOptions::check` checks the options without a scene.
  Without a turn, the pictures do not change. The names of the pictures in `render::PictureCache` change.
- New in `render`: `RenderOptions::theme` with the builder `with_theme`, and the type `Theme` (#177). `Theme::Dark` has a
  black page and light colours for the grid, the ground line and the labels. The default `Theme::Light` does not change.

### 0.7.1

- New: `render::RenderOptions` has the fields `decorations` and `background`, with the builders
  `without_decorations` and `with_background` (#170). The default pictures do not change. The names of the pictures in
  `render::PictureCache` change.
- Bug fix: `extract::extract` of a game folder (a folder with a `dta` folder) also reads the `addons` folders of the
  maps, after `dta` and `addons` (#158). It raises `extract-folder-unreadable` for a folder that it cannot read.
- Bug fix: the option `skip_mod_folders` of `index::files::FileIndexOptions` and `index::catalogue::ShapeOptions` also
  leaves out the `addons` folders deeper than `<folder>/addons`, such as the workshop items in `steamapps/workshop` of
  a server (#166). `index::config::vanilla_config_pbos` follows the same rule.
- Bug fix: a store of `render::PictureCache` is faster (#169). It does not wait for the disk, and it does not read
  the whole folder each time. Past `max_bytes`, it removes pictures down to 9/10 of the limit. Many threads and
  programs can use one folder: the new file `.size` in it has the size that they share.

### 0.7.0

The API only adds items: no existing item changes its signature.

**Change of behaviour** of a released item: `rvmat::RvmatStage::uv_source` was the `uvSource` of the stage itself.
It now also gives the `uvSource` of the `TexGen` class that the `texGen` of the stage names, so a stage that gave
an empty string before can give a value.

- New in `odol`: `OdolMesh::second_uvs` (UV set 1), `OdolMaterial::pixel_shader` and `OdolMaterial::stages` with
  `OdolStage` (texture, UV source and transform of each stage).
- New in `rvmat`: `Rvmat::pixel_shader`, `RvmatStage::transform` and `UvTransform`. The transform
  also comes from the `TexGen` class that the stage names.
- New module `render` (feature `render`, off by default, enables `image`). `render::render` draws a scene of
  triangles and surfaces into an image: front, side, top and angled views, with a grid in metres and a ground line.
  It draws on the processor and gives the same bytes on every machine.
- New in `render`: `Surface::Layered` (`Layered`, `TextureMap`, `LayerImage`, `UvSet`) draws the colour layers of
  a `Multi` material, and `Triangle::with_second_uvs` gives UV set 1. `model_scene` makes these surfaces and never
  uses a normal map as a colour.
- New in `render` (with `index`): `LookupAssets`, `entry_scene_options` and `PictureCache` with `PictureKey`
  and `Drawing`.
- New: `measure::read_model_file`, and `index::cache::InputStamp` is `Eq`.
- New in `render`: `model_scene` builds a scene from an ODOL or MLOD model, with `Assets` for the files and
  `SceneOptions` for the class. It raises `render-missing-texture`, `render-missing-proxy`,
  `render-texture-budget` and `render-file-limit`.
- Bug fix: `index::config::vanilla_config_pbos` also lists the `addons` folders of the maps, such as
  `sakhal/addons`, after `dta` and `addons` (#157). The new `vanilla_config_pbos_with_warnings` passes on the
  warnings of the folder walk.
- `index::files::FileIndexOptions` and `index::catalogue::ShapeOptions` have the new option `skip_mod_folders`
  (`without_mod_folders()`): for a game folder, it leaves out the folders whose names start with `@` or `!`.
  `index::files::pbo_files_with` gives the PBOs of such an index. Without the option, `files`, `pbo_files` and
  `models` list these folders, as before.
- New `index::config_query`: `lookup` gives one class of the merged config with its inheritance chain, properties,
  subclasses and PBOs. `ClassView` gives the own and inherited properties and nested classes of many classes. The
  lookup was in the `dayzmake` CLI before. A base class name with a `/` is now an unknown base.
- The function `index::config::nonfinite_text` is now public.
- New `index::catalogue`: `ShapeIndex` holds the shapes of all models of one source for the cache. `Catalogue`
  joins these indexes with the merged config and the stringtables. It gives one entry for each class with a model
  and for each model that no placeable class uses, with the measurement of the start state. `start_values` gives
  the values of the animations in a new object of a class, with the rule of the engine.
  `CatalogueEntry::all_parts_hidden` marks a class whose start state hides all parts; its size is that of all
  parts. `Catalogue::resolve`
  finds a class or a model by name. `Catalogue::model` gives the entry
  of a model file itself. `CatalogueEntry::whole` has the measurement of the whole object: the mesh with its fixed
  proxies, the ground that follows from it, and what is missing in it. `Catalogue::slots` gives the proxies that
  are empty on a new object: attachment slots and the seats of vehicles (`Catalogue::seats`).
  `CatalogueEntry::reversed` marks a class that the game turns by 180 degrees when it is placed by its name; its
  boxes are in the axes of the game (`measure::reversed_point`). `measure::ShapePart::hull` has the corners of the
  convex hull of a part, so the box of a turned part is that of its vertices. It is empty for a collision part and
  past a limit; the box of a turned part is then an upper bound. `ShapeIndex::build` fails when the system cannot read a
  PBO. An index that the model limit cut is not used from the cache. The catalogue finds the hidden parts once for
  each model and start state, and the texts that all entries copy have a limit (see the module documentation).
- New `index::find`: `find` searches the catalogue by words, a regular expression and size limits, with the best
  matches first. `parse_size` reads a size limit as `WxHxL`.
- `odol::OdolSelection` has the new field `triangles`: the triangles of the faces of the selection. Many
  selections of the game models have faces and no vertices, so use this field together with `vertices`. A face
  index past the faces of the LOD does not count. Selections of all LODs of a file with more than 2²³ triangle
  entries together are a mesh error.
- New module `measure`. `ModelShape::read` reads the shape of an ODOL or MLOD model: the visual and collision
  parts with the hide animations that own them, the bounding centre, proxies, memory points, Roadway heights,
  animations and properties. `measure` gives the boxes and the position of the ground for the values of the
  animations. `controller_key` names the value of an animation: its source, or its name for the source `user`.
  `hidden_hides` tells which hides hide. `measure_whole` gives the boxes of the whole model.
  `ModelShape::follows_slope` and `ModelShape::placement` read the `placement` property. `ModelShape::open` reads a model file, with a
  size limit. `placement_height` gives the height to write for a world file, a class name or a model path,
  as checked in the game.
- `odol::Odol` has the new fields `visual_min`, `visual_max`, `bounding_center`, `auto_center`, `bones` and `hides`,
  with the types `odol::OdolBone` and `odol::OdolHide`. The new method `Odol::hidden_selections` gives the bones that
  the hide animations hide for the values of their sources. A hide animation with reversed or equal limits has
  the phase 0, as in the game. `Odol::hidden_selections_by` takes a value for each animation, not for each source.
- The reader now refuses a model with a bounding box, a visual box or a bounding centre that is not finite. It also
  refuses a hide animation with a bone that is not in the skeleton, and a model in which the bone names of all hide
  animations together are more than 64 MiB.
- `odol::Odol::read` and `read_with` also read ODOL versions 53, 54 and 55. Many mod models have these versions.
  They accept materials of version 15, 16 and 20. `Odol::version` gives the version of the file.
- The new function `Odol::supports` tells if the reader reads a version.

### 0.6.4

The API only adds items: the existing API does not change.

- New `index::files`: the file index of every PBO entry of an install or of a mod, with a filter of extensions, the
  reading of many entries with one header read for each PBO, a path lookup that follows the engine rule for
  duplicate prefixes and paths, and `FileIndex` as the form that the cache stores (#153). `index::models` is the
  same walk with a `p3d` filter and keeps its API.

### 0.6.3

The API does not change.

- `Paa::read` rejects every LZO mipmap that has bytes after the end marker (#146). Before, it stopped at the end
  marker and accepted a mipmap with a second marker or with other bytes that end with `11 00 00`.
- `navmesh::generate::probe`, `Client::connect` and `Client::world_params` retry a connection that the data server
  refuses, resets, closes or breaks: `RetryPolicy::attempts` attempts for each step, with the `delay_unit` waits. Before,
  only tile requests were retried, and the world parameters at the start of `generate` made one attempt while the
  port of `DayZDiag_x64.exe` flaps. A name that does not resolve and a timeout are not retried, a malformed answer is
  never retried, and the last error gives the number of attempts. A tile stays at `attempts` tries: its lazy connect
  is still one try per attempt.
- `pbo::unpack` streams: it reads the header block and then the entries one at a time, in the order of the
  archive, and copies a stored entry straight to its file. The memory that an unpack needs is the size of the
  largest entry, not the size of the archive, so a game archive of 300 MB to 1 GB unpacks in a few megabytes
  (#148). The checks and the warning texts do not change: an unsafe name is skipped with `unsafe-path`, a name
  that is not UTF-8 warns with `non-utf8-filename`, a later entry with the same path is skipped with
  `duplicate-entry`, and the conflict check without `force` still runs before anything is written. An input that
  ends before the data of an entry is an error, as for `PBO::read`; the files that were written before the end
  stay, and so does the part of the truncated entry that was written.

### 0.6.2

This release changes only the documentation. The API and the behaviour do not change.

- The crate description, this README and the crate documentation name all formats: also ODOL models (read only)
  and `.rvmat` materials (read only). The module list names `index`, `fileid` and `error`.
- Each module has an overview with its entry points and its limits on hostile input.
- New examples: `sign` (generate a key, sign, verify), `warning`, `fileid`, `odol` and `index::stringtable`.

### 0.6.1

- PAA LZO compression and decompression use `rust-lzo1x` (MIT). The crate has no GPL-2.0-only dependency; `lzo1x`
  is a dev-dependency for tests only.
- The LZO reader rejects a stream whose output is not the expected size.
- `Paa` keeps a mipmap larger than the size limit uncompressed.
- The LZO reader rejects bytes after the LZO end marker (as before with `lzo1x`).
- LZO mipmaps are about 7 % larger than with `lzo1x` (measured on DayZ textures). The output stays deterministic.
  An independent LZO1X decoder (`lzo1x`) reads it.

### 0.6.0

0.5.0 was not published; 0.6.0 contains its changes (see 0.5.0 below).

- Stringtables (`index::stringtable`), after a check with the stringtables of 463 workshop mods:
  - An empty language name in the header does not move the later columns.
  - A quotation mark inside a cell without quotation marks reads, and so does text after the closing quotation
    mark of a cell. Only a quoted cell that is still open at the end of the file is an error.
  - A row with more cells than the header reads. The extra cells are ignored, and one `api-stringtable-row`
    warning names the first such row of a file.
  - A `stringtable.csv` with tabs between the cells reads.
  - A row with more than 1,024 cells is an error, which the reader finds before it stores the row.
- `odol::Odol::read_with` decodes the meshes of the LODs that `ReadOptions::meshes` asks for (`MeshLods::None`,
  `All` or `Resolutions`). `Odol::read` is the same as `read_with` with the default options, and it reads no mesh.
  `OdolLod::mesh` is an `OdolMesh`: positions, normals, UV set 0, triangles, sections (`OdolSection`), proxies with
  their 3×4 transform (`OdolProxy`) and the vertices of the named selections (`OdolSelection`). A quad becomes two
  triangles. A LOD whose mesh cannot be decoded keeps its listing: its `mesh` is `None` and `mesh_error` gives the
  reason. A proxy transform with a value that is not finite is such an error. Limits: 4,000,000 vertices and
  8,000,000 triangles for each LOD. All 32,367 LODs of the DayZ 1.30 server install decode.
- `Odol::memory_points`, `Odol::geometry`, `Odol::roadway` and `Odol::geometry_properties`, with the constants
  `RESOLUTION_GEOMETRY`, `RESOLUTION_MEMORY` and `RESOLUTION_ROADWAY`. The accessors compare resolutions with a
  relative tolerance, because the files store 1e13 as 9.999999827968e12.
- New module `rvmat`: `Rvmat::read` reads the stages of a text or rapified `.rvmat` (`RvmatStage`: name, texture
  and `uvSource`), and `procedural_colour` reads `#(argb,W,H,M)color(r,g,b,a)`. An `#include` is an error, and a
  material over 1 MiB is an error.
- `Paa::mipmap` gives one mipmap as `MipmapData` (width, height and bytes) with the LZO or LZSS compression undone:
  DXT blocks for DXT formats, packed pixels for the other formats. It does not need the feature `image`.

### 0.5.0

- New feature `index` (off by default; it adds the dependencies `serde`, `serde_json` and `csv`): the module `index`.
  It holds the config index, the mod discovery and the Steam lookup that the `dayzmake api` commands used before, so
  that other programs can use them too. The CLI and MCP output do not change.
  - `index::config`: the config index of an install and of mods (`build_source`, `merge_sources`,
    `vanilla_config_pbos`), with `ConfigSource`, `ConfigLayer`, `ConfigNode`, `Prop` and `PboRef`. A property value is
    a `PropValue` (`String`, `Integer`, `Number`, `Array`), not a `serde_json::Value`. The cache JSON does not change
    (`CONFIG_FORMAT` stays 3). `stringtable_files` lists the `stringtable.csv` entries of a source in load order.
  - `index::mods`: the mod selection and discovery (`parse_mods`, `resolve_mod`, `installed_mods`,
    `match_installed`, `installed_source`).
  - `index::steam`: the Steam lookup (`steam_roots`, `libraries`, `find_app`, `find_game`, `workshop_dir`). The
    library reads no environment variable: `SteamOptions` gives the Steam root, the home folder and other roots.
  - `index::cache`: the JSON cache (`cached`, `stamps`, `InputStamp`). `CacheOptions` gives the cache folder and the
    version of the tool.
  - `index::stringtable`: `Stringtable::read_csv`, `merge`, `lookup` and `resolve`, and `read_source` for all
    stringtables of a source. A file that cannot be read is a warning (`api-bad-stringtable`), and the other files
    are merged. Limits: 16 MiB for each file, 64 KiB for each cell, 64 columns and 1,000,000 rows.
  - `index::models`: `models` lists the `.p3d` entries of the PBOs in the `addons` folders below a root, and
    `read_entry` reads one of them. Only the PBO headers are read. An unsafe entry name is skipped
    (`api-unsafe-model`), and `ModelIndexOptions::max_entries` limits the list (`api-models-capped`).

### 0.4.0

- Breaking: the feature `image` uses `image` 0.25 (was 0.24). The re-export `dayzmake_core::image` changes with it. Only the image formats of the 0.24 default set are enabled (no AVIF).
- New feature `navmesh-testing` (off by default; it enables `navmesh`): the module `navmesh::testing` with `FakeServer`, `Fault`, `Faults` and `synthetic_world`. Use it to test programs that call `navmesh::generate::generate` with `Source::Servers`. The frame format stays internal: use the fake server, do not copy its wire code.

### 0.3.1

- New module `navmesh` (feature `navmesh`, on by default; it adds the dependency `safe_arch` on x86 and x86_64):
  `navmesh::client` (the data-server client with `Host` and `RetryPolicy`), `navmesh::wire` (world parameters and tile
  geometry), `navmesh::capture` (`.dzgeo` captures: `Capture` and `CaptureWriter`, and `CaptureFile` with
  `CaptureFileOptions`), `navmesh::build` (the tile builder with `BuildOptions` and `DoorPolicy`), `navmesh::detour`
  (`NavMeshSet`, the `.nm` reader and atomic writer), `navmesh::islands` and `navmesh::generate` (`probe`, and
  `generate` with `Source`, `GenerateOptions`, `Progress` and `GenerateReport`). It contains Rust ports of Recast and
  Detour (zlib licence, altered for DayZ). Its output does not depend on the number of threads. Three new warnings:
  `navmesh-tile-failed`, `navmesh-stray-part` and `navmesh-seed`.
- `CaptureFile` indexes a capture instead of loading it and reads the tiles of a range on demand, so a range of a
  capture of many gigabytes needs memory in proportion to the range (`CaptureFileOptions::range`); the capture format is
  unchanged. `Source::CaptureFile(CaptureFile)` builds from it: a malformed record fails its tile only, where
  `Capture::read` fails the whole read. `generate` refuses a run whose range the index does not cover ("the capture was
  indexed for the range ...") and a `GenerateOptions::record` onto the capture that is being read.
- The data-server client waits `RetryPolicy::delay_unit` (1 s by default) times the number of the failed attempt between
  the five attempts of a tile request, so 1, 2, 3 and 4 s. A tile that fails because its connection died goes to the
  other connections, and only a tile that fails on two connections, at least one of which had worked, or on no
  connection left, is reported as not fetched. A data-server I/O error names the server
  (`connection to host:port closed by the server`).
- `GenerateReport::seed` is the seed the island filter used (or would have used), and `GenerateReport::fetch_errors` is
  a list of `(x, z, message)` like `failed`. A `GenerateOptions::base` that does not match the world is an error. A tile
  whose heightfield needs more than 2^26 spans fails (`too many spans`). `NavMeshSet::version` is the version read (7 or
  9; writing always writes 9), and `NavMesh::into_set` is the consuming `to_set`. The `internals` types `Span` and
  `SpanPiece` have the hide-part layer (`Span::hide_part`, `NO_HIDE_PART`).
- The builder has been compared with the navmeshes shipped with DayZ 1.30, using live `DayZDiag_x64.exe` captures: of
  the 52,441 inner tiles of the central half of Badlands (tiles 49-277), 52,381 are byte-identical to the shipped mesh,
  and the other 60 have known causes (44 animated-tower, 8 door-order and 1 tree-obstacle-order tiles, which are data; 8
  tiles with an off-mesh connection with a different hide-part membership than in the shipped mesh, #127; one tile is in
  two of these groups). Five earlier blocks of Livonia and Badlands, including the irrigation tunnels, match on every
  inner tile. Edge tiles, the polygon flags of the island filter and the polygon link array and its size are not
  compared. See [Validation](https://bzed.github.io/dayzmake/guides/navmesh.html#validation) in the guide.

### 0.3.0

- Parsing a config nested to the depth limit (128 levels) fits a 1 MiB stack again on Windows debug builds: the recursive grammar rules for classes and arrays have smaller frames (about 410 KiB for the deepest class nesting instead of 920 KiB). The behaviour and the limits are unchanged (#108).
- New `PBO::read_entries_tolerant(input, wanted, &TolerantRead)` (a truncated or undecodable selected entry is an error of its own, and the selection is bounded by the byte limit of the new `#[non_exhaustive]` options struct `TolerantRead::new(max_bytes)`), `SelectedEntry::into_data`, `SelectedEntry::is_over_limit` and `PboSelection::into_entries`; `read_entries` is unchanged (#99).
- New `MemoryIncludes::with_unreadable` and `MemoryIncludes::get`: an include of an entry that could not be read fails with the reason instead of "not found". `MemoryIncludes` resolves `..` inside the PBO, against the folder of the including entry; a path that leaves the PBO's root is still an error (#99).
- `PBO::insert_entry` over an entry whose stored name is not UTF-8 (windows-1252) stores the raw bytes of the new name; it kept the old entry's bytes (part of #98).
- `extract`: a new target inside the source is refused without `force` too, before anything is created; a file/folder clash across entries skips the later entry with the warning `extract-path-clash` instead of failing (part of #98).
- `Config::read`/`from_string`: enum values are computed like CfgConvert, in `f32` (#107): a literal is rounded to `f32` and a value outside `i32` is `-2147483648` (`A = 2147483647`, `2147483648`, `99999999999999999999` and `-2147483649` all give it), hex keeps its low 32 bits at any length (`0x1FFFFFFFFF` is `-1`) and `0X` works, and an implicit value is the last explicit value plus its distance, added in `f32` (`A = 16777217, B` gives `16777216` twice; `A = 16777216, B, C` gives `16777216`, `16777216`, `16777218`). Such values were an error. `__EVAL` of large numbers keeps its exact floats; CfgConvert's imprecise low bits (`__EVAL(2^31)` is `0x4effffe4` there) are not copied.
- `Config::read`/`from_string`: a config value entry (not an array or a class) may end at the line end instead of `;` and keeps its value type (CfgConvert does the same) instead of becoming a string; the last entry of a file without a line end after it is a parse error (#95).
- `Config::read`/`from_string`: a float literal that overflows f32 (`1e999`, `-1e39`) is an infinity, not an error (CfgConvert does the same); `Config::to_string` writes an infinity as `1e999` / `-1e999`, which reads back to the same f32 (#102).
- `preprocess`: a `//` comment at the very end of the input (no line end after it) is stripped, and an unterminated `/*` runs to the end of the file (an include's ends with the include), as in CfgConvert, with a new warning `unterminated-comment`; before, the comment text reached the grammar (#103).
- `Config::read`/`from_string`: a decimal integer literal that does not fit 64 bits is a float, as in CfgConvert, at a line end and before `;`; in an array one that does not fit 32 bits is a float too. It was an error. A parse error no longer brings the `unquoted-string` warning of the failed attempt on the error's own line; warnings of earlier lines are kept (part of #104).
- New `ConfigEntry::Int64Entry(i64)` (the enum is `#[non_exhaustive]`): the rapified reader reads entry subtype 6 (it was an error), `Config::to_string` writes it as an integer literal and the writer rapifies a decimal literal that fits `i64` but not `i32` as subtype 6, as CfgConvert does. Arrays have no 64-bit element type, so such a literal is a float there. A hex literal without a sign keeps its low 32 bits (`0x1FFFFFFFFF` is `-1`) and one with a sign is a float (`-0x10` is `-16.0`), as in CfgConvert (#106).
- Config errors raised from a grammar action (a failing `__EVAL`/`__EXEC`, nesting too deep) start with `In line <file>:<line>:` like a parse error (#94).
- New `preprocess::MemoryIncludes` and `IncludeFolders::with_memory`: includes come from in-memory files only (a PBO's entries, relative to the including entry or as `\prefix\path`); absolute and drive paths are errors (and `..` in the `\prefix\path` form; in the relative form `..` is resolved inside the PBO since #99) and the file system is never read (#97). `IncludeFolders` has a new public field `memory`.
- `extract`: the `extract-path-clash` warning names the skipped entry, says whether it is a file or a folder and what the other PBO has at that path, with `/` separators on every platform; a source that cannot be resolved is an error of its own (part of #104).
- `extract`: the `pbo-map.tsv` prefix is written with `/` instead of `\`, and `\` is escaped as `\\` in both columns (#87).
- New module `extract`: `extract(source, target, &ExtractOptions, warnings)` unpacks an install, a mod or a PBO into one tree by prefix, with `ExtractOptions` (`force`, `derapify`, `only`, `exclude`), a `pbo-map.tsv` and an atomic swap; it streams entries, fails on I/O and decompression errors, and returns an `ExtractSummary` with `pbos()` and `files()` (#87). `force` only replaces an empty folder or an earlier extract result, never a folder that contains or lies inside the source.
- `UnpackOptions` gains `exclude` and `only` (glob patterns); `pbo::EntryFilter::new(only, exclude)` and `matches(name)` apply them; `exclude` wins (#86).
- `EntryHeader` gains `timestamp` and `name_bytes`, and `PBO::header_extensions_bytes` returns the stored bytes of the header extensions (#91).
- `PBO::write` and signing use the stored bytes of each header extension by position, so a UTF-8 and a windows-1252 spelling of one string no longer swap (#92).
- Config values in exponent notation (`1e-5`, `1.5E+3`, `3.162277e-5`) are rapified as floats (#85), not as strings with an
  `unquoted-string` warning, so derapify then rapify keeps a float a float. Values such as `1e5x` or `1e` stay strings.
  A float that does not fit an f32 (`1e999`, `-1e39`) becomes an f32 infinity, as in CfgConvert (#102); followed by text
  (`1e999x`) it stays an unquoted string, like an integer that does not fit (`99999999999x`, #93), and a float
  entry may end at a closing brace without a semicolon.
- `odol::Odol::read` reads binarized ODOL v56 models (#84): model properties, skeleton, animation classes and, per
  LOD, vertex and face counts, textures, materials, proxies, selections and properties. Only v56 is decoded,
  other versions are an error, and LOD ranges that overlap are refused. New dependency: `lzokay-native`
  (decompression only).
- `Paa::read` accepts the formats `0x4444` (`"ARGB4444"`), `0x1555` (`"ARGB1555"`) and `0x8080` (`"AI88"`) and
  `Paa::to_dynamic_image` decodes them to RGBA (#83); `Paa::write` writes their stored bytes back unchanged. A
  wrong checksum or a cut-short LZSS stream is an error, and a PNG file gives an error that names the PNG.
- `Config` reads, keeps and writes the enum table of a rapified config (#82): the parser accepts `enum { ... };`
  blocks, `Config::enum_values` returns the ordered `(lowercase name, value)` pairs, and `Config::to_string` prints
  them as an `enum` block first. A bad table offset or a cut-short table is not an error.

### 0.2.2

- PAA fixes in dayzmake-core: `Paa` remembers per mipmap whether it is LZO-compressed, so `Paa::write` no longer
  flags a short raw mipmap as compressed (#76) and `Paa::to_dynamic_image` decodes a `Paa` built by
  `Paa::from_dynamic_image` or `Paa::lzo_compress` without a write/read round trip (#78). `Paa::read` drops the
  `GGATSFFO` offset tagg, so a re-written PAA has it once (#75); `Paa::tagg("GGATSFFO")` now returns `None` after
  `read`.
- `Paa::write` and `img2paa` reject a mipmap of 16 MiB or more (its length field has 3 bytes), for example RGBA
  2048×2048 and larger or a DXT5 4096×4096 texture that LZO cannot shrink, instead of writing a wrong length, and `Paa::read`
  keeps an LZO-compressed mipmap compressed, so a read and re-written PAA stays readable (#79).
- `Paa::lzo_compress` LZO-compresses the DXT mipmaps wider than 128 pixels that are still raw (#70).
  `Paa::from_dynamic_image` is unchanged: it already compresses them.
- `config::WriteOptions` and `Config::write_with` write a config with a chosen indentation (#69). `Config::write`
  is unchanged (four spaces).

### 0.2.1

- `PBO::from_directory` with `PackOptions::pack()` no longer raises the `non-windows-binarization` warning for
  models; only a build that binarizes warns (#72).

### 0.2.0

The first published release.

Stricter checks, so code that relied on the old leniency can now get errors:

- `BIPrivateKey::generate` refuses key lengths that are not a multiple of 16, below 384 bits or above 16384 bits, and
  `sign` refuses keys below 384 bits.
- Reading a key or a `.bisign` rejects a wrong key blob header (`RSA1`/`RSA2`) or a modulus that is not exactly as wide as the header
  length says (a private key's length must also be a multiple of 16).
- `sign` and `verify` recompute the SHA-1 of the PBO and fail with a checksum-mismatch error when its stored trailer
  differs; `verify` also rejects a signature value that is not smaller than the modulus.
- OpenSSL is no longer used: key generation, signing and verification are pure Rust.

New public items: `preprocess::IncludeFolders` (folders searched recursively plus folders that are only checked
directly), `preprocess::preprocess_in`, `Config::read_in`, `Config::from_string_in` and `PackOptions::direct_include_folders`. The recursive
search of an include folder no longer follows directory symlinks that leave the folder, and enters no directory twice, and it
fails with an error naming the include after visiting 1,000,000 entries. `preprocess` and `Config::read` keep
their signatures and search every folder they get recursively.

New public items: the `fileid` module (`FileId::of`, `FileId::stdout`, `is_same_file`) compares files by identity
(device and inode, or volume and file index) instead of by name; `PackOptions::exclude_stdout` leaves out a
file that is the redirected stdout, and `PackOptions::exclude_paths` now matches by file identity too, so the
own output is never packed on case-insensitive file systems.

New errors on hostile input, all naming the offending item: nesting deeper than 128 levels (macro arguments,
config classes and arrays, `__EVAL`); an include cycle or include nesting deeper than 32; more than 10,000
`#include`s per `preprocess` call; macro expansion above 500,000 tokens, 64 MiB or 100,000 macro calls per line, or
16,000,000 tokens, 512 MiB or 100,000 macro calls per file (per `preprocess` call, includes counted). Lines in a disabled `#ifdef` branch are no longer expanded.
`pbo::is_device_name` recognises the full list of Windows device names.
