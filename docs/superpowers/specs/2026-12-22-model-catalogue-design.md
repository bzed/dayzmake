# Model catalogue: measure, find and draw every model

Status: design approved 2026-12-22. The maintainer then said who uses it (see *Users*); the placement methods follow from that.

## Intent

Agents place DayZ objects. For that they need the size of a model, how it sits on the ground and how it looks.
Today they use the API of Sam's Object Finder (<https://samsobjectfinder.com/api/v1/meta.json>). It covers only the
game's own objects, gives one picture for each, no origin and no ground information, and 3,966 of its 15,653 objects
have the size 2.5 x 2.5 x 2.5 m, which looks like a placeholder. dayzmake makes this information locally, for every
model of the game and of the selected mods.

The maintainer named two uses, and both are in scope:

1. The object is known; the agent needs its size and placement information.
2. The object is not known; the agent searches by description or tags.

## Users

- **Náves** is the main user (maintainer, 2026-12-22): our program that generates new DayZ maps. It links `dayzmake-core` as a library
  without default features. It writes objects into the world file (`8WVR`: rotation matrix, position, model path) that
  `binarize.exe` then converts, and it can scale an object evenly.
- Other people can use it for other tasks: agents through the MCP server, scripts through the CLI and its JSON.

So everything but printing is in the library, the API and the texts name no single program, and the JSON output has a
`"schema": 1` field.

## Goals

- **Measure** a model given by class name, game path or loose `.p3d` file.
- **Find** models by words over file names, folder names, class names, in-game names and descriptions, with size limits.
- **Draw** a model from several sides, with its textures, a scale and the ground line.
- The same three functions in the CLI and in the MCP server, on public functions of `dayzmake-core`.
- Read the ODOL versions that mods use, not only version 56 (see *Facts*).
- Never invent a value. A model that cannot be read is listed as unreadable, with the reason.

## Non-goals

- No placement: dayzmake does not write map files and does not choose positions.
- No copy of the data, pictures or hand-written tags of Sam's Object Finder, and no network access.
- No picture search and no generated descriptions. The agent looks at the pictures itself.
- No picture that matches the light of the game. No animation playback; a model is drawn in its rest pose.
- No drawing of all models in advance.
- No bypass of protection. A model that its author scrambled stays unreadable.

## Anti-goals

- A plausible but wrong number. It is worse than an error, because the agent places objects with it.
- One "correct" height. Many models are made to sink into uneven ground (maintainer, from experience).
- A graphics card, a display, a running game or Proton as a requirement.

## Facts (measured 2026-12-22)

- Game install: 10,623 `.p3d` entries, all ODOL v56. The current reader decodes all of them, with all meshes, in 2.1 s
  with 4 threads.
- 468 installed workshop mods, by the header of each `.p3d` entry:

  | Kind | Models | Mods with it |
  |---|---|---|
  | ODOL v56 | 36,198 (26,825 in two mods) | 84 |
  | ODOL v55 | 3,390 | 60 |
  | ODOL v54 | 14,195 | 105 |
  | ODOL v53 | 19,281 | 145 |
  | MLOD | 1,869 | 31 |
  | compressed PBO entry (`Cprs`), mostly decoys | 22,497 | 20 |
  | v48, v49, empty or unknown | 193 | few |

- The current reader rejects v53 to v55. With only the version check lifted, 568 of the v55 models in a sample of 9 mods
  decode, and the others fail, most of them in the model info and in the animations. So the layouts differ in fields,
  and the versions need real work.
- Most of the `Cprs` entries are decoys, not models: entries with scrambled names and the extension `.p3d` that hold pieces
  of script. Of 15,157 checked entries, 223 are normally compressed ODOL models, 6,958 are smaller than 64 bytes and the
  7,976 others do not start as a plain model; the samples of these were mostly script or config text and textures. The PBO reader
  already decompresses `Cprs` entries.
- ODOL stores a `bounding_center` that the reader skips today. For models with autocentre, the vertices are relative to it.
  `vertex + bounding_center` gives back the coordinates of the author. In 70 sampled game models this looks right: the
  wooden gate `Wall_Gate_Wood1` has a header box 2.36 m high with 1.00 m below the author's zero, a town sign 2.76 m with 0.46 m below,
  the drum `55galDrum` has nothing below.
- Some models have the geometry property `placement = slopelandcontact` or a Land Contact LOD.

### After part 1 (2026-12-22)

The reader over all `.p3d` entries of the game and of the 468 installed mods, with all meshes. Compressed PBO entries are part of the numbers.

| Models | Before | After |
|---|---|---|
| game, v56 | 10,623 of 10,623 | 10,623 of 10,623 |
| mods, v56 | 36,302 of 36,302 | 36,302 of 36,302 |
| mods, v55 | 0 of 3,390 | 3,390 of 3,390 |
| mods, v54 | 0 of 14,195 | 14,195 of 14,195 |
| mods, v53 | 0 of 19,524 | 19,524 of 19,524 (52 of one mod without a mesh, because its author planted a broken selection) |
| mods, v48 and v49 | 0 of 21 | 0 of 21 (not supported) |

28,877 more `.p3d` entries of mods are not models.

## Approaches

How the pictures are made:

1. **Software renderer in dayzmake (chosen by the maintainer).** Works without a graphics card, gives the same bytes for the
   same input, can be tested in CI. Simpler light, and probably our own rasteriser.
2. **Graphics card through `wgpu`, as in Náves.** Faster and could look better. Needs a driver, and the pictures differ
   between machines.
3. **Screenshots from the game.** Exact look. Needs a running DayZ with the mods; slow and fragile for an agent.

## What the user sees

Command and tool names are my call.

### Measure: `dayzmake model info <class|path|file>`, MCP `model_info`

```
Class:      Land_Wall_Gate_Wood1            (CfgVehicles, vanilla)
Model:      dz\structures\walls\wall_gate_wood1.p3d   ODOL v56
Size:       W 4.10 (x)  H 2.36 (y)  L 0.32 (z) m
Collision:  W 4.05      H 2.30      L 0.20 m
Origin:     centred, centre (0.00, 0.18, 0.00); box from (-2.05, -1.18, -0.16) to (2.05, 1.18, 0.16)
Ground:     author's zero is 1.00 m above the lowest point
            can sink up to 1.00 m; follows the slope (placement = slopelandcontact)
To place:   y = ground + 0.18 puts the author's zero on the ground
            y = ground + 1.18 puts the lowest point on the ground
```

(The numbers in this example only show the layout. The real gate is 1.20 m wide and 0.20 m deep.)

- **Size** is the box of the visible mesh: the first visual LOD, without proxies. **Collision** is the box of
  the Geometry LOD. A missing one is shown as `none`.
- **Ground** (measured with the fixed parts, see *Comparison with the site*) always gives the offset between the lowest point and the author's zero, as a fact. The line "can sink up to"
  appears only with a sign that the model is made for the ground: a `placement` property, a Land Contact LOD, or the model
  property `class = house`. Without such a sign, a model built around its own centre (a small item, a lamp) shows only the offset.
- **Parts.** A placed object does not show every part of its model: build stages, damage variants, attachments. For a
  class, the start state of the config (`AnimationSources`, `initPhase`) applies to `hide` animations, for size and picture
  (rule: *Result of the game check*, **Start state**). When the start state hides all parts, the size is that of all of them, with a mark.
  For a bare path the whole model counts, and the output says that some parts can be hidden.
- **Proxies.** A proxy that is an attachment slot in the config is empty on a new object, so it is neither measured nor drawn. The same is true for a seat, a proxy of a class with the base class `ProxyCrew` (fix of issue #161). The other
  proxies are fixed parts of the object: they are drawn, and a second line `With parts:` gives the size that includes
  them when it differs. The box of a turned part is that of its vertices: the shape cache keeps the corners of the convex hull of each
  part (fix of issue #160; the box of the eight corners of a part was up to 2.3 m too large).
- **MLOD** files store no centre. Their origin is shown as the author's coordinates, and `To place` stays hidden for them until
  the game check covers a binarized copy of the same model.
- Also listed when present: the Roadway surfaces (heights a player can stand on), the memory points, the doors
  (animations), the proxies.
- `--json` gives every value unrounded, in metres, with the axis names.
- A class name resolves through the merged config (`model`, inherited properties). A model path lists every class that uses it.

### Find: `dayzmake model find <words>...`, MCP `model_find`

- Searches, ignoring case: the file name, the folder names, the class name, `displayName` and `descriptionShort`
  (stringtable keys resolved, English by default). All words must match somewhere in the object; a word matches a part of a
  name. `--regex` takes one regular expression instead.
- Also searched: the `class` and `map` properties of the model, because they work as tags (`house`, `tourism`, `hide`).
- Limits: `--min-size` and `--max-size` as `WxHxL` (an empty part is no limit); W and L are compared in both
  orders, because an object can be turned. `--source` limits to the game or one mod.
- Classes come from every top-level config class whose children have a `model` (`CfgVehicles`, `CfgWeapons`, `CfgMagazines`,
  `CfgNonAIVehicles`, `CfgAmmo` and so on). Classes with `scope = 0` are left out, because nobody can place them; `--all`
  shows them. A bare class name is looked up in `CfgVehicles` first, then in the others; `CfgWeapons/M4A1` names one exactly.
- One result is one class, or a model that no class uses. Each has name, in-game name, path, source, size and depth below zero.
- Order: match in class or file name first, then in-game name, then folder and description; ties by name. The order is
  stable. Output is capped by `--max` and says how many results were left out.
- Unreadable models are found by name, and their size is `unreadable: <reason>`. A size limit leaves them out, and the
  output says how many.

### Draw: `dayzmake model render <class|path|file> <target.png>`, MCP `model_render`

- One PNG sheet with four views: front, side, top and an angled view. The first three are orthographic, at one shared scale,
  with a metre grid and labelled axes; the ground line at the author's zero is drawn in front and side. "Front" means
  the view along the z axis; a model does not store which side is its front, so the labels name the axis.
- `--view <name>` gives one view, `--size <px>` its size.
- Textured from the colour maps, with alpha cut-out, a fixed light and the smooth normals. Procedural `#(argb,...)color(...)`
  textures are drawn as their colour. A missing texture is grey and gives a warning.
- One fixed tone curve applies to each colour channel of the model after the light: `v' = (v + sqrt(v)) / 2`, with `v`
  from 0 to 1. Without it, dark materials such as rocks are nearly black; the exposure of the game shows them mid-grey.
  It applies to each sample before the downsampling, so the page, the grid and the labels stay. Only `+ - * /` and
  `sqrt` keep the pictures the same on every machine.
- Fixed proxies (see *Measure*) are drawn with their own model, to a fixed depth. A missing proxy gives a warning.
- One picture reads at most 4096 files. The triangles cover at most 2^31 samples, and these samples read at most 2^32
  maps. Each PBO header is read once, and the kept headers take at most 256 MiB.
- With a class name, the `hiddenSelectionsTextures` and `hiddenSelectionsMaterials` of the class apply, so a red and a green
  variant of one model look different. A path draws the model as it is.
- MCP returns the picture as MCP image content together with the path of the file, so the agent sees it at once.
- Pictures are kept in the dayzmake cache folder. The key covers the class, the files the picture was drawn from, the options and
  the versions of dayzmake and of the core. The warnings and the number of empty slots are kept with the picture. The
  cache has a size limit and drops the oldest pictures.
- The picture of a class entry that the game turns (`reversed`) is turned by 180 degrees about the vertical axis, as
  `model info` gives its points. A model path or a file is drawn as it is. The text answer has the `Turned:` lines of
  `model info`.
- Seats are empty like attachment slots. The text answer says how many attachment slots are empty in the picture;
  seats do not count.
- The macro maps of `Multi` materials are not applied, so some vehicle parts, such as bumpers and hubs, look white.

The three commands take the source options of the `api` commands (`--dayz`, `--experimental`, `-m`, `--refresh`, `--json`).
The game and mod lookup follows `index::files::FileLookup`, so a mod that replaces a model wins as in the engine.

## Cache

- Measurements: one cache file for each source (the game, each mod). Before each use dayzmake compares path, size and
  modification time of every PBO of the source, and its own version. A difference rebuilds that source only.
- Pictures: kept under a key that covers the same stamps for all selected sources, the object and the options. So an
  outdated picture is never found; the size limit removes it later.
- `--refresh` ignores the cache. A file that changes without a new size or time is not noticed; `--refresh` is for that case.
- The caller of the library gives the cache folder, so Náves has the same cache.

## Parts, in order

Each part is useful alone and is its own pull request.

1. **Read more models.** ODOL v53, v54 and v55 in `odol`; the values of `hide` animations, which the reader skips today; `bounding_center`, the visual box and the autocentre flag as public
   fields. An entry whose decompressed bytes have no model header is not a model: the catalogue leaves it out and counts it
   for `-v`. The layouts are written to a spec next to `2026-11-16-odol-v56-layout.md`. Sources: public documentation and observation, clean-room as in `AGENTS.md`.
2. **Measure and find.** The measurement in core (ODOL and MLOD), the catalogue index with its cache for each source
   (feature `index`), the lookup of inherited properties moved from the CLI (`src/api/config_query.rs`) to core,
   and the commands and tools `info` and `find`. The game check below belongs here.
3. **Draw.** The renderer in core behind a new feature `render`, the command and the tool, the picture cache.

## Constraints

- The rules of `AGENTS.md` hold: hostile input, no `unsafe`, limits before allocation, no print in core, additive features,
  options structs, deterministic output, crate review before own code, documentation in STE.
- New limits for drawing: picture size, triangles and texture bytes for one picture, proxy depth and proxy count.
- At most 4 threads by default.
- No game data in the repo. Test models are synthetic, or BI tool output from our own inputs.
- `dayzmake-core` semver: added fields on `#[non_exhaustive]` types are not breaking.

## Checks that prove it works

- **In the game, before part 2 is released:** a local test server spawns at least 20 objects at known positions (autocentred,
  not autocentred, with and without Land Contact LOD, one mod model). The box and origin that dayzmake reports agree with
  what the engine reports within 1 cm. This also settles which point of the model each placement method moves. In this order: an object in the
  world file (Náves), script (`SetPosition`), object spawner JSON, DayZ Editor `.dze` files. The world file is a must, also with a
  scale other than 1; the others are done when their tools are at hand. For a method without a test, `To place` is not shown. The result is written into this document.
- **Against the site:** sizes of the game models agree with the site where it has a real value; differences over 5 cm are
  listed and explained.
- **Mods:** the share of readable models for v53 to v56 over the installed mods is measured before and after part 1. The target is all
  models of these versions that are not damaged or scrambled, and the rest is listed with reasons.
- **Speed:** the first measurement of the game takes seconds, and later searches use the cache. One picture takes under 2 s.
- **Pictures:** golden pictures of synthetic models in CI. The maintainer looks at a set of real ones before part 3 is merged.

## Result of the game check (2026-12-22)

DayZ server 1.30.164484 for Linux, a flat test world made in the Náves way (`8WVR`, `binarize.exe`), 31 game models, own test
boxes, and one mod model each of ODOL v53, v54 and v55. For each object the server logged its position, the origin of its model, its collision
box, and rays against its Geometry LOD.

**Size.** For objects that do not move, all rays hit the mesh that dayzmake reads within 1 mm, at the scales 0.5, 1 and 2 and with a turn of 30
degrees. `GetCollisionBox` agrees for objects by path. For some classes (gate, fireplace, fence) the engine gives another box there, so
the rays are the proof. Small items that lie loose differ by up to 2.5 cm, because the engine tilts them.

**What a position means.** The engine call decides, not the tool:

| Method | The position is | With a scale s |
|---|---|---|
| world file | the origin of the model | the model grows around the position |
| by class name: `SetPosition`, object spawner, DayZ Editor file | the origin of the model | the same |
| by `.p3d` path: `CreateStaticObjectUsingP3D`, object spawner, DayZ Editor file | the author's zero at scale 1; the origin is at the position plus the centre | the centre is **not** scaled |

The origin of an ODOL model is its bounding centre; without autocentre the centre is zero and both are the same point. `CreateObjectEx` with
`ECE_KEEPHEIGHT` can move an item by some centimetres; `SetPosition` afterwards does not. The object spawner takes a path only below `DZ\plants...` and
`DZ\rocks...`, with upper and lower case as written here.

**Slopes.** A model with a `placement` property that begins with `slope` follows the ground: the engine shears it, and its vertical edges stay vertical.
`slopelandcontact` needs a Land Contact LOD for that, else nothing happens. It also moves the model by up to 1.1 cm for each unit of scale on flat ground and
by up to 3.2 cm on a slope of 20 %. `landcontact`, `class = house` and a Land Contact LOD alone have no such effect.

**Hide animations.** Own models with 18 combinations of limits, `hideValue` and `sourceAddress`, each at 41 values: the rule of the layout document is right.
Only for `maxValue <= minValue` it was wrong: there the phase is always 0.

**Start state** (second check, 2026-12-23, 24 own models with different names). An animation in the model has a name `N` and a source `S`; `AnimationSources` of the class is `AS`. No case matters.

1. `AS/S` exists: its `initPhase` is the start value when its own `source` is `user`. With another `source` (`hit`, `reload`, empty, its own name) or without one the start value is 0, also when `AS/N` exists.
2. `AS/S` does not exist and `S` is `user` or empty: `AS/N` gives the `initPhase`, whatever its `source` is. Without `AS/N` it is 0.
3. Else the start value is 0. `AS/N` does not count when `S` is another name.

**By path with a turn.** `CreateStaticObjectUsingP3D` adds the centre to the position without a turn and without a scale: a point `v` of the model space is at `position + centre + scale * turn(v)`.
The orientation of this call is in **radians**; `SetOrientation` takes degrees. The object spawner gives `ypr` to this call as it is, so in its JSON it is in
radians for a path and in degrees for a class name. A turn of 0.5 moves the x axis of the model from (1, 0, 0) to (0.878, 0, -0.479): clockwise, seen from above.

**Proxies.** The transform of a proxy places the author's coordinates of the proxy model: a point is at `transform * (vertex + centre of the proxy model)` in the model space of
the parent. This comes from the game files, not from the server: in models with a Roadway, 200 of 463 proxies stand on a Roadway height this way, and only 35 without the centre.

**Turned classes** (check of issue #162). The game turns the model of a class with `reversed = 1` by 180 degrees about the vertical axis: x and z
change their sign against the `.p3d` file. `CfgVehicles/All` sets 1 (vehicles, most items, infected); `Static` and `DefaultWeapon` / `DefaultMagazine`
set 0. An object that is placed by its model path has no class and is not turned. Measured at yaw 0 (x, z):

| Object | Point | File | Game |
|---|---|---|---|
| `OffroadHatchback` (class) | `axis_doors_hood` | -0.164, -1.768 | 0.164, 1.768 |
| the same model by path | `axis_doors_hood` | -0.164, -1.768 | -0.164, -1.768 |
| `Truck_01_Covered` (class) | `refill` | -0.964, -0.499 | 0.964, 0.499 |
| `Barrel_Green` (class) | `ce_radius` | -0.426, -0.303 | 0.426, 0.303 |
| `Land_Wreck_Uaz` (class, `reversed = 0`) | `sound_windobjectinner0spotmetalsqueak_1` | 0.247, 1.090 | 0.247, 1.090 |
| `M4A1` (class, `reversed = 0`) | `eye` | 0.257, 0.000 | 0.257, 0.000 |

A ray from above gave the same: the bonnet of the class is on the +z side, that of the object by path on the -z side. A class entry of the catalogue has
the axes of the game; an entry of a model file has the axes of the file.

**Turned classes in a world file** (`8WVR`, converted by `binarize.exe`, DayZ server 1.30.164484; a test box off the centre, yaw 0, ray from above).
The object is turned only when the game gives it a class with `reversed` that is not 0. That happens when the model has a `class` property
(tested: `house`) and a config class `Land_<file name without .p3d>` exists.

| Object in the world file | Class it gets | Turned |
|---|---|---|
| model with `class = house`, `Land_<name>` with `reversed = 1` | `Land_<name>` | yes |
| the same with `reversed = 0` | `Land_<name>` | no |
| model without `class` property, `Land_<name>` with `reversed = 1` exists | none | no |
| `55galdrum.p3d` (model of `Barrel_Green`, `reversed = 1`) | none | no: `ce_radius` at (-0.426, -0.303), as in the file |

A class `Land_...` with `reversed = 1` that a script places is turned. In the game, the `Land_*` and `StaticObj_*` classes have `reversed = 0`, so the
usual objects of a world are not turned.

**The example above.** The first visual LOD of `Wall_Gate_Wood1` has a post that goes down to 1.00 m below the author's zero. The second visual LOD begins
1.5 cm above it. So the choice of the LOD matters, and sizes come from the mesh of the first LOD, never from the boxes of the header.

## Comparison with the site (2026-12-23)

The catalogue of the game against the data of Sam's Object Finder, 15,653 objects, W and L in both orders:

| Objects | Number |
|---|---|
| the site has the placeholder 2.5 x 2.5 x 2.5 m | 3,966 |
| not found here | 6 |
| no visible mesh here, also not in the fixed parts | 51 |
| within 5 cm | 9,913 of the 11,630 others (85 %) |
| more than 5 cm apart | 1,717 |

These are the numbers of the object with its fixed parts, after the fix of issue #157 (the config index did not read `sakhal/addons` and `nasdara/addons`,
so 399 objects were not found). The mesh alone, before the fix, was within 5 cm for 9,725 of 11,209.

The LODs of 20 of the objects that differ show these reasons:

- The site counts the marker triangles of the proxies and parts that are hidden at the start. A zombie is 4.6 m wide there, an M16A2 2.9 m long.
- The site takes a later LOD (`Ruin_Church2`, `Tisy_RadarB_Antenna`, `Tank_Big2`).
- 132 objects have other placeholders there: 1.2, 4.5 or 1.0 m on each side.
- In the first LOD, large parts can be proxies: the tower of `Church4` (25.6 m without, 31.1 m with it), the body of `Wreck_Mining_Excavator`. In 403 of 13,190
  entries the fixed parts change the size by more than 5 cm, and in 102 they lower the lowest point by more than 2 cm.

The last point changed the design: the search, the ground line and the lowest point of `To place` use the object **with its fixed parts**. `info` shows both sizes.

## Left to the builder

Module and type names, the cache layout, the rasteriser (after the crate review), the exact light and colours, the memory
strategy for large mods, and the split of a part into tasks.

## My calls, not the maintainer's

- Command and tool names, output layout, four views on one sheet.
- Three pull requests in the order above, with the older ODOL versions first.
- Class textures (`hiddenSelections...`) apply when a class is drawn.
- No use of the site's data, although the site allows it: its tags do not cover mods.
- Which classes are listed, the hidden parts, the attachment slots and the rule for "can sink up to", as described above.
- v48 and v49 stay unreadable: 21 models in 2 mods.
