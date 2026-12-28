# Models: model

`dayzmake model` tells you the size of an object, how it stands on the ground and at which height you place it.
It also draws a picture and a floor plan of the object. `info`, `render`, `plan` and `find` read the models of the game and of the selected mods. The guide [Placing objects](../guides/place-objects.md)
shows how to use the answers. [`check`](#dayzmake-model-check) finds the faults of your own editable models.
[`diff`](#dayzmake-model-diff) lists what is different between two of them.
[`edit`](#dayzmake-model-edit) changes one of them. [`export`](#dayzmake-model-export) writes one as JSON, and
[`import`](#dayzmake-model-import) makes a model from JSON. The guide [Editing models](../guides/edit-models.md) shows
how.

All lengths are in metres. The axes are x (width), y (height, up) and z (length). The zero of the author is the
point that the maker of the model used as zero.

## What the commands read

This section is about `info`, `render`, `plan` and `find`. `plan` of a `.p3d` file reads only that file. [`check`](#dayzmake-model-check),
[`diff`](#dayzmake-model-diff), [`edit`](#dayzmake-model-edit), [`export`](#dayzmake-model-export) and
[`import`](#dayzmake-model-import) read only the files that you name.

- The commands read every `.p3d` entry of the game and of each mod, also in the `addons` folders of the maps,
  such as `sakhal/addons`. They read the merged config and the stringtables. In-game names and descriptions are
  English.
- A game or server folder can hold mods. The commands do not read the folders below it whose names start with `@`
  or `!` as part of the game. They also do not read `addons` folders deeper than `<folder>/addons`, such as the
  workshop items in `steamapps/workshop` of a server. Name these mods with `-m`. This rule is only for the game folder: the folder of a mod
  can have such a name.
- The first run reads all models and stores them in the cache. For the game this takes some seconds. Later runs
  use the cache. A changed PBO rebuilds the cache of its source only (see [Environment and
  files](environment.md)).
- The source options are those of [`api`](api.md): `--dayz`, `--experimental`, `-m` and `--refresh`. Without
  `-m`, the commands read the game only. `-m all` selects every installed mod that has scripts or a config.
- A mod that replaces a game model wins, as in the game. The `Model:` line then names the mod.
- The commands read the config, so they can give the `api-config-*` [warnings](warnings.md).
- Warnings about single rows of a stringtable (`api-stringtable-row`) appear only with `-v`.

## dayzmake model check

Find the faults of editable (MLOD) models that DayZ does not report. The command needs no DayZ install. To run the
check when you build a PBO, use [`build --check-models`](pbo.md#model-checks-of-a-build).

<div class="synopsis">

```text
dayzmake model check [-v] [--json] [--require-lod <lod>]... [--profile <profile>] [--config <file>] <model>...
```

</div>

| Option | Default | Meaning |
|---|---|---|
| `<model>` | | A model file, or a folder. |
| `-v`, `--verbose` | off | Also print the findings of the severity `note`. |
| `--json` | off | Print JSON. |
| `--require-lod <lod>` | | A LOD that each model must have. A missing one is an error. Repeat the option for more LODs. |
| `--profile <profile>` | | The kind of model, for the rules of that kind: `vehicle`. See [The profile vehicle](#the-profile-vehicle). |
| `--config <file>` | | The `config.cpp` of the vehicle, for the slots of its wheels. Needs `--profile vehicle`. |

The command checks a named file with any extension. In a folder, it checks each file with the extension `.p3d` in
any case, also in all subfolders, in the order of the paths. It does not follow a link to a folder that it finds in
a folder. It does follow a link to a file, and a link that you name. A model that you name two times, or also through
its folder, is checked and counted two times.

Each finding is one line: the file, the severity, the LOD, the text and the name of the rule. [Warnings](warnings.md)
describes each rule. A summary is the last line.

The first finding of a model has no LOD, because it is about the model: it tells which LODs the model does not have.
A missing visual LOD, Geometry LOD or Memory LOD is a note, because some models do not need all of them. The option
`--require-lod` names the LODs that each model must have, and a missing one of them is an error. The value is `visual`, `view-gunner`,
`view-pilot`, `view-cargo`, `shadow-volume`, `geometry`, `memory`, `land-contact`, `roadway`, `paths`, `hit-points`,
`view-geometry` or `fire-geometry`.

```text
$ dayzmake model check --require-lod fire-geometry mod/lamp.p3d
mod/lamp.p3d: error: the model has no Fire Geometry LOD, which must be there [model-no-lod]
checked 1 model: 1 error, 0 warnings, 1 note
error: the check found 1 error
```

A name that is none of these is a usage error. The command does not read a model then:

```text
$ dayzmake model check --require-lod geo mod/lamp.p3d
error: --require-lod must be visual, view-gunner, view-pilot, view-cargo, shadow-volume, geometry, memory, land-contact, roadway, paths, hit-points, view-geometry or fire-geometry, not "geo"
```

```text
$ dayzmake model check mod
mod/barrel.p3d: error: LOD 2 (View Geometry): 1 #Mass# tag (tag 1), but only the Geometry LOD can have a mass [model-mass-outside-geometry]
mod/data/crate.p3d: warning: LOD 1 (Geometry): 1 property has a name or a value that other tools cut; the first is "class": the value has 63 bytes [model-long-property]
checked 3 models: 1 error, 1 warning, 1 note (1 binarized model left out)
error: the check found 1 error
```

The notes are always in the summary. `-v` prints them too:

```text
mod/lamp.p3d: note: LOD 1 (Geometry): the LOD has no property "autocenter" [model-no-autocenter]
```

A file that you name can be missing, unreadable or binarized. It then has an error line without a LOD and a name of
a rule, and the check goes on with the other files:

```text
$ dayzmake model check mod/data/old.p3d
mod/data/old.p3d: error: this is a binarized ODOL model; only MLOD models can be read
checked 0 models: 1 error, 0 warnings, 0 notes
error: the check found 1 error
```

In a folder, the command leaves out binarized models and counts them in the summary. A file or a folder below it
that the command cannot read has an error line.

The exit status is 1 in these cases, and 0 in all other cases:

- A model has a finding of the severity `error`, also a LOD that `--require-lod` names and that is missing.
- A file or a folder cannot be read, or a named file is binarized.
- A name of `--require-lod` is no LOD kind, or a name of `--profile` is no profile.
- There was no model to check (`no models to check`).

A warning does not change the status.

### JSON of check

`--json` prints one line. It has all findings, also the notes.

```text
$ dayzmake model check --json mod/lamp.p3d
{"schema":1,"models":[{"path":"mod/lamp.p3d","error":null,"findings":[{"severity":"note","code":"model-no-autocenter","lod":1,"lod_name":"Geometry","message":"the LOD has no property \"autocenter\""}]}],"skipped_binarized":0,"errors":0,"warnings":0,"notes":1}
```

| Field | Meaning |
|---|---|
| `models` | A list of `{path, error, findings}`, one for each file that was checked or has an error. |
| `error` | Why the file was not checked, else `null`. |
| `findings` | A list of `{severity, code, lod, lod_name, message}`. `lod` is the index of the LOD in the file, from 0. `lod` and `lod_name` are `null` for a finding about the model, such as `model-no-lod`. |
| `skipped_binarized` | The number of binarized models in folders that were left out. |
| `errors`, `warnings`, `notes` | The numbers of the summary. `errors` also counts the files with an error. |

### The profile vehicle

`--profile vehicle` (MCP argument `profile`) adds the rules for a model that a player can drive or sit in. They
test the names that the vehicles of the game have. Three findings are notes, because the names depend on the
config of the vehicle: a vehicle can use other names.

| Finding | The rule |
|---|---|
| `model-vehicle-class` | The Geometry LOD has the property `class` = `vehicle`. |
| `model-vehicle-get-in` | The Memory LOD has the points `pos_driver`, `pos_driver_dir`, `pos_codriver` and `pos_codriver_dir`. |
| `model-vehicle-seat` | A View Geometry LOD or the Geometry LOD has the selections `seat_driver` and `seat_codriver`. |

The case of the letters does not count. A selection counts only when it has a point, and one finding names all names
that are missing. A name in one LOD of a kind counts for all LODs of that kind. A model without a View Geometry LOD and
without a Geometry LOD has no finding about a seat.

`--config <file>` (MCP argument `config`) reads the `config.cpp` of the vehicle. Then the check also tests the slots
of its wheels, and that finding is an error. Each slot in the `inventorySlot` of a class `Axles` names a slot of
`CfgSlots`, and the `selection` of that slot must have a face in a Fire Geometry LOD. A selection with points only
holds no face.

| Finding | The rule |
|---|---|
| `model-vehicle-wheel-slot` | A Fire Geometry LOD has the `selection` of each slot of a wheel with a face. |

The findings about the seats and the wheels are about the model, so they have no LOD. They come after `model-no-lod`.

```text
$ dayzmake model check --profile vehicle --config config.cpp mod/offroad.p3d
mod/offroad.p3d: error: no Fire Geometry selection with a face for wheel slot "wheel_1_1" [model-vehicle-wheel-slot]
checked 1 model: 1 error, 0 warnings, 3 notes
error: the check found 1 error
```

`--config` without `--profile vehicle` is a usage error, because the config gives the slots of the wheels of a
vehicle:

```text
$ dayzmake model check --config config.cpp mod/offroad.p3d
error: --config needs --profile vehicle
```

The profile also makes an axle `wheel_<n>_<n>_axis` with fewer than two points a warning, because the wheel turns
around it. Without the profile, this is a note, as for each other axis.

Of the 12 vanilla vehicles that a player can drive, all have `class` = `vehicle`, the four points of the get-in and
`seat_driver`. 10 have `seat_codriver`: the two buses do not. 11 have an axle `wheel_<n>_<n>_axis` with two different
points; `offroad_02` has none. A missing name is therefore a note, and no axle is no finding.

```text
mod/offroad.p3d: note: no selection "seat_codriver" in View Geometry or Geometry [model-vehicle-seat]
```

A name that is no profile is a usage error, like a wrong LOD name. The command does not read a model then:

```text
$ dayzmake model check --profile boat mod/offroad.p3d
error: --profile must be vehicle, not "boat"
```

## dayzmake model diff

List what is different between two editable (MLOD) models. The command needs no DayZ install. Use it, for example,
to see what an export from your editor changed.

<div class="synopsis">

```text
dayzmake model diff [-v] [--json] [--tolerance <m>] <a> <b>
```

</div>

| Option | Default | Meaning |
|---|---|---|
| `<a>`, `<b>` | | The two model files. |
| `--tolerance <m>` | 0.00001 | The largest difference of two equal points, normals, UVs, masses and animation points. `0` compares exactly. |
| `--json` | off | Print JSON. |
| `-v`, `--verbose` | off | No effect on this command. |

Each difference is one line: the LOD, the kind of the difference and the details. The last line is the number of
differences. The value of `<a>` is at the left of `!=`.

```text
$ dayzmake model diff barrel.p3d barrel_new.p3d
LOD 0 (Resolution 1): points: 1 of 8 differ, at most 0.25 m, first 6: (0, 1, 1) != (0, 1.25, 1)
LOD 0 (Resolution 1): textures: 6 of 6 differ, first face 0: "mod\data\barrel_co.paa" != "mod\data\barrel_red_co.paa"
LOD 0 (Resolution 1): selection: "lid": points: 0 added, 1 removed, 0 with another weight; faces: 0 added, 0 removed, 0 with another weight
LOD 1 (Geometry): mass: 8 of 8 differ, at most 0.5 kg, first 0: 2.5 != 3
LOD 1 (Geometry): property: property "class": value "house" != "tent"
5 differences
error: the models differ
```

Models without a difference give one line:

```text
$ dayzmake model diff barrel.p3d barrel.p3d
no differences (tolerance 0.00001)
```

The exit status is 0 when there are no differences. It is 1 when there are differences, with the message
`the models differ`. A negative or non-finite `--tolerance` is an error with status 1. The status is also 1 when a
file cannot be read or is binarized, with a message that names the file:

```text
$ dayzmake model diff barrel.p3d missing.p3d
error: missing.p3d: No such file or directory (os error 2)
```

### How the command compares

- LODs pair by their resolution number. LODs with the same number pair in file order. When only the order of the
  LODs differs, there is one difference, `lod-order`.
- The command lists the differences in the order of the LODs of `<a>`. A different version and `lod-order` come
  first. The LODs that are only in `<b>` come last, in their order.
- A tag pairs by its name. A property pairs also by the name of the property, and a UV set also by its number.
- The tolerance applies to each component of points, normals, UVs, masses and the points of animation frames.
  It does not apply to the time of a frame, to the resolution number or to the unused fourth corner of a triangle.
- With `--tolerance 0`, there are no differences exactly when dayzmake would write the same bytes for both models.
- When two LODs have a different number of points, normals or faces, the command does not compare the elements of
  that list, and it does not compare the tags whose size depends on that number.
- The command also does not compare UV sets when the number of face corners differs.
- The command compares a pair of tags with an inactive tag in all cases. It always lists a tag that is only in one
  model.
- `at most` is the largest distance between two values.

A LOD has at most one difference of each kind. `property`, `selection`, `uv-set` and `tag` are an exception: there
is one for each tag.

| Kind | What is different |
|---|---|
| `version` | The version of the file. |
| `lod-only-in-a`, `lod-only-in-b` | A LOD that is only in one model. |
| `lod-order`, `tag-order` | The order of the LODs, or of the tags of a LOD. |
| `lod-header` | The versions or the flags of a LOD. |
| `point-count`, `normal-count`, `face-count` | A number of elements. |
| `points`, `point-flags`, `normals` | The values of points and normals. |
| `corners`, `uvs`, `spare-corner`, `face-flags` | The corners, the UVs, the unused fourth corner of a triangle and the flags of faces. |
| `textures`, `materials` | The paths of faces. |
| `property`, `mass`, `uv-set` | Named properties, masses and UV sets. |
| `selection` | A selection, also `#Selected#`, `#Lock#` and `#Hide#`. |
| `tag` | Another tag, a tag that is not active or cannot be decoded, or the `active` byte. |

### JSON of diff

`--json` prints one line. The exit status is the same as without it.

```text
$ dayzmake model diff --json barrel.p3d barrel_heavy.p3d
{"schema":1,"equal":false,"tolerance":0.00001,"differences":[{"what":"mass","lod_a":1,"lod_b":1,"lod_name":"Geometry","message":"8 of 8 differ, at most 0.5 kg, first 0: 2.5 != 3"}]}
error: the models differ
```

| Field | Meaning |
|---|---|
| `equal` | `true` when there are no differences. |
| `tolerance` | The tolerance of the comparison. |
| `differences` | A list of `{what, lod_a, lod_b, lod_name, message}`. `what` is the kind. `lod_a` and `lod_b` are the indexes of the LOD in the files, from 0, or `null`. |

## dayzmake model edit

Change an editable (MLOD) model and write the result. The command needs no DayZ install. The guide
[Editing models](../guides/edit-models.md) shows the common tasks.

<div class="synopsis">

```text
dayzmake model edit [-v] [-f] [--from-blender] [--remove-proxy <name>]... [--scale <factor>] [--rotate <axis=degrees>]... [--move <x,y,z>] [--only-lod <lod>]... [--only-selection <name>] [--weighted] [--double-sided] [--triangulate] [--remove-property <name>]... [--property <name=value>]... [--property-lod <lod>] [--add-box <lod=x,y,z;x,y,z>]... [--box-material <path>] [--copy-lod <source=target>]... [--material <path>] [--mass <kg>] [--memory-point <name=x,y,z[;x,y,z]>]... [--move-proxy <name=x,y,z>]... [--turn-proxy <name=fx,fy,fz;ux,uy,uz>]... [--add-proxy <model=x,y,z>]... <source> <target>
```

</div>

| Option | Default | Meaning |
|---|---|---|
| `<source>`, `<target>` | | The model to read and the file to write. They can be the same file, with `-f`. |
| `-f`, `--force` | off | Overwrite the target. |
| `--from-blender` | off | Convert the axes of Blender to the axes of DayZ, in all LODs. |
| `--remove-proxy <name>` | | Remove the proxy with this selection name from all LODs that have it. |
| `--scale <factor>` | | Scale the model around its zero. The factor is a finite number above 0. |
| `--rotate <axis=degrees>` | | Turn the model around its zero, around the axis x, y or z. |
| `--move <x,y,z>` | | Move the model by this offset in metres, after the scale and the turns. |
| `--only-lod <lod>` | all LODs | The LODs of `--scale`, `--rotate` and `--move`, by index, name or kind. |
| `--only-selection <name>` | all points | The points of `--scale`, `--rotate` and `--move`: only those of this selection move. |
| `--weighted` | off | A point of the selection goes the share of its weight of the way. |
| `--double-sided` | off | Give each face of the visual LODs a twin that looks to the other side. |
| `--triangulate` | off | Split the quads of all LODs into triangles. |
| `--remove-property <name>` | | Remove the property with this name. |
| `--property <name=value>` | | Set the property. |
| `--property-lod <lod>` | the Geometry LOD | The LODs of `--remove-property` and `--property`, by index, name or kind. |
| `--add-box <lod=x,y,z;x,y,z>` | | Add a box as a component to the first LOD of this kind, or to a new one at the end. |
| `--box-material <path>` | | The material of the faces of the new boxes. |
| `--copy-lod <source=target>` | | Copy the first LOD of the source kind to a LOD of the target kind. |
| `--material <path>` | | The material of the faces of the copied LODs that have none. |
| `--mass <kg>` | | The mass of the Geometry LOD. |
| `--memory-point <name=x,y,z[;x,y,z]>` | | Set the points of a selection. |
| `--move-proxy <name=x,y,z>` | | Move the proxy with this selection name to this position in each LOD that has it. |
| `--turn-proxy <name=fx,fy,fz;ux,uy,uz>` | | Turn the proxy with this selection name in each LOD that has it. |
| `--add-proxy <model=x,y,z>` | | Add a proxy of a model to all visual LODs, with the axes of the model, or with the two directions of the attached model: `model=x,y,z;fx,fy,fz;ux,uy,uz`. |
| `-v`, `--verbose` | off | No effect on this command. |

The edits run in the order of the usage line, not in the order in which you write them. `--remove-proxy`,
`--rotate`, `--only-lod`, `--remove-property`, `--property`, `--add-box`, `--copy-lod`, `--memory-point`,
`--move-proxy`, `--turn-proxy` and `--add-proxy` can occur more than one time. The same options run in the order in which you write
them. You must give at least one edit.

The output has one line for each edit:

```text
$ dayzmake model edit --from-blender --mass 20 --memory-point ce_center=0,0.5,0 crate_blender.p3d crate.p3d
from-blender: converted 2 LODs
mass: 20 kg on 8 points of LOD 1 (Geometry)
memory point: "ce_center" is point 0 of LOD 2 (Memory) at (0, 0.5, 0)
```

An axis is a selection of two points. Give the position of each point, separated by `;`, and quote the value: the
shell reads a `;` that is not quoted as the end of the command. The line gives the index of each point and each
position:

```text
$ dayzmake model edit --memory-point "door_axis=0,0,0;0,1,0" crate.p3d edited.p3d
memory point: "door_axis" is points 1, 2 of LOD 2 (Memory) at (0, 0, 0), (0, 1, 0)
```

`--scale`, `--rotate` and `--move` give one line for each value, and then one line with the points and the LODs that
they moved:

```text
$ dayzmake model edit --scale 2 --rotate y=90 --move 0,0.5,0 crate.p3d crate_big.p3d
scale: 2
rotate: 90 degrees around y
move: (0, 0.5, 0)
moved 17 points of 3 LODs
```

The lines are singular for one point and one LOD: `moved 1 point of 1 LOD`.

The exit status is 1 when an edit fails, when the source is not a readable MLOD model, and when the target exists
without `-f`. It is also 1 when the edited model has more than 256 MiB. The command then writes nothing, also when an
earlier edit of the call worked. No reader of dayzmake accepts a model above 256 MiB, so the error gives the size of
the model and the limit.

```text
$ dayzmake model edit --mass 20 crate.p3d crate_blender.p3d
error: Target file "crate_blender.p3d" already exists. Use --force to overwrite.
```

### The values

`--memory-point`, `--move-proxy`, `--turn-proxy` and `--add-proxy` split their value at the last `=`, so the name
can have a `=`. The three numbers of a position are the place in the model, in metres: x, y (up) and z. A number
must be finite and must fit in 32 bits.

A direction is three numbers `x,y,z` in the axes of the model. `--turn-proxy` takes two of them, the forward
direction and the up direction, separated by `;`. `--add-proxy` takes the position, and then the same two directions
after a `;`. Two directions must have an angle of 0.1 to 179.9 degrees. Thus a direction and its opposite are an
error: the proxy would have no clear up direction.

`--add-box` splits its value at the first `=`. The part before it is the LOD: `geometry`, `view-geometry` or
`fire-geometry`, in any case, and with `-`, `_` and a space as the same. The part after it is two opposite corners
`x,y,z;x,y,z`, or `visual` for the box of the faces of the first visual LOD. Without such a LOD, the command makes
one at the end of the model. The faces of a box have no material without `--box-material`, which applies to all boxes
of the call.

`--copy-lod` splits its value at the first `=`. The part before it names the source LOD, and the part after it the
target LOD: `geometry`, `view-geometry` or `fire-geometry`, in any case. The two kinds must differ.

`--scale` takes a finite factor above 0. `--move` takes three numbers `x,y,z` in metres, like the position of
`--memory-point` without the name. `--rotate` takes an axis, `=`, and a finite number of degrees. The axes are those
of the model: x to the right, y up and z forward, in a left-handed system. The command reduces the degrees modulo
360 before it finds the multiples of 90, and those are exact: `y=450` is `y=90`, and `y=-90` is `y=270`. The
movement turns the model around its zero, which is the origin of its axes.

| Axis of `--rotate` | `--rotate <axis>=90` takes |
|---|---|
| `x` | +y to +z |
| `y` | +z to +x |
| `z` | +x to +y |

`--only-lod` takes an LOD by index, name or kind, like `--property-lod`: `0`, `Resolution 1`, `visual` or
`geometry`. You can give several of them, and an index that occurs two times counts one time. It is an error when
the model has no LOD with this value (`--only-lod: the model has no LOD "9"`).

`--only-selection` takes the name of a selection, as [`inspect`](pbo.md#dayzmake-inspect) shows it. The name compares
exactly, like the name of every other selection of an edit. It is an error when none of the LODs of the movement has
the selection, and it is no error when some of them have it and others do not. `--weighted` needs
`--only-selection`; without it, each point of the selection moves all the way.

`--property` splits its value at the first `=`. The name is before it, and the value is the rest, so the value can
have a `=`. The value can be empty. The name and the value have at most 62 bytes each. Other tools cut a longer name
or value, so the command refuses it.

`--memory-point` takes one position for each point of the selection, separated by `;`. An empty position is an
error.

### The edits

- `--from-blender` swaps y and z of each point, and maps and negates the normals. The order of the corners stays.
  This is a reflection. A proxy moves with its triangle, but the attached model is not mirrored.
- `--remove-proxy` takes the name of the selection, for example `proxy:\mymod\proxies\lamp.001`, as
  [`inspect`](pbo.md#dayzmake-inspect) shows it. It removes the face and the three points of the proxy. It is an
  error when no LOD has the proxy, when a LOD has more than one selection with this name, or when something else
  uses these points.
- `--scale`, `--rotate` and `--move` change the points of the model, one after the other: the scale, then each turn
  in the order in which you write them, then the move. All of them work around the zero of the model. A normal turns
  with its faces and keeps the length that it had. A scale and a move do not change a normal at all. The masses, the
  UVs and the properties stay. A memory point moves with the model, because all LODs move, so a loose memory point
  needs no option.
- A proxy moves with its triangle. A scale changes the position and the size of a proxy, but not the size of the
  model that it attaches: the frame of the triangle stays a rotation.
- `--only-lod` limits the movement to the LODs that it names, and `--only-selection` to the points of a selection. A
  point that is not in the selection keeps its bytes, also in the animation frames. A corner that does not move keeps
  the normal that it had, so a normal that two corners share can become two normals. Without `--weighted`, each point
  of the selection moves all the way; with `--weighted`, it goes the share of its weight of the way, which gives a
  smooth change of shape. The command refuses a selection that takes only a part of the triangle of a proxy, and,
  with `--weighted`, a triangle of a proxy whose three points have weights that differ: the triangle would lose its
  shape. For the same reason, it refuses `--weighted` with `--rotate` when the points of a proxy have a weight below 1.
- A proxy triangle is usually very small. Far from the zero, the numbers of the file are too coarse for it. If a
  movement would change the axes of a proxy in this way, the command refuses it and names the proxy.
- `--double-sided` adds a twin for each face of each visual LOD. A proxy triangle gets no twin. If you run it two
  times on one model, the second run adds twins again, also for the first twins.
- `--triangulate` splits each quad of each LOD. UVs, textures and selections stay with their corners and faces.
- `--remove-property` removes the property with this name, without regard to the case of the name. It lists the LODs
  that had the property. It is an error when the LODs of `--property-lod` do not have it.
- `--property` sets the property, without regard to the case of the name. A LOD that has this property two times has
  it one time after the edit. The new property takes the place of the first.
- `--property-lod` names the LODs of `--remove-property` and `--property`: an index of the file, a name such as
  `Resolution 1`, or a kind such as `visual` or `view-geometry`. A kind can name several LODs. Without it the edits
  use the Geometry LOD. It needs one of the two property edits.
- `--add-box` adds a box as a component to the first LOD of the kind in its value, and returns the name of the new
  selection, `Component01`, `Component02` and so on. The number is the smallest from 1 that no selection
  `Component` and digits uses; names that differ in case are the same component. A box has eight points and six
  quads, and its faces and normals point into the solid. The points get the mass 0 and are in no other selection.
  With `visual`, the box is the box of the faces of the first visual LOD at the time of the edit, thus after
  `--from-blender`. It is an error without a visual LOD, or when that LOD has no face. The command refuses a box
  with a side of 1 mm or less, with a side below 1/1000 of the longest side, and a box that the rounding of the
  file makes flat at its distance from the zero, for example 3 mm at 1000 m.
- `--box-material` gives each face of each new box of the call this material. Without it, the faces have no material
  and `model check` reports them (`model-no-surface-material`).
- `--copy-lod` copies the first LOD of the kind before the `=` to a LOD of the kind after it. The copy has the
  points, the faces, the face normals and all tags of the source, except its `#Mass#` tags and its property
  `class`: the points of the copy have no mass, and the model does not inherit the class. The selections of the
  copy stay, also those of the moving parts, such as `lid`, so the copy follows the animation. A LOD of the target
  kind that has no face takes the copy, and keeps its index and its resolution number. Without such a LOD, the copy
  goes to the end of the model, with the resolution number of the target kind. A LOD of the target kind that has
  faces is an error. The copy adds no finding of its own to `model check`. A Fire Geometry LOD needs a material on
  each face, so give `--material` when the source has a face without one; else `model check` reports that face
  (`model-no-surface-material`).
- `--material` gives each face of each copied LOD of the call this material if the face has no material. It never
  goes on the triangle of a proxy. It needs `--copy-lod`, and a call without it leaves each face as the source has
  it.
- `--mass` gives each point of the Geometry LOD the same mass, so that the sum is `<kg>`. It removes the masses of
  all other LODs. It is an error without a Geometry LOD. A point of a new box has the mass 0, so `--mass` can be in
  the same call.
- `--memory-point` sets the points of the selection `<name>` in the Memory LOD. A point of the selection that no face,
  no other selection and no sharp edge uses moves, and the edit adds a point for each position that is left. The
  positions go to these points in ascending order of their index, so the order of the positions is the direction of
  an axis. After the edit the selection has only these points, with the weight 1.

  It is an error when the selection has more points than you give positions, because then a point of the axis would
  lose its position. The error names the selection and both numbers. If the model has no Memory LOD, the command
  makes one at the end.
- `--move-proxy` takes the name of the selection, as `--remove-proxy` does, and a position. It moves the triangle
  of each LOD that has the proxy to this place. The axes and the size of the proxy stay, so each LOD keeps its own.
  It is an error when no LOD has the proxy, and when a LOD has more than one selection with this name. A triangle
  whose two smaller angles differ by less than 1 degree has no clear axes, so it is an error too: give
  `--turn-proxy` of the same name in the same call.
- `--turn-proxy` takes the name of the selection and the two directions of the attached model. The forward direction
  is where the z axis of the attached model points in this model, and the up direction is where its y axis points as
  near as possible. The proxy keeps its position and its size, also when the LODs have it at different places. The
  axes are those of the model: x to the right, y up and z forward.
- `--add-proxy` adds a triangle to each visual LOD, with the axes of the model. `<model>` is the path of the model
  without `proxy:` and without `.p3d`. The proxy gets the first number from 1 that is free in all visual LODs. It is
  an error without a visual LOD. With two directions after the position, the new proxy points them, as a proxy of
  `--turn-proxy` does.

`--property` and `--remove-property` run before `--add-box`, and `--copy-lod` runs after it: a copy has the boxes
of the same call. Thus a call cannot set a property of a LOD that the same call makes with `--add-box`. In that case, `--property` without `--property-lod` also fails, because the model
has no Geometry LOD yet. Use two calls: the first one for the box, and the second one for the property.

An edit can fail for a tag that it cannot keep:

- An edit that changes the number of points or faces fails for a LOD with an unknown `#...#` tag.
- Such an edit also fails for a known tag that depends on these numbers, if the command cannot decode it. An
  example is a `#UVSet#` tag of the wrong size.
- `--from-blender` fails for a damaged `#Animation#` tag.

## dayzmake model export

Write an editable (MLOD) model as JSON, for scripts in any language, or one LOD of it as a GLB file, for a 3D
editor or a viewer. The command needs no DayZ install.

<div class="synopsis">

```text
dayzmake model export [-v] [-f] [--lod <lod>]... [--no-proxies] <source> [<target>]
```

</div>

| Option | Default | Meaning |
|---|---|---|
| `<source>` | | The model to read. |
| `<target>` | standard output | The JSON file to write, or a GLB file when the name ends with `.glb`. |
| `--lod <lod>` | all LODs | Write only the LODs that this value names, by index, name or kind. The option can occur more than one time. A GLB file has one LOD, so it takes one value. |
| `--no-proxies` | off | Leave out the proxies of the LODs. |
| `-f`, `--force` | off | Overwrite the target. |
| `-v`, `--verbose` | off | No effect on this command. |

The exit status is 1 when the source is not a readable MLOD model, when a value of `--lod` names no LOD, when a
GLB file gets more than one LOD or a LOD without faces, and when the target exists without `-f`. The command then
writes nothing. A binarized (ODOL) model is not an MLOD model.

A value of `--lod` is an index of the file, the name of a LOD, or the kind of a LOD, as `model edit --only-lod` takes
them. The command writes the LODs in the order of the file, and an index that occurs two times is written one time. A
value that names no LOD is an error, also when another value names a LOD. The error lists the LODs of the model:

```text
$ dayzmake model export --lod 9 crate.p3d
error: crate.p3d: the model has no LOD "9"; it has 0 (Resolution 1), 1 (Geometry), 2 (Memory)
```

`--no-proxies` leaves out the proxies of each LOD: their faces, their selections, and the points that nothing else
uses. A point stays if another face, a sharp edge or another selection uses it. The normals stay too.

An export of some LODs, or without the proxies, is **partial**. Its text has `"partial": true`, and each LOD has its
`index`. Run [`model import`](#dayzmake-model-import) on a whole export only: a model needs all its LODs.

The limits are 256 MiB of MLOD data and 512 MiB of JSON text. Only the LODs that the export writes count for them.
The command refuses a larger model or text.

### The JSON format

```json
{"format": "dayzmake-mlod", "format_version": 1, "version": 257,
 "lods": [{"resolution": 1.0, "name": "Resolution 1", "version": [28, 256], "flags": 0,
   "points": [[0.0, 0.0, 0.0, 0]], "normals": [[0.0, 0.0, -1.0]],
   "faces": [{"corners": [[0, 0, 0.0, 0.0], [0, 0, 1.0, 0.0], [0, 0, 0.0, 1.0]],
              "flags": 0, "texture": "", "material": "", "spare": null}],
   "tags": [{"property": ["autocenter", "0"]}, {"mass": [1.0]}, {"sharp_edges": [[0, 0]]},
            {"uv_set": {"id": 0, "uvs": [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]}},
            {"animation": {"time": 0.0, "points": [[0.0, 0.0, 0.0]]}},
            {"selection": {"name": "Component01", "points": [[0, 1]], "faces": [[0, 1]]}},
            {"raw": {"name": "#X#", "active": 1, "hex": "00ff"}}]}]}
```

- A point is x, y, z and its flags. A corner is the index of its point, the index of its normal, u and v.
- `spare` is the unused fourth corner of a triangle. It can be missing.
- `name` of a LOD helps you to find the LOD. `import` ignores it, so a change of `name` has no effect. It can be
  missing.
- `index` is the index of the LOD in the whole model. Only a partial export has it, and `import` ignores it.
- `partial` says that the text is a partial export, see `--lod` and `--no-proxies`. Only such a text has it, and
  `import` refuses it.
- An entry of a selection is an index and its weight byte. The tags `#Selected#`, `#Lock#` and `#Hide#` are
  selections too.
- A tag has a typed form only if it is active and if the typed form gives the same bytes. Each other tag is `raw`,
  with its bytes in hexadecimal.
- A number that is not finite is a string with its bits, for example `"0x7fc00000"`.
- All other fields are necessary, and an unknown field is an error.

### The GLB file

A target with the ending `.glb` gets a binary glTF 2.0 file instead of the JSON. Blender and other 3D programs
open it. The ending counts in any case of its letters; every other target, and a command without a target, writes
the JSON.

```text
$ dayzmake model export crate.p3d crate.glb
```

A GLB file has one mesh with the triangles of one LOD: the LOD that `--lod` names, or the first visual LOD of the
model. The command refuses a selection of more than one LOD, and a LOD without faces:

```text
$ dayzmake model export --lod 0 --lod memory crate.p3d crate_memory.glb
error: a GLB file has one LOD; --lod selects 2
$ dayzmake model export --lod memory crate.p3d crate_memory.glb
error: crate.p3d: the LOD has no faces
```

The axes of an MLOD model are not the axes of glTF. An MLOD model has x to the right, y up and z forward, and its
axes are left-handed: the faces and the normals point into a solid. glTF is right-handed with y up, and its front
is +z. The command mirrors the model at x = 0, which changes the hand of the axes, and keeps +z as the front:

| MLOD | GLB |
|---|---|
| point (x, y, z) | (-x, y, z) |
| the order of the corners | the same: the cross product points in before the mirror and out after it |
| normal (x, y, z), points in | (x, -y, -z), with the length 1 |
| u, v | the same |
| quad | the triangles (0, 1, 2) and (0, 2, 3) |

A normal that is not finite, or that has no length, gets the direction of its face. A face without area keeps its
triangles, so a triangle gives one triangle and a quad gives two.

Each different pair of texture and material of the LOD is one material and one primitive, in the order of the
first face that uses it. The name of the material is its texture and its material, as `a.paa | a.rvmat`. The two
names are also in `extras` of the material. Both names can be empty: the material is then called `(none)`, and with
one empty name it has only the other name.

The file is not a model. It has the name of each texture and each material, but no texture, no selection, no other
LOD, no LOD number and no tag. The proxies of the LOD are in the file unless you give `--no-proxies`. A binarized
(ODOL) model has no GLB file, because the command reads MLOD models only.

The file has a JSON chunk with the mesh, its materials and its accessors, and a binary chunk with the positions,
the normals, the UV and the indexes. The name of the mesh and of its node is the name of the LOD. The length of
each chunk is a multiple of 4 bytes.

The limits are 10 000 different pairs of texture and material in the LOD, 512 MiB of JSON text, and 4 GiB for the
whole file. The command refuses a larger one.

## dayzmake model import

Make an editable (MLOD) model from the JSON of [`model export`](#dayzmake-model-export). The command needs no DayZ
install.

<div class="synopsis">

```text
dayzmake model import [-v] [-f] <source> <target>
```

</div>

| Option | Default | Meaning |
|---|---|---|
| `<source>` | | The JSON file to read, of at most 512 MiB. |
| `<target>` | | The model file to write. |
| `-f`, `--force` | off | Overwrite the target. |
| `-v`, `--verbose` | off | No effect on this command. |

An unchanged JSON file gives the same model as the one that `export` read. It gives the same bytes if that file has
no bytes after its last LOD, because `export` does not keep them. The command checks the indexes and the
sizes that the file format needs, but not the model itself. Run [`model check`](#dayzmake-model-check) on the result.
The command ignores a byte order mark at the start of the file, which some Windows tools write.

The command refuses a partial export, because a model needs all its LODs:

```text
$ dayzmake model export --lod memory crate.p3d crate_memory.json
$ dayzmake model import crate_memory.json crate_memory.p3d
error: crate_memory.json: invalid model JSON: this is a partial export; import needs an export with all LODs and proxies at line 1 column 73
```

The exit status is 1 when the JSON is not correct, when the model is too large, and when the target exists without
`-f`. The command then writes nothing. An error in the JSON names the place:

```text
$ dayzmake model import bad.json bad.p3d
error: bad.json: invalid model JSON: unknown field `textur`, expected one of `corners`, `flags`, `texture`, `material`, `spare` at line 2 column 411
```

## dayzmake model info

Give all that is known about one object.

<div class="synopsis">

```text
dayzmake model info [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--at <x,y,z>] [--yaw <degrees>] [--only <pattern>]... [--json] <name>
```

</div>

| Option | Default | Meaning |
|---|---|---|
| `-v`, `--verbose` | off | Add one line for each source that was read, and name the proxy models that the size does not have. |
| `--experimental` | off | Use the experimental branch. |
| `--dayz <dir>` | the Steam install | A DayZ client or server folder (`<dir>/dta/scripts.pbo`). |
| `-m <mods>`, `--mod <mods>` | game only | Also read these mods (see [`api`](api.md)). |
| `--refresh` | off | Read all models and configs again. |
| `--max <n>` | 120 | Show at most `n` items of each list, and at most `n` points of one memory point name. `0` shows none. A list that it cuts ends with `... <n> more (raise --max)`, and the number in its title is the one before the cut. |
| `--at <x,y,z>` | none | The position of the object in the world, in metres. The answer then gives the world place of each memory point and each door. See [The world place of a value](#the-world-place-of-a-value). |
| `--yaw <degrees>` | 0 | The turn of the object around the vertical axis, in degrees clockwise seen from above. It needs `--at`. |
| `--only <pattern>` | all sections | Show only these sections, separated by commas. Repeat it to add sections. See [The sections of the answer](#the-sections-of-the-answer). |
| `--json` | off | Print JSON instead of text. |

`<name>` is one of these:

- The path of a `.p3d` file on disk that exists. dayzmake reads this file only. It needs no install and builds no
  cache. A file of more than 256 MiB is refused.
- A class name, in any case, for example `Land_Wall_Gate_Wood1`. A name in `CfgVehicles` wins. `CfgWeapons/M4A1`
  names one class exactly.
- A model path, with `/` or `\`, in any case, with or without `.p3d`. The answer then lists the classes that use
  the model.

An unknown name is an error. The message names similar names and suggests `model find`.

A class:

```text
$ dayzmake model info Land_Wall_Gate_Wood1
Class:      Land_Wall_Gate_Wood1 (CfgVehicles, vanilla)
Model:      DZ\structures\walls\Wall_Gate_Wood1.p3d   ODOL v56
Size:       W 1.20 (x)  H 2.36 (y)  L 0.20 (z) m
Collision:  W 1.19      H 1.59      L 0.23 m
Origin:     centred, centre (-0.10, 0.18, -0.01); box from (-0.61, -1.18, -0.09) to (0.60, 1.18, 0.11)
Ground:     author's zero is 1.00 m above the lowest point
            can sink up to 1.00 m; follows the slope (placement = slopelandcontact)
To place:   world file or class name (SetPosition, spawner, .dze):
              y = ground + 0.18 puts the author's zero on the ground
              y = ground + 1.18 puts the lowest point on the ground
            model path (CreateStaticObjectUsingP3D, spawner, .dze):
              y = ground + 0.00 puts the author's zero on the ground
              y = ground + 1.00 puts the lowest point on the ground
            The model follows the slope, so these heights are accurate to some centimetres.
Memory points (4):
  bsphere  (-0.60, -0.18, 0.02)
  doors1  (0.55, 0.62, -0.03)
  doors1_action  (0.10, 0.71, -0.03)
  doors1_axis  (-0.39, 0.10, 0.04)
Animations (1):
  Doors1  (source doors1)
```

A model path ends with the classes that use the model:

```text
$ dayzmake model info 'dz\structures\walls\wall_gate_wood1.p3d'
Model:      DZ\structures\walls\Wall_Gate_Wood1.p3d   ODOL v56
Size:       W 1.20 (x)  H 2.36 (y)  L 0.20 (z) m
…
Classes (1):
  CfgVehicles/Land_Wall_Gate_Wood1 (vanilla)
```

A loose MLOD file:

```text
$ dayzmake model info small.p3d
Model:      small.p3d   MLOD
Size:       W 1.00 (x)  H 1.00 (y)  L 0.00 (z) m
Collision:  none
Origin:     author's coordinates (MLOD stores no centre); box from (0.00, 0.00, 0.00) to (1.00, 1.00, 0.00)
Ground:     none
To place:   world file or class name (SetPosition, spawner, .dze):
              y = ground + 0.50 puts the author's zero on the ground
              y = ground + 0.50 puts the lowest point on the ground
            model path (CreateStaticObjectUsingP3D, spawner, .dze):
              y = ground + 0.00 puts the author's zero on the ground
              y = ground + 0.00 puts the lowest point on the ground
```

### The sections of the answer

The options `--only` (MCP argument `only`) shows some sections of the answer only. It takes one name or several,
separated by commas. It can be given more than once, and the names add up:

| Section | The lines and the lists of the answer |
|---|---|
| `memory-points` | The Memory points list. |
| `animations` | The Animations list. |
| `doors` | The Doors list, or the note that says why there are none. |
| `proxies` | The Proxies list. |
| `slots` | The Proxies list, with the attachment slots only. `--max` counts these. |
| `seats` | The Proxies list, with the seats of a vehicle only. `--max` counts these. |
| `proxy-placements` | The Proxy places list. |
| `ground` | The `Ground:` lines. |
| `placement` | The `To place:` lines. |
| `parts` | The `With parts:` and `Parts:` lines. |
| `roadway-heights` | The Roadway heights list. |
| `classes` | The Classes list. |
| `properties` | The Properties list. |

The lines `Class:`, `Name:`, `Model:`, `Turned:`, `Size:`, `Collision:` and `Origin:` are always there, and so is
the `World:` block of [`--at`](#the-world-place-of-a-value).

A name that is no section is an error. The error lists the sections, and the command reads nothing:

```text
$ dayzmake model info --only door Land_Wall_Gate_Wood1
error: --only: "door" is not a section; the sections are memory-points, animations, doors, proxies, slots, seats, proxy-placements, ground, placement, parts, roadway-heights, classes, properties
```

### The lines of the answer

| Line | Meaning |
|---|---|
| `Class:` | The class, its top-level class and the source that defines it. `not placeable` marks a class with a `scope` of 0 or without a `scope`. |
| `Name:` | The in-game name, when the class has one. |
| `Model:` | The model path and its format. `(file from …)` appears when another source replaces the file. |
| `Size:` | The box of the visible mesh of the model itself: the first visual LOD, without proxies. |
| `Collision:` | The box of the Geometry LOD. `none` when there is none. |
| `With parts:` | The size of the whole object (see below). It appears when it differs from `Size:`, also when `Size:` is `none`, or when it is not complete. |
| `Parts:` | For a model path or a file: some parts can be hidden. For a class: the start state hides all parts (see below). |
| `Turned:` | The game turns an object of this class name, so x and z have the other sign than in the file (see [below](#turned-classes)). |
| `Origin:` | Where the zero of the model space is, the centre of a centred model, and the box of the visible mesh in this space. [Where the object is](../guides/place-objects.md#where-the-object-is) uses them. |
| `World:` | The position and the turn of the object, from `--at` and `--yaw`, and how a value becomes a place (see [below](#the-world-place-of-a-value)). |
| `Ground:` | The offset between the lowest point of the whole object and the zero of the author. |
| `To place:` | The height to write, for each way of placing the object. |
| `No doors:` | Why a model has no doors and no openings (see [below](#the-doors-and-the-openings)). |
| `Corrected:` | A shipped correction of the model changes its doors (see [below](#the-doors-and-the-openings)). |
| Lists | Roadway heights, memory points, animations (doors and other), proxies, the places of the proxies, doors and, for a model path, classes and properties. |

A class is measured in its start state. A model path or a file is measured as a whole, with every part.

A memory point name shows one point for each vertex of its selection, as `dayzmake inspect` does:

```text
Memory points (2):
  door_axis  (0.00, 0.00, 0.00), (0.00, 1.00, 0.00)
  pos center  (0.00, 0.00, 0.00)
```

An axis is such a selection of two points, and a caller that reads only the first point gets one end of it.
`--max` also limits the points of one name; the line then says how many it leaves out. When the
names of a model have more than 65,536 points together, each name shows only its first point.

### Turned classes

The game turns the model of a class with `reversed = 1` by 180 degrees about the vertical axis. Vehicles, most
items and the infected are such classes. `reversed` counts when it is a number that is not 0. A class can inherit
it. dayzmake takes a class without the value as not turned; this was not checked in the game.

For such a class, `model info` gives x and z in the axes of the game: the box, the centre, the memory points and
the box of the whole object. The sizes, the heights and `model find` do not change. The answer says so:

```text
Turned:     placed by class name, the game turns it by 180 degrees (reversed = 1); x and z are the game's.
            An object in the world file or placed by its model path has the axes of the model.
```

The memory points `boundingbox_min` and `boundingbox_max` keep their names. So `boundingbox_max` can have the
smaller x and z.

An object that you place by its model path has no class, so the game does not turn it. An object of a world file
is turned only when the game gives it a turned class. That happens when the model has a `class` property (tested:
`house`) and the config has a class `Land_<file name without .p3d>`. In the game, the `Land_*` and `StaticObj_*`
classes have `reversed = 0`, so the usual objects of a world are not turned. Run `model info` with the model path
to get the axes of the file.

### The start state

Parts that a `hide` animation hides in a new object of the class do not count. The start value of an animation
follows the rule of the engine, which was checked in the game. An animation in a model has a name and a source.
`AnimationSources` is the class of this name in the config class. Case does not count.

1. `AnimationSources` has a class with the name of the source: its `initPhase` is the start value when its own
   `source` is `user`. With another `source`, the start value is 0.
2. There is no such class, and the source is `user` or empty: the class with the name of the animation gives the
   `initPhase`. Without this class, the start value is 0.
3. In all other cases, the start value is 0.

The start state of some classes hides all parts, for example of a fence that you build step by step. Scripts
show the parts later. `model info` then gives the size of all parts and prints the line `Parts: the start state
hides all parts; this is the size of all of them`.

### The whole object

A proxy that is an attachment slot in the config is empty on a new object. The seats of a vehicle are also empty:
these are the proxies of classes with the base class `ProxyCrew`. dayzmake does not count these proxies, and marks
them in the list with `(attachment slot)` or `(seat)`. The other proxies are fixed parts of the object. The whole
object is the visible mesh and the visible meshes of these parts. Some objects, such as a fence, have no visible
mesh of their own: `Size:` is then `none`, and `With parts:` gives the size.

A part can be turned, scaled or mirrored. dayzmake measures the vertices of the part after that, within 1 mm.
For a very detailed part it uses the box of the part instead, so the size can be too large. This limit is
1,024 corners of the convex hull for one model. No object of the game is different because of it.

`Ground:`, the lowest point in `To place:` and `model find` use the whole object. When a part is lower than the
own mesh, `Ground:` has the line `a part reaches lower than the mesh`. A `.p3d` file on disk is measured alone:
dayzmake does not read its parts.

An MLOD model has no centre. As a proxy, dayzmake places its own coordinates, which are those of the author. The
proxies of an MLOD model count too: the triangle of a proxy gives its place, as in the binarized model.

When dayzmake cannot measure a fixed proxy, or a limit cuts the walk, the size is not complete. `With parts:`
says so, and `-v` names the models.

An object of parts only:

```text
$ dayzmake model info Fence
Class:      Fence (CfgVehicles, vanilla)
Name:       Fence
Model:      DZ\gear\camping\fence.p3d   ODOL v56
Turned:     placed by class name, the game turns it by 180 degrees (reversed = 1); x and z are the game's.
            An object in the world file or placed by its model path has the axes of the model.
Size:       none
Collision:  W 0.01      H 0.01      L 0.01 m
With parts: W 4.29      H 3.82      L 2.29 m
Parts:      the start state hides all parts; this is the size of all of them
…
Ground:     author's zero is 0.51 m above the lowest point
            can sink up to 0.51 m; follows the slope (placement = slopelandcontact)
…
```

### The doors and the openings

A building model gives the ways into it and the doors between its rooms, from its collision mesh. A model that is
no building has no such list, and the answer says why:

```text
$ dayzmake model info house.p3d
Model:      house.p3d   MLOD
Collision:  W 10.20      H 4.20      L 6.20 m
Origin:     author's coordinates (MLOD stores no centre)
Doors (3):
            positions in metres from the author's zero, along the axes of the model file; a direction points out of the building; a way in leads to a floor
  door  x 0.00  z -3.00  dir (0.00, -1.00)  width 1.00 m  sill 0.10 m
  opening  x 3.50  z 2.85  dir (0.00, 1.00)  width 1.00 m  sill 0.10 m
  inner-door  x -2.00  z 1.00  across x  width 1.00 m  sill 0.10 m  top 2.10 m
```

The line under the title names the zero of the values and their axes, because they can differ from those of the
other values: see [Turned classes](#turned-classes) and `Origin:`. It also says whether a way in leads to a floor.

| Value of the line | Meaning |
|---|---|
| the kind | `door` leads outside, `opening` is an open side or a gap in a wall, and `inner-door` leads from one room to another. |
| `x`, `z` | The middle of the door, in metres. |
| `dir` | The direction out of the building. The direction of an inner door is across its leaf, and the line names only the axis of it. |
| `width` | The width of the door. |
| `sill` | The height of the lower edge of the door, or of the floor in an opening. It counts from the same zero as `x` and `z`, so a door and a memory point at the same height in the model give the same height in the world. |
| `top` | The height of the upper edge of an inner door. It counts from that zero too. |
| `steps` | The model has steps or a ramp in front of the door. It appears only with steps. |
| `at` | The place in the world, with [`--at`](#the-world-place-of-a-value). |

The doors are those of [`model plan`](#dayzmake-model-plan), which draws them on the floor plan. A building is a
model with a body of at least 9 m2 between 0.3 and 2.5 m over the zero, which reaches 1.8 m over the zero and is at
most 300 m long, wide and high.

A model that is no building, or that has no collision mesh, has a note in place of the list. The note says what is
missing:

```text
No doors:   no building, so doors are not searched. A building has a body of at least 9 m2 between 0.3 and 2.5 m over the zero, reaches 1.8 m over the zero and is at most 300 m long, wide and high.
```

For some models of the game, dayzmake has corrected doors. The answer then says so, as `model plan` does:

```text
Corrected:  entrances (shipped correction).
```

A correction that is for another version of the model does not change the doors, and the line says that too.

### The place of the proxies

The list `Proxy places` gives the place of each proxy of the model. The values are those that
[`model edit`](#dayzmake-model-edit) takes: the name of the selection for `--move-proxy` and `--turn-proxy`, the
position, and the two directions.

```text
Proxy places (3):
            positions and directions in the axes of the model file, as model edit --move-proxy and --turn-proxy take them
  proxy:t22\a.001  (3.00, 0.00, 0.00)  forward (0.00, 1.00, 0.00)  up (0.00, 0.00, 1.00)  LOD 0 (Resolution 1)
  proxy:t22\b.001  (0.00, 2.00, 1.00)  forward (0.00, 1.00, 0.00)  up (-0.50, 0.00, 0.87)  LOD 0 (Resolution 1)
  proxy:t22\c.001  (-1.00, 0.50, 2.00)  forward (0.35, 0.93, -0.07)  up (-0.21, 0.15, 0.97)  LOD 0 (Resolution 1)
```

The `forward` direction is the direction that the attached model looks along, and `up` is the direction that is up
for it. Two directions are enough for `--turn-proxy`, because the third one follows from them.

An item is one place, not one proxy: a selection that two LODs place differently gives one item for each place, and
each item names the LODs that have it. A selection that every LOD places at the same spot is one item.

The values have the axes of the model file, and they count from the zero of the file. A binarized model has the
zero of its centre, so `Origin:` gives the offset of these values. `model edit` changes MLOD models only, so the
values of a binarized model are those of the file that `binarize.exe` made it from, moved by the centre.

### The world place of a value

`--at <x,y,z>` and `--yaw <degrees>` (MCP arguments `at` and `yaw`) place the object in the world. The answer then
gives the place of each memory point and of each door, in the world. `--yaw` is in degrees, clockwise seen from
above, as the heading of an object in the game. Without `--yaw`, the turn is 0, and `--yaw` without `--at` is an
error.

```text
$ dayzmake model info --at 1000,50,300 --yaw 90 Land_House
World:      at (1000.00, 50.00, 300.00), yaw 90.00 degrees clockwise seen from above
            a value v of this answer is at at + yaw(v)
```

A value `v` of the answer is at `at + yaw(v + offset)`. The offset is zero for a model that stores its centre, and
then the position of the object is the zero of the answer. An MLOD model stores no centre: its values are those of
the author, and the game puts the centre that `binarize.exe` computes at the position. The offset is then the other
sign of that centre, and the second line of the block says so:

```text
World:      at (1000.00, 50.00, 300.00), yaw 90.00 degrees clockwise seen from above
            a value v of this answer is at at + yaw(v + (-1.10, -0.18, -0.45)): an MLOD file stores
            no centre, so v counts from the centre that binarize.exe computes
```

The values that a [turned class](#turned-classes) has are the axes of the game already, so the turn of `--at` is
the only turn that the answer adds. A value of a memory point or a door that is at `x`, `y` and `z` of the answer
is at these places in the world:

| Place | The value |
|---|---|
| x | `at.x + (x + offset.x) * cos(yaw) + (z + offset.z) * sin(yaw)` |
| y | `at.y + y + offset.y` |
| z | `at.z - (x + offset.x) * sin(yaw) + (z + offset.z) * cos(yaw)` |

A direction turns in the same way, without the position and the offset.

```text
$ dayzmake model info --at 1000,50,300 --yaw 90 --only doors Land_House
Doors (3):
            positions in metres from the author's zero, along the axes of the model file; a direction points out of the building; a way in leads to a floor
  door  x 0.00  z -3.00  dir (0.00, -1.00)  width 1.00 m  sill 0.10 m  at (997.45, 49.00, 300.00)
```

### Ground and placement

`can sink up to` appears only with a sign that the model is made for the ground: a `placement` property, a Land
Contact LOD or the property `class = house`. It does not appear for a depth that shows as 0.00 m.

`follows the slope` appears when the `placement` property begins with `slope`, also for a model that cannot sink.
The value `slopelandcontact` counts only for a model with a Land Contact LOD.

`To place:` gives the height at scale 1. Ways of placing that show the same height share a block.

For an MLOD model, the heights are those of the model after `binarize.exe`. An MLOD file stores no centre, so
dayzmake computes the centre that `binarize.exe` gives the model. See
[MLOD models](../guides/place-objects.md#mlod-models). `Ground:` is `none` for an MLOD model.

### Unreadable models

When the model of a class cannot be read, `Size:` says `unreadable: <reason>`. dayzmake prints the rest that it
knows and ends with status 0. A `.p3d` file on disk that cannot be read is an error, with status 1.

### JSON

`--json` prints one line: `{"schema": 1, "entries": [...]}`. There is one entry for each class that matches. All
lengths are unrounded, in metres. A value that dayzmake does not know is `null`. With `--only`, the fields of the
sections that it does not name are not in the entry.

| Field | Meaning |
|---|---|
| `class` | The class path, or `null` for a model path or a file. |
| `display_name`, `description` | The in-game name and the short description; empty without one. |
| `source` | `vanilla` or the mod name; `null` for a file. |
| `placeable` | `false` for a class with a `scope` of 0 or without a `scope`; `null` without a class. |
| `model`, `model_source` | The model path (or the file) and the source of the file that wins. |
| `format` | `ODOL v<n>` or `MLOD`. |
| `error` | Why the model is unreadable, else `null`. |
| `size`, `collision` | `{x, y, z}`: width, height and length of the model itself. |
| `whole_size` | `{x, y, z}` of the whole object, the size that `model find` shows; `null` for a file with proxies. |
| `box`, `collision_box` | `{min: {x, y, z}, max: {x, y, z}}` in model space. |
| `center` | The bounding centre that the file stores; `null` for MLOD. |
| `follows_slope` | `true` when the model follows the slope of the ground. The heights in `placement` are then accurate to some centimetres. |
| `binarized_center` | For MLOD, the centre that `binarize.exe` computes, in the coordinates of the author; else `null`. |
| `parts_can_be_hidden` | `true` for a model path or file with hide animations. |
| `all_parts_hidden` | `true` when the start state of the class hides all parts. The sizes are then those of all parts. |
| `reversed` | `true` when the game turns the class by 180 degrees. `box`, `collision_box`, `center`, `binarized_center`, `memory_points`, `doors` and `with_parts.box` are then in the axes of the game. |
| `world` | The place of the values in the world: `at`, `yaw` and `offset` of [`--at`](#the-world-place-of-a-value); `null` without `--at`. |
| `ground` | `offset` (zero of the author minus the lowest point of the whole object), `mesh_offset` (the same for the own mesh, or `null`), `can_sink`, `follows_slope`, `placement_property`. |
| `placement` | A list of `{methods, anchor, y}`. `methods` has `world_file`, `class_name` or `model_path`. `anchor` is `author_zero` or `lowest_point`. `y` is the height above the ground at scale 1. Only ways with exactly equal heights share an item. The text also merges heights that show the same. |
| `with_parts` | The whole object: `size`, `box`, `left_out` (model paths) and `cut`; `null` without proxies or for a file. The size is not complete when `left_out` has items or `cut` is `true`. |
| `roadway_heights` | The y of the Roadway surfaces in model space. |
| `memory_points` | A list of `{name, x, y, z, points, world}`. `points` is a list of `{x, y, z}` with every point of the selection, in the order of the file. `x`, `y` and `z` are the first of them, for callers that read one point. `world` is a list of `{x, y, z}` with the place of each point, in the same order; `null` without `--at`. |
| `animations` | A list of `{name, source}`. |
| `doors` | `items`, `enterable`, `zero`, `axes` and `notes`; the field is not in the entry when `--only` leaves the doors out. Each item has `kind` (`door`, `opening` or `inner-door`), `x`, `z`, `sill`, `width`, `dir` (`{x, z}`), `steps`, `top` and `world`; see [The doors and the openings](#the-doors-and-the-openings). `zero` is `author` or `centre`, and `axes` is `file` or `game`. `notes` holds the text of the lines that say why there are no doors, and what a correction changed. |
| `proxies` | A list of `{model, count, slot, seat}`. `slot` marks an attachment slot and `seat` a seat of a vehicle. Both are `null` for a file. |
| `proxy_placements` | `items` and `note`; the field is not in the entry when `--only` leaves the places out. Each item has `selection` (the name as `model edit` takes it, or `null`), `model`, `position`, `forward`, `up` and `lods` (a list of `{index, name}`); see [The place of the proxies](#the-place-of-the-proxies). `note` says why the model file gives no places, or which LODs it does not hold, so that some proxies are not listed. |
| `classes` | For a model path: a list of `{class, source, placeable}`. |
| `properties` | A list of `{name, value}`, in the order of the model. |
| `truncated` | The number of list items that `--max` left out, the points of a memory point name included. |

## dayzmake model render

Draw a picture of one object into a PNG file.

<div class="synopsis">

```text
dayzmake model render [-v] [-f] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--view <view>] [--turn <degrees>] [--background <colour>] [--size <px>] <name> <target>
```

</div>

| Option | Default | Meaning |
|---|---|---|
| `-v`, `--verbose` | off | Print one line for each source that was read, and the file of the picture in the cache, if it is stored. |
| `-f`, `--force` | off | Replace an existing target. |
| `--experimental` | off | Use the experimental branch. |
| `--dayz <dir>` | the Steam install | A DayZ client or server folder. |
| `-m <mods>`, `--mod <mods>` | game only | Also read these mods, as for `model info`. |
| `--refresh` | off | Read all models and configs again, and draw the picture again. |
| `--view <view>` | all four | One view: `front`, `side`, `top` or `angled`. |
| `--turn <degrees>` | 0 | Turn the camera around the vertical axis. See [The turn of the camera](#the-turn-of-the-camera). |
| `--background <colour>` | `light` | `light` or `dark`. See [The background](#the-background). |
| `--size <px>` | 1024 | The width and height of the picture, 64 to 4096 pixels. |

`<name>` is as for [`model info`](#dayzmake-model-info): a class name, a model path or a `.p3d` file on disk.
`<target>` is the PNG file to write. The command keeps an existing target when you do not give `-f`, and also when
the command fails.

Without `-v`, the command prints only what you must know about the picture. It prints the `Turned:` lines of
`model info` for a [turned class](#turned-classes). It prints how many attachment slots are empty, for example
`Not drawn: 14 attachments (empty slots)`. Else it prints nothing. The picture does not show these texts.

```text
$ dayzmake model render -v Land_Wall_Gate_Wood1 gate.png
# config vanilla: 133219 classes, stable build 27408730
# models vanilla: 10623 models, 0 .p3d entries that are not models
# picture /home/user/.cache/dayzmake/api/pictures/d63982510092194dbcbf5fe9e3a8d49dbb5cc8e1.png
```

### The picture

Without `--view`, the picture is a sheet of four views:

| Part of the sheet | View | Looks along | Right on the page | Up on the page |
|---|---|---|---|---|
| Top left | `front` | +z | +x | +y |
| Top right | `side` | +x | -z | +y |
| Bottom left | `top` | -y | +x | +z |
| Bottom right | `angled` | 45 degrees round, 30 degrees down | +x and -z | +y |

"Front" is the view along the z axis. A model does not store which side is its front.

- `front`, `side` and `top` have one scale, so you can compare their lengths.
- They have a grid in metres. The label at the top of a view, such as `0.2m`, is the distance between two lines.
  The numbers at the lines are metres from the zero of the author.
- `front` and `side` show a brown ground line (orange on the dark page) at the zero of the author. All that is
  below the line is below the ground when you put the zero of the author on the ground.
- `angled` has its own scale. It shows the sizes of the drawn model in metres, and a marker of the axes.
- A view that is too small has no labels.

The light is a fixed light that turns with the camera, not the light of the game. Animations are not played.

One fixed tone curve lifts the colours of the model, because the game shows dark materials lighter. Each colour
channel `v` (0 to 1) of a lit sample becomes `(v + sqrt(v)) / 2`. Black and white stay. The page, the grid, the
ground line and the labels do not change.

### The turn of the camera

Without `--turn`, no view shows the faces towards +z and +x. `--turn` turns the camera around the vertical axis. The
angle is in degrees, clockwise seen from above, as the heading of an object in the game. All views turn together.

| `--turn` | `front` looks along | Face that `front` shows | Right on the page |
|---|---|---|---|
| 0 | +z | the face towards -z | +x |
| 90 | +x | the face towards -x | -z |
| 180 | -z | the face towards +z | -x |
| 270 | -x | the face towards +x | +z |

With 180, `front` shows the back, `side` the other side and `angled` the opposite corner. `side` always looks 90
degrees further than `front`. On the page of `top`, the direction of `front` is up.

- The object does not turn. The numbers of the grid, the names of the axes and the sizes stay those of the object, so a
  coordinate that you read is correct for each turn. The name of an axis is at the end where its values grow.
- `front`, `side`, `top` and the sheet need a multiple of 90. `angled` takes any angle, for example 22.5.
- dayzmake takes the angle modulo 360, so -90 is 270.

To see the back of the gate, run:

```text
$ dayzmake model render --turn 180 Land_Wall_Gate_Wood1 gate-back.png
```

### The background

The page is light, so white and very light parts of an object are hard to see. With `--background dark`, the page is
black, the labels are white, and the grid and the ground line have colours that fit. The colours of the object do not
change. Black parts, such as tyres, are easier to see on the light page.

```text
$ dayzmake model render --background dark OffroadHatchback car.png
```

### What the picture shows

The picture shows the parts that [`model info`](#dayzmake-model-info) measures for the same name:

- A class is drawn in its [start state](#the-start-state), with its `hiddenSelectionsTextures` and
  `hiddenSelectionsMaterials`. So a red and a green variant of one model look different. The start state of some
  classes hides all parts. dayzmake then draws all parts.
- A model path or a file is drawn whole, with its own textures.
- The picture of a [turned class](#turned-classes) has the axes of the game: dayzmake turns it by 180 degrees. The
  picture of a model path or a file has the axes of the model.
- Fixed proxies are drawn with their own model, also those of an MLOD model. Attachment slots are empty on a
  new object, so they are not drawn, and the command says how many. The seats of a vehicle are also empty; the command
  does not count them.
- A loose `.p3d` file takes its textures and proxy models from the game and the mods. Thus it needs an install.

dayzmake does not apply the macro maps of `Multi` materials. So some parts of a vehicle, such as bumpers and hubs,
look white. To see their shape, use [`--background dark`](#the-background).

A texture that is not found gives the warning [`render-missing-texture`](warnings.md#render-missing-texture), and
the part is grey. A missing layer or mask of a `Multi` material is left out. A proxy model that is not drawn gives [`render-missing-proxy`](warnings.md#render-missing-proxy).

### Limits

A model from a mod can ask for much time and memory. So each picture has limits:

| Limit | Value | Past the limit |
|---|---|---|
| Triangles | 4,000,000 | The command fails. |
| Files that the picture reads | 4096 | [`render-file-limit`](warnings.md#render-file-limit) |
| Decoded textures | 512 MiB | [`render-texture-budget`](warnings.md#render-texture-budget) |
| Samples that the triangles cover (4 samples for each pixel) | 2^31 | The command fails. |
| Texture maps that these samples read (a `Multi` material reads each of its maps) | 2^32 | The command fails. |
| Headers of the PBOs that are read | 256 MiB | The files of the other PBOs do not load. |

A drawing at the limit of the samples or of the maps takes about one to one and a half minutes. At all limits, a
picture takes about 2 to 2.5 GiB of memory. The vanilla models that we tried are far below the limits of files and
textures. A large building from above at 4096 pixels reads about 3.7 * 10^9 texture maps.

### The picture cache

dayzmake keeps each picture in the folder `pictures` of the [cache](environment.md). It draws a picture again when
one of these changes: the object, the view, the turn, the background, the size, the version of
dayzmake, the list or the order of the mods, a PBO of one of them, or the loose file. It does not keep a picture when a file changes while it draws. It keeps
the warnings of a picture with the picture, and each call gives them again. The pictures have a limit of 256 MiB
together. Past the limit, dayzmake removes the oldest ones until at most 90 % of the limit are left. Programs that
run at the same time can use one cache folder. They share the size of the pictures in the file `pictures/.size`.

If dayzmake cannot create the cache folder, it draws the picture without a cache and gives the warning
[`api-cache`](warnings.md#api-cache).

Like `model info`, each call reads the catalogue first. For a small model this takes most of the time.

## dayzmake model plan

Draw the floor plan of one model into an SVG or PNG file. Use it to find the doors of a building.

<div class="synopsis">

```text
dayzmake model plan [-v] [-f] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--cut <m|all>] [--size <px>] [--background <colour>] <name> <target>
```

</div>

| Option | Default | Meaning |
|---|---|---|
| `-v`, `--verbose` | off | Print one line for each source that was read. |
| `-f`, `--force` | off | Replace an existing target. |
| `--experimental` | off | Use the experimental branch. |
| `--dayz <dir>` | the Steam install | A DayZ client or server folder. |
| `-m <mods>`, `--mod <mods>` | game only | Also read these mods, as for `model info`. |
| `--refresh` | off | Read all models and configs again. |
| `--cut <m\|all>` | 1.2 m over the lowest floor | The height at which the walls are cut, -1000 to 1000 m over the zero of the author, or `all` for one plan for each storey. It changes only the cut walls, the floors of the storey and the inner doors. The outside doors are the same at each height. |
| `--size <px>` | 1024 | PNG only: the width and height, 64 to 4096 pixels. |
| `--background <colour>` | `light` | PNG only: `light` or `dark`. |

`<name>` is a class name, a model path or a `.p3d` file on disk, as for [`model info`](#dayzmake-model-info). A file
can be editable (MLOD) or binarized, and it needs no DayZ install. So you can check a house before you binarize it.
A class name that names classes with different models is an error.

The extension of `<target>` selects the format: `.svg` or `.png`. `--size` and `--background` with an `.svg` target
are errors. An SVG plan has 12 px for 1 m, and it has light and dark colours of its own. One model gives the same
bytes on every platform. The command keeps an existing target when you do not give `-f`, and also when the command
fails.

A model without a Geometry LOD has no plan:

```text
$ dayzmake model plan barrel.p3d barrel.svg
error: barrel.p3d has no Geometry LOD, so it has no plan
```

Without `-v`, the command prints only four kinds of lines:

- the `Turned:` lines of a [turned class](#turned-classes), because the plan of such a class has the axes of the model
  file, not those of the game,
- a `No doors:` line for a model [without doors](#models-without-doors),
- a `Corrected:` line for a model with a [shipped correction](#shipped-corrections),
- a `Storeys:` line for a model with several storeys. It names the cut of each storey, for `--cut all` and for one
  storey.

```text
$ dayzmake model plan Land_House_2W03 house.svg
$ dayzmake model plan OffroadHatchback car.png
Turned:     placed by class name, the game turns it by 180 degrees (reversed = 1).
            The plan has the axes of the model file, not those of the game.
No doors:   no building, so doors are not searched. A building has a body of at least 9 m2 between 0.3 and 2.5 m over the zero, reaches 1.8 m over the zero and is at most 300 m long, wide and high.
$ dayzmake model plan Land_House_2W03 house.svg
Storeys:    2, the walls cut at 1.30 m and 3.70 m
```

Without `--cut`, the walls are cut 1.2 m over the lowest floor of the model. This is the cut of its first storey. A
model whose lowest floor is at 1.5 m is cut at 2.7 m, so its ground floor shows its walls. A model without a floor
is cut 1.2 m over the zero of the author.

### One plan for each storey

`--cut all` draws one plan for each storey. The cut of a storey is 1.2 m over its floor. A target `house.svg`
writes `house-storey-1.svg`, `house-storey-2.svg` and so on, and the command names each file:

```text
$ dayzmake model plan --cut all Land_House_2W03 house.svg
Storeys:    2, the walls cut at 1.30 m and 3.70 m
Wrote:      house-storey-1.svg (storey 1, cut 1.30 m)
Wrote:      house-storey-2.svg (storey 2, cut 3.70 m)
```

A model with one storey writes the target itself. A model with more than 20 storeys has the plans of its 20 lowest
storeys.

### How to read a plan

The plan is the view from above, with x to the right and z up. The axes are those of the model file, and they start
at the zero of the author.

| Drawing | Meaning |
|---|---|
| Filled areas, darker when higher | The floors (Roadway LOD) up to 2 m over the floor of the storey of the cut. |
| Thin lines | All sides of the triangles of the collision mesh. |
| Thick lines | The walls: the collision mesh cut at `--cut`. |
| Nothing | A triangle of a `proxy:` selection only marks where the attached model stands. It is no wall and no floor. |
| Dashed rectangle | The smallest rectangle around the body of a building. |
| Cross | The zero of the author. |
| Solid bar with a filled arrow | An outside door. The arrow points outwards. |
| Broken bar with a hollow arrow | An opening without a door. |
| Bar with a tick across each end | An inner door. |

The number at an arrow is the height of the sill in metres over the zero of the author. The plan has all outside
doors and openings, at any height. It has an inner door only when the cut goes through its leaf. The floors are
those of the storey of the cut: the storey over the cut of 1.2 m stands on the floor 1.2 m under that cut, and its
floors lie up to 2 m over it. A shade of a floor is its height over the floor of its storey. A PNG plan also has a
bar of 10 m.

#### Shipped corrections

The rules that find doors and openings can be wrong. dayzmake has corrections for some models of the game, and the plan
of such a model shows the corrected ways in. A `.p3d` file on disk never has a correction. A mod that has a model at
the path of a game model can get the correction of the game model.

The line names the values that the correction gives. They can be `category`, `style`, `storeys`, `entrances` and
`exclusion`. A model with `exclusion` is not a building to use, but the command draws its plan.

```text
$ dayzmake model plan 'dz\structures\industrial\farms\barn_metal_big.p3d' barn.svg
Corrected:  entrances (shipped correction).
```

A correction was made for one version of the model. After the model changes, the doors and the storeys of the plan are
computed again, and the line says it:

```text
Corrected:  category, style. The shipped correction is for another version of the model: its entrances and storeys do not count.
```

#### Models without doors

The command searches doors and openings only in a building. A building here meets all of these conditions:

- Its Geometry LOD has selections `Component01`, `Component02`, and so on, with triangles. A selection that lists
  no triangle has the triangles whose corners are all in its points, so a part of points also counts.
- Its body is what these components have between 0.3 and 2.5 m over the zero of the author, without the doors. The
  body covers at least 9 m<sup>2</sup>.
- The model reaches at least 1.8 m over the zero.
- The model is not longer, wider or higher than 300 m.

The height and the depth come from the corners of triangles. A point that no face uses does not count. A triangle
of a `proxy:` selection counts nowhere. So a model with a proxy of a lamp over its roof has the height of its roof.

A plan of another model has no doors, openings and rectangle, and the command says why in a `No doors:` line. A model
without the selections gets this line:

```text
No doors:   the Geometry LOD has no selections Component01, Component02, ... with faces, so doors are not searched.
```

Make the selections with Find Components in Object Builder before you use the plan to check a model.

Rules compute the doors and openings from the collision mesh, so they can
be wrong. See [Shipped corrections](#shipped-corrections).

## dayzmake model sheet

Write a catalogue of models into a folder, as static web pages. Use it to choose buildings for a map. The guide
[A catalogue of models](../guides/model-catalogue.md) shows the work.

<div class="synopsis">

```text
dayzmake model sheet [-v] [-f] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--all] [--threads <n>] <folder> [<name>]...
```

</div>

| Option | Default | Meaning |
|---|---|---|
| `-v`, `--verbose` | off | Print one line for each source that was read. |
| `-f`, `--force` | off | Replace the sheet that the folder has. |
| `--experimental` | off | Use the experimental branch. |
| `--dayz <dir>` | the Steam install | A DayZ client or server folder. The pages then say `build unknown`. |
| `-m <mods>`, `--mod <mods>` | game only | Also read these mods, as for `model info`. |
| `--refresh` | off | Read all models and configs again, and draw all pictures again. |
| `--all` | off | All models, not only the buildings. |
| `--threads <n>` | 4 | The threads that read and draw. Without it, 4 or the number of processors when that is smaller. More than 64 count as 64. |

Without a `<name>`, the sheet has the buildings. With names, it has exactly these models. A name is a class name, a
model path or a regular expression on the model path, tried in this sequence. A name without a model is an error.
`--all` together with a name is an error.

The sheet has one list page for each group of models and one page for each model. A page of a model has one floor
plan for each storey, six pictures of 400 px, the doors and all measurements. The plan of a storey is cut 1.2 m over
the floor of that storey, and each plan has its heading with the number of the storey and the height of its cut. The
list pages show the plan of the lowest storey. A model that cannot be read or drawn has a page with
the reason, and the command gives the warning [`sheet-model`](warnings.md#sheet-model). The same inputs give the
same files. The pages have no time and no path of your computer.

The side list of a page shows at most 200 folders of other models, those around the current folder. A line such as
`350 more folders after` goes to a list of all folders, with 200 folders on a page. A list with more than 20 pages
names only the first, the last and some of the other pages. A name or description of a class with more than 500
characters is cut and ends with `(cut)`. A memory point name shows at most 20 points, then `... N more`.

The pictures of one model have a limit of work: the samples of the triangles in all six pictures together. It is
about five times what the largest model of the game needs. A model above the limit has no pictures, and its page says
why. The limit counts work and not time, so it is the same on each computer. [`model render`](#dayzmake-model-render)
limits the work of one picture only, so it can still draw many of these models.

The models of one mod have a second limit: the work of all of them together. Each model of the mod gets an equal part:
the limit divided by the number of model files of the mod. A model above its part has no pictures, and its page says
why. The part does not depend on the number of threads, on the names of the selection or on the pictures that are
stored. So the same input gives the same pictures. When a mod gets one model more, the command
draws a model that the mod had only when the smaller part changes whether that model has pictures.

A model of the game that draws a proxy model of a mod has a quarter of the limit of one model instead, which is 2^27
by default and more than each model of the game needs. Such a model loses its pictures only when the proxy models of
the mod take it above that quarter. A model
of the game that draws no `.p3d` file of a mod has the limit of one model only.

A proxy model that many models use is read once for the whole run. The run keeps at most 64 MiB of proxy models,
with at most 16 MiB for one file, and it removes the file that was used longest ago first.

There is no such limit for the whole run. A mod with many models that are each below their part can still keep the
processor busy for a long time. Give only mods that you trust to `-m`.

### The folder of a sheet

The command writes only into a folder that is missing, empty, or has a sheet. A folder with a sheet needs `-f`.

- The page of a model is `m/<name>_<hash>.html`. `<name>` is the start of the file name of the model, and `<hash>`
  is the SHA-1 of its path in lower case, with 40 hex digits.
- `sheet.json` lists each file of the sheet with its size, its SHA-1 and its content type. The command writes it
  last.
- While the command writes, the folder has no `sheet.json`. It has `sheet.partial`, which names the files of the
  sheet with their sizes and SHA-1. So a later run knows a folder of a run that did not finish. Run the command
  again with `-f`.
- The command replaces or removes a file only when `sheet.json` or `sheet.partial` names it, and the file still has
  that size and SHA-1. It leaves all other files. It does not take over your file, also when your file has the same
  bytes as a new file of the sheet.
- The command never writes through a symbolic link.
- Before the command writes `sheet.json`, each file of the sheet must be there with its size. If you remove or
  change one during the run, the command stops with an error. Run it again with `-f`.
- A file that you changed, or your file at the path of a file of the sheet, stops the command with an error. The
  error names at most five such files and gives their number. Move the files, then run the command again with
  `-f`. A file that you removed is no error.
- `sheet.json` and `sheet.partial` can name only paths that a sheet has: `index.html` and files in `a/`, `g/`,
  `m/`, `img/` and `plan/`. The command stops with an error for another path, for a damaged file and for a folder
  that is a symbolic link.
- The command syncs the content of each file to the disk before it puts the file in place. It syncs the lines of
  `sheet.partial` before the files that they name, once for a group of files. It does not sync folders.
- After a loss of power, the command can still refuse a file. Move the files that the error names, then run the
  command again with `-f`. When `sheet.json` or `sheet.partial` is damaged, give a new folder. The pictures stay in
  the cache.
- A run that was stopped by force can leave a temporary file with `.dayzmake-tmp-` in its name. You can delete it.

```text
$ dayzmake model sheet catalogue
Sheet:      660 models, 5207 files in catalogue
```

The pictures are also kept in the [cache](environment.md), in the folder `sheet`. There is one folder for each
catalogue. A catalogue is these parts:

- the branch;
- the selection: `--all`, the names, or the buildings;
- the game: with `--dayz`, its folder; without it, the Steam install of the branch, without its path;
- the mods, in their order. A mod with a workshop id is that id. A mod without one that is below the game folder is
  its path below that folder. Any other mod is its folder.

So a game or a mod that moves to another Steam library keeps its folder in the cache. A later run draws a model
again only when a file of its pictures changed. A file of the pictures is a PBO, and its size and its time say
whether it changed. So a move that gives a PBO a new time draws the models of that PBO again. This cache has no limit
of its size. You can delete it at any time.

## dayzmake model serve

Serve the catalogue of [`model sheet`](#dayzmake-model-sheet) over HTTP and keep it current.

<div class="synopsis">

```text
dayzmake model serve [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--all] [--threads <n>] [--listen <address>] [--interval <s>] [<name>]...
```

</div>

| Option | Default | Meaning |
|---|---|---|
| `-v`, `--verbose` | off | Print one line for each source that was read, to standard error. |
| `--experimental` | off | Use the experimental branch. |
| `--dayz <dir>` | the Steam install | A DayZ client or server folder. |
| `-m <mods>`, `--mod <mods>` | game only | Also read these mods, as for `model info`. |
| `--refresh` | off | Read all models and configs again, and draw all pictures again, at the first run. |
| `--all` | off | All models, not only the buildings. |
| `--threads <n>` | 4 | The threads that read and draw, as for `model sheet`. |
| `--listen <address>` | `127.0.0.1:8765` | An IP address with a port, for example `[::1]:8765`. A host name is not accepted. Port 0 takes a free port. |
| `--interval <s>` | 60 | The seconds between two checks for changes, at least 5. |

A `<name>` selects models as for `model sheet`. The command ends only when you stop it, for example with Ctrl-C.

Standard output has one line with the address, then one line for each new version:

```text
$ dayzmake model serve
Serving http://127.0.0.1:8765/
Version 1: 660 models, 0 of 3,960 pictures
Version 2: 660 models, 3,450 of 3,960 pictures
Version 3: 660 models, 3,960 of 3,960 pictures
```

The second number is that of six pictures for each model. A model that cannot be drawn has no pictures, so the number
of drawn pictures can stay lower. The command has no line that says that the catalogue is complete. A model that waits
for its pictures says `Not drawn yet` on its page.

Notes and warnings go to standard error. The command gives each warning only once. Each time that it makes the
catalogue, it gives at most ten new warnings of each name, and then the number of the other new ones. So a problem
that a later change adds is shown, and an update without a new problem gives no warning. Use `-v` to see all.

### How the catalogue stays current

1. The command reads the game and the mods. It makes a first version with the pictures that are stored.
2. It draws the other pictures. It makes a new version at most once a minute, and one when all pictures are drawn.
   A model without a picture says `Not drawn yet`.
3. At each interval, it makes a list of the folders of the game and of the mods. It compares the size and the time
   of all PBOs. A change counts when two checks in a row see the same files, because Steam writes for some time. A
   folder that is new counts in the same way.
4. Then it starts again at step 1. It reads the list of the mods again. It draws a model again only when a file of
   its pictures changed.

A run that fails keeps the last version, and the command says `The update failed, and the last version stays` with
the reason. When there is no version, it says `The update failed, and there is no version to serve`. This occurs when
the cache was lost and a new version cannot be made. The command says the same reason once, until a check finds all
in order. Examples are a game that an update removed, a full disk and a name that has no model. The command tries
again at the next check.

The command does not start when the game or a mod of `-m` is not there. An error before the first version also ends
the command. A file that changes during a run ends that run, so that no version has mixed files. A game that moves to
another Steam library is found at the second check, also when its old folder keeps all the files of the game. A mod
that you install later is found in the same way: at the second check after its folder is there. A start after a move
uses the folder of the cache of the game and the pictures that are stored there, so it draws a picture again only
when a file of it changed.

The pages answer 404 until the first version is there. At a start, the last version of an earlier run is served at
once.

### Old pages

A visitor loads a picture when he scrolls to it. So a page that he loaded before a change needs files of an older
version. A version is *complete* when no model waits for its pictures. The server keeps these versions:

- the current version and the one before it;
- the newest complete version;
- the complete version before that one, for 10 minutes after the newer one. A still newer complete version ends
  this time at once.

A page of an older version can miss pictures and plans. Load the page again then. A run that fails does not remove
the newest complete version.

### The disk

The pictures and the versions are in the folder `sheet` of the [cache](environment.md). A file that did not change
is a hard link, so a version needs little disk space. The command says how much disk the missing pictures need. For
the buildings, that is about 0.3 GB, and with `--all` about 2.2 GB. It stops the run when it finds that less than 1 GB
would stay free. This is an estimate, and the command looks at the disk only from time to time while it draws. So the
free space can become less than 1 GB for a short time. It deletes the versions that it does not keep, and the pictures that no kept version uses.

You can delete the cache while the command runs. The next check says so and makes the catalogue again.

Put the cache on a local disk. The server reads each file on its one thread. A disk that does not answer, such as a
network share, stops all answers.

The folder `sheet`, the folder of a catalogue, its `versions` folder and its `serve.lock` cannot be symbolic links.
To put the cache on another disk, set `DAYZMAKE_CACHE`.

Only one `model serve` can use a catalogue at a time. A second one with the same game, mods and selection ends with
an error.

### The memory

The command keeps the records of all models in memory while it draws. Measured on one machine, with 3 threads:

| Catalogue | Peak | Between two checks |
|---|---|---|
| buildings (660 models) | 1.3 GB | 0.6 GB |
| `--all` (10,623 models) | 1.7 GB | 1.2 GB |

### The server

The server answers `GET` and `HEAD` for the files of the catalogue. All other paths are 404, and all other methods
are 405. It writes nothing for a request and reads no file that is not in the catalogue. It has no TLS and no login.
With an address that is not loopback, the command gives a note: the pages are visible for others and show pictures
of the models of the game and the mods. Make sure that you have the right to show them.

## dayzmake model find

Search all objects by words, a regular expression and size.

<div class="synopsis">

```text
dayzmake model find [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--json] [--all] [--regex <regex>] [--min-size <WxHxL>] [--max-size <WxHxL>] [--source <name>] [<word>]...
```

</div>

| Option | Default | Meaning |
|---|---|---|
| `-v`, `--verbose` | off | Add one line for each source that was read, with the number of `.p3d` entries that are not models. |
| `--experimental` | off | Use the experimental branch. |
| `--dayz <dir>` | the Steam install | A DayZ client or server folder. |
| `-m <mods>`, `--mod <mods>` | game only | Also read these mods. |
| `--refresh` | off | Read all models and configs again. |
| `--max <n>` | 120 | Show at most `n` results. `0` shows none. |
| `--json` | off | Print JSON instead of text. |
| `--all` | off | Also list the classes with a `scope` of 0 or without one, which you cannot place. |
| `--regex <regex>` | none | One regular expression, matched against each name, folder, description and tag. |
| `--min-size <WxHxL>` | none | The smallest width, height and length. An empty part is no limit: `x2x` limits only the height. |
| `--max-size <WxHxL>` | none | The largest width, height and length. |
| `--source <name>` | all | Only `vanilla` or one mod, with the name that the results show. |

A search needs a word, a regular expression or a size limit.

- The size and the depth are those of the whole object (see [above](#the-whole-object)). A size that is not
  complete has `(not complete)` after it, and a size limit compares it as it is.
- `(all parts hidden at start)` marks a class whose [start state](#the-start-state) hides all parts. The size is
  that of all parts.
- Each word must match somewhere: in the class name, the file name, a folder name, the in-game name, the
  description, or the model properties `class` and `map`. A word matches a part of a name. Case does not count.
- `--regex` is matched against each of these texts on its own.
- The width and length limits also apply turned by a quarter, because you can turn an object. The height does
  not turn.
- Matches in the class name or file name come first, then in the in-game name, then in the folder names, then in
  the description and tags.
- A model that no placeable class uses has `-` as its class.

```text
$ dayzmake model find wall gate wood
Land_Wall_Gate_Wood1  1.20 x 2.36 x 0.20 m  1.00 m below zero  DZ\structures\walls\Wall_Gate_Wood1.p3d  vanilla
Land_Wall_Gate_Wood2  0.96 x 2.00 x 0.08 m  1.00 m below zero  DZ\structures\walls\Wall_Gate_Wood2.p3d  vanilla
Land_Wall_Gate_Wood3  0.86 x 1.00 x 0.13 m  DZ\structures\walls\Wall_Gate_Wood3.p3d  vanilla
Land_Wall_Gate_Wood4  1.86 x 2.21 x 0.45 m  0.54 m below zero  DZ\structures\walls\Wall_Gate_Wood4.p3d  vanilla
```

```text
$ dayzmake model find --max 4 --min-size 2xx --max-size x1.5x --regex fence
-  3.86 x 1.30 x 0.17 m  DZ\gear\camping\proxies\base_fence_up.p3d  vanilla
-  0.41 x 0.22 x 3.03 m  0.04 m below zero  DZ\gear\camping\fence_folded.p3d  vanilla
-  4.04 x 0.91 x 0.10 m  0.16 m below zero  DZ\gear\camping\fence_kit_deployed.p3d  vanilla
-  4.17 x 0.91 x 0.18 m  0.16 m below zero  DZ\gear\camping\fence_kit_deployed_orig.p3d  vanilla
20 more results left out (raise --max or narrow the query)
```

Each result line has the class (or `-`), the in-game name, width x height x length, the depth of the lowest point
below the zero of the author (when it is more than 0), the model path and the source. A class of `CfgVehicles`
appears by its name alone; other classes appear as `CfgWeapons/M4A1`.

An unreadable model is found by its name, and its size is `unreadable: <reason>`. A size limit leaves it out, and
the last line says how many entries have no size. A search without a result prints `no results`.

### JSON

`--json` prints one line: `{"schema": 1, "results": [...], "left_out": n, "without_size": n}`. Each result has
`class`, `display_name`, `model`, `source`, `model_source`, `placeable`, `size` (`{x, y, z}` or `null`), `complete`
(`false` when a part is not in the size), `all_parts_hidden`, `depth` (how far the lowest point is below the zero of the author, or
`null`) and `error`. `left_out` counts the results
that `--max` cut. `without_size` counts the entries that have no size for the size limit.
