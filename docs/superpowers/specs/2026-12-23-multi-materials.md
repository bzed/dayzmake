# Multi materials, as the renderer draws them

This note records what `render::model_scene` assumes about layered materials, and how each point was checked.
The sources are public documentation and the game files. No code of BI tools was used.

## Public sources

- "Mondkalb's MultiMaterial Tutorial" (BI community wiki): `TexGen0` to `TexGen3` belong to the colour layers
  for a black, red, green and blue mask. `Stage4` is the mask. UV set 1 puts the textures, UV set 0 gives the scale.
- "DayZ Modding Wiki", materials (community): the stages of a `Super` material are `nohq`, `dt`, `mc`, `as`,
  `smdi`, fresnel and environment. The colour is not a stage; the model gives it.

## Embedded material in ODOL

- The four `u32` after the specular power are pixel shader, vertex shader, main light and fog mode.
- Pixel shader ids, compared with `PixelShaderID` of the `.rvmat` files of the same materials: 102 `Super`,
  103 `Multi`, 107 `Tree`, 110 `Skin`, 114 `TreeAdv`, 116 `TreeAdvTrunk`, 129 `SuperHair`, 5 `NormalMapDiffuse`,
  18, 19 and 22 to 25 the `NormalMap…SpecularMap` family, 6 `Detail`, 59 `Grass`.
- The position of a stage in the list is the `N` of `StageN`. A `Super` material has an empty stage 0.
- The id of a stage is the index of its transform. It equals the `texGen` of the `.rvmat`.
- A transform is `u32 uv_source`, then `aside`, `up`, `dir` and `pos`. `uv_source` 1 is `tex`, 5 is `tex1`.
- The image coordinates are `u' = aside.x u + up.x v + pos.x` and `v' = aside.y u + up.y v + pos.y`.

## What a `Multi` material shows

- Stages 0 to 3 are colour layers. The mask of stage 4 selects them: black is stage 0. The red channel blends to
  stage 1, then the green channel to stage 2, then the blue channel to stage 3.
- The mask uses UV set 1 (`tex1`). The layers use UV set 0 (`tex`) with a scale.
- The texture that a face names is not part of the layers. Vehicle paint shows this: the face textures of
  `Sedan_02` in three colours are grey placeholders, and the colour comes from the layers of the class material.
  The renderer therefore draws the layers when a section has no texture or a procedural one. A file texture of a
  section still wins; a few rock materials of the game have such a file.

## Checked on game models

| Model | Mask channels used | Result in the picture |
|---|---|---|
| `House_1W01` (walls, roof) | R, G, B | broken brick below, green and red planks on the walls, corrugated roof; matches the layer names |
| `Wall_Gate_Wood1` | R, RG | wood on the planks, concrete on the post, brick patches in the concrete |
| `Wall_Cnc_5` | R, B | old concrete, damaged concrete with bricks, dark grime near the ground |
| `rock_monolith1` | G, B | dark rock with moss; the colour textures are dark, so the rock is dark |

The order of the blend for two channels at once (red, then green, then blue) was not proved: the masks of these
models seldom mix channels. Normal maps, macro maps, detail maps and specular light are not drawn, so a picture
can be darker or flatter than the game.
