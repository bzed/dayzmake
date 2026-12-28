dayzmake
========

[![](https://github.com/bzed/dayzmake/actions/workflows/ci.yml/badge.svg)](https://github.com/bzed/dayzmake/actions/workflows/ci.yml)
[![](https://github.com/bzed/dayzmake/actions/workflows/codeql.yml/badge.svg)](https://github.com/bzed/dayzmake/actions/workflows/codeql.yml)
[![crates.io](https://img.shields.io/crates/v/dayzmake.svg)](https://crates.io/crates/dayzmake)
[![crates.io](https://img.shields.io/crates/v/dayzmake-core.svg)](https://crates.io/crates/dayzmake-core)
[![docs.rs](https://docs.rs/dayzmake-core/badge.svg)](https://docs.rs/dayzmake-core)
[![](https://img.shields.io/badge/license-GPL--2.0--or--later-blue.svg)](LICENSE)

Documentation: <https://bzed.github.io/dayzmake/> (guides and a reference of every command, option, MCP tool and warning).

<!-- ANCHOR: intro -->
DayZ modding tools written in Rust: PBO packing and unpacking, config
preprocessing and rapification, model inspection and binarization, PAA
conversion, signature handling, the size and placement of objects, and navigation mesh (navmesh) generation for
terrain mods.

## History

dayzmake is a fork of [armake2](https://github.com/KoffeinFlummi/armake2),
which is itself the successor of armake. dayzmake diverged from armake2 for DayZ modding.
Arma 3 targets are no longer the focus. This project maintains the DayZ-specific behaviour
(binarization through DayZ Tools under Proton, `product=dayz` header extensions and similar).
<!-- ANCHOR_END: intro -->

## Changes
<!-- ANCHOR: changes -->

### Unreleased

### 3.6.0

With dayzmake-core 0.8.1.

- `model plan` draws one plan for each storey of a model with `--cut all` (MCP argument `cut: "all"`). A target
  `house.svg` writes `house-storey-1.svg`, `house-storey-2.svg` and so on for a model with several storeys, and the
  target itself for a model with one storey. The answer names each file and the cut of its storey, and it names the
  cut of each storey also without `--cut all` (#243).
- Without `--cut`, `model plan` cuts the walls 1.2 m over the lowest floor of the model, not 1.2 m over the zero of
  the author. A house on a high base shows its ground floor, and a model without a floor keeps the cut of 1.2 m
  (#243).
- The floors of a plan lie up to 2 m over the floor of the storey of the cut, and each is one shade darker over that
  floor. So the plan of an upper storey shows the floors of that storey, and not those of the ground floor (#243).
- `model sheet` and `model serve` draw one plan for each storey of a building, with the cut 1.2 m over the floor of
  that storey, and the page of the model names the storeys and their cuts (#243).
- dayzmake-core: `PlanOptions::storey_cuts` gives the cuts of all storeys of a model, and `ModelRecord::storeys`
  holds the plan, the number and the cut of each storey (#243).
- `model info` (MCP tool `model_info`) lists the doors and the openings of a building. Each way in has its kind
  (`door` or `opening`), x, z, the direction out of the building, the width, the sill and the steps; each door
  between two rooms has its kind `inner-door`, x, z, the width, the sill and the top. A note names the zero of
  these values and the axes that they follow, or says why the model has no doors (#241).
- `model info` gives the place of each proxy: the name of its selection as `model edit --move-proxy` takes it, its
  position, its forward and up directions as `model edit --turn-proxy` takes them, and the LODs that have it. Two
  LODs that place one selection differently give two items (#245).
- `model info` shows the properties of a model. A new list has the name and the value of each property (#244).
- `model info` takes `--at <x,y,z>` and `--yaw <degrees>` (MCP arguments `at` and `yaw`) and then gives the world
  place of each memory point and each door. The answer says how a value becomes a place, so a centred model and a
  model that the game turns by 180 degrees are both correct (#242).
- `model info` takes `--only <sections>` (MCP argument `only`) and then shows only the sections that it names, for
  example `--only doors,memory-points`, and it can take it more than once. The class, the model, the size and the
  origin stay. A name that is no section is an error that lists the sections (#244).
- `model check` treats a needle triangle of a collision LOD as an error. A needle triangle has an area below
  1e-6 square metres, also when its three edges have the same length (#246).
- `model check` reports a visual LOD with more than 65535 distinct vertices (`model-vertex-budget`). A vertex is a
  point with its normal and its UV, and the game gives a visual LOD 16-bit indices (#246).
- `model check --profile vehicle --config <file>` reads the `config.cpp` of the vehicle and tests the selections of
  its wheel slots against the Fire Geometry LODs (`model-vehicle-wheel-slot`). The MCP tool `model_check` has the
  argument `config` (#246).
- `model edit` copies a collision LOD to another collision LOD (option `--copy-lod`, MCP argument `copy_lods`).
  The value names the source and the target: `geometry`, `view-geometry` or `fire-geometry`. The copy has the
  points, the faces, the normals and the tags of the source, without its mass and its property `class`, so the
  moving parts of a model keep their selections. Option `--material` (MCP argument `material`) gives the faces
  that have none a material, and never a proxy triangle. A face that stays without a material is a finding of
  `model check` in a Fire Geometry LOD, and the copy is no error (#240).
- `model edit` fails and writes nothing when the edited model is larger than 256 MiB, the size that the readers of
  dayzmake accept. The error gives the size of the model and the limit (#233).
- `model serve` finds a game that moves to another Steam library, and a mod that is installed later, when it checks
  the folders of the game and of the mods. This is true also when the old folder of the game keeps all its files. A
  folder that is new counts at the second check in a row, like a changed file (#229).

### 3.5.0

With dayzmake-core 0.8.0.

- `model sheet` and `model serve` find the pictures of the cache after the game or a mod moves to another Steam
  library. A catalogue is the branch, the selection, the game and the mods in their order. A mod is its workshop id,
  else its path below the game folder, else its folder. A start after a move uses the stored pictures, so it draws a
  model again only when a file of it changed (#228).
- A floor plan has the same bytes on every platform. dayzmake-core uses `libm` for the lengths and angles of the
  building finder, and not the functions of `f64` whose last bit Rust does not specify (#217).
- The height and the depth of a building come from the corners of its triangles. A point that no face uses and the
  triangle of a proxy no longer make a model taller or deeper, so `model plan`, `model sheet` and `model serve` show
  the right height on the models that were too high (#201).
- A part of a collision mesh that lists its points and no face counts: the walls of such a model are closed, and
  `model plan` no longer shows an opening where there is a wall (#201).
- `model export` writes a GLB file (binary glTF 2.0) when the target ends with `.glb`, in any case of the letters.
  The file holds one LOD of the model with its normals, its UV and its textures as materials, and a 3D editor or a
  viewer opens it. `--lod` names the LOD; without it the command writes the first visual LOD. A GLB file has one
  LOD, so more than one LOD is an error. The axes become the axes of glTF: x is mirrored and the y and z of the
  normals turn round, so the faces point out (#215).
- `model export` writes some LODs of a model and leaves out the proxies (options `--lod` and `--no-proxies`, MCP
  arguments `lods` and `no_proxies`). Such an export is partial: its text has `"partial": true` and the `index` of
  each LOD, and `model import` refuses it (#216).
- Bug fix: `model info` (MCP tool `model_info`) showed only the first point of a memory point selection, so the
  second point of an axis was missing without a word. It now gives every point of the selection, in the text and in
  the new JSON field `points` (#204).
- Bug fix: `model edit --memory-point` (MCP tool `model_edit`, argument `memory_points`) set only the first point of
  a selection that has several, so it dropped the other points without a word. The value now takes one position for
  each point, separated by `;`, as in `--memory-point "door_axis=0,0,0;0,1,0"`, and it is an error to give fewer
  positions than the selection has points (#203).
- `model edit` moves and turns a proxy in each LOD that has it (options `--move-proxy` and `--turn-proxy`, MCP
  arguments `move_proxies` and `turn_proxies`). The move keeps the axes and the size of the proxy. The turn keeps
  its position and its size, and sets its axes from two directions of the attached model. `--add-proxy` (MCP
  argument `add_proxies`) takes the same directions after the position (#211).
- `model edit` scales, turns and moves a model (options `--scale`, `--rotate` and `--move`, MCP arguments `scale`,
  `rotate` and `move`). The three edits form one movement around the zero of the model, in the order scale, rotate,
  move. Option `--only-lod` (MCP argument `only_lods`) names the LODs of the movement, and `--only-selection` (MCP
  argument `only_selection`) limits it to the points of a selection, with `--weighted` (MCP argument `weighted`) for
  the share of the weight of each point. A normal turns with its faces and keeps its length (#212).
- `model edit` adds a box as a collision component (option `--add-box`, MCP argument `add_boxes`). The value names
  the LOD (`geometry`, `view-geometry` or `fire-geometry`) and gives two corners, or `visual` for the box of the
  first visual LOD. The command makes the LOD at the end of the model when the model has none. Option
  `--box-material` (MCP argument `box_material`) gives the faces of the box a material; without it they have none
  (#214).
- `model edit` sets and removes named properties (options `--property` and `--remove-property`, MCP arguments
  `properties` and `remove_properties`). Option `--property-lod` (MCP argument `property_lod`) selects their LODs;
  the Geometry LOD without it. The command refuses a name and a value of more than 62 bytes (#213).
- `model check` has a profile for the models that a player can drive or sit in: the option `--profile vehicle` (MCP
  argument `profile`). A missing property `class` = `vehicle`, a missing point of a get-in and a missing selection of
  a seat are notes (`model-vehicle-class`, `model-vehicle-get-in`, `model-vehicle-seat`). An axle
  `wheel_<n>_<n>_axis` with fewer than two points is a warning with the profile (#210).
- `model check` tells about faces of a collision LOD without a material (`model-no-surface-material`). In a Fire
  Geometry LOD this is a warning. In a Geometry LOD or a View Geometry LOD it is a note, and only when the model has
  no Fire Geometry LOD with a face (#209).
- `model check` tells which LODs a model does not have (`model-no-lod`): a visual LOD, a Geometry LOD or a Memory
  LOD. A missing one of them is a note for the model. The new option `--require-lod` (MCP argument `require_lods`)
  names the LODs that each model must have, and a missing one of them is an error (#208).
- `model check` and `build --check-models` report an axis of the Memory LOD that has no direction. An axis with fewer
  than two points is a note, because the character models of the game have some on purpose. All points of an axis at
  one place are a warning (#207).
- `model check` and `build --check-models` test each closed part of a component of a collision LOD alone, so a
  turned part that touches a healthy one is found. The finding `model-part-inside-out` names the component of the
  first turned part (#206).
- The MCP tool `model_check` answers with `isError: true` when it checked no model, or when it did not check a file
  or a folder that you named (#205). The text and the JSON stay the same.
- Messages show the bidirectional control characters of names from mods as `\u{202e}` and so on (#200).
- New command `model serve`: it serves the catalogue of `model sheet` over HTTP, read-only, and makes it again when
  the game or a mod changes (#200).
- New command `model sheet`: a catalogue of the buildings, of all models or of named models as web pages in a
  folder, with plans, pictures, sizes and doors (#200).
- `model sheet` gives the models of one mod a limit of work together: each model of the mod gets an equal part, the
  limit divided by the number of model files of the mod, and a model above its part has no pictures. A model of the
  game that draws a proxy model of a mod has a quarter of the limit of one model instead, which is enough for the
  models of the game. A hostile mod with many models just below the limit of one model can therefore not keep the
  processor busy for hours (#225).
- `model sheet` reads a proxy model that many models use once for a whole run. It also keeps the texts of the
  classes once, also when many classes inherit one text (#225).
- New command `model plan` (MCP tool `model_plan`): the floor plan of a class, a model path or a `.p3d` file as SVG
  or PNG, with the doors and openings of a building (#200).
- dayzmake has corrections of building models of the game, which `model plan` and `model_plan` apply. A `Corrected:`
  line says which values they change (#200).
- dayzmake-core: the new module `building` tells which models are buildings. It gets their outline, entrances and
  inner doors, and their category, style and number of storeys (#200).
- dayzmake-core: the new module `plan` draws floor plans as SVG, and `render::render_plan` as pictures (#200).
- dayzmake-core: the new module `sheet` gives one record for each model of a selection, such as all buildings, with
  pictures that it draws again only when their inputs change (#200).

### 3.4.1

With dayzmake-core 0.7.3.

- Bug fix: without `-f`, a command does not replace a target that another process made during the run (#189).
- Bug fix: without `-f`, `navmesh generate` (and the MCP tool `navmesh_generate`) does not replace a target or a
  `--record` file that another process made during the run (#194). It saves the mesh to a new file next to the target,
  such as `mymap.kept.nm`, and the error names that file.
- Bug fix: without `-f`, `extract` and `unpack` also keep what another process made at their target during the
  run (#196). `extract` moved such a folder away and deleted it.
- Bug fix: a mod folder that dayzmake cannot read is an error or the warning `api-bad-mod`, not a mod without PBOs
  (#193).
- Bug fix: a workshop or game folder that dayzmake cannot read gives the warning `api-bad-mod`, not a list without
  mods. A workshop mod that dayzmake cannot reach is not "not installed" (#195).
- Bug fix: an unreadable `dta` or `addons` folder of the game always gives the warning `api-config-limit` (#195).
  Before, a linked folder, or a folder with a list but no access to its entries, gave no warning.
- Bug fix: `api config` no longer fails for a map folder with a list but no access to its entries (#197). It gives
  the warning `api-config-limit` and reads the other PBOs. The warnings about folders name the folder, and one
  unreadable addons folder gives one warning.
- Bug fix: `model` gives the warning `api-files-capped` when it cannot read an entry of a folder (#195). Before, such an
  entry was missing without a warning.
- Bug fix: a cached index gives the warnings of its build again (#192). Before, `api`, `model` and `mcp` gave them
  only on the run that built the index. dayzmake builds each old cache file again one time.
- Bug fix: `model` does not keep the warnings about folders that it cannot read in its cache (#192). Each run gives
  them again, and only while the folder cannot be read.
- `model info` (and the MCP tool `model_info`) shows the heights under `To place:` also for MLOD models (#191). The
  JSON has the new fields `binarized_center`, the centre that `binarize.exe` computes, and `follows_slope`. The next
  run reads the models again.

### 3.4.0

With dayzmake-core 0.7.2.

- New commands `model export` and `model import` (MCP tools `model_export` and `model_import`): they write an MLOD
  model as JSON and make a model from the JSON again, for scripts in any language. An unchanged JSON file gives the
  same model. It gives the same bytes if the source has no bytes after its last LOD. The JSON text of a model can
  have at most 512 MiB.
- New command `model edit` (MCP tool `model_edit`): it changes an MLOD model. It converts the axes of Blender, adds
  and removes proxies, makes faces double-sided, splits quads, sets the mass and sets memory points. A failed edit
  writes nothing.
- New command `model diff` (MCP tool `model_diff`): it lists what is different between two MLOD models, such as
  points, textures, selections, mass and properties. `--tolerance` sets how much the numbers of points,
  normals, UVs, masses and animation points can differ. The status is 1 when the models differ.
- Bug fix: `P3D::write` of `dayzmake-core` refuses an MLOD model that has a tag with the name `#EndOfFile#` (#182).
  The name ends the list of tags, so a reader lost the tags after it. The CLI is not affected.
- Bug fix: `model render` and the `With parts:` size of `model info` turn the fixed proxies of a model the correct
  way (#180). Before, they used the opposite turn. The next run reads the models and draws the pictures again.
- `inspect` and `pbo_inspect` show more of MLOD models: the total mass of each LOD, the proxies with their
  positions, the memory points, and the numbers of points and faces of each selection. An inactive selection shows
  `(inactive)`. A selection or a mass that `inspect` cannot decode shows `(unreadable)`.
- New command `model check` (MCP tool `model_check`): it finds the faults of MLOD models that DayZ does not report.
  It reads files and folders, and it needs no DayZ install. The status is 1 when a model has an error.
- New option `build --check-models` (MCP argument `check_models` of `pbo_build`): the errors and the warnings of
  `model check` become warnings of the build, also with a `$NOBIN$` file. `-w` mutes them. The PBO does not change.
- `dayzmake-core` can check the structure, the names and the collision geometry of MLOD models (`p3d::P3D::check`).
  The check also reads the normals, the direction of the edges and the Memory LOD.
  It finds collision components that are not convex (#181) or have more than one part, and very thin triangles.
- `model render --turn <degrees>` (argument `turn` of the MCP tool `model_render`) turns the camera around the
  vertical axis (#174). With 180, the picture shows the back and the other side of the object. The grid keeps the axes
  of the model.
- `model render --background dark` (argument `background` of the MCP tool `model_render`) draws a black page with white
  labels, for objects with white parts (#177). The default stays light.
- `model render` draws the fixed proxies of MLOD models, and the `With parts:` size of `model info` and the sizes of
  `model find` have them (#183). The next run reads the models and draws the pictures again.
- Bug fix: `img2paa` writes the colour tags that `ImageToPAA.exe` writes: the average colour, the maximum colour and
  the kind of alpha (#184). Before, the files had no such tags.
- Bug fix: `build --proton-binarize` and `binarize` on Linux give `binarize.exe` the materials and textures of the
  installed game (#185). Before, a model with a material of the game lost the data of the material, such as the surface
  for bullets. The new warning `binarize-missing-file` names a material that is not found.
- Bug fix: `build --proton-binarize` works with an addon at the root of the drive (a `$PBOPREFIX$` of only `\`).
- Documentation: the guide *Placing objects* names `g_Game.SurfaceY(x, z)` for the height of the ground (#175). Before,
  it named a function that DayZ does not have.

### 3.3.1

With dayzmake-core 0.7.1.

- Bug fix: `extract` of a game folder also reads the `addons` folders of the maps, such as `sakhal/addons`. Before,
  it left them out without a message (#158). The new warning `extract-folder-unreadable` names a folder that it
  cannot read.
- Bug fix: `api config`, `model` and the stringtables do not read the workshop items in `steamapps/workshop` of a
  server folder as part of the game (#166). Name these mods with `-m`.
- dayzmake-core: `render::RenderOptions` can draw the model without decorations and on a background colour, also a
  transparent one (#170). The CLI has no new option.
- Bug fix: `model render` stores a picture faster (#169). Past the limit of 256 MiB, it removes the oldest pictures
  until at most 90 % of the limit are left. Programs that run at the same time share the size of the picture folder
  in its new file `.size`.

### 3.3.0

With dayzmake-core 0.7.0.

- New command `model render` (MCP tool `model_render`): a picture of a class, a model path or a `.p3d` file, with
  its textures, a grid in metres and the ground line. The MCP tool returns the picture as image content. dayzmake
  keeps the pictures in its cache, at most 256 MiB. The picture of a class has the axes of the game. It says when the
  class is turned and how many attachment slots are empty.
- New commands `model info` and `model find` (MCP tools `model_info` and `model_find`). `info` gives the size, the
  ground and the height to place a class, a model path or a `.p3d` file. `find` searches all models of the game and
  of the mods by words and by size. A class is measured in its start state, with the rule of the engine for the
  values of the animations. See *Sizes and placement of objects*. The folders of mods inside the game folder
  (`@...`, `!...`) are not part of the game.
- Bug fix: `api config`, `model` and the stringtables now read the `addons` folders of the maps, such as
  `sakhal/addons`. Before, the classes of the maps were missing (#157).
- dayzmake-core: `measure` measures models, and `index::catalogue` and `index::find` list and search them.
- `inspect` and `pbo_inspect` list ODOL models of versions 53, 54 and 55 in addition to 56. Many mod models have these
  versions. Before, they showed only the format and version.
  A damaged model of these versions is now an error.
- `inspect` and `pbo_inspect` now refuse an ODOL model with one of these errors: a box or centre that is not finite, a
  hide animation whose bone is not in the skeleton, or more than 64 MiB of bone names in the hide animations.
- The listing of an ODOL model has the new line `Centre:` after `Bounding box:`. A vertex of the model plus this
  value gives the coordinates of the author.
- dayzmake-core: `odol::Odol` reads versions 53 to 55, has the centre, the visual box, the bones and the hide
  animations of a model, and has the new method `Odol::supports`.

### 3.2.6

With dayzmake-core 0.6.4.

- dayzmake-core: file index of every PBO entry, a path lookup with the engine rule for duplicates, and the reading of
  many entries per PBO (#153).

### 3.2.5

With dayzmake-core 0.6.3.

- `Paa::read` rejects every LZO mipmap that has bytes after the end marker (#146). Before, it stopped at the end
  marker and accepted a mipmap with a second marker or with other bytes that end with `11 00 00`.
- `navmesh probe`, and the request for the world parameters at the start of `navmesh generate`, retry a connection
  that the data server refuses, resets, closes or breaks: five attempts for each step, with waits of 1, 2, 3 and 4
  seconds.
  Before, they made one attempt, and the port of `DayZDiag_x64.exe` flaps while the world loads. A name that does not
  resolve and a timeout are not retried, a malformed answer is never retried, and the last error now gives the number
  of attempts. Tile requests retry as before.
- `unpack` streams a PBO. It reads the header block and then the entries one at a time, in the order of the
  archive, and copies a stored entry straight to its file. The memory that an unpack needs is the size of the
  largest entry, not the size of the archive, so a game archive of 300 MB to 1 GB unpacks in a few megabytes
  (#148). An input that ends before the data of an entry is an error, as before; the files that were written
  before the end stay.

### 3.2.4

With dayzmake-core 0.6.2. This release changes only the documentation.

- The crates.io pages and the docs.rs front page of `dayzmake-core` describe all of its modules and features: ODOL
  models, `.rvmat` materials, the file identity and the `index` feature.
- The modules of `dayzmake-core` have an overview, and `sign`, `warning`, `fileid`, `odol` and
  `index::stringtable` have an example.

### 3.2.3

With dayzmake-core 0.6.1.

- `dayzmake` has no dependency under GPL-2.0-only any more. The PAA reader and the PAA writer use `rust-lzo1x` (MIT)
  for LZO mipmaps. The writer output is about 7 % larger than with `lzo1x` (measured on DayZ textures) and stays
  deterministic. An independent LZO1X decoder (`lzo1x`) reads it. The reader rejects bytes after the LZO end marker
  (as before with `lzo1x`). `make no-gpl2-only` checks that `lzo1x` stays a test dependency.

### 3.2.2

With dayzmake-core 0.6.0.

- The behaviour of the commands does not change. The config index, the mod discovery and the Steam lookup of
  `dayzmake api` are now in `dayzmake-core` (feature `index`), and the CLI uses them from there. The output of
  `dayzmake api` and of the MCP tools is the same as in 3.2.1, and the cache files stay valid.

### 3.2.1

With dayzmake-core 0.4.0.

- `img2paa` and `paa2img` use `image` 0.25. The JPEG decoder is now `zune-jpeg`, and the decoding is not parallel.
  The output for the same JPEG or WebP input can differ from the output of the earlier versions.

### 3.2.0

With dayzmake-core 0.3.1.


- New command group `navmesh` for navigation meshes of terrain mods:
  - `navmesh probe` shows the world parameters (and one tile) of the navmesh data server of `DayZDiag_x64.exe`.
  - `navmesh generate` builds the `.nm` file from that server or from a capture (`--capture`, `--record`; `--range`,
    `--base`/`--skip-existing` and `--checkpoint` to resume; `--threads`, `--connections`, several `--server`;
    `--doors`, `--sea-level`, `--no-links`, `--no-island-filter`, `--seed`).
  - `navmesh info` summarises a `.nm` file (`--tiles`, `--json`).

  The output is the same for any number of threads. There are new warnings `navmesh-tile-failed`,
  `navmesh-stray-part` and `navmesh-seed`. See the guide *Navigation meshes for a terrain mod*. `dayzmake-core` has the
  new module `navmesh` (feature `navmesh`, on by default). The MCP server has the new tools `navmesh_probe`,
  `navmesh_generate` and `navmesh_info`. `--threads` and `--connections` take at most 256 and refuse negative numbers
  (0 is the default). A tile that needs more than 2^26 heightfield spans fails and does not use all memory. `--base`
  must match the grid and tile size of the world. `navmesh info` shows the file version that it read (7 or 9). The MCP
  argument `sea_level` takes a number or a string.
- `navmesh generate --capture` does not load the whole capture. It indexes the file and reads only the tiles of the
  range. The memory use depends on the range, not on the file. A 3 x 3 range of a 50 GB capture ran in 6 s and 300 MB.
  `dayzmake-core` has the new items `capture::CaptureFile` and `Source::CaptureFile`. The capture format did not
  change.
- `navmesh generate`: if a data-server connection is refused or reset, dayzmake tries it again five times, with 10
  seconds of waiting in total (1, 2, 3 and 4 s between the tries). If the connection still fails, the tile goes back
  to the queue for the other connections, and does not fail. If a tile fails on two working connections, or gets a
  wrong answer, dayzmake reports it as not fetched. It does not take the connections down. `--record` cannot name the
  `--capture` file. From a capture, dayzmake indexes only the tiles of `--range` (library: `CaptureFileOptions`).
  dayzmake refuses a run for a range that is wider than the indexed range.

### 3.1.0

With dayzmake-core 0.3.0.


- Parsing a config nested to the depth limit (128 levels) fits a 1 MiB stack again on Windows debug builds: the recursive grammar rules for classes and arrays have smaller frames (a debug build needs about 410 KiB for the deepest class nesting, it needed 920 KiB). The behaviour and the limits are unchanged (#108).
- `api config`: the warning `api-config-limit` of a merge is raised once and names the PBO where the merge stopped; `api-config-order` names only the PBOs of the cycle, each as `[<source>] <pbo>`, and, like `api-config-base-changed` across PBOs, is raised on every query.
- `api config` reads the includable text entries of a PBO only when it has a text `config.cpp`, skips a truncated or undecodable one with the new warning `api-config-include-unreadable` (the configs of the PBO still load, and an include of it names the read error), reads at most 64 MiB of them per PBO (new warning `api-config-includes-capped`), and resolves `..` inside the PBO: `#include "..\macros.hpp"` from `sub\config.cpp` finds `macros.hpp`; a path that leaves the PBO's root is still refused (#99).
- `PBO::insert_entry` over an entry whose stored name is not UTF-8 (windows-1252) stores the raw bytes of the new name; it kept the old entry's bytes (part of #98).
- `api config` sorts the config PBOs of the game and of all selected mods together by `requiredAddons`, as the engine does (a game addon that requires a mod addon loads after it); ties go to the source (game, then the mods in `-m` order) and then to the path. `-m all` includes mods that have only a config. The `api-config-base-changed` warning shows the class path as written (`CfgVehicles/Car_Base`), the game is recognised by a flag and no longer by the name `vanilla`, and an infinite float is shown as `1e999` / `-1e999` as derapify writes it (a string in `--json`) (part of #98).
- `extract` refuses a new target folder inside the source also without `-f`, before it creates anything (it used to write into the mod folder, and the `-f` re-run was then refused). A file/folder clash across PBOs (`p/a` in one, `p/a/b` in another) no longer fails the extract: the first entry in the sorted PBO order is written, the later one is skipped with the new warning `extract-path-clash` (part of #98).
- The `extract-path-clash` warning names the skipped entry, says whether it is a file or a folder and what the other PBO has at that path, with `/` separators on every platform; an extract source that cannot be resolved is an error of its own (part of #104).
- `api grep` prints at most the first 512 bytes of a matching line (counted before escaping), cut at a character boundary and followed by ` […]`; `--json` cuts `text` the same way and adds `"truncated": true` to cut hits. The MCP `api_source` refuses `target` together with `context` or `lines` instead of ignoring it, and also `target` without `cat` (error `target is only used with cat`; it did nothing there) (part of #98, #104).
- `inspect` of an ODOL v56 model leaves out the `Class:` and `Damage:` lines when they are empty and a section (Textures, Materials, Proxies, Properties, Selections, Animations) that has no items; an empty material name was already printed as `(none)` (#96).
- A config value entry (not an array or a class) may end at the line end instead of `;`, as in CfgConvert; it keeps its value type, as in CfgConvert: `x = 1.5` is a float, no longer the string `"1.5"`, and `x = 1e999` is an infinity (see below). At the very end of a file without a line end such an entry is a syntax error, as in CfgConvert (#95). An integer literal that overflows at a line end is handled as before a `;` (see the next bullets).
- The preprocessor strips a `//` comment at the very end of the input, with no line end after it, as CfgConvert does; before, `x = 1;` followed by `// c` without a final newline was a syntax error. An unterminated `/*` runs to the end of the file, also as in CfgConvert (silently there), and raises the new warning `unterminated-comment` with file and line; an included file's comment ends with that file. When the last line of a config is picked out to decide whether its entry may end at the end of the file, a lone CR now counts as a line break; CfgConvert rejects `x = 1\r#define Y 1` and `x = 1\r// c`, dayzmake accepts them (#103).
- A config float literal that overflows f32 (`1e999`, `-1e39`) is rapified as an infinity, no longer an error, as CfgConvert does; a literal that underflows is 0. `derapify` writes an infinity as `1e999` / `-1e999`, so derapify then rapify keeps the bits (#102).
- A decimal integer literal that does not fit 64 bits (`99999999999999999999`) is a float, as in CfgConvert (`x = 1e20`), at a line end and before a `;`; in an array every decimal literal that does not fit 32 bits is a float (`{3000000000}` is `3000000000.0`). It was an error. A decimal literal that fits 64 bits but not 32 is a 64-bit integer entry (`x = 2147483648`, entry subtype 6), as CfgConvert writes it; `derapify` and `api config` read it (they rejected subtype 6, `Unrecognized variable entry subtype: 6`). Followed by text it stays an unquoted string. Two other inputs were checked against CfgConvert and need no change: `x = 1 // c` and `x = 2 \` + a comment line, both without a final newline, are syntax errors in both; an included file whose last line has no line end is accepted by both (CfgConvert glues its own `#line` marker to the value, dayzmake does not) (part of #104).
- Config enum values are computed like CfgConvert, in `f32` (#107): a literal is rounded to `f32` and a value outside `i32` is `-2147483648` (`A = 2147483647`, `2147483648`, `99999999999999999999` and `-2147483649` all give it), hex keeps its low 32 bits at any length (`0x1FFFFFFFFF` is `-1`) and `0X` works, and an implicit value is the last explicit value plus its distance, added in `f32` (`A = 16777217, B` gives `16777216` twice; `A = 16777216, B, C` gives `16777216`, `16777216`, `16777218`). Such values were an error. `__EVAL` of large numbers keeps its exact floats; CfgConvert's imprecise low bits (`__EVAL(2^31)` is `0x4effffe4` there) are not copied.
- A hex config literal does what CfgConvert does: without a sign it keeps its low 32 bits at any length (`0x1FFFFFFFFF` is `-1`, `0x100000000` is `0`; it was an error), `0X` works like `0x`, and with a sign it is a float (`-0x10` is `-16.0`, it was the integer `-16`) (#106).
- A config syntax error no longer brings the `unquoted-string` warning that the failed parse raised on the error's own line (`x = 1 // c` was tried as an unquoted string first); warnings from earlier lines are kept (part of #104).
- Config errors raised while parsing a value (a failing `__EVAL`/`__EXEC`, nesting too deep) carry the `In line <file>:<line>:` context of a parse error (#94).
- `api config <path>` looks up a config class such as `CfgVehicles/Hatchback_02`: its inheritance chain, its own and
  inherited properties each tagged with the class they come from, the classes inside it, its subclasses and the PBOs
  that define it. It indexes every `config.bin` and `config.cpp`, also the ones in folders of a PBO. It reads the PBOs of the game
  in `dta` and in each `addons` folder (the maps too) and those of the `-m` mods. It loads the PBOs of all sources by
  `CfgPatches` `requiredAddons` (ties: vanilla, the mods in order, sorted path), and merges like the engine: a class defined again extends the
  earlier one, properties overwrite, the base class becomes what the last definition names (none included; the lookup prints `Base changed: A -> (none) by [<source>] <pbo>` and a mod's change raises `api-config-base-changed`), `delete` removes, `+=` appends, `class X;` creates nothing. `--max` cuts the
  output, `--json` prints an object, `--refresh` rebuilds the cached index of each source. An inheritance cycle is an
  error. An `#include` in a mod `config.cpp` is resolved from the entries of the same PBO only, never from the file system (#97). The MCP tool is `api_config`; new warnings `api-config-order`, `api-config-base-changed` and `api-config-limit` (#89).
- `extract [-f] [--derapify] [--only <pattern>]... [-x <pattern>]... <source> <targetfolder>` unpacks every PBO in the
  `dta` and `addons` folders of a DayZ install or mod, or a single PBO, into `<targetfolder>/<prefix>/`, optionally
  derapifying the rapified `.bin` files to `.cpp`, and writes `pbo-map.tsv` (prefix with `/` separators, TAB, PBO path; `\`, TAB, CR and LF are escaped as `\\`, `\t`, `\r`, `\n`). The tree is
  written to a staging folder and swapped in, so a re-run drops stale files and a failure keeps the old tree; `-f`
  only replaces an empty folder or an earlier result (one with a `pbo-map.tsv`) and never one that contains or lies
  inside the source. Entries are streamed, not read whole, and an I/O or decompression error fails the extract. The MCP
  tool is `extract` (#87).
- `api grep <regex>` searches the lines of every `.c` file of vanilla and of the selected mods, straight from the
  PBOs, and prints `[<source>] <prefix>\<path>:<line>: <text>` sorted by source, path and line. `--ignore-case`
  matches case-insensitively, `--max` cuts the output and bounds the memory used (all further matches are still counted for the
  `... N more lines` note) and `--json` prints an array of `{source, path, line, text}`. The MCP tool is
  `api_grep` (#88).
- `api src --context <n>` prints n lines around each declaration and `--lines <a-b>` lines a to b of each file, as
  `<line>| <text>` (with `--json`: `"lines"`); the options exclude each other and `--cat`. The MCP tool `api_source`
  takes `context` and `lines` (#90).
- `unpack` takes `-x <pattern>` (leave entries out) and `--only <pattern>` (write only matching entries); `-x`
  wins. The MCP tool `pbo_unpack` has the arguments `exclude` and `only`. `UnpackOptions` gains `exclude` and
  `only`, and `dayzmake_core::pbo::EntryFilter` is the shared filter (#86).
- `inspect --json <file.pbo>` prints the PBO header as one JSON object: the header extensions, the prefix and the
  entries, each name next to the lowercase hex of its raw bytes, so a prefix with a control character or a byte that
  is not UTF-8 is unambiguous. The MCP tool `pbo_inspect` takes the argument `json`. A model gives an error (#91).
- Writing and signing a PBO keep the stored bytes of header extensions and entry names that a UTF-8 and a windows-1252
  spelling would otherwise swap (#92).
- Config values in exponent notation (`1e-5`, `1.5E+3`, `3.162277e-5`) are rapified as floats (#85), not as strings with an
  `unquoted-string` warning, so derapify then rapify keeps a float a float. Values such as `1e5x` or `1e` stay strings.
  A float that does not fit an f32 (`1e999`, `-1e39`) becomes an f32 infinity, as in CfgConvert (#102); followed by text
  (`1e999x`) it stays an unquoted string, like an integer that does not fit (`99999999999x`, #93), and a float
  entry may end at a closing brace without a semicolon.
- `inspect` and `pbo_inspect` list ODOL v56 models (#84): skeleton, bounding box, LODs with vertex and face counts,
  textures, materials, proxies, properties, selections and animations. Other ODOL versions still show the format
  and version, with a note that only v56 is decoded. A model whose LOD ranges overlap is refused.
- PAA reads ARGB4444, ARGB1555 and AI88 (#83): `paa2img` and `paa_to_image` decode the 19 such textures the game
  ships (LZSS mipmaps with a checksum); a wrong checksum or a cut-short stream is an error. A PNG file named
  `.paa` is reported as a PNG file.
- Config enum blocks (#82): `rapify` accepts `enum { A, B = 5, C };` at any class level (values count up from
  the last explicit one, as in C) and writes the names, lowercase, into the enum table of the `config.bin`;
  `derapify` prints the table as an `enum { name = value, ... };` block at the top. A table that is missing or
  damaged gives no block and no error.

### 3.0.2

With dayzmake-core 0.2.2.


- PAA fixes in dayzmake-core: `Paa` remembers per mipmap whether it is LZO-compressed, so `Paa::write` no longer
  flags a short raw mipmap as compressed (#76) and `Paa::to_dynamic_image` decodes a `Paa` built by
  `Paa::from_dynamic_image` or `Paa::lzo_compress` without a write/read round trip (#78). `Paa::read` drops the
  `GGATSFFO` offset tagg, so a re-written PAA has it once (#75); `Paa::tagg("GGATSFFO")` now returns `None` after
  `read`.
- `Paa::write` and `img2paa` reject a mipmap of 16 MiB or more (its length field has 3 bytes), for example RGBA
  2048×2048 and larger or a DXT5 4096×4096 texture that LZO cannot shrink, instead of writing a wrong length, and `Paa::read`
  keeps an LZO-compressed mipmap compressed, so a read and re-written PAA stays readable (#79).
- `dayzmake cat` accepts `-f` to overwrite its target; the "Use --force" error was already printed for it (#71).
- `img2paa -c` and the MCP tool `image_to_paa` (`compress`) LZO-compress DXT mipmaps wider than 128 pixels (#70).
  dayzmake already did that for every conversion, so the output does not change. New in dayzmake-core:
  `Paa::lzo_compress`.
- `derapify -d` and the MCP tool `config_derapify` (`indent`) set the indentation: spaces and tabs only, empty
  allowed (#69). New in dayzmake-core: `config::WriteOptions` and `Config::write_with`.

### 3.0.1

- Releases have `SHA256SUMS` and `SHA512SUMS` of all archives with GPG signatures, and the public key
  (`dayzmake-release-key.asc`). See *Verifying downloads*.
- The documentation is a web site with guides and a reference of every command, option, MCP tool and
  warning: <https://bzed.github.io/dayzmake/>.
- `pack` no longer warns that models were not binarized; only `build` does (#72, fixed in dayzmake-core 0.2.1).

### 3.0.0

The changes since 2.0.0. Breaking: a missing `#include` no longer searches the working directory (it is only
checked directly; pass `-i` for folders to search), stricter key and PBO checks (see below), and new errors on
hostile config input. `dayzmake` 3.0.0 needs `dayzmake-core` 0.2.0.

- Backslash line continuations count as source lines: in a `#define` and in disabled lines they used to be
  lost, and a macro use no longer shifts the line numbers after it, so warnings and errors point at the right line
  (#65).
- Behaviour change: a missing absolute include no longer walks the whole working directory (#66): the implicit working directory is
  only checked directly (`./DZ/data/x.hpp`), so a file buried below it is no longer found without `-i`. Folders
  given with `-i` are still searched recursively, but the search does not follow directory symlinks that leave the
  folder, and enters no directory twice, and it fails with an error naming the include after 1,000,000 visited entries (the
  author's `P:` drive copy has 109,000).
- Line numbers in warnings and errors stay right after a disabled `#ifdef`/`#ifndef` branch (plain lines, `#define`,
  `#undef`, `#include`, nested branches); they used to drift up by one per disabled line (#63).
- Macro expansion also charges its work: every call of a defined macro costs, so an exponential chain whose
  expansion is empty (`#define E(x)` with `E(A)E(A)` levels) fails like the others; at most 100,000 macro calls
  per line, real configs need at most 34 (#59).
- Macro work is capped per file too: at most 100,000 macro calls over a file and its includes (a 3000-line file of
  `A13` lines, each about 16,000 calls with an empty expansion, took 37 s); real configs under the author's trees
  need at most 174 (#64).
- At most 10,000 `#include`s are processed per `preprocess` call (nested ones and repeated inclusions count), so an
  exponential include fan-out fails at once; real configs under the author's trees use at most 1 (#60).
- Lines in a disabled `#ifdef`/`#ifndef` branch are skipped before any macro expansion, so they cannot raise macro
  errors or cost time (#61).
- All Windows device names are recognised in PBO entry names and output targets: `COM0`-`COM9` and `LPT0`-`LPT9`
  also with the superscript digits (`COM¹`), `CONIN$` and `CONOUT$`, in any case, with or without an extension
  (#62).
- `pack` and `build` recognise their own output by file identity (device and inode, or volume and file index), so
  `M\OUT.PBO` over an existing `m\out.pbo` on a case-insensitive file system is never packed into itself (#37).
- An existing regular file with a device-like name (`NUL`, `COM1`, reached through a verbatim path) is not
  overwritten in place and needs `--force` like any file (#40); a new target with such a name can still be created
  (#45).
- `unpack` warns about a leading separator only for entries it extracts, and `build`'s duplicate-entry warning names
  the stored entry (`config.bin`, `m.p3d`) it kept (#41).
- A closed stderr no longer panics: usage and other errors still end with their normal exit status (1, or 0 with
  only warnings) instead of 101 (#43).
- Macro expansion is capped: a source line that makes expansion copy more than 500,000 tokens, or a file (with its
  includes) more than 16,000,000, is an error naming the macro, so an exponential definition chain (billion
  laughs) fails at once instead of exhausting memory (#57). The counters measure copying work, re-counted at each
  expansion level, not the size of the output. The most that the author's DayZ trees (1596 configs) need is 888
  tokens per line and 749,577 per file.
- The same cap also counts bytes (64 MiB per line, 512 MiB per file), so that `#x` stringification, which
  collapses a large expansion into one token, cannot bypass it (#58). Real configs need at most 12 KB per line
  and 7.3 MB per file.
- Nesting deeper than 128 levels (macro argument parentheses, config classes, config arrays, `__EVAL`
  parentheses and operator chains) is a parse error, not a stack overflow (#54). Parentheses inside macro
  arguments count even in strings, as the preprocessor reads them.
- An include cycle (`#include` of a file already being included) or include nesting deeper than 32 is an error
  naming the chain, not a stack overflow (#53).
- A closed stdout pipe (`dayzmake inspect x.pbo | head -3`) ends the command quietly with exit status 0 and no
  error line (it used to print `Broken pipe` and exit 1, or panic in `api`). A closed pipe on stderr, a target file
  or an external tool is still an error (#39).
- OpenSSL is gone from the dependency tree, tests included (they use `num-bigint` as the independent check): building
  and testing need no system libraries, and the CI and the Dockerfile no longer install `libssl-dev` or `pkg-config`.
  `dayzmake keygen` generates the RSA key pair with the pure-Rust `rsa` crate and the operating system's random number
  generator, and signing and verification run on `rsa` too (blinded, constant-time private-key operation; the result is
  checked against the public key before it is written). Key files and `.bisign` output are byte-identical to before. A
  signature value that is not smaller than the key's modulus is a verification error. Our copies of key components
  read from a key file are wiped from memory when dropped (best effort: the `rsa` crate makes internal copies it does
  not wipe).
- Two misleading errors are fixed: a `.bisign` with a bad header says "Invalid signature file" (not "public key"), and
  verifying with a key other than the one that made the signature says "The signature was made with a different key"
  (names and lengths only) instead of a complaint about the modulus (#56).
- `sign` and key generation refuse keys below 384 bits, the `CryptoAPI` minimum BI's tools and the game need (smaller
  keys could only sign with broken padding). Reading such keys and verifying their signatures still works (#55).
- A `.bisign` file is read with the same checks as a public key: its embedded key must carry the `RSA1` blob header and a
  modulus exactly as wide as the header length says; anything else is a read error (#52).
- Macro expansion has a depth limit on every path (64 levels); a config that nests deeper, or expands a macro into
  itself through its arguments, is an error naming the macro instead of a stack overflow (#51).
- Key files must carry the CryptoAPI blob header (type, key algorithm, `RSA1`/`RSA2` magic) that `dayzmake` and BI's
  tools write; any other header is a read error (#50).
- Keys and `.bisign` files are limited to 16384 bits (288 at the low end); a larger header length is a read error
  (#49).
- A key file whose modulus is not exactly as wide as its header length says, and a private key whose length is not a
  multiple of 16, is rejected when read (#48).
- `verify` and `sign` recompute the SHA-1 of the PBO instead of trusting its stored trailer: a PBO whose bytes
  changed (`config.bin`, files a signature version leaves out, the header) no longer verifies, and a PBO with a
  wrong trailer is not signed. Both fail with a "checksum mismatch" error (#46); repack the PBO
  (`dayzmake pack`/`build`) before signing. BI's `DSCheckSignatures` trusts the stored trailer, `dayzmake verify` does
  not. `inspect` and `unpack` still read such files.
- `dayzmake cat` on an entry that is not in the PBO now exits 1 with an error (it used to exit 0 and print
  `not found`).
- `x = ;` (or a value macro that expands to nothing) now raises the `empty-value` warning; the value is still
  stored as `""` (#19).
- `build .` (and a symlinked addon folder) without `$PBOPREFIX$` uses the folder's name as the prefix instead of
  failing with "Invalid addon directory" (#11).
- Preprocessor parse errors report 1-based line numbers (#12).
- Unpacking a PBO skips entry names with any control character (C1 included), `..` or drive-letter components or
  an empty component (`unsafe-path` warning); a leading separator is stripped instead (`\scripts\x.c` is written as
  `scripts/x.c`, `leading-separator` warning). Modifying a PBO rejects such names. The API index (`api`) is more
  lenient: an entry with a leading or trailing separator is indexed under its normalised name instead of being
  skipped (#13, #21).
- Rewriting a read PBO keeps the packing method of entries it does not know (#14).
- Names, paths and values from untrusted files are shown with control characters escaped in errors, warnings and
  `inspect` listings. `derapify` refuses a class or entry name that cannot be written as config text (#15, #22, #26,
  #28).
- Writing a P3D rejects an inconsistent model (bad selection size, vertex index out of range, a face without 3 or 4
  vertices, a NUL in a name) before the first byte is written; the error names the LOD index (#16).
- A string with an embedded NUL fails rapifying with an error naming the config entry, instead of writing a corrupt
  file (#23).
- Proton binarizing rejects a `$PBOPREFIX$` that would leave its sandbox (#17).
- Output files (`build`, `pack`, `rapify`, `binarize`, `keygen`, ...) are replaced atomically: a failed command
  keeps the old target, an existing target keeps its permissions (with `--force` a read-only target is replaced on unix and stays
  read-only; Windows refuses it and leaves it intact), a symlink is written through, and a device, FIFO
  or pipe (`/dev/null`, `/dev/stdout`, and on Windows `NUL`, `CON`, ...) is written in place. A failure to create the temporary file names the
  directory (#18, #25).
- `build` never packs its own output: the target and its temporary file are left out when they lie inside the
  source folder (#24). The same holds for `pack` and `build` with stdout redirected into the source folder
  (`dayzmake pack m > m/out.pbo`) (#38).
- The `api` warning for a mod with an unsafe prefix shows the prefix escaped once, not twice (#31).
- `keygen` creates the private key readable by its owner only (`0600`) (#20).
- `build` and `pack` skip FIFOs, devices and sockets in the source folder (`unsupported-file` warning, no more hanging
  on a FIFO) and files whose names are unsafe as PBO entry names (`unsafe-path` warning); `-x` excludes apply first.
  Names that collide (case-insensitively, for example `config.cpp` and `config.bin`) give a `duplicate-entry`
  warning; the first in sorted order wins, except that an entry generated from source (the rapified `config.cpp`, a
  `.p3do` packed as `.p3d`) wins over a plain `config.bin` or `.p3d` of the same name (#35). An unreadable source file, such as a dangling symlink, is named in the
  error (#27, #30, #32, #33, #35).
- `build` matches the model extensions `.p3d`, `.rtm` and `.p3do` case-insensitively (`N.P3D` is binarized like
  `n.p3d`; `xp3d` is not a model) (#34).

<!-- ANCHOR_END: changes -->
## Building
<!-- ANCHOR: building -->

To build dayzmake, you need `cargo`, the package manager of Rust. You do not need system libraries. All code,
also the RSA code for `sign` and `keygen`, is pure Rust.
To compile and run dayzmake, use:

```
cargo run
```

To build a release, use:

```
cargo build --release
```

<!-- ANCHOR_END: building -->
## Verifying downloads
<!-- ANCHOR: verifying -->
Every release lists `SHA256SUMS` and `SHA512SUMS` of its archives, each with a detached GPG signature
(`SHA256SUMS.asc`, `SHA512SUMS.asc`). The signing key is

```
dayzmake release signing key (https://github.com/bzed/dayzmake)
ed25519, expires 2029-11-15
6624 41B3 6A57 85AD 18FB  8667 DF75 3D99 D064 EB7E
```

The public key is a release asset (`dayzmake-release-key.asc`). It is also published at
<https://bzed.github.io/dayzmake/release-key.asc>. Get it from the site or from a release. Before you trust it,
compare its fingerprint with the fingerprint above and with the fingerprint in `AGENTS.md` of the repository.

Download the archive you want, the checksum files and the key. Use the release page or the GitHub CLI. Without a
tag, the GitHub CLI downloads the latest release:

```
gh release download -R bzed/dayzmake -p '*debian-trixie*' -p 'SHA*' -p 'dayzmake-release-key.asc'
```

On Linux or macOS, run these commands in the folder with the downloaded files. The Linux archive has a name like
`dayzmake-v3.6.0-debian-trixie-x86_64.tar.gz`:

```
gpg --import dayzmake-release-key.asc
gpg --fingerprint 662441B36A5785AD18FB8667DF753D99D064EB7E
s=$(gpg --status-fd 1 --verify SHA256SUMS.asc SHA256SUMS 2>/dev/null)
[ "$(grep -c '^\[GNUPG:\] NEWSIG' <<<"$s")" = 1 ] &&
  grep -q '^\[GNUPG:\] GOODSIG DF753D99D064EB7E ' <<<"$s" &&
  grep -q '^\[GNUPG:\] VALIDSIG 662441B36A5785AD18FB8667DF753D99D064EB7E ' <<<"$s" &&
  ! grep -Eq '^\[GNUPG:\] (EXPSIG|EXPKEYSIG|REVKEYSIG|BADSIG|ERRSIG) ' <<<"$s" &&
  echo 'signature OK'
sha256sum -c --ignore-missing SHA256SUMS
```

The check must print `signature OK`. Do not trust the `Good signature` text or the exit status of a plain
`gpg --verify`. For a signature of a key that has expired since, gpg prints that text and exits with 0. Only the
`GOODSIG` status line means that the signature is good and that its key is not expired and not revoked. `VALIDSIG`
names the key that made the signature. The check also demands that the file has exactly one signature. It demands
that no `EXPSIG`, `EXPKEYSIG`, `REVKEYSIG`, `BADSIG` or `ERRSIG` line appears. Thus a second, bad signature cannot
hide behind a good one.

gpg gives a warning that the key is not certified with a trusted signature. This warning is normal until you sign
the key yourself. The check ignores it, because the fingerprint is what counts.

`sha256sum -c --ignore-missing` checks the archives that you downloaded and ignores the other archives. On macOS,
use `shasum -a 256 -c --ignore-missing`. `SHA512SUMS` works in the same way with `sha512sum`.

On Windows, use PowerShell with [Gpg4win](https://www.gpg4win.org/) installed. Check the signature, and compare the
hash of your download with its line in `SHA256SUMS`:

```
gpg --import dayzmake-release-key.asc
$s = @(gpg --status-fd 1 --verify SHA256SUMS.asc SHA256SUMS 2>$null)
(@($s | Select-String -Pattern '^\[GNUPG:\] NEWSIG').Count -eq 1) -and
  [bool]($s | Select-String -Quiet -Pattern '^\[GNUPG:\] GOODSIG DF753D99D064EB7E ') -and
  [bool]($s | Select-String -Quiet -Pattern '^\[GNUPG:\] VALIDSIG 662441B36A5785AD18FB8667DF753D99D064EB7E ') -and
  -not ($s | Select-String -Quiet -Pattern '^\[GNUPG:\] (EXPSIG|EXPKEYSIG|REVKEYSIG|BADSIG|ERRSIG) ')
$file = 'dayzmake-v3.6.0-windows-x86_64.zip'
$expected = ((Select-String -SimpleMatch $file SHA256SUMS).Line -split '\s+')[0]
(Get-FileHash -Algorithm SHA256 $file).Hash -eq $expected.ToUpper()
```

The signature check and the last line must each print `True`.

<!-- ANCHOR_END: verifying -->

## Testing
<!-- ANCHOR: testing -->

Unit tests:

```
cargo test
```

The end-to-end DayZ test harness builds a small test mod, binarizes it, packs
it into a PBO and signs it. Then it starts a local DayZ server (Steam app 223350, plus
app 1042420 with `--both`) to show that the mod loads and runs:

```
testharness/run.sh --both
```

See [testharness/README.md](https://github.com/bzed/dayzmake/blob/main/testharness/README.md) for details.

<!-- ANCHOR_END: testing -->
## Usage

```
dayzmake

Usage:
    dayzmake rapify [-v] [-f] [-w <wname>]... [-i <includefolder>]... [<source> [<target>]]
    dayzmake preprocess [-v] [-f] [-w <wname>]... [-i <includefolder>]... [<source> [<target>]]
    dayzmake derapify [-v] [-f] [-d <indentation>] [<source> [<target>]]
    dayzmake binarize [-v] [-f] [-w <wname>]... <source> <target>
    dayzmake build [-v] [-f] [--proton-binarize] [--check-models] [-w <wname>]... [-i <includefolder>]... [-x <excludepattern>]... [-e <headerext>]... [-k <privatekey>] [-s <signature>] <sourcefolder> [<target>]
    dayzmake pack [-v] [-f] [-x <excludepattern>]... [-e <headerext>]... [-k <privatekey>] [-s <signature>] <sourcefolder> [<target>]
    dayzmake inspect [-v] [--json] [<source>]
    dayzmake unpack [-v] [-f] [--use-prefix] [-x <excludepattern>]... [--only <pattern>]... <source> <targetfolder>
    dayzmake extract [-v] [-f] [--derapify] [--only <pattern>]... [-x <excludepattern>]... <source> <targetfolder>
    dayzmake cat [-v] [-f] <source> <filename> [<target>]
    dayzmake keygen [-v] [-f] <keyname>
    dayzmake sign [-v] [-f] [--v2] <privatekey> <pbo> [<signature>]
    dayzmake paa2img [-v] [-f] <source> <target>
    dayzmake img2paa [-v] [-f] [-c] [-t <paatype>] <source> <target>
    dayzmake verify [-v] <publickey> <pbo> [<signature>]
    dayzmake api class [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--inherited] [--mods-only] [--json] <name>
    dayzmake api find [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--class <class>] [--json] <regex>
    dayzmake api sub [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--all] [--json] <name>
    dayzmake api enum [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--json] <name>
    dayzmake api chain [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--json] <name>
    dayzmake api src [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--cat] [--context <n>] [--lines <a-b>] [--json] <name>
    dayzmake api grep [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--max <n>] [--ignore-case] [--json] <regex>
    dayzmake api defines [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--json] [<regex>]
    dayzmake api config [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--json] <path>
    dayzmake api update [-v] [--experimental] [--dayz <dir>] [-m <mods>]
    dayzmake api mods [-v] [--experimental] [--dayz <dir>] [--json]
    dayzmake model check [-v] [--json] [--require-lod <lod>]... [--profile <profile>] [--config <file>] <model>...
    dayzmake model diff [-v] [--json] [--tolerance <m>] <a> <b>
    dayzmake model edit [-v] [-f] [--from-blender] [--remove-proxy <name>]... [--scale <factor>] [--rotate <axis=degrees>]... [--move <x,y,z>] [--only-lod <lod>]... [--only-selection <name>] [--weighted] [--double-sided] [--triangulate] [--remove-property <name>]... [--property <name=value>]... [--property-lod <lod>] [--add-box <lod=x,y,z;x,y,z>]... [--box-material <path>] [--copy-lod <source=target>]... [--material <path>] [--mass <kg>] [--memory-point <name=x,y,z[;x,y,z]>]... [--move-proxy <name=x,y,z>]... [--turn-proxy <name=fx,fy,fz;ux,uy,uz>]... [--add-proxy <model=x,y,z>]... <source> <target>
    dayzmake model export [-v] [-f] [--lod <lod>]... [--no-proxies] <source> [<target>]
    dayzmake model import [-v] [-f] <source> <target>
    dayzmake model info [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--at <x,y,z>] [--yaw <degrees>] [--only <pattern>]... [--json] <name>
    dayzmake model render [-v] [-f] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--view <view>] [--turn <degrees>] [--background <colour>] [--size <px>] <name> <target>
    dayzmake model plan [-v] [-f] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--cut <m|all>] [--size <px>] [--background <colour>] <name> <target>
    dayzmake model sheet [-v] [-f] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--all] [--threads <n>] <folder> [<name>]...
    dayzmake model serve [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--all] [--threads <n>] [--listen <address>] [--interval <s>] [<name>]...
    dayzmake model find [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--json] [--all] [--regex <regex>] [--min-size <WxHxL>] [--max-size <WxHxL>] [--source <name>] [<word>]...
    dayzmake navmesh probe [-v] [--json] [--server <host>] [--tile <x,z>]
    dayzmake navmesh generate [-v] [-f] [--server <host>]... [--capture <dzgeo>] [--record <dzgeo>] [--range <x0,z0,x1,z1>] [--base <nm>] [--skip-existing] [--checkpoint <n>] [--threads <n>] [--connections <n>] [--sea-level <m>] [--doors <state>] [--no-links] [--no-island-filter] [--seed <x,y,z>] <target>
    dayzmake navmesh info [-v] [--json] [--tiles] <source>
    dayzmake mcp [-v]
    dayzmake (-h | --help)
    dayzmake --version

Commands:
    rapify      Preprocess and rapify a config file.
    preprocess  Preprocess a file.
    derapify    Derapify a config.
    binarize    Binarize a file using BI's binarize.exe (Windows; on Linux through Proton).
                The model's folder is the addon and its name the prefix; use build
                for models whose textures are referenced by a longer prefix.
    build       Build a PBO from a folder.
    pack        Pack a folder into a PBO without any binarization or rapification.
    inspect     Inspect a PBO and list contained files, or a model (MLOD/ODOL v53-v56) and
                show its format, version, LODs, textures, materials, selections, mass,
                proxies and (MLOD only) memory points.
    unpack      Unpack a PBO into a folder.
    extract     Unpack every PBO of a DayZ install (with its maps), a mod folder or a single PBO into one tree by prefix,
                optionally derapified, with a prefix -> PBO map (pbo-map.tsv).
    cat         Read the named file from the target PBO to stdout.
    keygen      Generate a keypair with the specified path (extensions are added).
    sign        Sign a PBO with the given private key.
    verify      Verify a PBO's signature with the given public key.
    paa2img     Convert a PAA file to a standard image format (e.g. PNG).
    img2paa     Convert a standard image file to PAA.
    api         Query the DayZ script API from the installed scripts.pbo (vanilla) and,
                with -m, from mods: class, find, sub, enum, chain, src, grep, defines, update;
                config looks up a config class (inheritance chain, resolved properties);
                mods lists the installed mods.
    model       The size, the ground, the placement height, the pictures and the floor plans of
                models: info, render and plan for one class, model path or .p3d file, find to
                search all models of the game and of the mods. sheet writes a catalogue of
                models as web pages into a folder. serve keeps that catalogue current and serves it
                over HTTP, read-only. check finds the faults of MLOD
                models (files or folders) and diff lists what is different between two of them.
                edit changes one of them: its proxies, faces, mass and memory points. export
                writes one as JSON, or one LOD of it as a GLB file, and import makes a model from
                JSON. check, diff, edit, export and import need no DayZ install.
    navmesh     Generate DayZ navigation meshes (.nm) from a running DayZDiag navmesh data server
                or from a capture: probe shows the server's world parameters, generate builds the
                mesh, info summarises a .nm file.
    mcp         Run an MCP server on stdin/stdout (tools for the API index, the file commands and navmeshes).

Options:
    -v --verbose                Enable verbose output.
    -f --force                  Overwrite the target file/folder if it already exists.
    -w --warning <wname>        Warning to disable
    -i --include <includefolder>    Folder to search for includes; the CWD is only checked directly.
    -x --exclude <excludepattern>   Glob pattern to exclude from PBO.
                                      For unpack and extract: pattern of entries to leave out (matched against the
                                      entry path).
    -d --indent <indentation>   String to use for indentation. 4 spaces by default.
    -e --headerext <headerext>  Extension to add to PBO header as "key=value".
    -k --key <privatekey>       Sign the PBO with the given private key.
    -c --compress               LZO-compress DXT mipmaps wider than 128 px (always done; kept for compatibility).
    -t --type <paatype>         PAA compression type (e.g. dxt1, dxt5). [default: dxt5]
    -s --signature <signature>  Signature path to use when signing the PBO.
    --v2                     Generate an older v2 signature.
    --use-prefix                unpack: extract into <targetfolder>/<prefix>/.
    --only <pattern>            unpack, extract: write only the entries that match a pattern (-x wins).
                                model info: show only these sections, separated by commas: memory-points,
                                animations, doors, proxies, slots, seats, proxy-placements, ground,
                                placement, parts, roadway-heights, classes or properties. Repeat it to add
                                sections.
    --derapify                  extract: write every rapified .bin as a .cpp of the same name.
    --proton-binarize           Linux: binarize .p3d/.rtm with DayZ Tools' binarize.exe under Proton.
    --tolerance <m>             model diff: the largest difference of points, normals, UVs, masses and
                                animation points that are equal; 0 compares exactly; 0.00001 without it.
    --from-blender              model edit: convert the axes of Blender to the axes of DayZ. The edits run
                                in the order of the usage line.
    --remove-proxy <name>       model edit: remove the proxy with this selection name from all LODs.
    --scale <factor>            model edit: scale the model around its zero; the factor is above 0.
    --rotate <axis=degrees>     model edit: turn the model around its zero; the axis is x, y or z, and
                                the degrees are finite: y=90 takes +z to +x, x=90 takes +y to +z and
                                z=90 takes +x to +y.
    --move <x,y,z>              model edit: move the model in metres, after the scale and the turns.
    --only-lod <lod>            model edit: the LODs of the movement, by index, name or kind; all LODs
                                without it.
    --only-selection <name>     model edit: only the points of this selection move.
    --weighted                  model edit: a point of the selection goes the share of its weight of
                                the way.
    --double-sided              model edit: give each face of the visual LODs a twin.
    --triangulate               model edit: split the quads of all LODs into triangles.
    --remove-property <name>    model edit: remove this property from the LODs of --property-lod,
                                or else from the Geometry LOD.
    --property <name=value>     model edit: set the property in the LODs of --property-lod, or else in
                                the Geometry LOD.
    --property-lod <lod>        model edit: the LODs of --property and --remove-property, by index, name
                                or kind; the Geometry LOD without it.
    --add-box <lod=x,y,z;x,y,z>  model edit: add a box as a component to the first LOD of this kind,
                                or to a new one at the end; <lod> is geometry, view-geometry or
                                fire-geometry, and the corners are x,y,z;x,y,z or visual for the box
                                of the first visual LOD.
    --box-material <path>       model edit: the material of the faces of the new boxes.
    --copy-lod <source=target>  model edit: copy the first LOD of this kind to a LOD of another kind;
                                <source> and <target> are geometry, view-geometry or fire-geometry,
                                and they differ. The copy has the points, faces, normals and tags of
                                the source, without its mass and its "class" property. A target LOD
                                that has faces is an error. It runs after --add-box.
    --material <path>           model edit: the material of the faces of the copied LODs that have
                                none. It never goes on a proxy triangle.
    --mass <kg>                 model edit: the mass of the Geometry LOD; removes the masses of the
                                others.
    --memory-point <name=x,y,z[;x,y,z]>
                                model edit: set the points of a selection, one position x,y,z for each
                                point, separated by ";"; makes the Memory LOD if necessary.
    --move-proxy <name=x,y,z>   model edit: move the proxy with this selection name to this position in
                                each LOD that has it. Its axes and its size stay.
    --turn-proxy <name=fx,fy,fz;ux,uy,uz>
                                model edit: turn the proxy with this selection name in each LOD that has
                                it. Its z axis points along fx,fy,fz and its y axis is as near to
                                ux,uy,uz as possible. Its position and its size stay.
    --add-proxy <model=x,y,z>   model edit: add a proxy of a model to all visual LODs, with the axes of
                                the model or with two directions after the position:
                                model=x,y,z;fx,fy,fz;ux,uy,uz.
    --lod <lod>                 model export: the LODs to write, by index, name or kind; all LODs
                                without it, or the first visual LOD of a GLB file. A value that
                                names no LOD is an error. A GLB file has one LOD, so more than one
                                LOD is an error too.
    --no-proxies                model export: leave out the proxies. A JSON export is then partial,
                                and `model import` refuses it.
    --check-models              build: warn about the faults of the MLOD models, as `model check` finds them.
    --require-lod <lod>         model check: a LOD that each model must have; a missing one is an error:
                                visual, view-gunner, view-pilot, view-cargo, shadow-volume, geometry,
                                memory, land-contact, roadway, paths, hit-points, view-geometry or
                                fire-geometry.
    --profile <profile>         model check: also use the rules for a kind of model: vehicle.
    --config <file>             model check: the config.cpp of the vehicle, for the slots of its
                                wheels. Needs --profile vehicle.
    --experimental              api, model: use the experimental branch instead of stable.
    --dayz <dir>                api, model: DayZ client/server directory (uses <dir>/dta/scripts.pbo).
    -m --mod <mods>             api, model: also query mods, comma separated: cf, cot, dabs, expansion, aliases
                                (those four, if installed), all (every installed mod with scripts; the
                                first run can take a while: each mod is indexed once, then cached), a
                                workshop id, a mod name or @dir name (see `api mods`) or a directory.
                                Without -m only vanilla is queried.
    --refresh                   api, model: rebuild the cached index. model render, sheet, serve: also draw
                                the pictures again.
    --max <n>                   api: print at most n lines (or JSON items). model: show at most n
                                      results, or n items of each list. [default: 120]
    --inherited                 api class: also show the base classes.
    --mods-only                 api class: show only what the mods declare.
    --class <class>             api find: search only the members of this class or enum.
    --all                       api sub: include indirect subclasses. model find: also list the classes
                                      that cannot be placed (scope 0 or missing). model sheet, serve: all models,
                                      not only the buildings.
    --regex <regex>             model find: a regular expression on the names, folders and descriptions.
    --min-size <WxHxL>          model find: the smallest width, height and length in metres; an empty
                                      part is no limit (x2x limits the height).
    --max-size <WxHxL>          model find: the largest width, height and length.
    --source <name>             model find: only vanilla or one mod.
    --at <x,y,z>                model info: the position of the object in the world, in metres. The answer
                                then also gives the world place of the memory points and the doors.
    --yaw <degrees>             model info: the turn of the object around the vertical axis, in degrees
                                clockwise seen from above. 0 without it; it needs --at.
    --view <view>               model render: one view (front, side, top or angled) in place of the
                                      sheet of all four.
    --turn <degrees>            model render: turn the camera around the vertical axis, clockwise seen
                                      from above. 180 shows the back. Only the angled view takes an
                                      angle that is not a multiple of 90.
    --cut <m|all>               model plan: the height over the zero of the model at which the walls
                                      are cut, -1000 to 1000 m, or all for one plan for each storey.
                                      Without it, 1.2 m over the lowest floor of the model. One plan
                                      for each storey writes <stem>-storey-<n>.<extension>.
    --background <colour>       model render, model plan (.png only): light or dark; light without it.
                                      model render: dark gives a black page with white labels, for an
                                      object with white parts.
    --size <px>                 model render, model plan (.png only): the width and height of the
                                      picture, 64 to 4096; 1024 without it.
    --ignore-case               api grep: match case-insensitively.
    --cat                       api src: print the full source files.
    --context <n>               api src: print n lines around each declaration, with line numbers.
    --lines <a-b>               api src: print lines a to b of each file, with line numbers.
    --json                      api, model, navmesh probe, navmesh info: print JSON instead of text.
    --server <host>             navmesh: data server, host or host:port (port 36533 by default, host 127.0.0.1).
                                A refused or reset connection is retried five times, 1, 2, 3 and 4 s apart.
                                generate: repeatable; each server gets its own connection.
    --tile <x,z>                navmesh probe: also fetch tile x,z and summarise it.
    --capture <dzgeo>           navmesh generate: read the tiles from a capture file instead of a server.
    --record <dzgeo>            navmesh generate: write the fetched tiles to a capture file.
    --range <x0,z0,x1,z1>       navmesh generate: tile range to build (inclusive, clamped to the world).
    --base <nm>                 navmesh generate: patch the new tiles into this existing mesh.
    --skip-existing             navmesh generate: leave out the tiles that --base already has.
    --checkpoint <n>            navmesh generate: save the target after every n finished tiles (0: off).
    --threads <n>               navmesh generate: builder threads, at most 256 (default: cores - 1, at least 1).
                                model sheet, serve: threads that read and draw (default: 4, or the number of
                                processors when that is smaller).
    --listen <address>          model serve: the IP address and port to listen on; 127.0.0.1:8765 without
                                it. Port 0 takes a free port.
    --interval <s>              model serve: seconds between two checks for changed files, at least 5; 60
                                without it.
    --connections <n>           navmesh generate: connections to the data servers, at most 256 (default: one per server).
    --sea-level <m>             navmesh generate: sea level in metres instead of the server's deep sea height.
    --doors <state>             navmesh generate: door state baked into the mesh: closed (default), open or enabled.
    --no-links                  navmesh generate: no jump, climb or ladder links.
    --no-island-filter          navmesh generate: do not flag polygons that the seed cannot reach.
    --seed <x,y,z>              navmesh generate: island filter seed instead of the world's seed position.
    --tiles                     navmesh info: one line per tile.
    -h --help                   Show usage information and exit.
       --version                Print the version number and exit.
```

See `dayzmake --help` for more.

`build` and `pack` pack only regular files and links to them. They skip the files that `-x` excludes, without a message.
They skip a file whose name is not valid as a PBO entry name (not UTF-8, control characters, `:`, a Windows device
name) and give an `unsafe-path` warning. They skip FIFOs, devices and sockets and give an `unsupported-file` warning.

Entry names compare case-insensitively. Two files can map to the same name: `A.txt` and `a.txt`, or `config.cpp` and
`config.bin` in `build` (there the `.cpp` becomes `config.bin`). Then the first file in sorted order is packed. The
other file is skipped with a `duplicate-entry` warning that names both files. An entry that is generated from source
(the rapified `config.cpp`, a `.p3do`) wins over a plain `config.bin` or `.p3d` of the same name.

Model extensions (`.p3d`, `.rtm`) are matched case-insensitively. `.p3do` files are packed as `.p3d`. If `m.p3d` and
`m.p3do` collide, dayzmake reports it and the `.p3do` wins. A file that cannot be opened or read fails the build with
an error that names the file.

## Using dayzmake-core as a library
<!-- ANCHOR: library -->

The code for the file formats is in the [`dayzmake-core`](https://crates.io/crates/dayzmake-core) crate
(`crates/dayzmake-core`). It handles PBO, configs, P3D models (MLOD and ODOL), PAA, `.rvmat` materials, BI keys and
signatures, and navigation meshes (`.nm`, with their generator). The module `building` gets the outline, the
entrances and the kind of building models. The module `sheet` (features `index` and `render`) gives the data of a
catalogue of models: one record and six pictures for each model. The crate has no CLI dependencies. It never prints.
Warnings go to a `WarningSink` that you provide, so you can safely use it from many threads.

```
cargo add dayzmake-core
```

Features: `sign` (BI keys and signatures), `image` (PAA from and to images), `navmesh` (the navmesh generator:
the data-server client, the tile builder and the `.nm` reader and writer), `navmesh-testing` (the fake data
server and the synthetic world for tests), `index` (the config index, the file index, the stringtables, mod
discovery and the Steam lookup), `render` (pictures of models, drawn on the processor), `p3d-json` (MLOD models
as JSON) and `no-replace` (a rename that does not replace the target). `sign`, `image` and `navmesh` are on by
default; `navmesh-testing`, `index`, `render` and `p3d-json` are off by default. `no-replace` is on with `navmesh`.
`default-features = false` builds without the default features. The
[API documentation](https://docs.rs/dayzmake-core) has a complete example (key, PAA, pack, sign, verify).
The licence is GPL-2.0-or-later, so GPLv3 and AGPLv3 projects can link it. `dayzmake-core` has its own version
number, independent of the CLI.

<!-- ANCHOR_END: library -->
## Script API index

`dayzmake api` answers questions about the DayZ script API from the installed game. It does not extract anything.
It knows classes, members, enums, base class chains, the place of a declaration and compile-time defines.

```
dayzmake api class PlayerBase --max 40        # members of a class
dayzmake api class PlayerBase --inherited     # with its base classes
dayzmake api find GetGroup -m cf              # regex over members, classes and enum items
dayzmake api sub ManBase --all                # subclasses
dayzmake api enum EStatLevels
dayzmake api chain PlayerBase
dayzmake api src AIAgent                      # file and line of every declaration
dayzmake api src AIAgent --cat                # the full source files
dayzmake api src AIAgent --context 5          # five lines around each declaration
dayzmake api grep 'GetGame\(\)\.GetMission\(\)'   # call sites: a text search over the script bodies
dayzmake api defines [regex]
dayzmake api config CfgVehicles/Hatchback_02   # a config class: chain, resolved properties, subclasses
dayzmake api update                           # rebuild the cache now
```

- **Branch:** the default is stable. Use `--experimental` for the experimental branch. The two branches have separate
  indexes and caches. dayzmake finds the install through Steam. It checks `STEAM_ROOT` first. On Windows it then
  checks the `SteamPath` of the registry, `%ProgramFiles(x86)%\Steam` and `%ProgramFiles%\Steam`. `--dayz <dir>` names
  a DayZ client or server directory (`<dir>/dta/scripts.pbo`) and skips the Steam search.
- **Mods:** without `-m`, dayzmake queries only vanilla. These values of `-m` add mods: `-m cf,cot` (aliases `cf`,
  `cot`, `dabs`, `expansion`), a Steam workshop id, a mod name (`meta.cpp` name or `@dir`, see `dayzmake api mods`)
  or a mod directory. `-m aliases` means the four aliases that are installed. `-m all` means every installed mod that
  has scripts (`api config` also counts a mod that has only a config). The first run indexes each mod once. This can
  take a while. Later runs use the cache. A mod contributes the scripts of every `addons/*.pbo` (the `.c` files, with
  the `defines[]` of its `config.cpp`/`config.bin`). Dayzmake tags results from several indexes with the index name.
- **Output:** text, at most `--max` lines (default 120). `--json` prints JSON instead (errors stay on stderr as
  text). `-v` first prints one `# <index>: <build>` line for each index.
- **Cache:** one JSON file for each index in `$DAYZMAKE_CACHE`, else `$XDG_CACHE_HOME/dayzmake/api`, else
  `~/.cache/dayzmake/api` (Windows: `%LOCALAPPDATA%\dayzmake\api`). dayzmake rebuilds it automatically when the size
  or modification time of a PBO changes, or when the index format changes. `--refresh` forces a rebuild. dayzmake
  replaces a corrupt file. The file also keeps the warnings of the build, and each query that uses the file gives
  them again (at most 100 of each name in a file). If dayzmake cannot find or write the cache (read-only directory, no `HOME`), it gives a
  warning (`api-cache`). The query still runs on the index that dayzmake just built.
- PBO contents are untrusted. dayzmake skips entries and prefixes with unsafe paths and gives a warning. It does not
  extract anything to disk.

## Sizes and placement of objects

`dayzmake model check <file or folder>` finds the faults of your editable models (see
[Inspecting models](#inspecting-models-and-checking-their-textures)). The commands `info`, `find`, `render`, `plan`,
`sheet` and `serve` of `dayzmake model` answer three questions about objects: how large is it, how does it look, and
at which height do I place it? They read the models of the game and, with `-m`, of mods. The first run builds a
cache; later runs are quick.

```
dayzmake model info Land_Wall_Gate_Wood1      # size, ground, placement height, memory points, animations
dayzmake model find wall gate wood            # search by words
dayzmake model find --max-size x1.5x --regex fence   # search by size
dayzmake model render Land_Wall_Gate_Wood1 gate.png  # a picture with front, side, top and angled views
dayzmake model plan Land_House_2W03 house.svg        # the floor plan with doors and openings
dayzmake model plan --cut all Land_House_2W03 house.svg  # one plan for each storey
dayzmake model sheet catalogue                       # a catalogue of the buildings as web pages
dayzmake model serve                                 # the same catalogue at http://127.0.0.1:8765/
```

The size, the ground and `model find` include the fixed parts of an object. Attachment slots and the seats of
vehicles are empty on a new object, so they do not count. The game turns an object of some
class names by 180 degrees, for example of the vehicles. `model info` then gives x and z in the axes of the game,
and says so.

The picture shows the parts that `model info` measures, with the textures of the class. It has a metre grid and the
ground line at the zero of the author. `--view` gives one view, `--size` its size in pixels. `--turn 180` shows the
back and the other side. `--background dark` gives a black page, on which white parts are easier to see. The picture
of a class has the axes of the game, so a turned class is drawn turned, and the command says so. Attachment slots and seats are
empty; the command says how many attachment slots. Macro maps are not applied, so some vehicle parts look white.

`model plan` draws the view from above into an SVG or PNG file, by the extension of the target. It has the floors, the
walls cut 1.2 m over the lowest floor (`--cut`), the zero of the author, and for a building its doors and openings.
`--cut all` draws one plan for each storey, with the cut 1.2 m over the floor of that storey, and writes
`<stem>-storey-<n>.<extension>` for each of them. An outside door has a
filled arrow outwards, an opening a hollow arrow, each with the height of the sill. For a model that is no building, the
command says that it does not search doors. A model of the game can have a shipped correction of its doors, category,
style or storeys, and the command says so in a `Corrected:` line. `--cut` changes only the cut walls, the floors of
the storey and the inner doors. A `.p3d` file, editable (MLOD)
or binarized, needs no DayZ install. So you can check a house before you binarize it.

`model sheet` writes a catalogue into a folder: one floor plan for each storey, six pictures, the sizes and the doors
of each model, as web pages that work from disk. Without a name it takes the buildings; names select exactly these models,
and `--all` takes all. A folder with an earlier sheet needs `-f`, and the command then replaces and removes only the
files of that sheet.

`model serve` serves the same catalogue at `http://127.0.0.1:8765/` (`--listen`) and keeps it current. It checks the
files of the game and of the mods every 60 s (`--interval`). A first version has the stored pictures only; the others
follow while it draws them. The server only reads. It has no TLS and no login, so put a reverse proxy in front of it
if others are to see it. The guide [A catalogue of models](https://bzed.github.io/dayzmake/guides/model-catalogue.html)
shows how to run it as a service, how to publish it and how much disk and memory it needs.

`To place:` gives `y = ground + n` for each way of placing the object. A class name, a model path and the world file
differ, and `model info` names them. All lengths are in metres. `--json` gives all values unrounded.

## MCP server

`dayzmake mcp` runs a [Model Context Protocol](https://modelcontextprotocol.io) server on stdin/stdout
(newline-delimited JSON-RPC, tools only). To register it with Claude Code, run:

```
claude mcp add dayzmake -- dayzmake mcp
```

Tools:

- `api_class`, `api_find`, `api_subclasses`, `api_enum`, `api_chain`, `api_source`, `api_grep`, `api_defines`,
  `api_config`, `api_update`, `api_mods`: the script API index (see above). All tools but `api_grep` and `api_mods` take
  `mods`, `experimental`, `dayz` and `refresh`. `api_grep` takes the same arguments without `refresh` (it reads the
  PBOs and builds no index). `api_mods` takes `experimental`, `dayz` and `json`. The queries also take `json`. All
  queries but `api_chain` take `max` (default 120). `api_update` takes neither. Without `mods`, the tools query only
  vanilla. No tool uses `all` as default. The first `mods=all` run builds the caches and can take a while.
  `api_update` with `mods=all` warms the script indexes.
- `model_info`, `model_find`: `dayzmake model info` and `find` (see above). They take `mods`, `experimental`, `dayz`,
  `refresh`, `json` and `max`.
- `model_check`: `dayzmake model check`. It takes `paths` (files or folders), `json`, `notes`,
  `require_lods`, `profile`, `config`, `offset` and `length`. It fails when it checked no model, or when it did not
  check a file or a folder that you named. A missing LOD is a finding, so it does not fail the call; a name in
  `require_lods` that is no LOD kind, a name in `profile` that is no profile, and `config` without `profile` `vehicle`
  do.
- `model_diff`: `dayzmake model diff`. It takes `a`, `b`, `tolerance`, `json`, `offset` and `length`.
- `model_edit`: `dayzmake model edit`. It takes `source`, `target`, `force`, `from_blender`, `remove_proxies`,
  `scale`, `rotate`, `move`, `only_lods`, `only_selection`, `weighted`, `double_sided`, `triangulate`,
  `remove_properties`, `properties`, `property_lod`, `add_boxes`, `box_material`, `mass`, `memory_points`,
  `move_proxies`, `turn_proxies` and `add_proxies`.
- `model_export`: `dayzmake model export`. It takes `source`, `target`, `force`, `lods` and `no_proxies`. Without
  `target`, the JSON is the result, and a JSON text of more than 200 000 bytes is an error. `lods` and `no_proxies`
  write a partial export. A `target` with the ending `.glb` gets a GLB file of one LOD instead of the JSON.
- `model_import`: `dayzmake model import`. It takes `source`, `target` and `force`.
- `model_render`: `dayzmake model render`. It returns the picture as MCP image content and the path of its file. It
  takes `name`, `target`, `view`, `turn`, `background`, `size`, `force`, `mods`, `experimental`, `dayz` and `refresh`.
- `model_plan`: `dayzmake model plan`. It returns the plan as MCP image content. A `target` also writes it to a `.svg`
  or `.png` file. It takes `name`, `target`, `cut`, `background`, `size`, `force`, `mods`, `experimental`, `dayz` and
  `refresh`.
- `pbo_inspect`, `pbo_cat`, `pbo_unpack`, `extract`, `pbo_pack`, `pbo_build`, `pbo_sign`, `pbo_verify`, `key_generate`,
  `config_rapify`, `config_derapify`, `config_preprocess`, `paa_to_image`, `image_to_paa`, `binarize`: the file
  commands with the arguments of their CLI counterparts. No tool overwrites a file unless you set `force`.
- `navmesh_probe`, `navmesh_generate`, `navmesh_info`: `dayzmake navmesh probe`, `generate` and `info`. `navmesh_generate`
  reports no progress and returns when the run is over. A whole map takes many minutes (use `range`).

The tools take file paths as given (relative to the working directory of the server). They act with the permissions
of the user who runs the server. They can read and create any file that this user can, and with `force` they can
overwrite it. Register the server only with a client that you trust to do this.

The output is limited to 200 000 bytes. To get the rest, `api_source` (with `cat`), `pbo_cat`, `model_check` and
`model_diff` take `offset` and `length` (bytes). `api_source` also takes `target` to write the files instead. Warnings
come first in the result, so a cut never removes them. A failure is a result with `isError: true`.

## Inspecting models and checking their textures

`dayzmake inspect <file.p3d>` shows the format and version of a model. For an editable MLOD, it also lists the LODs,
textures, materials, properties and selections. Each selection has its numbers of points and faces. It also lists the
total mass of each LOD, the proxies and the memory points. A selection or a mass that `inspect` cannot decode shows
`(unreadable)`. For a binarized ODOL model of version 53 to 56, it lists the skeleton, the bounding box, the centre, the
LODs with vertex and face counts, textures, materials, proxies, properties, selections and animations. The models of the
game are version 56, and many mod models are version 53 to 55. The `Centre:` line gives the offset to the coordinates of
the author (vertex plus centre). A damaged model is an error. For other ODOL versions and for BMTR, `inspect` shows only
the format and version. For ODOL, a note says that dayzmake decodes only versions 53 to 56. If the input has no model
header, `inspect` treats it as a PBO.

`build` checks every MLOD model before it binarizes the model (also without `--proton-binarize`). It warns about
textures and materials that are not in the addon (`missing-texture`, `missing-material`; mute them with `-w`).
`build` looks up references that start with the prefix of the addon in the source folder, and ignores the case.
It checks other references (vanilla `dz\...`, other mods) only if they exist below an `-i` folder or the current
directory. If they do not exist, `build` does not report them, because it cannot know if they are wrong. `build`
skips procedural textures (`#(argb,...)`).

With `--check-models`, `build` also runs `model check` on every MLOD model. Each error and warning of the check
becomes a warning of the build, with the same name, so `-w` mutes it. The notes are left out. The check never stops
the build, and the PBO is the same with and without the option. With a `$NOBIN$` file, `build` still checks the
models, but not their textures.

`dayzmake model check <model>...` finds faults of MLOD models that DayZ does not report: in the structure, the names,
the collision components, the normals and the Memory LOD. It also tells which LODs a model does not have: a missing
visual LOD, Geometry LOD or Memory LOD is a note. `--require-lod` names the LODs that each model must have, and a
missing one of them is an error. `--profile vehicle` adds the rules for a vehicle: the property `class` = `vehicle`, the
four points of a get-in, the selections of the seats, and a warning for an axle with fewer than two points. With
`--config <file>`, it reads the `config.cpp` of the vehicle and tests the selections of its wheel slots against the Fire
Geometry LODs. A `<model>` is a file, or a folder that it searches for `.p3d` files. It prints a line for each error and
warning, and `-v` also prints the notes. The status is 1 when a model has an error, when a name of `--require-lod` is no
LOD kind, when a name of `--profile` is no profile, when `--config` is given without `--profile vehicle`, when a file
cannot be read, and when there is no model to check. `--json` gives all findings. The book describes each rule.

`dayzmake model diff <a> <b>` lists what is different between two MLOD models, one line for each difference.
`--tolerance` (0.00001 without it) applies to points, normals, UVs, masses and the points of animation frames. Two
such numbers are equal when they differ by not more than it. The resolution of a LOD, the time of a frame and the
unused corner of a triangle must be exactly equal. The status is 1 when the models differ, and also when a file
cannot be read.

`dayzmake model edit <source> <target>` changes an MLOD model. Its options convert the axes of Blender
(`--from-blender`), add and remove proxies (`--add-proxy`, `--remove-proxy`), make faces double-sided
(`--double-sided`), split quads (`--triangulate`), remove and set named properties (`--remove-property`,
`--property`), add boxes as collision components (`--add-box`, `--box-material`), copy a collision LOD
(`--copy-lod`, `--material`), and set the mass (`--mass`) and memory points (`--memory-point`). `--property-lod`
names the LODs of the property edits. The edits run in the order of the usage line. A failed edit writes nothing.

`dayzmake model export <source> [<target>]` writes an MLOD model as JSON, to the target or to standard output, for
scripts in any language. `--lod` writes the named LODs only, and `--no-proxies` leaves out the proxies. Such an export
is partial, and `dayzmake model import` refuses it. A target with the ending `.glb` gets a GLB file (binary glTF 2.0)
of one LOD instead, which Blender and other 3D programs open; the file has the axes of glTF, so it shows the model
with its front at +z and its faces out. `dayzmake model import <source> <target>` makes a model from a
whole JSON file again. An unchanged JSON file gives the same model. It gives the same bytes if the source has no bytes
after its last LOD, because the export does not keep them. The JSON text of a model can have at most 512 MiB. A
failed import writes nothing.

## Navigation meshes

`dayzmake navmesh generate` builds the navmesh (`.nm`) of a terrain mod. It asks the navmesh data server of
`DayZDiag_x64.exe` (started with `-server -startNavmeshDataServer`, port 36533) for the geometry of the world, tile by
tile. It builds the mesh with a Rust port of Recast and Detour, including the changes that DayZ made to them. It
writes the file atomically. `navmesh probe` shows the world parameters of a server. `navmesh info` summarises a `.nm`
file.

We compared the builder with the navmeshes that ship with DayZ 1.30, with live `DayZDiag_x64.exe` captures. The
central half of Badlands has 52,441 inner tiles (tiles 49-277). Of these, 52,381 are byte-identical to the shipped
mesh. The other 60 have known causes:

- 44 animated-tower, 8 door-order and 1 tree-obstacle-order tiles, which are data.
- 8 tiles with an off-mesh connection that has a different hide-part membership than in the shipped mesh (#127).
- One tile is in two of these groups.

Five earlier blocks of Livonia and Badlands, including the irrigation tunnels, match on every inner tile. We did not
compare edge tiles, the polygon flags of the island filter, and the polygon link array and its size. See
[Validation](https://bzed.github.io/dayzmake/guides/navmesh.html#validation) in the guide.

```
dayzmake navmesh probe
dayzmake navmesh generate --record mymap.dzgeo mymap.nm
dayzmake navmesh generate --capture mymap.dzgeo --doors open -f mymap-open.nm   # offline, from the recording
dayzmake navmesh generate --base mymap.nm --skip-existing -f mymap.nm           # continue a partial run
dayzmake navmesh info --tiles mymap.nm
```

A run can stop, or tiles can fail to be fetched while none fail to build. Then the run ends with the command that
continues it. The command repeats the options of the first run, but not `--record` (a repeated recording would be
overwritten) and not `--base`. It is quoted for a POSIX shell. In PowerShell and `cmd.exe`, change the quotes.

The same input gives the same bytes for any number of threads and connections. A failed tile does not stop the run
(the file is saved and the exit status is 1). On x86 and x86_64, the generator uses the same approximate reciprocal
square root as DayZ. Other processors (and Intel versus AMD) can classify a slope that is almost exactly the maximum
slope in a different way.

The guide explains the work for a terrain mod, with DayZDiag under Windows and Proton:
<https://bzed.github.io/dayzmake/guides/navmesh.html>. The reference is at
<https://bzed.github.io/dayzmake/reference/navmesh.html>.

<!-- ANCHOR: thirdparty -->
## Third-party code

The `navmesh` module of `dayzmake-core` contains Rust ports of
[Recast and Detour](https://github.com/recastnavigation/recastnavigation) by Mikko Mononen (zlib licence). We altered
them for DayZ. The files keep the original copyright line and the zlib notice. They also say that they were ported to
Rust and altered, and that they are not the original software. The zlib licence is compatible with
GPL-2.0-or-later.

The frame rule of MLOD proxies, the rules of the model check and the ideas for the edits of MLOD models
(double-sided faces, memory points and the conversion from Blender) in `dayzmake-core` come from
[py3d-dayz](https://github.com/willy92wins/py3d-dayz) (MIT licence, Copyright (c) 2017 Felix Wiegand). The file
`crates/dayzmake-core/src/p3d/LICENSE-py3d` holds the licence text.
<!-- ANCHOR_END: thirdparty -->

## Binarizing models on Linux

The `binarize.exe` of BI runs only on Windows. Thus on Linux, `build` copies `.p3d`/`.rtm` files as they are (with the
`non-windows-binarization` warning). With `--proton-binarize` (and for `dayzmake binarize`), dayzmake runs the
`binarize.exe` of DayZ Tools under Proton instead. The rapification of configs and rvmat files does not change.

Files that are already binarized (`ODOL` models, `BMTR` animations) never reach `binarize.exe`. dayzmake copies them as
they are and gives the `prebinarized-file` warning, which names the format and version (for example `ODOL v56`).
dayzmake accepts any version. It does not know which versions the game loads.

Requirements: DayZ Tools (Steam app 830640) and any Proton that is installed through Steam.

- `STEAM_ROOT`: Steam directory. Default: first of `~/.steam/debian-installation`, `~/.steam/steam`, `~/.local/share/Steam` that has `steamapps/common`.
- `DAYZ_TOOLS`: DayZ Tools directory. Default: `<steam>/steamapps/common/DayZ Tools` (uses `Bin/Binarize/binarize.exe`).
- `PROTON`: Proton directory (containing the `proton` script). Default: `Proton Hotfix`, `Proton - Experimental`, `Proton Experimental`, then any `Proton*` in `steamapps/common`.
- `BIOUTPUT=1`: show the output of Proton/binarize.exe.

Once in each run, dayzmake builds a throw-away sandbox in the temp directory (a copy of `Binarize`, a fresh Wine
prefix and an output folder). It removes the sandbox at the end. The default `Z:` drive of Wine maps to `/`, and
`binarize.exe` walks directory trees from the drive root. On a real home directory it would run for minutes. Thus the
sandbox points `Z:` at itself. The first model of a run is slow, because dayzmake must create the Wine prefix (up to a
few minutes on a cold start). dayzmake does not change anything in the Steam installation.

`binarize.exe` resolves texture and material paths (`my\mod\data\x_ca.paa`) relative to the project root. It sets the
alpha flags of a model only if it can read the texture. Thus dayzmake gives the sandbox a `P:` drive with the addon
linked at its PBO prefix (`P:\my\mod` → the source folder), and runs `binarize.exe` from `P:\`. The materials and
textures of the game that a model names are on the drive too: dayzmake copies them from the PBO files of the installed
DayZ. A material that is not in the addon and not in the game gives the warning `binarize-missing-file`. Its data, such
as the surface for bullets, is then not in the model. The source folder is linked, not copied. Thus `binarize.exe` can read it and, in principle, write it. Its output goes to the sandbox, and
the source does not change.

`dayzmake binarize <source> <target>` has no PBO from which to take the prefix. It treats the folder of the model as
the addon and uses the folder name as the prefix. This works only for a model in the addon root of a prefix with one
component. For all other cases (a model in `data\`, or a prefix like `my\mod`), use `build --proton-binarize`. It
takes the prefix from `$PBOPREFIX$`.
