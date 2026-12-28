# Warnings

Every warning has a name. The name is in square brackets at the end of its line. To mute a warning, use `-w <name>`
on the commands that accept it (`rapify`, `preprocess`, `binarize`, `build`). You cannot mute the warnings of `pack`,
`unpack` and `api`. The MCP server returns the warnings with the result of each tool call. dayzmake shows at most ten
warnings of the same name in each run. Use `-v` to see them all. A warning never changes the exit status. Only errors
change it.

The messages below are real output (`…` marks a shortened path). A note marks the exceptions. In an exception, the
format is quoted from the source, because the situation needs files that this manual cannot include (DayZ Tools, a
damaged PBO of the game).

The names that start with `model-` are also the codes of `model check`, except `model-unreadable`. `model check` has no
`-w`, and it does not stop at ten findings of the same name. It ends with status 1 when a model has a finding of the
severity `error`. `build --check-models` raises the errors and the warnings of the check as warnings, and `-w` mutes
them there. It does not raise the notes. The MCP argument `check_models` of `pbo_build` raises the same warnings,
but you cannot mute them there. A build shows such a warning as
`In file <model>: warning: LOD 1 (Geometry): <text> [<name>]`. `model check` prints the notes only with `-v`. It also
ends with status 1 when it cannot read a file, and when there is no model to check. The examples of these sections
give the format of `model check`: the file, the severity, the LOD, the text and the name.

Each section lists the commands that can raise the warning, what triggers it and an example.

## api-bad-config

Raised by: `api`, `model`, `mcp`.

dayzmake cannot read a `config.bin` or `config.cpp`. dayzmake resolves an `#include` in a `config.cpp` only from the
entries of the same PBO. The path is relative to the including entry, or it is `\prefix\path` inside the prefix of the
PBO. These cases make the config unreadable: an absolute path, a drive letter, a `..` that leaves the root of the PBO,
and a file that is not in the PBO. (A `..` inside the PBO is resolved against the folder of the including entry.)
dayzmake never reads the file system for an include. For a mod PBO, dayzmake does not collect its `defines[]`, but it
still indexes the scripts of the PBO. For `api config`, dayzmake leaves the config out of the config index. dayzmake
skips a class with a name that cannot be a path segment (empty, with a `/` or a control character) with the same
warning.

```text
In file …/badmod/addons/entry.pbo: warning: cannot read config.bin: failed to fill whole buffer [api-bad-config]
```

## api-bad-entry

Raised by: `api`, `model`, `mcp`.

dayzmake cannot read an entry of a PBO that holds scripts (for example, a corrupt compressed entry). It skips the entry.

```text
warning: cannot read "<entry name>": <reason> [api-bad-entry]   (the message format; no synthetic file in this manual triggers it)
```

## api-bad-mod

Raised by: `api`, `model`, `mcp`, and the mod list of `dayzmake-core` (feature `index`).

dayzmake cannot read or index a mod. For example, you do not have the permission to read its folder or its `addons` folder, its folder disappeared, or an indexing thread failed. With `-m all` and `-m aliases`, dayzmake skips the mod and answers for the other mods.

The list of the installed mods (`api mods`, `-m all`) also gives this warning when dayzmake cannot list the workshop folder or the game folder, or cannot read an entry there. The list then does not have these mods. A folder that does not exist gives no warning. If you name a mod that dayzmake cannot read, the command fails.

The `model` commands give it also when they cannot read the models of a mod.

```text
warning: skipping mod <name>: <reason> [api-bad-mod]   (the message format)
warning: cannot read the mod <folder name>: <reason> [api-bad-mod]   (the message format of the mod list)
warning: cannot list the installed mods: cannot read "<folder>": <reason> [api-bad-mod]   (the message format of the mod list)
```

## api-bad-pbo

Raised by: `api` (also `api grep`), `model`, `mcp`, and the file and model indexes of `dayzmake-core` (feature
`index`).

dayzmake cannot read a PBO of a mod as a PBO. It skips the PBO.

```text
In file …/badmod/addons/junk.pbo: warning: skipping unreadable PBO: …/badmod/addons/junk.pbo: failed to fill whole buffer [api-bad-pbo]
```

## api-bad-stringtable

Raised by: `model`, `mcp`, and programs that use the `index` feature of `dayzmake-core`.

A `stringtable.csv` of a PBO cannot be read, or the file is not a stringtable that dayzmake can use. dayzmake skips
that file and merges the other stringtables of the source. These cases make a stringtable unreadable: a quotation
mark that is not closed, a cell over 64 KiB, a header over 64 columns, more than 1 000 000 rows, more than 16 MiB of
input, a header whose first column is not `Language`, and a row with another number of cells than the header.

```text
In file …/badmod/addons/entry.pbo: warning: skipping the stringtable stringtable.csv: A quotation mark of the stringtable is not closed. [api-bad-stringtable]   (the message format; no synthetic file in this manual triggers it)
```

## api-cache

Raised by: `api`, `model` (also the pictures of `model render`), `mcp` (also `model_render`).

dayzmake cannot find, create or write the cache folder, or it cannot write a cache file. The query still runs on the new index. The next run is slower. When `model render` or `model_render` cannot store a picture, it still gives the picture. `model sheet` and `model serve` give this warning when they cannot remove the unused pictures of their cache.

```text
warning: cannot create the cache directory /proc/nope/x: No such file or directory (os error 2); the index is built without a cache [api-cache]
```

## api-config-base-changed

Raised by: `api config`, `model`, `mcp`.

A class is defined again with another base class, or with none. The engine takes the base of the last definition. A mod
that writes `class X { ... }` without `: Base` therefore cuts X off from its base. The lookup shows the change too.
dayzmake warns only about a change that a mod (a `-m` source) makes, each time it merges the PBO of the mod over what
loaded before it. The game changes some bases on purpose. The lookup shows those changes without a warning.

```text
In file …/mod/addons/rebase.pbo: warning: class CfgVehicles/Hatch changes its base class: Base -> (none) [api-config-base-changed]
```

## api-config-include-unreadable

Raised by: `api config`, `model`, `mcp`.

dayzmake indexes a text `config.cpp`, and a text entry of the same PBO that the config could include (`.hpp`, `.h`,
`.inc`, `.txt`, `.cfg` and so on) is truncated or cannot be decompressed. dayzmake skips the entry, and the configs of
the PBO still load. A config that includes the entry fails with the same reason (`api-bad-config`), not with "not
found". dayzmake reads no such entries for PBOs with only a `config.bin`.

```text
In file …/mod/addons/entry.pbo: warning: cannot read the includable zz_readme.txt: PBO entry "zz_readme.txt" is truncated (its data ends past the end of the file).; it is skipped [api-config-include-unreadable]
```

## api-config-includes-capped

Raised by: `api config`, `model`, `mcp`.

The includable text entries of one PBO add up to more than 64 MiB. dayzmake does not read the entries past that total. It warns once for each PBO. A config that includes one of these entries fails with `api-bad-config`.

```text
In file …/mod/addons/huge.pbo: warning: the includable files of this PBO are more than 67108864 bytes; the rest is skipped [api-config-includes-capped]   (the message format; no synthetic file in this manual triggers it)
```

## api-config-limit

Raised by: `api config`, `model`, `mcp`.

The config of one source (the game or a mod) has more than 2 million classes or 10 million properties. The merge of the selected sources can also exceed these limits. dayzmake skips the rest. You can still look up the classes that it read before.

The search for the `dta` folder and the addons folders of the game (also the folders of the maps) gives this warning too. This occurs when dayzmake cannot read a folder or a PBO entry there, or when the search stops at one of its limits.

```text
In file …/mod/addons/huge.pbo: warning: the config of mod is too large (more than 2000000 classes or 10000000 properties); the rest is skipped [api-config-limit]   (the message format; no synthetic file in this manual triggers it)
```

## api-config-order

Raised by: `api config`, `model`, `mcp`.

The `requiredAddons` of the `CfgPatches` of some PBOs depend on each other in a cycle (the PBOs can belong to different
sources), so no order satisfies them. The PBOs of the cycle, and the PBOs that depend on them, load after the others.
They load in the global tie-break order: first the source (the game first, then the mods in `-m` order), then the
path. The warning names and counts only the PBOs that really are in the cycle, each as `[<source>] <pbo>`. dayzmake
raises the warning on every query, not only when it builds the index, because the merge runs for every query. The
same is true for `api-config-base-changed` of a change across PBOs.

```text
warning: requiredAddons form a cycle between 2 configs ([vanilla] Addons/c1.pbo, [vanilla] Addons/c2.pbo); they and the configs that depend on them load last, in source and path order [api-config-order]
```

## api-files-capped

Raised by: `model`, `mcp`, and programs that use the `index` feature of `dayzmake-core`.

dayzmake does not list every file. The index stops in these cases: the number of files reaches `max_entries` of the
options (2 000 000 with the default options), the walk reaches 100 000 folders or 100 000 PBOs, or dayzmake cannot
list a folder. The index does not have the files past the limit, and it does not have the files in a folder that
dayzmake cannot list. If dayzmake cannot read an entry of a folder, it keeps the other entries, and files of this folder
can be missing.

```text
warning: the file index stops at 2 files of 3; the rest is not listed [api-files-capped]   (the message format; no synthetic file in this manual triggers it)
```

## api-models-capped

Raised by: programs that use the `index` feature of `dayzmake-core`. The `model` commands do not give this warning.
They set no limit for the number of models, and they report the folders that they cannot read with
`api-files-capped`.

dayzmake does not list every model. The index stops in these cases: the number of models reaches `max_entries` of
the options (2 000 000 with the default options), the walk reaches 100 000 folders or 100 000 PBOs, or dayzmake
cannot list a folder. The index does not have the models past the limit, and it does not have the models in a folder
that dayzmake cannot list.

```text
warning: the model index stops at 2 models of 3; the rest is not listed [api-models-capped]   (the message format; no synthetic file in this manual triggers it)
```

## api-stringtable-row

Raised by: `model -v`, and programs that use the `index` feature of
`dayzmake-core`.

dayzmake skips a row of a `stringtable.csv` that has no key. It also warns when a key appears more than once: the
last row of that key then wins.

A row with more cells than the header is not an error. dayzmake warns one time for each file, names the first such
row, and ignores the cells after the columns of the header. Mods write a trailing comma, and commas in a text that
is not in quotes.

```text
warning: the key "STR_house" appears more than once in the stringtable; the last row wins [api-stringtable-row]   (the message format; no synthetic file in this manual triggers it)
warning: row 4 of the stringtable has 16 cells; the header has 15, so the cells after its columns are ignored [api-stringtable-row]   (the message format; no synthetic file in this manual triggers it)
```

## api-unsafe-entry

Raised by: `api`, `mcp`.

A script entry of a PBO has a name that cannot be a path (`..` components, a drive letter, control characters). dayzmake skips the entry. It never builds a file system path from PBO content.

```text
In file …/badmod/addons/entry.pbo: warning: skipping unsafe entry name "..\x\a.c" [api-unsafe-entry]
```

## api-unsafe-file

Raised by: `model`, `mcp`, and programs that use the `index` feature of `dayzmake-core`.

The path of a file does not name an entry inside a PBO: it has a `..` component, it is an absolute path, it has a
drive letter, it is a Windows device name, or it has a control character. The prefix of the PBO is part of the path.
dayzmake skips the file and lists the other files. It never builds a file system path from PBO content.

```text
In file …/badmod/addons/unsafe.pbo: warning: skipping unsafe file paths (1 of them; first: "x\..\x.paa") [api-unsafe-file]   (the message format; no synthetic file in this manual triggers it)
```

## api-unsafe-model

Raised by: `model`, `mcp`, and programs that use the `index` feature of `dayzmake-core`.

The path of a model does not name a file inside a folder: it has a `..` component, it is an absolute path, it has a
drive letter, it is a Windows device name, or it has a control character. The prefix of the PBO is part of the path.
dayzmake skips the model and lists the other models. It never builds a file system path from PBO content.

```text
In file …/badmod/addons/unsafe.pbo: warning: skipping unsafe model paths (1 of them; first: "x\..\x.p3d") [api-unsafe-model]   (the message format; no synthetic file in this manual triggers it)
```

## api-unsafe-prefix

Raised by: `api`, `mcp`.

The prefix in the header of a mod PBO is unsafe. dayzmake skips the whole PBO.

```text
In file …/badmod/addons/unsafe.pbo: warning: skipping PBO with unsafe prefix "..\evil" [api-unsafe-prefix]
```

## binarize-missing-file

Raised by: `build --proton-binarize`, `binarize`, and the MCP tools `pbo_build` and `binarize`, on Linux.

`binarize.exe` does not get a file that a model names. dayzmake looks for each material and texture in the addon and
then in the installed game. This warning has one of these causes:

- A material is not in the addon and not in the game. The path can be wrong, or the material is from another mod. The
  binarized model then does not have the data of the material, such as the surface for bullets. For a path below the
  prefix of the addon, `build` also gives the warning [`missing-material`](#missing-material).
- A file of the game does not read.
- The addon has an entry in the place of the file that does not read, such as a link without a target.
- The models of the addon need more than 4096 files or 2 GiB of the game.

A texture that is not found gives no `binarize-missing-file` warning.

```text
In file m.p3d: warning: The material "dz\data\gone.rvmat" was not found in the addon or in the game. The binarized model loses the data of the material, such as the surface for bullets. [binarize-missing-file]
```

## binarize-missing-texture

Raised by: `build --proton-binarize`, `binarize`, and the MCP tools `pbo_build` and `binarize`.

`binarize.exe` printed a line that says it cannot find a texture or material (`cannot`, `not found`). This is typical
for the files of another mod. On Linux, `binarize.exe` gets the files of the addon and of the installed game only.
`binarize.exe` still binarizes the model. The alpha flags depend on the texture.

```text
warning: <model>: <the line binarize.exe printed> [binarize-missing-texture]   (needs DayZ Tools; not reproducible without it)
```

## derapify-failed

Raised by: `extract --derapify`, and the MCP tool `extract`.

A `*.bin` starts with the rapified signature, but dayzmake cannot read it as a config. dayzmake writes it as it is, with its `.bin` name.

```text
warning: Keeping "config.bin" as it is: failed to fill whole buffer [derapify-failed]
```

## duplicate-entry

Raised by: `build`, `pack`, `unpack`, `extract`.

Two files map to the same PBO entry name when case is ignored (`A.txt` and `a.txt`), or, when you unpack, a PBO has two entries with the same path. dayzmake uses the first in sorted order and skips the other. An entry that dayzmake generates from source (the rapified `config.bin`) wins over a plain file of the same name.

```text
warning: Skipping "data/a.txt": an entry named "data\A.txt" was already packed. [duplicate-entry]
```

## duplicate-path

Raised by: `extract`.

Two PBOs of the source write the same path when case is ignored. The PBO that comes later wins. The PBOs of `dta` and `addons` come first, in sorted order, then the PBOs of the maps. The warning names both PBOs.

```text
warning: "a/x.txt" is in Addons/c.pbo and in dta/a.pbo; keeping the one of dta/a.pbo. [duplicate-path]
```

## empty-value

Raised by: `rapify`, `build`, `config_rapify`.

A config entry has no value (`z = ;`, or a macro that expanded to nothing). dayzmake stores it as an empty string.

```text
In file warn.cpp:1: warning: Entry "z" has no value; it is stored as an empty string. [empty-value]
```

## extract-folder-unreadable

Raised by: `extract`, and the MCP tool `extract`.

dayzmake cannot read a folder of the game folder, its `addons` folder or a PBO in it, for example because you do not
have the permission. dayzmake looks for the `addons` folders of the maps in these folders. If the folder belongs to a
map, the files of the map are not part of the tree. Correct the permissions and run the command again. Ignore the
warning if the folder does not belong to a map.

```text
warning: Skipping the folder "private"; the PBOs of its addons folder are missing if it has one: Failed to read folder "/srv/dayz/private":
Permission denied (os error 13) [extract-folder-unreadable]
```

## extract-path-clash

Raised by: `extract`, and the MCP tool `extract`.

An entry would be a file where an earlier entry of the same extract has a folder, or a folder where it has a file
(`p/a` in one PBO, `p/a/b` in another). dayzmake writes the first one in the order of the PBOs. It skips the later
entry, and the entry is not part of the tree. The warning says which case it is. It names both PBOs and the path
(always with `/`). The other case reads `Skipping "p/a" from <pbo>: it is a file, but <other pbo> has a folder there`.
`<pbo>` is the skipped PBO. `<other pbo>` is the PBO whose entry dayzmake wrote (the owner).

```text
warning: Skipping "p/x/y.txt" from addons/b.pbo: it needs "p/x" as a folder, but addons/a.pbo has a file there. [extract-path-clash]
```

## include-case

Raised by: `rapify`, `preprocess`, `build`.

An `#include` matched a file only when case is ignored. It works on Linux, because dayzmake falls back to a case-insensitive match. DayZ itself uses Windows file names. Fix the case, so that the build is the same everywhere.

```text
warning: Include "Inc/Common.HPP" only matched ".../w/inc/common.hpp" ignoring case. [include-case]
```

## leading-separator

Raised by: `unpack`, `extract`.

A PBO entry name starts with `\` or `/`. dayzmake extracts it without this character.

```text
warning: Entry "\scripts\hello.c" starts with a path separator; extracting it as "scripts/hello.c". [leading-separator]
```

## macro-arg-count

Raised by: `rapify`, `preprocess`, `build`.

A call of a macro has a different number of arguments than the macro declares.

```text
In file mac.cpp:2: warning: Macro "M" expects 2 argument(s), got 1 [macro-arg-count]
```

## missing-material

Raised by: `build`, `pbo_build`.

An editable model references a material (`.rvmat`) that starts with the prefix of the addon, but the material is not in the addon. The rules for other prefixes are the same as for [missing-texture](#missing-texture).

```text
In file small.p3d: warning: Model references material "t21\data\m.rvmat", which is not in the addon. [missing-material]
```

## missing-texture

Raised by: `build`, `pbo_build`.

An editable model references a texture that starts with the prefix of the addon, but the texture is not in the addon. dayzmake checks references to other prefixes only if the file exists below an `-i` folder or the current directory. If the file does not exist, dayzmake reports nothing, because it cannot know whether the reference is wrong. dayzmake skips procedural textures (`#(argb,...)`).

```text
In file small.p3d: warning: Model references texture "t21\data\gone_co.paa", which is not in the addon. [missing-texture]
```

## model-absolute-path

Raised by: `model check`, `build --check-models`.

Severity: warning. A texture or a material of a face starts with a drive letter, for example `P:\`.
The triangle of a proxy does not count.

The game looks for the path inside the PBOs, so it does not find the file. The face has no texture or material.

To correct it, set a path that starts with the prefix of the addon, or with `dz\` for a file of the game. In Object
Builder, remove the drive letter from the path of the face.

```text
box.p3d: warning: LOD 0 (Resolution 1): 12 faces have a path with a drive letter; the first is face 0: "P:\t\data\a_co.paa" [model-absolute-path]
```

## model-axis-empty-selection

Raised by: `model check`, `build --check-models`.

Severity: warning. The Memory LOD has a selection `<name>_axis`. A visual LOD has the selection `<name>`, but no
visual LOD has a point in it. The case of the letters does not count.

The animation that uses the axis has nothing to move.

To correct it, add the points of the moving part to the selection `<name>` in the visual LODs.

```text
box.p3d: warning: LOD 1 (Memory): 1 axis has a selection without points in the visual LODs; the first is "doors_axis" [model-axis-empty-selection]
```

## model-axis-no-direction

Raised by: `model check`, `build --check-models`.

Severity: note or warning. The Memory LOD has a selection `<name>_axis` with fewer than two points, or all of its
points are at the same place. The case of the letters does not count. A model without a visual LOD gets this finding
too. The selection `flag_mast_axis` has a rule of its own, see [model-axis-points](#model-axis-points).

An axis without two points at two different places has no direction. The animation that uses the axis cannot move
the part.

The character models of the game have such axes on purpose: `head_axis`, `aiming_axis` and others. For that reason,
an axis with fewer than two points is a note, and `build --check-models` never raises it. An empty selection is an
axis without a point.

```text
box.p3d: note: LOD 1 (Memory): 1 axis has fewer than two points; the first is "door_axis" [model-axis-no-direction]
```

All points at the same place are a warning, because such an axis is probably a mistake.

```text
box.p3d: warning: LOD 1 (Memory): 1 axis has all points at one place; the first is "door_axis" [model-axis-no-direction]
```

The profile `vehicle` makes an axle with fewer than two points a warning too. An axle is a selection
`wheel_<n>_<n>_axis`, with one or more digits for each number, and the case of the letters does not count. A wheel of
the game turns around its axle, so an axle without a direction is wrong there. The warning is apart from the note, so
one Memory LOD can have one note and two warnings of this name.

```text
car.p3d: warning: LOD 2 (Memory): 1 axis has fewer than two points; the first is "wheel_1_1_axis" [model-axis-no-direction]
```

`model check` counts all axes of each kind and names the first of them in the file.

To correct it, give the selection two points at two different places, one at each end of the axis.

## model-axis-points

Raised by: `model check`, `build --check-models`.

Severity: error. The selection `flag_mast_axis` of the Memory LOD does not have two points.

The game needs the two points to move the flag along the mast.

To correct it, give the selection exactly two points, one at the bottom and one at the top of the way of the flag.

```text
box.p3d: error: LOD 1 (Memory): "flag_mast_axis" has 1 point, not 2 [model-axis-points]
```

## model-axis-short

Raised by: `model check`, `build --check-models`.

Severity: warning. The two points of `flag_mast_axis` are less than 0.1 m apart in height (y). A
height that is not a finite number also raises it.

The flag can move only along that height.

To correct it, move the points apart. Put one at the bottom and one at the top of the way of the flag.

```text
box.p3d: warning: LOD 1 (Memory): the points of "flag_mast_axis" are 0.050 m apart in y, less than 0.1 m [model-axis-short]
```

## model-axis-without-selection

Raised by: `model check`, `build --check-models`.

Severity: warning. The Memory LOD has a selection `<name>_axis`, but no visual LOD has the selection `<name>`. The
case of the letters does not count. A model without a visual LOD has no such finding.

The part that the axis is for does not move. `model.cfg` can give an axis any name. If your `model.cfg` uses the axis
with a different selection, you can ignore this finding.

To correct it, give the moving part of the visual LODs the selection `<name>`.

```text
box.p3d: warning: LOD 1 (Memory): 1 axis has no selection of its name in a visual LOD; the first is "doors_axis" [model-axis-without-selection]
```

## model-bad-tag

Raised by: `model check`, `build --check-models`.

Severity: warning. An active tag of a LOD has the wrong size: `#Property#`, `#Mass#`, `#SharpEdges#`, `#UVSet#`,
`#Animation#`, `#Selected#`, `#Lock#` or `#Hide#`. There is one finding for each LOD, with the number of such tags
and the first of them.

Tools cannot read the data of the tag. The game can read wrong UVs, masses or properties.

To correct it, open the model in Object Builder or in your exporter and write the tag again. For example, delete the
UV set and make it again.

```text
box.p3d: warning: LOD 0 (Resolution 1): 1 tag does not decode (the first is tag 0): tag "#UVSet#" has 36 bytes, which is the wrong size for 3 points, 1 faces and 3 face corners [model-bad-tag]
```

## model-box-placing

Raised by: `model check`, `build --check-models`.

Severity: warning. The Memory LOD has only one of the points `box_placing_min` and `box_placing_max`.

The two points are the corners of one box. One point alone does not give a box.

To correct it, add the other point, or remove the point that you do not need.

```text
box.p3d: warning: LOD 1 (Memory): the LOD has the point "box_placing_min" but not "box_placing_max" [model-box-placing]
```

## model-component-name

Raised by: `model check`, `build --check-models`.

Severity: warning. A collision LOD (Geometry, View Geometry or Fire Geometry) has selections that start with
`component`, but none is `Component` and a number. The case of the letters does not count.

The game reads only the selections `Component01`, `Component02` and so on as components. The object has no collision
there.

To correct it, give each selection the name `Component` and a number, without `_` and without other characters. In
Object Builder, "Find components" makes these selections.

```text
box.p3d: warning: LOD 2 (View Geometry): no selection is "Component" and a number; 1 name starts with "component", the first is "Component_01" [model-component-name]
```

## model-component-parts

Raised by: `model check`, `build --check-models`.

Severity: warning. A component of a collision LOD has more than one part. A part is the faces that share corner
positions. Only the faces of the component count, and not the triangle of a proxy.

The game treats a component as one convex body. It can compute a wrong collision for separate parts.

To correct it, give each part its own component. In Object Builder, run "Find components" again.

```text
box.p3d: warning: LOD 1 (Geometry): 1 component has more than one part; the first is "Component01" [model-component-parts]
```

## model-degenerate-face

Raised by: `model check`, `build --check-models`.

Severity: warning. A face of a collision LOD has no area: its area is below 5e-9 square metres. A quad with three
corners in one line has an area and does not count.

A face without area has no direction. The game can compute a wrong collision for its component.

To correct it, remove the face or move its points apart. In Object Builder, merge the points that are too near.

```text
box.p3d: warning: LOD 1 (Geometry): 1 face has no area; the first is face 6 [model-degenerate-face]
```

## model-edge-direction

Raised by: `model check`, `build --check-models`.

Severity: warning or note. In a visual or collision LOD, two faces that share two points run that edge the same way.
Only edges that exactly two faces use count. The triangle of a proxy does not count.

In a collision LOD, the finding is a warning. One of the two faces is usually turned the wrong way.

In a visual LOD, the finding is a note. Sheets that share points often do this, and it is then no fault: both faces
agree with their normals. Because it is a note, `model check` shows it only with `-v`, and `build --check-models`
never raises it.

To correct it, turn the face that points to the wrong side. In Object Builder, select it and reverse it.

```text
box.p3d: warning: LOD 1 (Geometry): 4 edges run the same way in both of their faces; the first is at face 0 [model-edge-direction]
```

## model-face-without-component

Raised by: `model check`, `build --check-models`.

Severity: warning. A collision LOD has components, but a face, or a point of a face, is in none of them. The triangle
of a proxy does not count. The faces that `model-part-without-component` reports do not count.

That face or point is not a part of the collision.

To correct it, add the face and its points to a component. In Object Builder, run "Find components" again.

```text
box.p3d: warning: LOD 1 (Geometry): 1 face is not fully in a component; the first is face 3 [model-face-without-component]
```

## model-inconsistent

Raised by: `model check`, `build --check-models`.

Severity: error. The LOD has an index of a point or of a normal that is out of range, or an active selection of the
wrong size. dayzmake cannot write such a model. The other rules do not check this LOD.

The data of the LOD does not agree with itself. The game can draw wrong faces or stop with an error.

To correct it, export the model again. If the fault stays, delete and make again the part that the text names.

```text
box.p3d: error: LOD 0 (Resolution 1): face 0 vertex 1 has point index 9 but there are 3 points [model-inconsistent]
```

## model-long-property

Raised by: `model check`, `build --check-models`.

Severity: warning. The name or the value of a named property has 63 or 64 bytes. The count is in bytes, not in
characters. There is one finding for each LOD, with the number of such properties and the first of them.

The field of the file has 64 bytes. Other tools keep the last byte for the end of the text and cut the rest, so the
game can get a different value.

To correct it, make the name or the value 62 bytes long or shorter. [`model edit`](model.md#dayzmake-model-edit)
refuses a longer name or value with `--property`, so it does not write such a property.

```text
box.p3d: warning: LOD 1 (Geometry): 1 property has a name or a value that other tools cut; the first is "class": the value has 63 bytes [model-long-property]
```

## model-mass-outside-geometry

Raised by: `model check`, `build --check-models`.

Severity: error. A LOD other than Geometry has an active `#Mass#` tag. A mass of 0 counts too.

Only the Geometry LOD gives the mass of an object. A mass in another LOD can give a wrong total mass or a wrong centre
of mass.

To correct it, remove the mass from all points of that LOD. Set the mass in the Geometry LOD only.

```text
box.p3d: error: LOD 2 (View Geometry): 1 #Mass# tag (tag 0), but only the Geometry LOD can have a mass [model-mass-outside-geometry]
```

## model-memory-faces

Raised by: `model check`, `build --check-models`.

Severity: warning. The Memory LOD has faces. The triangle of a proxy does not count.

The game reads the points of the Memory LOD only.

To correct it, delete the faces and keep the points.

```text
box.p3d: warning: LOD 1 (Memory): the LOD has 1 face, but a Memory LOD has points only [model-memory-faces]
```

## model-no-autocenter

Raised by: `model check`.

Severity: note. The Geometry LOD has no named property `autocenter`. The case of the letters does not count.

Without `autocenter=0`, the engine can move the model so that its centre is at the origin. Then the object is not
where the model puts it. Many healthy models do not have the property.

To correct it, add the named property `autocenter` with the value `0` to the Geometry LOD, if you want the origin of
the model to stay. Use [`model edit --property`](model.md#dayzmake-model-edit):

```text
$ dayzmake model edit --property autocenter=0 box.p3d box_fixed.p3d
property: "autocenter" = "0" in LOD 1 (Geometry)
```

```text
box.p3d: note: LOD 1 (Geometry): the LOD has no property "autocenter" [model-no-autocenter]
```

## model-no-component

Raised by: `model check`, `build --check-models`.

Severity: error. A collision LOD has faces and no selection that starts with `component`. The triangle of a proxy does
not count.

Without components, the game has no collision for the LOD. Players and bullets go through the object.

To correct it, select each closed convex part and give it the name `Component01`, `Component02` and so on. In Object
Builder, use "Find components". Or remove the faces and add boxes with `--add-box` of `dayzmake model edit`, which
gives each box a component (see
[Add a simple collision shape](../guides/edit-models.md#add-a-simple-collision-shape)). A box alone is not
sufficient: the faces that the LOD already has get no component from it.

```text
box.p3d: error: LOD 1 (Geometry): 6 faces and no selection "Component01", "Component02" and so on [model-no-component]
```

## model-no-lod

Raised by: `model check`.

Severity: note or error. The model does not have a LOD that most models have. This is a note for a visual LOD, a
Geometry LOD and a Memory LOD, because some models do not have one of them on purpose. The option `--require-lod` of
[`model check`](model.md#dayzmake-model-check) names more LODs; a missing one of them is an error.

A model without a visual LOD is not visible. A model without a Geometry LOD has no collision, so the player goes
through the object. A model without a Memory LOD has no axes and no named points for animations and scripts.

The command gives one finding for the model, not one for each LOD. The finding has no LOD, and it comes before the
findings of the LODs. It names the LODs that are not there.

```text
box.p3d: note: the model has no Geometry LOD (no collision) and no Memory LOD (no axes and named points) [model-no-lod]
```

A LOD that `--require-lod` names and that is missing is in the error only, not in the note as well.

```text
box.p3d: error: the model has no Fire Geometry LOD, which must be there [model-no-lod]
```

To correct it, add the LOD in your 3D program or in Object Builder. You can ignore the note when the model does not
need the LOD. For a missing Geometry LOD, View Geometry LOD or Fire Geometry LOD, `--add-box` of
[`model edit`](model.md#dayzmake-model-edit) makes the LOD at the end of the model, with a box in it.

`build --check-models` uses the default options and leaves out the notes, so it never raises this finding.

## model-no-pos-center

Raised by: `model check`.

Severity: note. The Memory LOD has no point in a selection `pos center`. The case of the letters does not count.

The game and scripts can use this point as the centre of the object. Many healthy models do not have it.

To correct it, add a point to the Memory LOD and give it the selection `pos center`, if your object needs it.

```text
box.p3d: note: LOD 1 (Memory): the LOD has no point "pos center" [model-no-pos-center]
```

## model-no-surface-material

Raised by: `model check`, `build --check-models`.

Severity: warning or note. A face of a collision LOD has no material. The triangle of a proxy does not count. A
material name of only spaces is a name, not an empty one.

The game uses the material of a face for the surface of a hit: the sound, the particles and the penetration of the
bullet. A face without a material has no surface.

In a Fire Geometry LOD the finding is a warning. The game uses these faces for the hits.

In a Geometry LOD or a View Geometry LOD the game uses the faces for the hits only when the model has no Fire
Geometry LOD with a face. The finding there is a note, and it is there only then. Most models of the game have no
material in these LODs, so a warning would be wrong for them. Because it is a note, `model check` shows it only with
`-v`, and `build --check-models` never raises it.

The command gives one finding for each LOD, and it names the first face.

```text
box.p3d: warning: LOD 2 (Fire Geometry): 2 of 6 faces have no material; the first is face 3 [model-no-surface-material]
```

To correct it, give each face of the collision LODs the material of its surface. In Object Builder, select the face
and set its material.

## model-normals-against-winding

Raised by: `model check`, `build --check-models`.

Severity: error. In a visual LOD, fewer than 10 % of the faces agree with their normals. A face agrees when its
corner normals point to the same side as the order of its corners. A face does not count in these cases: its normals or
its area are zero, its normals are at a right angle to the face, or a value is not finite. A face also does not count
when another face is on the same corners, or when it is the triangle of a proxy.

The game can light the surface from the wrong side. The finding does not tell if the normals or the order of the
corners are wrong. Look at `model-part-inside-out`, which tells about the order of the corners.

To correct it, calculate the normals again, or turn the faces.

```text
box.p3d: error: LOD 0 (Resolution 1): 1 of 20 faces agree with their normals; the normals and the winding disagree, but this does not tell which one is wrong (model-part-inside-out tells about the winding) [model-normals-against-winding]
```

## model-normals-budget

Raised by: `model check`, `build --check-models`.

Severity: warning. A LOD has more than 32768 normals.

A very large number of normals in one LOD can give wrong lights or missing faces in the game.

To correct it, make the LOD simpler, split the model into proxies, or let faces share normals with fewer sharp edges.

```text
box.p3d: warning: LOD 0 (Resolution 1): the LOD has 40000 normals, more than 32768 [model-normals-budget]
```

## model-normals-mixed

Raised by: `model check`, `build --check-models`.

Severity: warning. In a visual LOD, from 10 % to 90 % of the faces agree with their normals. The faces count as for
`model-normals-against-winding`.

Some parts of the surface can have the wrong light.

To correct it, find the parts that are different, and calculate their normals again or turn their faces.

```text
box.p3d: warning: LOD 0 (Resolution 1): 2 of 4 faces agree with their normals [model-normals-mixed]
```

## model-open-edges

Raised by: `model check`, `build --check-models`.

Severity: warning. A collision LOD has an edge that an odd number of faces use. The triangle of a proxy does not
count. Corners at the same position are the same corner, although they can be separate points.

The part has a hole. The game can compute a wrong collision for it.

To correct it, close the part: add the missing face, or merge the points that must be at the same position.

```text
box.p3d: warning: LOD 1 (Geometry): 4 edges have an odd number of faces; the first is at face 0 [model-open-edges]
```

## model-part-inside-out

Raised by: `model check`, `build --check-models`.

Severity: error, warning or note. The faces of a closed part point out. The normals of an editable model must point
into the solid. A part is the faces that share corner positions. An open part and a flat part are not tested.

| LOD | All closed parts are inside out | Some closed parts are inside out |
|---|---|---|
| collision LOD | error | warning |
| visual LOD | warning | note |

A collision LOD tests each closed part of a component alone, and each closed part that no component holds. The
finding names the component of the first turned part, if a component holds it.

In a collision LOD, the game does not collide correctly with such a part. In a visual LOD, the player sees the object
from inside. A part of a visual LOD can also be a room that the player sees from inside, so one part is only a note.
A visual LOD uses the signed volume of the whole part. The volume is a sum, so a part that is turned can cancel a
healthy part that touches it.

To correct it, turn the faces of the part around (in Object Builder, select the part and reverse its faces). If the
whole model comes from Blender, check the settings of the export.

```text
box.p3d: error: LOD 1 (Geometry): 1 of 1 closed part is inside out; the first, in "Component01", has face 0 [model-part-inside-out]
```

## model-part-not-convex

Raised by: `model check`, `build --check-models`.

Severity: warning or note. A closed part of a component of a collision LOD is not convex: one of its points is in
front of one of its triangles. The distance must be more than 1 mm plus 0.1 % of the diagonal of the box of the part.
A file holds the coordinates with a limited precision, so a narrow triangle has an inexact direction. For each
triangle, the check adds `4 * 1.19e-7 * reach * diagonal / height` to this limit. `reach` is the largest absolute
coordinate of the part (at least 1). `height` is the smallest height of the triangle.
A face with four corners counts as two triangles. Triangles below 5e-9 square metres do not count. An open part is not
tested. Each component that is not convex has one finding, with the largest distance.

The game needs convex components. It can compute a wrong collision for a bent part.

To correct it, split the part into convex parts, each in its own component, or move the points so that the part is
convex.

The work of the test has a limit for the whole model: the points times the triangles of the parts, at most 200000000.
After the first part that is above the limit, the check tests no other part. In each LOD, the components together can
use each face four times, or 100000 faces in a small LOD. A note says how many parts or components of a LOD were not
tested.

```text
box.p3d: warning: LOD 1 (Geometry): Component01 is not convex: a point is 1.000 m in front of face 6 [model-part-not-convex]
box.p3d: note: LOD 1 (Geometry): 1 closed part is not tested: the work limit is reached [model-part-not-convex]
```

## model-part-without-component

Raised by: `model check`, `build --check-models`.

Severity: error. A collision LOD has components, but a closed part has no face and no point in any of them.

The game has no collision for that part.

To correct it, give the part its own component, for example `Component02`. In Object Builder, run "Find components"
again. Or remove the part and add a box with `--add-box` of [`model edit`](model.md#dayzmake-model-edit); the box is
a component.

```text
box.p3d: error: LOD 1 (Geometry): 1 closed part is in no component; the first has face 6 [model-part-without-component]
```

## model-thin-face

Raised by: `model check`, `build --check-models`.

Severity: error. A face of a collision LOD has a needle triangle. A triangle is a needle in two
cases. Its area is below 1e-6 square metres, also when its three edges have the same length. Or its
area is below 1e-4 times the square of its longest edge. A face with four corners counts as two
triangles. A triangle below 5e-9 square metres does not count, and a face that `model-degenerate-face`
reports does not count.

The game can compute a wrong collision for a component with such a face. One report on DayZ 1.29
says that ray casts miss the component. We did not measure this.

A face with four corners and three of them in one line can raise the finding. The rounding of the
coordinates decides this.

To correct it, move the points apart, or merge the two points that are near each other. For a face
with three corners in one line, start the face at a different corner, or split it into different
triangles. A needle triangle of a small detail has no use: remove it.

```text
box.p3d: error: LOD 1 (Geometry): 1 face has a very thin triangle; the first is face 0 [model-thin-face]
```

## model-unknown-lod

Raised by: `model check`, `build --check-models`.

Severity: warning. The number of the LOD is none of these: a visual LOD (0 to below 1000), a view (1000, 1100 or
1200), a shadow volume (10000 to below 20000), Geometry, Memory, Land Contact, Roadway, Paths, Hit-points, View
Geometry or Fire Geometry.

dayzmake does not know this number, so the game possibly does not use the LOD as you intend. A common cause is a
wrong exponent, for example `1e12` for `1e13`.

To correct it, set the number of the LOD in Object Builder or in your exporter.

```text
box.p3d: warning: LOD 3 (1e12): dayzmake does not know this LOD number [model-unknown-lod]
```

## model-unreadable

Raised by: `build`, `pbo_build`.

A `.p3d` is neither a readable MLOD nor a known binarized model, so dayzmake cannot check its textures and materials.
With a `$NOBIN$` file, the build checks no textures. Then only `--check-models` raises this warning, with the text
`Cannot check the model`.

```text
In file data/broken.p3d: warning: Cannot check textures and materials: not an MLOD model [model-unreadable]
```

## model-vehicle-class

Raised by: `model check --profile vehicle`.

Severity: note. The Geometry LOD has no property `class` with the value `vehicle`. The case of the name and the case
of the value do not count.

All vehicles of the game that a player can drive have this property.

To correct it, add the property `class` = `vehicle` to the Geometry LOD in Object Builder.

```text
car.p3d: note: LOD 1 (Geometry): the LOD has no property "class" = "vehicle" [model-vehicle-class]
```

## model-vehicle-get-in

Raised by: `model check --profile vehicle`.

Severity: note. The Memory LOD has no point `pos_driver`, `pos_driver_dir`, `pos_codriver` or `pos_codriver_dir`.
One finding names all of them that are missing. The case of the letters does not count, and an empty selection is no
point.

The vehicles of the game use these points for the places where a player gets in: at the driver seat and at the seat
beside it. The config of a vehicle can use other names. Then you can ignore this finding.

To correct it, add the four points to the Memory LOD in Object Builder. A pair of a name and the same name with
`_dir` is a place and its direction.

```text
car.p3d: note: LOD 2 (Memory): the LOD has no point "pos_driver_dir", "pos_codriver" [model-vehicle-get-in]
```

## model-vehicle-seat

Raised by: `model check --profile vehicle`.

Severity: note. No View Geometry LOD and no Geometry LOD of the model has the selection `seat_driver` or
`seat_codriver` with a point. The finding is about the model, so it has no LOD. One finding names all seats that are
missing, and a name in one LOD of a kind counts for all LODs of that kind. The case of the letters does not count, and
a selection without a point is no seat. A model without a View Geometry LOD and without a Geometry LOD has no such
finding.

The vehicles of the game use these selections for the seats. A seat can be absent without a fault: the two buses of
the game have no `seat_codriver`. The config of a vehicle can also use other names. Then you can ignore this finding.

To correct it, give the part of the seat in the View Geometry LOD the selection.

```text
car.p3d: note: no selection "seat_codriver" in View Geometry or Geometry [model-vehicle-seat]
```

## model-vehicle-wheel-slot

Raised by: `model check --profile vehicle --config <file>`.

Severity: error. A slot of a wheel in the config of the vehicle names a selection. No Fire Geometry
LOD of the model has that selection with a face. A selection with points only holds no face, so the
wheel has no collision. The finding is about the model, so it has no LOD. One finding names all
selections that are missing. The case of the letters does not count.

The config gives the slots in the `inventorySlot` of a class `Axles`. The class `CfgSlots` gives the
name and the selection of each slot. `--config` reads that config.

To correct it, give the faces of the wheel the selection in the Fire Geometry LOD. If the config uses
another name, correct the config.

```text
car.p3d: error: no Fire Geometry selection with a face for wheel slot "wheel_1_1" [model-vehicle-wheel-slot]
```

## model-vertex-budget

Raised by: `model check`, `build --check-models`.

Severity: error. A visual LOD has more vertices than 65535, the limit of its 16-bit indices. A vertex
is a point with its normal and its UV. Two faces with the same point, normal and UV use one vertex,
and the UVs `-0.0` and `0.0` are the same. The triangle of a proxy does not count.

The game cannot draw such a LOD. It can show the model without its texture, or not at all.

To correct it, split the model into more LODs, or give the model fewer points. Join the points that
are near each other, and use one normal and one UV for them.

```text
box.p3d: error: LOD 0 (Resolution 1): the LOD has 70000 distinct vertices (point, normal and UV), more than 65535 [model-vertex-budget]
```

## navmesh-seed

Raised by: `navmesh generate`, `navmesh_generate`.

The island filter found no polygon near the seed position (a box that reaches 30 m in x, 30 m in height and 3 m in z to each side of it). dayzmake skipped the filter, so no polygon is flagged as an island. The seed is the `seedPosition` of the world, or the position that you give with `--seed`. It must be on land, near walkable ground.

```text
warning: island filter skipped: no polygon near the seed (-5000.0 10.0 -5000.0) [navmesh-seed]
```

## navmesh-stray-part

Raised by: `navmesh generate`, `navmesh_generate`.

A built tile had polygons whose door part id was beyond the list of parts of the tile. This happens for trees below sea level on a tile that also has doors. dayzmake ignored the ids (the polygons get no door part). The mesh is complete. dayzmake gives one warning for each tile.

```text
warning: tile (12,40): 3 polygons had out-of-range door part ids, which were ignored [navmesh-stray-part]
```

## navmesh-tile-failed

Raised by: `navmesh generate`, `navmesh_generate`.

dayzmake could not build a tile or add it to the mesh, or the data of the tile from the server was malformed. The run goes on without that tile, saves the mesh and exits with status 1. The report lists the tile. dayzmake gives one warning for each tile.

```text
warning: tile (1,0): unknown cell class 99 [navmesh-tile-failed]
```

## non-utf8-filename

Raised by: `unpack`, `extract`.

A PBO entry name is not valid UTF-8. dayzmake extracts it as Windows-1252.

```text
warning: Entry name "café.txt" is not valid UTF-8; extracting it as windows-1252. [non-utf8-filename]
```

## non-windows-binarization

Raised by: `build` and the MCP tool `pbo_build`.

On Linux and macOS, `build` without `--proton-binarize` copies each `.p3d` and `.rtm` as it is.

```text
In file small.p3d: warning: On non-Windows systems binarize.exe is only used with --proton-binarize; file will be copied as-is. [non-windows-binarization]
```

## prebinarized-file

Raised by: `build`, `binarize`, `pbo_build`.

A model or animation is already binarized (`ODOL`, `BMTR`). dayzmake copies it unchanged and does not run `binarize.exe`. The message names the format and version.

```text
In file data/odol.p3d: warning: File is already binarized (ODOL v58); copying it as-is. [prebinarized-file]
```

## old-tree-left

Raised by: `extract`.

The new tree is in place, but dayzmake could not remove the old target folder that it moved away. Delete the folder that the warning names.

```text
warning: Could not remove the old tree ".out.extract-4242-0.old": Permission denied (os error 13) [old-tree-left]
```

## prefix-slash

Raised by: `build`, `pack`.

The prefix in `$PBOPREFIX$` or `-e prefix=...` has leading or trailing slashes. dayzmake removes them.

```text
warning: Removed leading/trailing slashes from prefix "/leading/". [prefix-slash]
```

## prerapified-file

Raised by: `rapify`, `build`.

A config that dayzmake must rapify is already rapified. dayzmake copies it unchanged.

```text
In file data/pre.cpp: warning: File is already rapified; copying it as-is. [prerapified-file]
```

## render-file-limit

Raised by: `model render`, `model sheet`, `model serve`, `mcp` (`model_render`), and the library function `render::model_scene`
of `dayzmake-core`.

One picture needs more than 4096 files (proxy models, materials and textures). dayzmake does not read the files
after the limit. Their proxy models are not drawn, and their textures are grey. A file that does not load counts
too. A call raises this warning once.

```text
warning: The scene needs more than 4096 files. It does not read "dz\data\a_co.paa" and the files after it: their proxy models are not drawn, and their textures are grey. [render-file-limit]   (the message format; no synthetic file in this manual triggers it)
```

## render-missing-proxy

Raised by: `model render`, `model sheet`, `model serve`, `mcp` (`model_render`), and the library function `render::model_scene`
of `dayzmake-core`.

A proxy model is not in the picture. The model is not found or does not read. In an editable (MLOD) model, a proxy
whose selection is off, or is not a well-formed triangle, also raises this warning. A walk over more than 1000 proxies, or deeper than 4, also raises this warning. The
function raises one warning for each model.

```text
$ dayzmake model render M4A1 m4a1.png
warning: The proxy model "dz\trunk\dz\weapons\attachments\muzzle\bottle_suppressor.p3d" of "DZ\weapons\firearms\M4\m4a1.p3d" is not drawn: it is not found [render-missing-proxy]
```

## render-missing-texture

Raised by: `model render`, `model sheet`, `model serve`, `mcp` (`model_render`), and the library function `render::model_scene`
of `dayzmake-core`.

A texture (`.paa`) or a material (`.rvmat`) is not found or does not read. The part that needs it is grey. A
missing layer or mask of a `Multi` material is left out: the part has the colours of the other layers, and it is
not grey. The function raises one warning for each file.

```text
warning: The texture "dz\t\a_co.paa" of "dz\s\sign.p3d" is not used: it is not found [render-missing-texture]   (the message format, from a test model)
```

## render-texture-budget

Raised by: `model render`, `model sheet`, `model serve`, `mcp` (`model_render`), and the library function `render::model_scene`
of `dayzmake-core`.

The decoded textures of one picture need more than 512 MiB. The textures that do not fit are grey.

```text
warning: The textures need more than 536870912 bytes; "dz\data\a_co.paa" and the textures after it that do not fit are grey. [render-texture-budget]   (the message format; no synthetic file in this manual triggers it)
```

## sheet-model

Raised by: `model sheet`, `model serve`, and the library function `sheet::sheet` of `dayzmake-core` (features `index` and
`render`).

A part of the record of a model is missing. The model is not found, or it does not read, or it has no floor plan.
The record of the model has the reason in `problems`. The function raises one warning for each problem. The warning
can also name a file of your computer, which the record does not.

```text
warning: <model>: <reason> [sheet-model]   (the message format)
```

## unquoted-string

Raised by: `rapify`, `build`.

A value or array element is not in quotes (`name = hello;`). dayzmake stores it as a string. Macro arguments that dayzmake does not evaluate also cause this warning.

```text
In file warn.cpp:1: warning: String value "hello" is not quoted properly. [unquoted-string]
```

## unsafe-header

Raised by: `unpack`.

A header extension of a PBO contains control characters (line breaks). `unpack` replaces them with spaces in the `$PBOPREFIX$` that it writes.

```text
warning: Header extension "note" contains control characters; replaced them with spaces. [unsafe-header]
```

## unsafe-path

Raised by: `build`, `pack`, `unpack`, `extract`.

A file name cannot be a PBO entry name (not UTF-8, control characters, `:`, a Windows device name such as `CON` or `NUL`, `..`). When you unpack, an entry can also leave the target folder or go through a symbolic link. dayzmake skips the file or entry. `extract` also skips a whole PBO whose prefix is not a safe folder name or is `pbo-map.tsv`.

```text
warning: Skipping "data/bad:name.txt": unsafe entry name. [unsafe-path]
```

## unsupported-file

Raised by: `build`, `pack`.

A file in the source folder is a FIFO, a device or a socket. dayzmake skips it. It never opens the file, so it cannot hang on it.

```text
In file data/pipe: warning: Skipping a file that is not a regular file (FIFO, device or socket). [unsupported-file]
```

## unterminated-comment

Raised by: `rapify`, `preprocess`, `build`, `api config`, `model`, `mcp`.

A `/*` comment is never closed. CfgConvert says nothing about this. dayzmake does the same, and takes the rest of the
file as the comment. It ignores every line after the comment, also an `#include` (which it does not look up). In an
included file, the comment ends with that file. The warning names the file and the line of the `/*`. dayzmake does
not raise it for a `/*` inside a string. The warning also covers a comment that opens after a directive
(`#endif /* c`, `#define X 1 /* c`), and a comment in a disabled `#ifdef` branch.

```text
In file open.cpp:2: warning: A /* comment is never closed; the rest of the file is ignored. [unterminated-comment]
```
