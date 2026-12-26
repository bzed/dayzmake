# Placing objects

This guide shows how to get the size of an object, how it looks and the height to place it at. The examples use the game. Add
`-m <mods>` for the objects of mods. [`model`](../reference/model.md) is the reference of both commands.

## You know the object

1. Run `dayzmake model info Land_Wall_Gate_Wood1`.
2. Read `Size:` for the room that the object needs. Read `With parts:` instead, when it appears.
3. Read `To place:` for your way of placing the object.
4. Add the number to the height of the ground at your position, for example from
   `g_Game.SurfaceY(x, z)`.

```text
$ dayzmake model info Land_Wall_Gate_Wood1
…
To place:   world file or class name (SetPosition, spawner, .dze):
              y = ground + 0.18 puts the author's zero on the ground
              y = ground + 1.18 puts the lowest point on the ground
            model path (CreateStaticObjectUsingP3D, spawner, .dze):
              y = ground + 0.00 puts the author's zero on the ground
              y = ground + 1.00 puts the lowest point on the ground
            The model follows the slope, so these heights are accurate to some centimetres.
…
```

The first height puts the zero of the author on the ground. Many makers put the zero where the ground belongs.
A gate with parts below its zero then sinks into uneven ground, as its maker planned. The second height puts the
whole object, with its fixed parts, above the ground.

## You search for an object

1. Run `dayzmake model find` with words, size limits or a regular expression.
2. Choose a result. Note its class name, or its model path when the class is `-`.
3. Run `dayzmake model info <name>` for the placement.

```text
$ dayzmake model find wall gate wood
Land_Wall_Gate_Wood1  1.20 x 2.36 x 0.20 m  1.00 m below zero  DZ\structures\walls\Wall_Gate_Wood1.p3d  vanilla
Land_Wall_Gate_Wood2  0.96 x 2.00 x 0.08 m  1.00 m below zero  DZ\structures\walls\Wall_Gate_Wood2.p3d  vanilla
…
```

An agent does the same with the MCP tools `model_find` and `model_info`. See the [MCP server
page](../reference/mcp.md#model_find).

## Look at a candidate before you write a position

`model find` gives names and sizes. A picture shows if the object is what you want, and which side is which.

1. Run `dayzmake model find` and choose a result.
2. Run `dayzmake model render <name> look.png`. An agent calls `model_render` and gets the picture in the answer.
3. Read the views of the sheet. Compare them with your place: its width, its length and its height.
4. Read the ground line to see which parts go into the ground.
5. Look at the other sides too: run `dayzmake model render --turn 180 <name> look-back.png` (`turn` in
   `model_render`). The first sheet shows only the sides towards -z and -x. A door can be on one of the others.
6. If parts of the object are white and hard to see, run
   `dayzmake model render --background dark <name> look-dark.png` (`background` in `model_render`).
7. Note which side of the object points along +z. You need it to choose the yaw.
8. For a building, run `dayzmake model plan <name> plan.png` (`model_plan`). The plan shows on which sides the doors
   are. See [`model plan`](../reference/model.md#dayzmake-model-plan). The plan has the axes of the model file, so for
   a [turned class](../reference/model.md#turned-classes), +z of the plan is -z of the picture of step 3.
9. Run `dayzmake model info <name>` and write the position with its `To place:` height.

```text
$ dayzmake model render Land_Wall_Gate_Wood1 gate.png
```

How to read the sheet:

- Top left is the front view (along z), top right the side view (along x). Bottom left is the view from above,
  bottom right an angled view.
- Without a turn, +x is right in the front view, and +z is left in the side view. In the view from above, +x is right
  and +z is up.
- The grid is in metres. The label at the top of a view gives the distance between its lines.
- The brown line in the front and side views is the height of the ground, when you put the zero of the author on it.
  On the dark page, the line is orange.

With `--turn`, the directions on the page change. The names of the axes and the numbers stay those of the object. See
[The turn of the camera](../reference/model.md#the-turn-of-the-camera).

The numbers on the grid count from the zero of the author. The box on the `Origin:` line of `model info` is in the
model space, which a centred model has around its centre. Add `centre` to a point of that box to get the number on
the grid.

The picture of a class that the game turns has the axes of the game; the picture of its model path does not. See
[Which way an object looks](#which-way-an-object-looks). Some parts of a vehicle look white, because dayzmake does
not apply the macro maps of its materials.

The picture does not show the light of the game. See [`model render`](../reference/model.md#dayzmake-model-render).

## The placement rules

The engine call decides which point of the model the position moves, not the program that writes the position.
These rules were checked on a DayZ 1.30 server.

| Way of placing | The position is | With a scale |
|---|---|---|
| World file (`8WVR`) | the origin of the model | the model grows around the position |
| By class name: `SetPosition`, object spawner, DayZ Editor file | the origin of the model | the same |
| By `.p3d` path: `CreateStaticObjectUsingP3D`, object spawner, DayZ Editor file | the zero of the author, for scale 1 without a turn | the centre is not scaled |

- The object spawner takes a path only below `DZ\plants...` and `DZ\rocks...`, with upper and lower case as
  written here.
- `CreateObjectEx` with `ECE_KEEPHEIGHT` can move an item by some centimetres. Call `SetPosition` afterwards to
  set the height.
- The engine can tilt a loose item. Its box then differs by some centimetres.

### Where the object is

The table above tells you which point the position moves. This section gives the place of each point of the
object in all three directions. Take these values from `model info`:

- `centre`, from the `Origin:` line (`center` in JSON). A model that is not centred has the centre zero.
  Run `model info` with the name that you place: the class name, or the model path.
- `v`, a point of the model space, for example a corner of the box on the `Origin:` line. The zero of the author
  is at `v = -centre`.

`turn` is the rotation of the object, and `s` is its scale.

| Way of placing | The point `v` is at |
|---|---|
| Class name | `position + s * turn(v)` |
| World file | `position + s * turn(v)` |
| Model path | `position + centre + s * turn(v)` |

For a [turned class](#which-way-an-object-looks), the values of `v` and `centre` are not the same for all rows.

By path, the engine adds the centre without a turn and without a scale. So a turned object does not stand on the
position with the zero of its author. In many models, the centre is not on the zero of the author in x and z.

A positive yaw turns the object clockwise, seen from above. A yaw of 90 degrees turns the z axis of the model
to +x: `turn(x, y, z)` is `(z, y, -x)`. The unit of the angles depends on the call:

| Call | Unit |
|---|---|
| `SetOrientation`, object spawner (`ypr`) with a class name | degrees |
| `CreateStaticObjectUsingP3D`, object spawner (`ypr`) with a model path | radians |

For a yaw of 90 degrees, give `Vector(90, 0, 0)` to the first and `Vector(90 * Math.DEG2RAD, 0, 0)` to the second.
In a spawner file, write 90 for a class name and 1.5708 for a model path.

The examples use the gate `Land_Wall_Gate_Wood1`. It has the centre (-0.10, 0.18, -0.01) and a box that starts at
(-0.61, -1.18, -0.09). The position is (1000, 50, 2000), the scale is 1 and the yaw is 90 degrees.

By class name or in a world file (the gate is not a turned class):

```text
corner:          position + turn(-0.61, -1.18, -0.09) = ( 999.91, 48.82, 2000.61)
zero of author:  position + turn( 0.10, -0.18,  0.01) = (1000.01, 49.82, 1999.90)
```

By model path:

```text
corner:          position + centre + turn(-0.61, -1.18, -0.09) = (999.81, 49.00, 2000.60)
zero of author:  position + centre + turn( 0.10, -0.18,  0.01) = (999.91, 50.00, 1999.89)
```

To put the zero of the author on a wanted point, solve the rule for the position. By class name, the position is
`point + s * turn(centre)`. By path, it is `point - centre + s * turn(centre)`.

### Which way an object looks

The game turns the model of a class with `reversed = 1` by 180 degrees about the vertical axis. `model info`
marks such a class with a `Turned:` line. Vehicles, most items and the infected are turned. Buildings, walls and
weapons are not.

Take `v` and `centre` of a turned class as follows:

| Way of placing | Turned | Take `v` and `centre` from |
|---|---|---|
| Class name | yes | `model info <class>` |
| World file, the game gives the object the turned class | yes | `model info <class>` |
| World file, all other objects | no | `model info <model path>` |
| Model path | no | `model info <model path>` |

The game gives an object of a world file a class only when two conditions are true. The model has a `class`
property (tested: `house`), and the config has a class `Land_<file name without .p3d>`. In the game, the `Land_*`
and `StaticObj_*` classes have `reversed = 0`. So the usual objects of a world are not turned.

To make an object that is not turned look like an object of the turned class, add 180 degrees to its yaw. The
yaw examples above are for a class that is not turned, such as the gate.

### Scales other than 1

`model info` gives the height at scale 1. For a scale `s`, use the two numbers of the class-name block, `A`
(author's zero) and `B` (lowest point).

| Way of placing | Author's zero on the ground | Lowest point on the ground |
|---|---|---|
| World file, class name | `y = ground + s*A` | `y = ground + s*B` |
| Model path | `y = ground + s*A - A` | `y = ground + s*B - A` |

For the gate, `A` is 0.18 and `B` is 1.18. At scale 2 by class name, the lowest point needs `ground + 2.36`.

### Slopes

A model that follows the slope is sheared by the engine: it follows the ground, and its vertical edges stay
vertical. The engine also moves such a model by up to about 1 cm for each unit of scale on flat ground, and by up to
about 3 cm on a slope of 20 %. Do not rely on these heights to the centimetre.

## MLOD models

An editable MLOD file has no stored centre. `binarize.exe` computes the centre when it converts the model. dayzmake
computes the same centre. So `model info` shows the heights under `To place:`, and `model info --json` gives the
centre as `binarized_center`. These numbers are for the model after `binarize.exe`.

The points of an MLOD model, and its box on the `Origin:` line, are in the coordinates of the author. They do not
count from the centre. For a point `a` of the MLOD model, use `v = a - centre` in
[the table above](#where-the-object-is), with `binarized_center` as `centre`.

`binarize.exe` computes the centre as follows:

- The centre is the middle of the box around the points of all LODs. Points without a face count, such as memory
  points.
- An Edit LOD (resolution 20000 to below 30000) does not count. Another LOD without points counts as one point at
  (0, 0, 0).
- The property `autocenter` in the Geometry LOD can set the centre to (0, 0, 0). It does so when its value starts
  with no number other than 0, such as `0`, `false` or `yes`. An empty value has no effect.
- `binarize.exe` loses the kind and the properties of a LOD that has an inactive tag. Then the `autocenter` of this LOD
  has no effect, and an Edit LOD counts.
