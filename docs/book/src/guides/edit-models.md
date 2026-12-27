# Editing models

This guide shows how to correct an editable (MLOD) model with `dayzmake model edit`, without a 3D editor. It also
shows how to change a model with your own script. The commands `model edit`, `model export` and `model import` need
no DayZ install. [`model edit`](../reference/model.md#dayzmake-model-edit) is the reference. The
examples use a small crate that was made with the axes of Blender.

`model edit` always writes a `<target>` file. Keep your source file until you have checked the result.

## A model from Blender

In Blender, z is up. In DayZ, y is up. A model that has the axes of Blender lies on its side in the game, and it is
inside out.

1. Run `dayzmake model check` on the exported file.

   ```text
   $ dayzmake model check crate_blender.p3d
   crate_blender.p3d: warning: LOD 0 (Resolution 1): 1 of 1 closed part is inside out; the first has face 0 [model-part-inside-out]
   crate_blender.p3d: error: LOD 1 (Geometry): 1 of 1 closed part is inside out; the first, in "Component01", has face 0 [model-part-inside-out]
   checked 1 model: 1 error, 1 warning, 1 note
   error: the check found 1 error
   ```

2. Make sure that the height of the model is on z. These findings alone do not show the axes of Blender. A model
   with y up and reversed faces gives the same findings. This crate is 0.5 m high, and 2 m long from front to back.
   Run `dayzmake model info` on the file.

   ```text
   $ dayzmake model info crate_blender.p3d
   Model:      crate_blender.p3d   MLOD
   Size:       W 1.00 (x)  H 2.00 (y)  L 0.50 (z) m
   …
   ```

   `model info` always shows y as H. Compare the numbers with the real height of your model.

   The height of 0.5 m is on z, so this model has the axes of Blender. A model editor also shows which axis is up.

   Do not convert a model that has its height on y. The conversion turns it on its side. Reverse its faces in your
   3D program instead (see [`model-part-inside-out`](../reference/warnings.md#model-part-inside-out)).

3. Convert the axes. In the same call, set the mass and a memory point.

   ```text
   $ dayzmake model edit --from-blender --mass 20 --memory-point ce_center=0,0.5,0 crate_blender.p3d crate.p3d
   from-blender: converted 2 LODs
   mass: 20 kg on 8 points of LOD 1 (Geometry)
   memory point: "ce_center" is point 0 of LOD 2 (Memory) at (0, 0.5, 0)
   ```

4. Check the result.

   ```text
   $ dayzmake model check crate.p3d
   checked 1 model: 0 errors, 0 warnings, 1 note
   ```

   `-v` shows the notes. `model check` does not find wrong axes, so look at the size again.

   ```text
   $ dayzmake model info crate.p3d
   Model:      crate.p3d   MLOD
   Size:       W 1.00 (x)  H 0.50 (y)  L 2.00 (z) m
   …
   ```

The edits run in a fixed order, and `--from-blender` is the first one. Thus you give all positions of the same call
with the axes of DayZ: x, y (up) and z.

`--from-blender` is a reflection. A proxy that the source already has moves with its triangle, but the attached
model is not mirrored. Run `dayzmake inspect` and look at the positions of the proxies. Then look at their
directions in your editor or in the game. Do not convert a model two times. The second conversion undoes the first.

## Look at the model in Blender or in a viewer

`model export` writes the JSON of a model. A target with the ending `.glb` gives a GLB file instead: one LOD of the
model as a mesh, which Blender and other 3D programs open.

```text
$ dayzmake model export crate.p3d crate.glb
```

1. Start Blender.
2. Select `File` > `Import` > `glTF 2.0 (.glb)`.
3. Open `crate.glb`.

The crate stands upright and the faces that you see are the outside. The GLB file has the names of the textures and
the materials of the model, but no texture image, so Blender shows the surfaces without a picture. It also has one
LOD only: the first visual LOD, or the LOD that `--lod` names.

```text
$ dayzmake model export --lod geometry crate.p3d crate_geometry.glb
```

That file shows the collision shape of the crate, which the game does not draw. Such a file is also a quick way to
show a model to another person: a GLB file opens in a viewer of a web browser, which needs no DayZ install.

[The GLB file](../reference/model.md#the-glb-file) gives the axes and the limits of an export.

## Add and remove a proxy

A proxy attaches another model. `--add-proxy` takes the path of that model without `.p3d`, then `=` and the
position. The command adds the proxy to all visual LODs, with the axes of the model.

```text
$ dayzmake model edit --add-proxy '\mymod\proxies\lamp=0,1,0' crate.p3d crate_lamp.p3d
add-proxy: "proxy:\mymod\proxies\lamp.001" at (0, 1, 0) in 1 visual LOD
```

`--move-proxy` moves the proxy of each LOD that has it. Its axes and its size stay. `--turn-proxy` turns it: the
first direction is where the z axis of the attached model must point, and the second one is where its y axis points
as near as possible. Its position and its size stay. Both take the name of the selection, as `--remove-proxy` does.

```text
$ dayzmake model edit --move-proxy 'proxy:\mymod\proxies\lamp.001=0,0.9,0' crate_lamp.p3d crate_lamp_low.p3d
move-proxy: "proxy:\mymod\proxies\lamp.001" at (0, 0.9, 0) in LOD 0 (Resolution 1)
$ dayzmake model edit --turn-proxy 'proxy:\mymod\proxies\lamp.001=1,0,0;0,1,0' crate_lamp.p3d crate_lamp_right.p3d
turn-proxy: "proxy:\mymod\proxies\lamp.001" forward (1, 0, 0), up (0, 1, 0) in LOD 0 (Resolution 1)
```

`--remove-proxy` takes the name of the selection. `dayzmake inspect` shows it in the list of selections.

```text
$ dayzmake inspect crate_lamp.p3d
…
Selections:
- LOD 0 (Resolution 1): proxy:\mymod\proxies\lamp.001 (3p/1f)
- LOD 1 (Geometry): Component01 (8p/6f)
- LOD 2 (Memory): ce_center (1p/0f)
…
$ dayzmake model edit -f --remove-proxy 'proxy:\mymod\proxies\lamp.001' crate_lamp.p3d crate_lamp.p3d
remove-proxy: "proxy:\mymod\proxies\lamp.001" removed from LOD 0 (Resolution 1)
```

The second call writes to its own source, so it needs `-f`.

## Turn, scale and move the model

`--rotate` turns the model around its zero. Each axis of the model has a direction: x to the right, y up and z
forward. The turn `y=90` takes +z to +x.

```text
$ dayzmake model edit --rotate y=90 crate.p3d crate_turned.p3d
rotate: 90 degrees around y
moved 17 points of 3 LODs
$ dayzmake model info crate_turned.p3d
Model:      crate_turned.p3d   MLOD
Size:       W 2.00 (x)  H 0.50 (y)  L 1.00 (z) m
…
```

The crate is 2 m long from front to back, so the quarter turn makes it 2 m wide. You can give `--rotate` more than
one time, and the turns run in the order in which you write them.

`--scale` changes the size around the zero, and `--move` changes the position. The scale comes first, then the
turns, then the move:

```text
$ dayzmake model edit --scale 0.5 crate.p3d crate_half.p3d
scale: 0.5
moved 17 points of 3 LODs
$ dayzmake model info crate_half.p3d
Model:      crate_half.p3d   MLOD
Size:       W 0.50 (x)  H 0.25 (y)  L 1.00 (z) m
…
```

The masses, the UVs and the properties stay. A normal turns with its faces, so the model looks the same after a turn.
A proxy moves with its triangle, but a scale does not change the size of the model that it attaches.

`--only-lod` limits the movement to some LODs, and `--only-selection` to the points of a selection. So a call can move
the collision component alone, without the visual LODs. This call moves it 0.5 m to the front:

```text
$ dayzmake model edit --move 0,0,0.5 --only-selection Component01 crate.p3d crate_front.p3d
move: (0, 0, 0.5)
moved 8 points of 1 LOD
```

A memory point moves with the model, because all LODs move. With `--weighted`, a point of the selection
goes the share of its weight of the way, which gives a smooth change of shape.

## Faces that you see from both sides

The game draws a face from one side only. For a thin part, for example a flag or a fence of one layer, make the
faces double-sided. `--triangulate` splits each quad into two triangles.

```text
$ dayzmake model edit --double-sided --triangulate crate.p3d crate_2.p3d
double-sided: 6 faces added in 1 visual LOD
triangulate: 18 quads split in 2 LODs
```

Run `--double-sided` one time only. A second run adds twins again.

## Add a simple collision shape

The collision of a model is in its Geometry LOD: a selection `Component01`, `Component02` and so on, with a closed
and convex part in each. A box is the simplest part. `--add-box` makes such a box.

The value of `--add-box` has two parts, and the first `=` splits them. The part before it names the LOD: `geometry`,
`view-geometry` or `fire-geometry`. Without such a LOD, the command makes one at the end of the model. The part
after it is either two opposite corners `x,y,z;x,y,z`, or `visual` for the box of the faces of the first visual LOD.

This crate has no Fire Geometry LOD. The call adds one, with the shape of the visual LOD:

```text
$ dayzmake model edit --add-box 'fire-geometry=visual' --box-material 'dz\data\data\penetration\wood.rvmat' crate.p3d crate_fire.p3d
add-box: "Component01" in LOD 3 (Fire Geometry), from (-0.5, 0, -1) to (0.5, 0.5, 1)
$ dayzmake model check crate_fire.p3d
checked 1 model: 0 errors, 0 warnings, 1 note
```

`--box-material` gives each face of each new box of the call this material. Without it the faces have no material,
and `model check` tells about them (see [`model-no-surface-material`](../reference/warnings.md#model-no-surface-material)).
The engine uses the material of a face of a collision LOD for the sound and the particles of a hit.

The new box gets the smallest number that no selection uses: the first box of a model is `Component01`. A new point
of a box has the mass 0, and `--mass` gives each point of the Geometry LOD the same mass. Thus both edits can be in
one call:

```text
$ dayzmake model edit --add-box 'geometry=0,0,0;1,0.5,1' --box-material 'dz\data\data\penetration\wood.rvmat' --mass 20 crate.p3d crate_box.p3d
add-box: "Component02" in LOD 1 (Geometry), from (0, 0, 0) to (1, 0.5, 1)
mass: 20 kg on 16 points of LOD 1 (Geometry)
```

`--mass` counts the 8 new points too, so each point of this Geometry LOD has 1.25 kg.

The command refuses a box that the game cannot use. Each side must be above 1 mm and above 1/1000 of the longest
side. The rounding of the file must also keep the box thick at its distance from the zero: a box of 3 mm at 1000 m
from the zero is flat.

```text
$ dayzmake model edit --add-box 'geometry=0,0,0;1,0,1' crate.p3d x.p3d
error: LOD Geometry: a side of the box is 0 m, which is not above 1 mm
```

`--property` runs before `--add-box`. Thus a call cannot set a property of a Geometry LOD that the same call makes.
Give the model a Geometry LOD in a first call, then set the property in a second call.

## Copy the collision LOD to View and Fire Geometry

A model of an old exporter often has a Geometry LOD only. Then the bullets and the bodies meet no View Geometry
or Fire Geometry LOD. The copy of the Geometry LOD gives them the same components, and also the selections of the
moving parts, such as `lid`, so they follow the animation.

The value of `--copy-lod` has two parts, and the first `=` splits them: the source LOD and the target LOD. Both
are `geometry`, `view-geometry` or `fire-geometry`, and they differ. `--material` gives each copied face that has
no material this material. The copy runs after `--add-box`, so a box of the same call is in the copy:

```text
$ dayzmake model check crate.p3d
checked 1 model: 0 errors, 0 warnings, 2 notes
$ dayzmake model edit --copy-lod geometry=view-geometry --copy-lod geometry=fire-geometry \
    --material 'dz\data\data\penetration\wood.rvmat' crate.p3d crate_hits.p3d
copy-lod: LOD 1 (Geometry) to LOD 2 (View Geometry) (7 faces)
copy-lod: LOD 1 (Geometry) to LOD 3 (Fire Geometry) (7 faces)
$ dayzmake model check crate_hits.p3d
checked 1 model: 0 errors, 0 warnings, 1 note
```

The copy has the points, the faces, the normals and all tags of the source. It has no mass, and it does not take
the property `class` of the source. A LOD of the target kind that has faces is an error. A LOD of the target kind
without a face takes the copy and keeps its index and its resolution number; without such a LOD, the copy goes to
the end of the model.

`--material` is optional: without it, a copied face keeps what the source has. A Fire Geometry LOD needs a
material on each face, so `model check` reports a copied face that has none. The edit itself is no error, so you can
give the faces their material per component in a later call:

```text
$ dayzmake model edit --copy-lod geometry=fire-geometry crate.p3d crate_fire.p3d
copy-lod: LOD 1 (Geometry) to LOD 2 (Fire Geometry) (7 faces)
$ dayzmake model check crate_fire.p3d
crate_fire.p3d: warning: LOD 2 (Fire Geometry): 1 of 6 faces has no material; the first is face 3 [model-no-surface-material]
checked 1 model: 0 errors, 1 warning, 1 note
```

## A property that the engine reads

The engine can move a model so that its centre is at the origin. Then the object is not where the model puts it. The
property `autocenter` = `0` of the Geometry LOD stops this. `model check -v` shows that this shelf has no
such property:

```text
$ dayzmake model check -v shelf.p3d
shelf.p3d: note: LOD 1 (Geometry): the LOD has no property "autocenter" [model-no-autocenter]
checked 1 model: 0 errors, 0 warnings, 1 note
```

`--property` sets the property. Without `--property-lod`, the command changes the Geometry LOD.

```text
$ dayzmake model edit --property autocenter=0 shelf.p3d shelf_fixed.p3d
property: "autocenter" = "0" in LOD 1 (Geometry)
$ dayzmake model check -v shelf_fixed.p3d
checked 1 model: 0 errors, 0 warnings, 0 notes
```

`--property` splits its value at the first `=`, so the value can have one: `--property note=a=b` sets `note` to
`a=b`. The name and the value have at most 62 bytes. Other tools cut a longer one (see
[`model-long-property`](../reference/warnings.md#model-long-property)). The engine reads other properties too, for
example `class` = `vehicle` for a vehicle (see [`model-vehicle-class`](../reference/warnings.md#model-vehicle-class)).

`--property-lod` changes another LOD, or several LODs: `visual`, `view-geometry`, or an index of the file.
`--remove-property` removes a property.

```text
$ dayzmake model edit --property lodnoshadow=1 --property-lod visual shelf.p3d shelf_a.p3d
property: "lodnoshadow" = "1" in LOD 0 (Resolution 1)
```

## When an edit fails

A failed edit writes nothing, and all other edits of the call are lost too.

```text
$ dayzmake model edit --remove-proxy proxy:x.001 crate.p3d x.p3d
error: no LOD has the proxy "proxy:x.001"
```

To see what an edit changed, compare the two files with [`model diff`](../reference/model.md#dayzmake-model-diff).

## Change a model with a script

For a change that `model edit` does not have, write the model as JSON, change the JSON and make the model again. You
can use each language that reads JSON. [`model export`](../reference/model.md#the-json-format) gives the format.

`model export --lod` writes some LODs only, which marks the text as partial. Use such a text to read one LOD of a
large model, not to make a model again: `model import` refuses it.

This Python script gives all faces of the visual LODs one texture. It uses only the standard library. Save it as
`set_texture.py`.

```python
import json
import sys

source, target, texture = sys.argv[1:]
with open(source, encoding="utf-8") as file:
    model = json.load(file)

count = 0
for lod in model["lods"]:
    if lod["name"].startswith("Resolution"):
        for face in lod["faces"]:
            face["texture"] = texture
            count += 1

with open(target, "w", encoding="utf-8") as file:
    json.dump(model, file)
print(f"{count} faces changed")
```

1. Write the model as JSON.

   ```text
   $ dayzmake model export crate.p3d crate.json
   ```

2. Run the script.

   ```text
   $ python3 set_texture.py crate.json crate_new.json 'mymod\data\crate_co.paa'
   6 faces changed
   ```

3. Make the new model.

   ```text
   $ dayzmake model import crate_new.json crate_new.p3d
   ```

4. Compare the two models. The status of `model diff` is 1 because the models differ.

   ```text
   $ dayzmake model diff crate.p3d crate_new.p3d
   LOD 0 (Resolution 1): textures: 6 of 6 differ, first face 0: "" != "mymod\data\crate_co.paa"
   1 difference
   error: the models differ
   ```
