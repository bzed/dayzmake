# Placing objects

This guide shows how to get the size of an object and the height to place it at. The examples use the game. Add
`-m <mods>` for the objects of mods. [`model`](../reference/model.md) is the reference of both commands.

## You know the object

1. Run `dayzmake model info Land_Wall_Gate_Wood1`.
2. Read `Size:` for the room that the object needs. Read `With parts:` instead, when it appears.
3. Read `To place:` for your way of placing the object.
4. Add the number to the height of the ground at your position, for example from `GetSurfaceY`.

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

## The placement rules

The engine call decides which point of the model the position moves, not the program that writes the position.
These rules were checked on a DayZ 1.30 server.

| Way of placing | The position is | With a scale |
|---|---|---|
| World file (`8WVR`) | the origin of the model | the model grows around the position |
| By class name: `SetPosition`, object spawner, DayZ Editor file | the origin of the model | the same |
| By `.p3d` path: `CreateStaticObjectUsingP3D`, object spawner, DayZ Editor file | the zero of the author at scale 1 | the centre is not scaled |

- The object spawner takes a path only below `DZ\plants...` and `DZ\rocks...`, with upper and lower case as
  written here.
- `CreateObjectEx` with `ECE_KEEPHEIGHT` can move an item by some centimetres. Call `SetPosition` afterwards to
  set the height.
- The engine can tilt a loose item. Its box then differs by some centimetres.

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

An editable MLOD file has no stored centre. `model info` shows its size, but no height to place it at.
