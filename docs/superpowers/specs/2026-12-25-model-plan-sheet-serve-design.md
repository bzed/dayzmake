# Model plan, model sheet and a served catalogue

Status: approved 2026-12-25, with the corrections and their tools. Issue: <https://github.com/bzed/dayzmake/issues/200>. Approach A was picked by the
maintainer on 2026-12-25.

State 2026-12-26: all six parts of *Sequence of the work* are made. The text below is the design as approved. The
program differs from it in these points:

- A version of `serve` is a folder with hard links to the pictures, not only a manifest and pages.
- `serve` keeps more than the current and the last version. It also keeps the newest complete version, and for 10
  minutes the complete version before that one, so that open pages do not lose their pictures.
- `serve` keeps the records of all models in memory while it draws. With `--all`, its peak memory is 1.7 GB, more
  than the 1.1 GB of `sheet --all`.
- `sheet` replaces and removes a file only when its size and SHA-1 are those of the earlier sheet. It writes
  `sheet.partial` during a run.

## Intent

A person who makes a map chooses buildings by eye. For that the person needs the floor plan, pictures from all sides, the
measurements and the places of the doors, for many models on one page. Today only Náves has such a page, as a developer
example on a branch that is not merged. It starts `dayzmake` once for each picture.

dayzmake will make this catalogue itself, keep it up to date, and serve it. Náves will get the same data from
`dayzmake-core`.

## Decisions of the maintainer

1. The catalogue has the buildings by default. An option gives a catalogue of all models.
2. Everything that finds, measures or draws goes into `dayzmake-core`, so that Náves can use it.
3. The catalogue is made and updated automatically. A new command of dayzmake serves it.
4. The server is read-only and safe to publish. It has no connection to the MCP server or to other functions.
5. The page follows the layout of the Náves building sheet. In addition it has pictures from all sides, all measurements
   and the places of the doors.
6. The finder of entrances, the building filter and the category rules are copied now from the Náves branch
   `buildings-catalogue`, under GPL-2.0-or-later (same copyright holder).
7. Core gets all that code can compute from the models. It also ships the corrections of the Náves tag file, each with the
   version of the model it was made for (see *Corrections*). Only the weights stay in Náves.
8. The repository has the tools and the instructions with which a person or an agent updates the shipped corrections.

## Goals

- `render::plan` (as `plan` in core), `model plan`, the MCP tool `model_plan` and `model sheet` of issue 200, with real
  entrances in place of the simple door marks of its example.
- `model serve`: the same catalogue as `model sheet`, over HTTP, always current.
- One public API in core that gives Náves the sizes, plans, entrances and pictures, with no HTML and no server.

## Non-goals

- No weights and no loot data in dayzmake. No correction file of the user: the corrections are part of the release.
- No TLS, no login and no user accounts. A reverse proxy does that.
- No 3D viewer. No plan for each storey: one cut at one height for each plan.
- No MCP tool for the sheet or the server.

## Anti-goals

These make the feature a failure even if it works:

- A visitor can cause work (an index build, a drawing, a read of a PBO) or read a file that is not in the catalogue.
- The published page shows a path of the local machine, a user name or an install folder.
- Náves must copy code because core lacks a part or gives only HTML.

## What the user sees

```
dayzmake model plan  [--cut <m>] [--size <px>] [--background <colour>] <name> <target>
dayzmake model sheet [-f] [--all] [--threads <n>] <folder> [<name>]...
dayzmake model serve [--all] [--threads <n>] [--listen <address>] [--interval <s>] [<name>]...
```

All three also take `-v`, `--experimental`, `--dayz <dir>`, `-m <mods>` and `--refresh`, as `model render` does.

- Without a `<name>`, `sheet` and `serve` take the buildings. With names, they take exactly these models. A name is a class
  name, a model path or a regular expression on the model path, tried in this sequence. A name without a match is an error.
  `--all` takes all models. `--all` together with a name is an error.
- `plan` also takes a loose `.p3d` file, and it reads ODOL and MLOD models, as `model render` does. So a modder can check
  a house before it is binarized.
- `plan` writes SVG or PNG, by the extension of the target. `--size` is the width and height of a PNG, 1024 without it.
- `--listen` is `127.0.0.1:8765` without it. An address that is not loopback gives one note on stderr: the page is
  visible for others and shows pictures of the models of the game and the mods.
- `--interval` is the time between two checks for changes, 60 s without it, at least 5 s.
- `--threads` is 4 without it, or the number of processors when that is smaller.

### The list page

One static HTML page for each group, with a common head and side list. The first page is the first group that has a
model.

```
Building models   Find [________]  Show [all v]  Scale [normal v]  |--------| 10 m   600 models   x 1.20, z -3.40
----------------------------------------------------------------------------------------------------------------
House        24 | House
Row house    16 | 24 models, 24 can be entered.
Apartment     3 |
Shop         10 |  [ plan with doors ]  [ front, angled ]  [ back, angled ]
...             |  house_1w10
Special     221 |  12.2 x 5.7 m, 6.1 m high, 1 storey      can be entered
                |  > 1 door, 1 opening   (list: place, direction, width, sill, steps)
Other models    |  dz\structures\residential\houses\house_1w10.p3d   (click copies it)
 dz\gear     .. |  All pictures and measurements ->
```

- The plans of all pages have one scale, so that models are comparable. The scale choice is small, normal or large.
- *Show*: all, can be entered, cannot be entered, sizes differ much, corrected, outdated correction. *Find* searches the paths and class names of all
  groups and links to the hits.
- The bar shows the x and z of the pointer over a plan.
- A side list has at most 200 folders, those around the current one; a line at each end goes to a list of all
  folders, 200 on a page. So the size of the site grows with the number of models, not with its square.
- Buildings are in the 23 categories of the Náves sheet, the smallest first. Other models (`--all`, or a named model
  that is not a building) are in groups by folder. A group with more than 200 models has more than one page.
- An *Excluded* list at the end has the models that a correction leaves out, each with its page.
- The texts of the page say which values are computed and which are corrected.

### The page of a model

- The large plan and six pictures: front, right, back and left without perspective, and the angled view at 0 and 180 degrees.
- A table of all doors and openings: kind (outside door, opening, inner door), place x and z, direction, width, sill,
  steps. Whether a way in leads to a floor is known for the building, not for each door.
- All measurements of `model info`: visible size and box, collision size and box, the size with parts, the centre, the
  ground, the placement heights for each method, the roadway heights, the memory points, the proxies, the animations.
- For a building also: outline, smallest rectangle, foundation depth, height of the floor, storeys, category, style.
- The classes that use the model. A class that the game turns by 180 degrees is marked.

There is one page for each model, not for each class. A class name selects its model. The pictures show all parts of the
model in the axes of its file, so that they agree with the plan and the measurements. Their textures are those of the
first placeable class that uses the model, because many objects have no textures without a class.

The pages work from disk (`file://`) and below any URL path: all links are relative, and nothing loads from a network.
Light and dark mode follow the browser.

### The plan

The view from above, x to the right and z up, in the axes of the model file, counted from the zero of the author.

| Layer | Drawing |
|---|---|
| floors | the Roadway LOD up to 2 m over the zero, darker when higher |
| edges | all edges of the collision mesh, thin |
| walls | the collision mesh cut at `--cut`, 1.2 m without it, thick |
| rectangle | the smallest rectangle around the body, dashed |
| zero | a cross |
| outside door | solid bar as wide as the door, filled arrow outwards, height of the sill |
| opening | broken bar, hollow arrow outwards, height of the sill |
| inner door | a bar without an arrow, with a tick of 0.7 m across the wall at each end |

Doors, openings and inner doors differ in form and not only in colour. The plan has all outside doors and openings, at any
height, as the Náves sheet has. It has an inner door only when the cut goes through its leaf. The table has all doors. A caller of core can switch each layer off and give its own marks.
`model plan` and `model_plan` apply the shipped correction to a model of the catalogue, not to a loose file, by the
rule of the sheet, and a `Corrected:` line says it.

A model without a Geometry LOD has no plan. `model plan` then gives an error, and the page says "no collision mesh".

## Approaches

- **A, picked: generate files, serve only finished files.** One generator writes a folder. `sheet` runs it once. `serve`
  runs it again when the game files change, and a separate part serves the finished version. Visitors cause no work. It
  costs disk space and a longer first run.
- **B: draw when someone looks.** It starts at once and needs less disk space. But a visitor causes load, and the
  public process parses mod files on request.
- **C: only generate, no server.** Smallest and safest, but the maintainer wants dayzmake to serve and update it.

## Structure

### `dayzmake-core`

| Module | Content | Feature |
|---|---|---|
| `building` (new) | meshes of a model, outline, foundation, floor, entrances, inner doors; category, style and storeys by rules; the building filter | none; `serde` derives with `index` |
| `building::corrections` (new) | the shipped corrections, the fingerprint of a model, and the comparison of the two | `index` |
| `plan` (new) | a plan from meshes and marks, with options; SVG output | none |
| `render::plan` (new) | the PNG output of a plan, with the size, theme and background of `RenderOptions` | `render` |
| `index::load` (new) | what `src/api/models.rs` does now: from a game folder, mod folders and a cache folder to the catalogue, files, config and input stamps, in one call | `index` |
| `sheet` (new) | for a selection of models: one record for each model with all measurements, the plan and the pictures; parallel, incremental | `index` and `render` |

- `building` comes from the Náves files `building_catalog/{shape,entrances,openings,grid,filter,category}.rs`, with
  their tests and fuzz seeds, and from the parts of `naves-core` they use (`flat.rs`, the types of `buildings.rs`). The commit
  names the source commit. The rules for loot usage are not computed from a model; `style` takes the usages as an
  argument, and dayzmake gives none.
- The work budget of the finder stays, so that a hostile model has a bounded time.
- Náves limits its buildings to `dz\structures` and `dz\structures_bliss`. The filter gets the roots as an option.
  The default of dayzmake is every `dz\structures*` folder. For a mod, a model is a candidate when a placeable class
  that inherits from `House` uses it, and every file of a mod below the roots, also at a new path, counts by the rule
  of the game. The words that exclude a path (`data`, `_wall`, `fence`, ...) count for a mod only in
  the file name, because a mod can have its models in any folder. In both cases the shape rules decide (at least 9 m² and 1.8 m high).
- `sheet` gives plain data through a callback for each finished model. It writes no HTML and knows no server. A caller
  can ask for any set of views and picture sizes, or for no pictures.
- `index::load` takes folders. The search for the Steam install stays where it is; `index::steam` is already public.
- The library starts threads only up to the number in its options. Each thread has its own warning sink; the warnings
  come out in the order of the models. The result is the same for each number of threads.

### `dayzmake` (CLI)

| Part | Content |
|---|---|
| `src/commands/model_plan.rs`, `src/mcp.rs` | `model plan` and `model_plan` (PNG picture, SVG when a target file asks for it) |
| `src/sheet/` | HTML, CSS and script; writes a version folder from the records of core |
| `src/serve/` | the HTTP part: gets a finished version, answers requests |
| `src/commands/model_serve.rs` | the loop: check, generate, swap |

`src/serve/` uses nothing of the index, the renderer, the commands or `mcp.rs`. A test checks this on its `use` lines.

## Generation and update

1. Load the catalogue. This takes about 1.4 s with a warm cache (measured on the maintainer's machine).
2. Select the models. Make the records and plans. Publish a first version whose pictures are marked "not drawn yet".
3. Draw the pictures in parallel. Publish a new version at most once a minute while pictures are missing, and at the end.
4. Check the size and time of all input PBOs each interval. When they differ, wait until two checks in a row are
   equal, because Steam writes for some time. Then start again at step 1.

- **What is drawn again.** The key of `PictureCache` has all PBOs, so each change of one PBO would draw every
  picture again. `sheet` keeps for each model the list of files that the drawing asked for, with the PBO, size and time of
  each, and also the names that were not found. A model is drawn again only when an item of its list differs, or its
  options or the versions of dayzmake or of the drawing differ.
- **Store.** `serve` keeps its pictures and versions in a `sheet` folder beside the other caches, not in the
  `PictureCache`, whose limit of 256 MiB is too small. Files have the hash of their content in the name. A version is a manifest
  plus pages. A file that neither the current nor the last version names is deleted.
- **`sheet <folder>`** writes only into a folder that is missing, empty, or has the manifest of an earlier sheet; the last
  needs `-f`. It deletes only files that the earlier manifest names. It writes the manifest last.
- **Names of pages.** A page of a model is named by its file name and all 40 hex digits of the SHA-1 of its path, so
  that a mod cannot make two paths with one name. Two paths that still get one name, such as paths that differ only
  in case, get two pages: the second name has a SHA-1 of the path and a count.
- **Failures.** A model that cannot be read or drawn has a card with the reason. When a whole run fails (the game is not there
  during an update), the server keeps the last version and the command prints why.
- Output has no timestamps. The page shows the build of the game and the names of the mods.

Measured with `model sheet` of the game (build 27408730, pictures of 400 px, on a machine with a load of 10 to 15):

| | Models | Files | First run | Folder | Picture cache | Peak memory |
|---|---|---|---|---|---|---|
| buildings, 4 threads | 660 | 5,207 (3,905 pictures) | 67 s | 0.29 GB | 0.26 GB | 1.2 GB |
| all, 2 threads | 10,623 | 69,370 | 10 minutes | 2.2 GB | 2.2 GB | 1.1 GB |

A second run of the buildings with stored pictures takes 9 s. So a sheet needs its folder and the same size again in the
cache.

The pictures are lossless WebP. For 300 pictures of 50 buildings, it needs 32 % less space than PNG (66 kB and
97 kB for each picture). `serve --all`
says the expected disk use before it starts and stops with an error when the disk is full; it does not fill the last 1 GB.

## Safety of the server

- It answers `GET` and `HEAD` for the paths in the manifest of the current version, from a table in memory. No part of a
  request ever becomes a file path. All else is 404, and other methods are 405. Query strings are ignored.
- It reads no request body. The size of the head, the time for a request and the number of connections have limits.
- Each answer has a fixed content type, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` and a content
  security policy that allows only files of the same origin. No inline script, no cookies, no CORS header.
- All texts from game and mod files are escaped. They are untrusted.
- Generated files hold no local path. Warnings on the page name only the path inside the game. The full text goes
  to stderr.
- The folder of a catalogue and its versions must be folders of the user that others cannot write to, so that a
  prepared folder in a shared place is not served.
- The six pictures of a model have a limit of work together (2^29 samples, about five times the largest model of the
  game). A run has none: a limit for each mod would depend on which pictures are stored already.
- The process never writes below the game or a mod. It writes only the caches.
- Default is loopback. For the public, the guide describes a reverse proxy with TLS, or an upload of a `sheet` folder.
- The pictures show models of Bohemia Interactive and of mod authors. The guide says that the publisher must have the
  right to show them. dayzmake does not decide this.

HTTP crate: `hyper` 1 with `hyper-util` and `tokio` is the candidate: maintained, no TLS needed. `tiny_http` had its last
release in 2022, and `rouille` in 2023. The review of the source that `AGENTS.md` asks for is the first step of that task; if `hyper`
fails it, the task stops and asks.

## Corrections

The rules are not always right. The Náves tag file has 102 entries: 51 correct a category, 27 the entrances, 17 the storeys,
9 the style, and 13 leave a model out. They move to `crates/dayzmake-core/data/building-corrections.toml` without the
weights. They hold model paths and our own judgement, and no game data.

**Version of a model.** Each entry has one or more fingerprints. A fingerprint is a hash of what the finder reads. It
has the lift of the centre and then, for the collision mesh and for the Roadway LOD:

1. the positions, in the order of the file,
2. the triangles, sorted by their three indices; equal triangles stay,
3. the named selections, in the order of the file: the name, the sorted vertex indices and the sorted corners of the
   triangles.

Each list has its length, and all numbers are little endian. The order of the triangles does not count, because the files
of the client and of the server differ in it. It is not a hash of the file: a new texture does not change a door. It is not
the build of the game: each patch would make all entries outdated. The entry names the build only as information.

Test of 2026-12-25 with all 1410 candidates of the filter (client build 27408730, server build 27258642):

| Hash of the triangles | Candidates that differ | Buildings that differ | Corrected models that differ |
|---|---|---|---|
| in the order of the file | 380 | 359 of 660 | 48 of 102 |
| sorted | 7 | 0 of 660 | 0 of 102 |

So an entry has one fingerprint for both. The 7 models that differ are no buildings: their collision mesh is empty, and
only the lift differs.

**Use.**

| Fingerprint | Entrances, storeys | Category, style, exclusion |
|---|---|---|
| matches | corrected value, marked "corrected" | corrected value, marked "corrected" |
| differs | computed value, marked "outdated correction" | corrected value, marked "outdated correction" |

A value that follows from a corrected one is not marked. A corrected category can change the storeys (a hall has 1), also
for an entry with another fingerprint, and corrected storeys can change the category.

Core gives the computed value, the corrected value and the state of the correction. The rule is public
(`building::apply_correction`), so that a program with loot usages does not copy it. Models of mods have no corrections, and
a mod that replaces a game model gets an outdated correction by the same rule. The first fingerprints are those of the install
of 2026-12-25 (client build 27408730), against which the entries were made. The server of that day (build 27258642) gives
the same ones.

**Tools.** `cargo run --release --example building-corrections -- <command>` is for developers and is not in the release:

| Command | Work |
|---|---|
| `status [--json]` | lists the entries that are current, outdated, without a model or without effect (equal to the computed value), and the buildings that nobody has reviewed. Exit status 1 when there is work |
| `show <model>` | prints the computed and the corrected values and writes the plan and the pictures to a folder, for a review by eye |
| `accept <model>...` | writes the fingerprint and the build after a review. It takes named models only: there is no "accept all" |

A list of reviewed models without a correction (path and fingerprint) is in the same data file. So after a game update `status`
gives only the new and the changed buildings. The tool changes the file in place, keeps its comments and sorts nothing.

**Instructions.** `docs/building-corrections.md` tells an agent without context how to do the work: when, which install,
how to list, how to look at a plan and at pictures, how coordinates and directions are measured, when a correction is right and when
the finder has a bug that needs a fix and a test instead, how to verify, and what the commit says. `AGENTS.md` names it in the
repository layout and in the release steps, so that an agent finds it.

## Tests

- `building`: the tests of Náves, moved, plus inner doors, mods and roots. Fuzz target `building_shape` with its seeds.
- `building::corrections`: the shipped file parses; a matching and a differing fingerprint; the tool on a synthetic install: outdated,
  new, missing and useless entries; `accept` keeps comments. Moved vertices, doors and floors change a fingerprint; a texture does not.
- `plan`: synthetic models with known walls and doors; cut height, layers, marks, `auto_center`, damaged indices,
  double leaves (`doorstwin1`); the same bytes twice. Snapshots of SVG and PNG.
- `sheet`: a synthetic install; 1 and 4 threads give the same result; a changed PBO draws only the models that use it; a texture
  that appears draws its model again.
- Pages: escaped hostile names, only relative links, no local path in any generated file, works from disk.
- `serve`: a test on a free loopback port: known file, 404, 405, `..` and encoded paths, long head, slow client, version swap
  during a download. Time is a parameter of the loop, so no test sleeps.
- By hand, before the pull request: the real install, compared with the Náves sheet.

## Documentation

`README.md`, `USAGE`, the reference pages `model.md`, `mcp.md`, `library.md` and `warnings.md`, a new guide
`model-catalogue.md` (make, serve and publish), `docs/building-corrections.md`, `AGENTS.md`, rustdoc and the core README.

## Sequence of the work

Each step is one pull request that is useful alone:

1. `building` in core.
2. `plan`, `model plan`, `model_plan`.
3. `index::load` and `sheet` in core.
4. Corrections, their tool and their instructions.
5. `model sheet`.
6. `model serve`.

After step 4 Náves can drop its copies. That change is not part of this work.

## Calls of the author

The maintainer did not decide these; the design proposes them:

- Names in `sheet` and `serve` select exactly these models. They do not add to the buildings.
- The buildings of Sakhal and Nasdara are in the catalogue. Náves leaves them out.
- A model has a page of its own for all pictures and tables; the list page has the plan and two pictures.
- One page for each model with the look of its first placeable class; plans of MLOD models; all entrances on the
  plan; the rule for the buildings of mods.
- Port 8765, a check each 60 s, 4 threads.

## Left to the builder

Names of types and functions, the split into files, the exact limits of the server, the HTML and CSS within the layout above,
the drawing of the PNG plan (own primitives of `render` or a reviewed crate), and the file format of the manifest.
