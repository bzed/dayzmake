# MCP server: mcp and its tools

The Model Context Protocol (MCP) lets an AI assistant call tools. `dayzmake mcp` is an MCP server. It offers the
script API index, the model catalogue, the file commands and the navmesh commands of dayzmake as tools. The [guide](../guides/mcp.md)
shows how to register it. This page is the reference of the protocol subset and of every tool.

## dayzmake mcp

Run the MCP server on standard input and output.

<div class="synopsis">

```text
dayzmake mcp [-v]
```

</div>

| Option | Default | Meaning |
|---|---|---|
| `-v`, `--verbose` | off | Remove the limit of ten warnings for each name in each tool call. |

Behaviour:

- Transport: newline-delimited JSON-RPC 2.0 on standard input and output, with one JSON object on each line.
  Standard output has only JSON-RPC replies. Progress notes of tools (for example the Proton sandbox) go to
  standard error. The server runs until its standard input ends. Then it exits with status 0.
- Methods: `initialize`, `ping`, `tools/list` and `tools/call`.
  - `initialize` answers with the protocol version that the client asks for, if it is `2025-06-18`, `2025-03-26` or
    `2024-11-05`. Otherwise it answers with `2025-06-18`. The capabilities are `{"tools": {}}`.
  - Notifications get no reply.
  - The server does not offer resources, prompts and sampling.
- The server handles requests one after the other. A request line can have 16 MiB at most. The server answers a
  longer line with `request line too long` and skips it.
- Tool arguments are JSON objects. A missing required argument, or an argument of the wrong type, gives a tool error
  result such as `argument "pbo" must be a string`.
- The tools take file paths as given, relative to the working directory of the server. They act with the permissions
  of the user who runs the server. They can read, create and, with `force`, overwrite any file that this user can.
  No tool overwrites a file unless `force` is true. Register the server only with a client that you trust to do
  this.

See also: [Using dayzmake from an MCP client](../guides/mcp.md), [Script API: api](api.md).

## Results and errors

A successful `tools/call` returns `{"content": [{"type": "text", "text": "..."}], "isError": false}`. A tool that
fails returns the same shape with `isError: true` and the error message as the text. The server keeps running.
[`model_check`](#model_check) also sets `isError: true` when its answer is incomplete; its text is then its usual
output. [`model_render`](#model_render) and [`model_plan`](#model_plan) add a content item with the picture.

- The warnings of the call come first: `warnings:` and one line for each warning, then a blank line, then the output.
  A cut never removes them. Each call has its own limit of ten warnings for each name.
- The output has a limit of 200000 bytes. A cut result ends with
  `[truncated: showing bytes A-B of N; call again with offset=B]`. The `offset` and `length` arguments exist on
  `pbo_cat`, `api_source`, `model_check` and `model_diff`. The other tools have no such arguments. Their output is
  usually short.
  `model_export` without `target` does not cut its JSON text. A longer text is an error, which tells you to give a
  `target` or to select LODs with `lods`.
- The server catches a panic in a tool and reports it as `internal error: the tool "<name>" panicked`.

Protocol errors are JSON-RPC errors:

| Code | When |
|---|---|
| `-32700` | The line is not JSON (`parse error`). |
| `-32600` | The request is not an object, has an invalid `id` or no `method`, or the line is too long. |
| `-32601` | Unknown method (`method not found: <method>`). |
| `-32602` | `tools/call` with bad parameters or an unknown tool (`unknown tool "<name>"`). |

This is a session with the real server. The lines that start with `>` are requests. The other lines are replies.
`mymod.pbo` is the PBO of the [first mod guide](../guides/first-mod.md).

```text
> {"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"doc","version":"1"}}}
{"id":1,"jsonrpc":"2.0","result":{"capabilities":{"tools":{}},"protocolVersion":"2025-06-18","serverInfo":{"name":"dayzmake","version":"3.5.0"}}}
> {"jsonrpc":"2.0","method":"notifications/initialized"}
> {"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"api_class","arguments":{"name":"PlayerBase","mods":"My Mod"}}}
{"id":2,"jsonrpc":"2.0","result":{"content":[{"text":"class PlayerBase : Entity  [vanilla 4_world]\n  bool IsAlive()  // Returns true while the player is alive.\n  void OnRPC(PlayerIdentity sender,int rpc_type,ParamsReadContext ctx)\nclass PlayerBase  [My_Mod 4_world]  [modded]\n  void Heal(float amount)  // Added by MyMod.","type":"text"}],"isError":false}}
> {"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"pbo_cat","arguments":{"pbo":"mymod.pbo","file":"config.bin"}}}
{"id":3,"jsonrpc":"2.0","result":{"content":[{"text":"the entry is not UTF-8 text (291 bytes); pass target to write it to a file","type":"text"}],"isError":true}}
> {"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"nope","arguments":{}}}
{"error":{"code":-32602,"message":"unknown tool \"nope\""},"id":4,"jsonrpc":"2.0"}
> {"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"pbo_build","arguments":{"source":"t21","target":"t21-mcp.pbo"}}}
{"id":5,"jsonrpc":"2.0","result":{"content":[{"text":"warnings:\nIn file small.p3d: warning: Model references texture \"t21\\data\\gone_co.paa\", which is not in the addon. [missing-texture]\nIn file small.p3d: warning: Model references material \"t21\\data\\m.rvmat\", which is not in the addon. [missing-material]\nIn file small.p3d: warning: On non-Windows systems binarize.exe is only used with --proton-binarize; file will be copied as-is. [non-windows-binarization]\n\nwrote t21-mcp.pbo","type":"text"}],"isError":false}}
> {"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"pbo_build","arguments":{"source":"t21","target":"t21-mcp.pbo"}}}
{"id":6,"jsonrpc":"2.0","result":{"content":[{"text":"Target file \"t21-mcp.pbo\" already exists. Use --force to overwrite.","type":"text"}],"isError":true}}
> {"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"pbo_verify","arguments":{"public_key":"mykey.bikey","pbo":"mymod.pbo"}}}
{"id":7,"jsonrpc":"2.0","result":{"content":[{"text":"signature is valid","type":"text"}],"isError":false}}
```

## Tools

The API tools take the same `mods`, `experimental`, `dayz` and `refresh` arguments. They also take `json` and `max`
where the CLI command has `--json` and `--max`. Without `mods`, a tool queries only vanilla. No tool uses `all` as
a default. The file tools take the arguments of their CLI counterparts, with `force` for `--force`.

### api_class

Members of a DayZ script class from the installed scripts.pbo (vanilla; mods only when selected with mods).

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `name` | string | yes | Class name. |
| `dayz` | string | no | DayZ client/server directory (uses `<dir>`/dta/scripts.pbo) instead of the Steam install. |
| `experimental` | boolean | no | Use the experimental branch instead of stable. |
| `inherited` | boolean | no | Also show the base classes. |
| `json` | boolean | no | Return JSON instead of text. |
| `max` | integer (&ge; 0) | no | At most this many lines or items (default 120). |
| `mods` | string | no | Also query these mods, comma separated: cf, cot, dabs, expansion, aliases (those four, if installed), all (every installed mod with scripts; the first run builds the caches and can take a while, later runs are quick; api_update with mods=all warms the script indexes only, not the config and model caches), a workshop id, a mod name or @dir name (see api_mods) or a mod directory. Without it only vanilla is queried. |
| `mods_only` | boolean | no | Show only what the selected mods declare. |
| `refresh` | boolean | no | Rebuild the cached index first. |

Result: The text of `dayzmake api class`, or JSON with `json`. See [api class](api.md#dayzmake-api-class).

### api_find

Case-insensitive regex over member names, signatures, docs, class names and enum items (so ^OnRPC finds the OnRPC methods).

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `regex` | string | yes | The regular expression. |
| `class` | string | no | Search only the members of this class or enum. |
| `dayz` | string | no | DayZ client/server directory (uses `<dir>`/dta/scripts.pbo) instead of the Steam install. |
| `experimental` | boolean | no | Use the experimental branch instead of stable. |
| `json` | boolean | no | Return JSON instead of text. |
| `max` | integer (&ge; 0) | no | At most this many lines or items (default 120). |
| `mods` | string | no | Also query these mods, comma separated: cf, cot, dabs, expansion, aliases (those four, if installed), all (every installed mod with scripts; the first run builds the caches and can take a while, later runs are quick; api_update with mods=all warms the script indexes only, not the config and model caches), a workshop id, a mod name or @dir name (see api_mods) or a mod directory. Without it only vanilla is queried. |
| `refresh` | boolean | no | Rebuild the cached index first. |

Result: The text of `dayzmake api find`. See [api find](api.md#dayzmake-api-find).

### api_subclasses

Subclasses of a class.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `name` | string | yes | Class name. |
| `all` | boolean | no | Include indirect subclasses. |
| `dayz` | string | no | DayZ client/server directory (uses `<dir>`/dta/scripts.pbo) instead of the Steam install. |
| `experimental` | boolean | no | Use the experimental branch instead of stable. |
| `json` | boolean | no | Return JSON instead of text. |
| `max` | integer (&ge; 0) | no | At most this many lines or items (default 120). |
| `mods` | string | no | Also query these mods, comma separated: cf, cot, dabs, expansion, aliases (those four, if installed), all (every installed mod with scripts; the first run builds the caches and can take a while, later runs are quick; api_update with mods=all warms the script indexes only, not the config and model caches), a workshop id, a mod name or @dir name (see api_mods) or a mod directory. Without it only vanilla is queried. |
| `refresh` | boolean | no | Rebuild the cached index first. |

Result: The names on one line, as `dayzmake api sub`.

### api_enum

Items of an enum.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `name` | string | yes | Enum name. |
| `dayz` | string | no | DayZ client/server directory (uses `<dir>`/dta/scripts.pbo) instead of the Steam install. |
| `experimental` | boolean | no | Use the experimental branch instead of stable. |
| `json` | boolean | no | Return JSON instead of text. |
| `max` | integer (&ge; 0) | no | At most this many lines or items (default 120). |
| `mods` | string | no | Also query these mods, comma separated: cf, cot, dabs, expansion, aliases (those four, if installed), all (every installed mod with scripts; the first run builds the caches and can take a while, later runs are quick; api_update with mods=all warms the script indexes only, not the config and model caches), a workshop id, a mod name or @dir name (see api_mods) or a mod directory. Without it only vanilla is queried. |
| `refresh` | boolean | no | Rebuild the cached index first. |

Result: The text of `dayzmake api enum`.

### api_chain

Base class chain of a class.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `name` | string | yes | Class name. |
| `dayz` | string | no | DayZ client/server directory (uses `<dir>`/dta/scripts.pbo) instead of the Steam install. |
| `experimental` | boolean | no | Use the experimental branch instead of stable. |
| `json` | boolean | no | Return JSON instead of text. |
| `mods` | string | no | Also query these mods, comma separated: cf, cot, dabs, expansion, aliases (those four, if installed), all (every installed mod with scripts; the first run builds the caches and can take a while, later runs are quick; api_update with mods=all warms the script indexes only, not the config and model caches), a workshop id, a mod name or @dir name (see api_mods) or a mod directory. Without it only vanilla is queried. |
| `refresh` | boolean | no | Rebuild the cached index first. |

Result: The chain, as `dayzmake api chain`.

### api_source

Files and lines that declare a class or enum; with cat the full source files, with context or lines part of them.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `name` | string | yes | Class or enum name. |
| `cat` | boolean | no | Return the full source files (with json: the files as JSON). |
| `context` | integer (&ge; 0) | no | Return n lines around each declaration, with line numbers (excludes cat and lines). |
| `dayz` | string | no | DayZ client/server directory (uses `<dir>`/dta/scripts.pbo) instead of the Steam install. |
| `experimental` | boolean | no | Use the experimental branch instead of stable. |
| `force` | boolean | no | Overwrite existing target files. |
| `json` | boolean | no | Return JSON instead of text. |
| `length` | integer (&ge; 0) | no | Return at most this many bytes (default and maximum 200000). |
| `lines` | string | no | Return lines a to b of each file as "a-b", with line numbers (excludes cat and context). |
| `max` | integer (&ge; 0) | no | At most this many lines or items (default 120). |
| `mods` | string | no | Also query these mods, comma separated: cf, cot, dabs, expansion, aliases (those four, if installed), all (every installed mod with scripts; the first run builds the caches and can take a while, later runs are quick; api_update with mods=all warms the script indexes only, not the config and model caches), a workshop id, a mod name or @dir name (see api_mods) or a mod directory. Without it only vanilla is queried. |
| `offset` | integer (&ge; 0) | no | Start at this byte of the output (default 0). A cut-off reply names the offset that fetches the rest. |
| `refresh` | boolean | no | Rebuild the cached index first. |
| `target` | string | no | With cat: write the files to this file instead of returning them (cannot be combined with context or lines). |

Result: The locations, as `dayzmake api src`. With `cat`, the source files, which can be long. Use `offset` and `length` to page, or `target` to write them to a file. `target` together with `context` or `lines`, or without `cat`, gives an error.

### api_grep

Full-text search over the script bodies (every .c file of vanilla and the selected mods, read from the PBOs). Matches raw lines, comments included.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `regex` | string | yes | Regular expression, matched against each line. |
| `ignore_case` | boolean | no | Match case-insensitively. |
| `dayz` | string | no | DayZ client/server directory (uses `<dir>`/dta/scripts.pbo) instead of the Steam install. |
| `experimental` | boolean | no | Use the experimental branch instead of stable. |
| `json` | boolean | no | Return JSON instead of text. |
| `max` | integer (&ge; 0) | no | At most this many lines or items (default 120). |
| `mods` | string | no | Also query these mods, comma separated: cf, cot, dabs, expansion, aliases (those four, if installed), all (every installed mod with scripts; the first run builds the caches and can take a while, later runs are quick; api_update with mods=all warms the script indexes only, not the config and model caches), a workshop id, a mod name or @dir name (see api_mods) or a mod directory. Without it only vanilla is queried. |

Result: The matching lines, as `dayzmake api grep`.

### api_config

Look up a config class (config.bin and config.cpp of the game and the selected mods, merged in load order the way the engine does): its inheritance chain, its own and inherited properties each tagged with the class they come from, its direct subclasses and the PBOs that define it; a redefinition that changes or drops the base class (as the engine does) is reported as a base change. The path is a /-separated class path such as CfgVehicles/Hatchback_02, matched ignoring case.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `path` | string | yes | The class path, for example CfgVehicles/Hatchback_02 or CfgWeapons/M4A1. |
| `dayz` | string | no | DayZ client/server directory (uses `<dir>`/dta/scripts.pbo) instead of the Steam install. |
| `experimental` | boolean | no | Use the experimental branch instead of stable. |
| `json` | boolean | no | Return JSON instead of text. |
| `max` | integer (&ge; 0) | no | At most this many lines or items (default 120). |
| `mods` | string | no | Also query these mods, comma separated: cf, cot, dabs, expansion, aliases (those four, if installed), all (every installed mod with scripts; the first run builds the caches and can take a while, later runs are quick; api_update with mods=all warms the script indexes only, not the config and model caches), a workshop id, a mod name or @dir name (see api_mods) or a mod directory. Without it only vanilla is queried. |
| `refresh` | boolean | no | Rebuild the cached index first. |

Result: The class, as `dayzmake api config`.

### model_info

Size, ground and placement of one object. Use it when you know the object. `size` is the visible mesh of the
model. `whole_size` is the whole object with its fixed parts, the size that `model_find` shows.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `name` | string | yes | A class name, `CfgWeapons/M4A1`, a model path, or a `.p3d` file on disk. |
| `at` | string | no | The position of the object in the world, as `x,y,z` in metres. The answer then also gives the place of the memory points and of the doors in the world. |
| `yaw` | number or string | no | The turn of the object around the vertical axis, in degrees clockwise seen from above; 0 without it. It needs `at`. |
| `only` | string | no | Show only these sections, comma separated, as [`--only`](model.md#the-sections-of-the-answer). |
| `dayz` | string | no | DayZ client/server directory (uses `<dir>`/dta/scripts.pbo) instead of the Steam install. |
| `experimental` | boolean | no | Use the experimental branch instead of stable. |
| `json` | boolean | no | Return JSON instead of text. |
| `max` | integer (&ge; 0) | no | At most this many results, or items of each list (default 120). |
| `mods` | string | no | Also read these mods, comma separated, as for [api_config](#api_config). Without it only vanilla is read. |
| `refresh` | boolean | no | Read all models and configs again. |

Result: The object, as [`dayzmake model info`](model.md#dayzmake-model-info): its size, the ground, the placement
heights, the doors and the openings, the places of the proxies, the properties, the memory points and the
animations.

### model_render

A picture of one object, so that the agent can look at it.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `name` | string | yes | A class name, `CfgWeapons/M4A1`, a model path, or a `.p3d` file on disk. |
| `target` | string | no | Write the picture to this file. Without it, the picture is only in the cache. |
| `view` | string | no | `front`, `side`, `top` or `angled`. Without it the sheet of four views. |
| `turn` | number or string | no | Turn the camera around the vertical axis, in degrees, as [`--turn`](model.md#the-turn-of-the-camera). 0 without it. |
| `background` | string | no | `light` or `dark`, as [`--background`](model.md#the-background). `light` without it. Use `dark` for an object with white parts. |
| `size` | integer (&ge; 0) | no | Width and height, 64 to 4096 pixels; 1024 without it. Large pictures make large answers. |
| `force` | boolean | no | Replace an existing target. |
| `dayz` | string | no | DayZ client/server directory (uses `<dir>`/dta/scripts.pbo) instead of the Steam install. |
| `experimental` | boolean | no | Use the experimental branch instead of stable. |
| `mods` | string | no | Also read these mods, comma separated, as for [api_config](#api_config). Without it only vanilla is read. |
| `refresh` | boolean | no | Read all models and configs again, and draw the picture again. |

Result: two content items. The first is a text with the file of the picture and its size. The second is the picture
as MCP image content. A call that fails has only the text.

```text
{"content":[{"text":"picture /home/user/.cache/dayzmake/api/pictures/d63982510092194dbcbf5fe9e3a8d49dbb5cc8e1.png (1024 x 1024 px)","type":"text"},{"data":"iVBORw0KGgo…","mimeType":"image/png","type":"image"}],"isError":false}
```

With `target`, the text is `wrote <target> (1024 x 1024 px)`. When the picture is not stored, the text is
`the picture is not stored (1024 x 1024 px)`.

The text can have more lines after the first one:

- For a [turned class](model.md#turned-classes), the two `Turned:` lines of `model info`. The picture of a class has
  the axes of the game.
- When attachment slots are empty, for example `Not drawn: 14 attachments (empty slots)`.

When the drawing gives warnings, the text starts with `warnings:`, one line for each warning and a blank line (see
[Results and errors](#results-and-errors)). [`model render`](model.md#dayzmake-model-render) says what the picture
shows and how to read it.

### model_plan

The floor plan of one model, so that the agent can see where the doors are.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `name` | string | yes | A class name, a model path, or a `.p3d` file on disk. |
| `target` | string | no | Write the plan to this file. It must end in `.svg` or `.png`. |
| `cut` | number or string | no | The height at which the walls are cut, as [`--cut`](model.md#dayzmake-model-plan), or `all` for one plan for each storey. 1.2 m over the lowest floor without it. |
| `background` | string | no | `light` or `dark`. `light` without it. Not with an SVG target. |
| `size` | integer (&ge; 0) | no | Width and height of the picture, 64 to 4096 pixels; 1024 without it. Not with an SVG target. |
| `force` | boolean | no | Replace an existing target. |
| `dayz` | string | no | DayZ client/server directory (uses `<dir>`/dta/scripts.pbo) instead of the Steam install. |
| `experimental` | boolean | no | Use the experimental branch instead of stable. |
| `mods` | string | no | Also read these mods, comma separated, as for [api_config](#api_config). Without it only vanilla is read. |
| `refresh` | boolean | no | Read all models and configs again. |

Result: two content items. The first is a text, the second the plan as a PNG picture in MCP image content. The answer
has the picture also for an SVG target. A call that fails has only the text.

| Call | Text |
|---|---|
| without `target` | `plan of <model> (1024 x 1024 px)` |
| PNG `target` | `wrote <target> (1024 x 1024 px)` |
| SVG `target` | `wrote <target>` |
| `cut` `all` with a `target` | one line `wrote <stem>-storey-<n>.<extension> (storey <n>, cut <m> m)` for each storey |

For a turned class, two `Turned:` lines follow. For a model [without doors](model.md#models-without-doors), a `No doors:` line says why.
For a model with a [shipped correction](model.md#shipped-corrections), a `Corrected:` line names the corrected values.
For a model with several storeys, a `Storeys:` line names the cut of each storey.
[`model plan`](model.md#dayzmake-model-plan) says how to read the plan.

With `cut` `all`, a `target` `house.svg` writes `house-storey-1.svg`, `house-storey-2.svg` and so on. The returned
picture is the plan of the lowest storey.

For an SVG `target`, the returned picture is 1024 px and light. The call writes the file before it draws the picture.
When it cannot draw the picture, the file stays, and the text has a `No picture:` line in place of the picture.

### model_check

Find the faults of editable (MLOD) models. It needs no DayZ install.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `paths` | array of strings | yes | Model files or folders on disk. |
| `json` | boolean | no | Return JSON instead of text. |
| `notes` | boolean | no | Also show the findings of the severity `note`. The summary and the JSON always have them. |
| `require_lods` | array of strings | no | The LODs that each model must have. A missing one is an error. The names are those of `--require-lod` of the command. |
| `profile` | string | no | The kind of model, for the rules of that kind: `vehicle`. The name is that of `--profile` of the command. See [The profile vehicle](model.md#the-profile-vehicle). |
| `config` | string | no | The `config.cpp` of the vehicle, for the slots of its wheels. Needs `profile` `vehicle`. The path is that of `--config` of the command. |
| `offset` | integer (&ge; 0) | no | Start at this byte of the output (default 0). A cut-off reply names the offset that fetches the rest. |
| `length` | integer (&ge; 0) | no | Return at most this many bytes (default and maximum 200000). |

Result: The text of [`dayzmake model check`](model.md#dayzmake-model-check). Faults in the models do not make the call
fail. A missing LOD is a finding, so it does not fail the call either. When the command line would end with status 1,
the last line of the text gives the reason, for example `the check found 1 error` or `no models to check`. With
`json`, the result is the JSON only.

The call sets `isError: true` in these cases:

- It checked no model. A folder without `.p3d` files, or a folder that holds only binarized models, is such a case.
- It did not check a path that you named: a missing file, a file that it cannot read, a binarized model file, or a
  folder that it cannot read. A bad file that the search of a folder finds is not such a case. That file is a finding
  of the folder, and the call does not fail when it checked another model.
- A name in `require_lods` is no LOD kind. This is a usage error, and the text starts with `require_lods must be`.
- A name in `profile` is no profile. This is a usage error, and the text starts with `profile must be`.
- `config` is given without `profile` `vehicle`. This is a usage error, and the text is `config needs profile vehicle`.
- The config cannot be read. This is a usage error, and the text starts with the reason.

The summary and the reason are at the end of the output. For a cut result, call again with `offset` to read them. Each
call checks the models again.

### model_diff

List what is different between two editable (MLOD) models. It needs no DayZ install.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `a` | string | yes | The first model file on disk. |
| `b` | string | yes | The second model file on disk. |
| `tolerance` | number or string | no | The largest difference of two equal points, normals, UVs, masses and animation points. `0` compares exactly (default 0.00001). Other numbers always compare exactly. |
| `json` | boolean | no | Return JSON instead of text. |
| `offset` | integer (&ge; 0) | no | Start at this byte of the output (default 0). A cut-off reply names the offset that fetches the rest. |
| `length` | integer (&ge; 0) | no | Return at most this many bytes (default and maximum 200000). |

Result: The text of [`dayzmake model diff`](model.md#dayzmake-model-diff). Differences do not make the call fail,
and the text has no `the models differ` line. A file that cannot be read, a binarized model, or a negative or
non-finite `tolerance` makes the call fail. For a cut result, call again with `offset`. Each call compares the models
again.

### model_edit

Change an editable (MLOD) model and write the result. It needs no DayZ install.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `source` | string | yes | The model file on disk. |
| `target` | string | yes | The file to write. It can be the source, with `force`. |
| `force` | boolean | no | Overwrite existing target files. |
| `from_blender` | boolean | no | Convert the axes of Blender to the axes of DayZ. |
| `remove_proxies` | array of strings | no | Selection names of the proxies to remove from all LODs. |
| `scale` | number or string | no | The factor of the scale of the model around its zero. Above 0. |
| `rotate` | array of strings | no | Turns of the model around its zero, each as an axis and degrees, for example `y=90`, which takes +z to +x. The axes are `x`, `y` and `z`. |
| `move` | string | no | The offset of the model in metres, as `x,y,z`, after the scale and the turns. |
| `only_lods` | array of strings | no | The LODs of `scale`, `rotate` and `move`, by index, name or kind. Without it, all LODs move. |
| `only_selection` | string | no | The selection of `scale`, `rotate` and `move`: only its points move. |
| `weighted` | boolean | no | A point of the selection goes the share of its weight of the way. It needs `only_selection`. |
| `double_sided` | boolean | no | Give each face of the visual LODs a twin. A second call on its result adds twins again. |
| `triangulate` | boolean | no | Split the quads of all LODs. |
| `remove_properties` | array of strings | no | Names of the properties to remove from the LODs of `property_lod`, or else from the Geometry LOD. |
| `properties` | array of strings | no | Properties to set, each as `name=value`, in the LODs of `property_lod`, or else in the Geometry LOD. A name and a value have at most 62 bytes. |
| `property_lod` | string | no | The LODs of `properties` and `remove_properties`, by index, name or kind. Without it they use the Geometry LOD. |
| `add_boxes` | array of strings | no | Boxes as new collision components, each as `lod=x,y,z;x,y,z` or `lod=visual`. `<lod>` is `geometry`, `view_geometry` or `fire_geometry`; `visual` uses the box of the first visual LOD. |
| `box_material` | string | no | The material of the faces of the new boxes, for example `dz\data\data\penetration\wood.rvmat`. Without it the faces have no material. |
| `copy_lods` | array of strings | no | Collision LODs to copy, each as the source kind, `=`, and the target kind, for example `geometry=fire-geometry`. `<kind>` is `geometry`, `view_geometry` or `fire_geometry`, and the two kinds differ. The copy has the points, the faces, the normals and the tags of the source, without its mass and its property `class`. |
| `material` | string | no | The material of the faces of the copied LODs that have none, for example `dz\data\data\penetration\wood.rvmat`. It never goes on a proxy triangle. |
| `mass` | number or string | no | The mass of the Geometry LOD in kg. |
| `memory_points` | array of strings | no | Memory points, each as `name=x,y,z`. A selection with two points, such as an axis, takes one position for each point, separated by `;`: `name=x,y,z;x,y,z`. |
| `move_proxies` | array of strings | no | Proxies to move, each as the name of the selection, `=`, and the new position `x,y,z`, for example `proxy:\dz\x\lamp.001=0,1,0`. Each LOD that has the proxy keeps its axes and its size. |
| `turn_proxies` | array of strings | no | Proxies to turn, each as the name of the selection, `=`, and two directions `fx,fy,fz;ux,uy,uz`. The z axis of the proxy points along the forward direction, and its y axis is as near to the up direction as possible. Each LOD that has the proxy keeps its position and its size. |
| `add_proxies` | array of strings | no | Proxies for all visual LODs, each as `model=x,y,z`, or as `model=x,y,z;fx,fy,fz;ux,uy,uz` with the two directions of the attached model. |

The edits run in the order of this table. A call needs at least one edit.

`move_proxies` and `turn_proxies` name a selection, as `remove_proxies` does. A `turn_proxies` value needs an angle
of 0.1 to 179.9 degrees between the two directions. Thus a direction and its opposite are an error. The directions
of `add_proxies` have the same rules.

`scale`, `rotate` and `move` run in this order, inside one movement: all of them work around the zero of the model,
and `only_lods` and `only_selection` limit what they change. The movement is one edit, so its answer has one line for
each of its three values and then one line with the number of the points and of the LODs that it moved.

`add_boxes` needs no LOD of that kind in the model: the call makes a Geometry, View Geometry or Fire Geometry LOD
at the end when the model has none. `box_material` needs `add_boxes`.

`copy_lods` copies the first LOD of the source kind to a LOD of the target kind, and it runs after `add_boxes`, so
a copy has the boxes of the same call. A LOD of the target kind that has faces is an error. A Fire Geometry LOD
needs a material on each face: give `material` when the source has a face without one, else
[`model_check`](#model_check) reports that face. `material` needs `copy_lods`.

If the target is the source, a second call applies the edits again. For example, `double_sided` adds more twins.
[`model_diff`](#model_diff) cannot show if the first call was successful, because the source is changed. Write to a new
target if you must be able to repeat a call.

Result: The text of [`dayzmake model edit`](model.md#dayzmake-model-edit), one line for each edit. A failed call
writes nothing.

### model_export

Convert an editable (MLOD) model to JSON, or one LOD of it to a GLB file. It needs no DayZ install.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `source` | string | yes | The model file on disk. |
| `target` | string | no | The JSON file to write, or a GLB file when the name ends with `.glb`. |
| `lods` | array of strings | no | The LODs to write, by index, name or kind; all of them without it, or the first visual LOD of a GLB file. |
| `no_proxies` | boolean | no | Leave out the proxies; a JSON export is then partial. |
| `force` | boolean | no | Overwrite existing target files. |

Result: Without `target`, the JSON text of [`dayzmake model export`](model.md#dayzmake-model-export). A text of more
than 200000 bytes is an error, which tells you to give a `target` or to select LODs with `lods`. With `target`,
`exported <source> to <target>`. `lods` and `no_proxies` write a partial export, which [`model_import`](#model_import)
refuses.

A `target` with the ending `.glb` gets a GLB file, which a 3D editor or a viewer opens: see
[the GLB file](model.md#the-glb-file). A GLB file has one LOD, so `lods` can name one LOD only; two LODs are an error.

### model_import

Make an editable (MLOD) model from JSON. It needs no DayZ install.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `source` | string | yes | The JSON file on disk. |
| `target` | string | yes | The model file to write. |
| `force` | boolean | no | Overwrite existing target files. |

Result: `imported <source> to <target>`. An error names the place in the JSON, as
[`dayzmake model import`](model.md#dayzmake-model-import) does. A failed call writes nothing.

### model_find

Search all objects by words and size. Use it when you do not know the object.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `words` | string | no | Words separated by spaces; each must match somewhere. |
| `regex` | string | no | A regular expression on the names, folders, descriptions and tags. |
| `min_size` | string | no | The smallest `WxHxL` in metres; an empty part is no limit, for example `x2x`. |
| `max_size` | string | no | The largest `WxHxL` in metres, for example `3x1.5x`. |
| `source` | string | no | Only `vanilla` or one mod, with the name that the results show. |
| `all` | boolean | no | Also the classes that you cannot place (`scope` is 0 or missing). |
| `dayz` | string | no | DayZ client/server directory (uses `<dir>`/dta/scripts.pbo) instead of the Steam install. |
| `experimental` | boolean | no | Use the experimental branch instead of stable. |
| `json` | boolean | no | Return JSON instead of text. |
| `max` | integer (&ge; 0) | no | At most this many results, or items of each list (default 120). |
| `mods` | string | no | Also read these mods, comma separated, as for [api_config](#api_config). Without it only vanilla is read. |
| `refresh` | boolean | no | Read all models and configs again. |

A call needs `words`, `regex` or a size limit.

Result: The matches, as [`dayzmake model find`](model.md#dayzmake-model-find).

### api_defines

Compile-time defines of the selected indexes, optionally filtered by a regex.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `dayz` | string | no | DayZ client/server directory (uses `<dir>`/dta/scripts.pbo) instead of the Steam install. |
| `experimental` | boolean | no | Use the experimental branch instead of stable. |
| `json` | boolean | no | Return JSON instead of text. |
| `max` | integer (&ge; 0) | no | At most this many lines or items (default 120). |
| `mods` | string | no | Also query these mods, comma separated: cf, cot, dabs, expansion, aliases (those four, if installed), all (every installed mod with scripts; the first run builds the caches and can take a while, later runs are quick; api_update with mods=all warms the script indexes only, not the config and model caches), a workshop id, a mod name or @dir name (see api_mods) or a mod directory. Without it only vanilla is queried. |
| `refresh` | boolean | no | Rebuild the cached index first. |
| `regex` | string | no | Filter regular expression. |

Result: The defines, as `dayzmake api defines`.

### api_update

Rebuild the cached indexes now. With mods=all this indexes every installed mod, which warms the script indexes for later queries. It does not build the config and model caches.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `dayz` | string | no | DayZ client/server directory (uses `<dir>`/dta/scripts.pbo) instead of the Steam install. |
| `experimental` | boolean | no | Use the experimental branch instead of stable. |
| `mods` | string | no | Also query these mods, comma separated: cf, cot, dabs, expansion, aliases (those four, if installed), all (every installed mod with scripts; the first run builds the caches and can take a while, later runs are quick; api_update with mods=all warms the script indexes only, not the config and model caches), a workshop id, a mod name or @dir name (see api_mods) or a mod directory. Without it only vanilla is queried. |
| `refresh` | boolean | no | Rebuild the cached index first. |

Result: One line per rebuilt index, as `dayzmake api update`.

### api_mods

List the installed mods (workshop id, name, directory, whether they have scripts); the names and ids can be used in the mods argument of the other api tools. Reading them is quick; querying all of them with mods=all builds the caches on the first run and can take a while; api_update with mods=all warms the script indexes only, not the config and model caches.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `dayz` | string | no | DayZ client/server directory instead of the Steam install. |
| `experimental` | boolean | no | Use the experimental branch instead of stable. |
| `json` | boolean | no | Return JSON instead of text. |

Result: The installed mods, as `dayzmake api mods` (JSON with `json`).

### pbo_inspect

List the entries of a PBO, or describe a model (P3D, MLOD or ODOL v53 to v56: format, LODs, textures, selections, mass, proxies; MLOD also memory points).

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `path` | string | yes | PBO or P3D file. |
| `json` | boolean | no | PBOs only: return the header as JSON with the raw bytes of names as hex. |

Result: The text of `dayzmake inspect`: the PBO listing or the model description; with `json`, the object of
`dayzmake inspect --json` (an error for a model).

### pbo_cat

Read one entry of a PBO: returned as text if it is UTF-8, otherwise write it to target.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `file` | string | yes | Entry name. |
| `pbo` | string | yes | PBO file. |
| `force` | boolean | no | Overwrite existing target files. |
| `length` | integer (&ge; 0) | no | Return at most this many bytes (default and maximum 200000). |
| `offset` | integer (&ge; 0) | no | Start at this byte of the output (default 0). A cut-off reply names the offset that fetches the rest. |
| `target` | string | no | Write the entry to this file instead of returning it (required for binary data). |

Result: The entry as text when it is UTF-8, or `wrote <target> (<n> bytes)` with `target`. A binary entry without `target` gives an error: `the entry is not UTF-8 text (291 bytes); pass target to write it to a file`. The tool cuts large entries at 200000 bytes and adds a note that names the `offset` to continue with.

### pbo_unpack

Unpack a PBO into a folder, all of it or the entries that `only` and `exclude` select. The tool skips unsafe entry names and gives a warning.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `pbo` | string | yes | PBO file. |
| `target` | string | yes | Folder to extract into. |
| `force` | boolean | no | Overwrite existing target files. |
| `use_prefix` | boolean | no | Extract into `<target>`/`<prefix>`/. |
| `exclude` | array of strings | no | Glob patterns of entries to leave out (case-insensitive, `/` separators). |
| `only` | array of strings | no | Glob patterns: write only the entries that match one (`exclude` wins). |

Result: `unpacked <pbo> to <target>`.

### extract

Unpack every PBO of a DayZ install, a mod folder or a single PBO into one tree `<target>`/`<prefix>`/`<entry>`, optionally derapified, and write the prefix to PBO map `pbo-map.tsv`. The tree replaces an existing target atomically with `force`.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `source` | string | yes | DayZ client or server folder (`dta/`, `addons/` and the `addons/` folders of the maps are searched), mod folder (`addons/`) or one PBO. |
| `target` | string | yes | Folder to write the tree to. |
| `force` | boolean | no | Replace an earlier extract result or an empty folder. |
| `derapify` | boolean | no | Write every rapified `.bin` as a `.cpp` of the same name. |
| `exclude` | array of strings | no | Glob patterns of entries to leave out (case-insensitive, `/` separators). |
| `only` | array of strings | no | Glob patterns: write only the entries that match one (`exclude` wins). |

Result: `extracted <n> files from <m> PBOs to <target>`. See [extract](pbo.md#dayzmake-extract).

### pbo_pack

Pack a folder into a PBO without binarizing or rapifying.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `source` | string | yes | Folder to pack. |
| `target` | string | yes | PBO file to write. |
| `exclude` | array of strings | no | Glob patterns to leave out. |
| `force` | boolean | no | Overwrite existing target files. |
| `headerext` | array of strings | no | Header extensions as key=value. |
| `key` | string | no | Private key (.biprivatekey): sign the PBO after packing. |

Result: `wrote <target>`, or `wrote and signed <target>` when you give `key`.

### pbo_build

Build a PBO from a folder, rapifying configs and binarizing models.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `source` | string | yes | Folder to pack. |
| `target` | string | yes | PBO file to write. |
| `exclude` | array of strings | no | Glob patterns to leave out. |
| `force` | boolean | no | Overwrite existing target files. |
| `headerext` | array of strings | no | Header extensions as key=value. |
| `include` | array of strings | no | Folders to search for includes (the current directory is only checked directly, not searched). |
| `key` | string | no | Private key (.biprivatekey): sign the PBO after packing. |
| `proton_binarize` | boolean | no | Linux: binarize models with DayZ Tools' binarize.exe under Proton. |
| `check_models` | boolean | no | Warn about the faults of the MLOD models. See [Model checks of a build](pbo.md#model-checks-of-a-build). |

Result: `wrote <target>`. The warnings of the build come first in the text.

### config_rapify

Preprocess and rapify a config file.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `source` | string | yes | Config source file. |
| `target` | string | yes | File to write. |
| `force` | boolean | no | Overwrite existing target files. |
| `include` | array of strings | no | Folders to search for includes. |

Result: `wrote <target> (<n> bytes)`.

### config_derapify

Convert a rapified config back to text.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `source` | string | yes | Rapified config. |
| `force` | boolean | no | Overwrite existing target files. |
| `target` | string | no | Write the text here; absent: return it. |
| `indent` | string | no | Indentation per level: spaces and tabs only, at most 64 characters, default four spaces. |

Result: The text of the config, or `wrote <target> (<n> bytes)` with `target`.

### config_preprocess

Preprocess a file (macros, includes).

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `source` | string | yes | File to preprocess. |
| `force` | boolean | no | Overwrite existing target files. |
| `include` | array of strings | no | Folders to search for includes. |
| `target` | string | no | Write the result here; absent: return it. |

Result: The preprocessed text, or `wrote <target> (<n> bytes)` with `target`.

### paa_to_image

Convert a PAA texture to an image (the format follows the target extension, e.g. png). DXT1 to DXT5, RGBA,
ARGB4444, ARGB1555 and AI88 are read; a PNG file named `.paa` gets an error that says so.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `source` | string | yes | PAA file. |
| `target` | string | yes | Image file to write. |
| `force` | boolean | no | Overwrite existing target files. |

Result: `wrote <target>`.

### image_to_paa

Convert an image to a PAA texture.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `source` | string | yes | Image file. |
| `target` | string | yes | PAA file to write. |
| `compress` | boolean | no | LZO-compress DXT mipmaps wider than 128 px (always done; kept for compatibility). |
| `force` | boolean | no | Overwrite existing target files. |
| `type` | string | no | PAA type, e.g. dxt1, dxt5 (default dxt5). |

Result: `wrote <target>`.

### key_generate

Generate a key pair (`<name>.biprivatekey` and `<name>.bikey`).

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `name` | string | yes | Path of the key without extension. |
| `force` | boolean | no | Overwrite existing target files. |

Result: `generated <name>.biprivatekey and <name>.bikey`.

### pbo_sign

Sign a PBO with a private key.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `pbo` | string | yes | PBO file. |
| `private_key` | string | yes | Private key file. |
| `force` | boolean | no | Overwrite existing target files. |
| `signature` | string | no | Signature file (default `<pbo>.<key>.bisign`). |
| `v2` | boolean | no | Write an older v2 signature. |

Result: `signed`. The tool writes the signature to `signature`, by default `<pbo>.<key>.bisign`.

### pbo_verify

Verify the signature of a PBO with a public key.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `pbo` | string | yes | PBO file. |
| `public_key` | string | yes | Public key file (.bikey). |
| `signature` | string | no | Signature file (default `<pbo>.<key>.bisign`). |

Result: `signature is valid`, or an error result that tells what does not match.

### binarize

Binarize a model with BI's binarize.exe (Windows; on Linux through Proton).

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `source` | string | yes | Model file. |
| `target` | string | yes | File to write. |
| `force` | boolean | no | Overwrite existing target files. |

Result: `wrote <target>`, or an error when the tool cannot find DayZ Tools or Proton (see [Binarizing models](binarize.md)).

### navmesh_probe

Ask the navmesh data server of `DayZDiag_x64.exe` (started with `-startNavmeshDataServer`) for the world parameters and, with `tile`, one tile.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `server` | string | no | Data server, host or `host:port` (port 36533 by default, host 127.0.0.1). |
| `tile` | string | no | Also fetch this tile and summarise it, as `"x,z"`. |
| `json` | boolean | no | Return JSON instead of text. |

A refused, reset or closed connection is retried five times (1, 2, 3 and 4 s apart). Result: the text of `dayzmake navmesh probe` (JSON with `json`), or an error that names the server, tells how to start it and, after more than one attempt, gives the number of attempts. See [navmesh](navmesh.md).

### navmesh_generate

Build the navmesh (`.nm`) of a terrain mod from a navmesh data server or a capture and save it to `target`. A whole map can take many minutes. The call returns only when the run is over. Use `range` for a part. The tool saves the mesh even when some tiles failed, and the call then reports an error that says so. The request for the world parameters at the start retries a refused, reset or closed connection five times (1, 2, 3 and 4 s apart).

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `target` | string | yes | The `.nm` file to write. |
| `server` | array of strings | no | Data servers, each host or `host:port` (default 127.0.0.1); several share the work. Not with `capture`. |
| `capture` | string | no | Read the tiles from this `.dzgeo` capture instead of a server. |
| `record` | string | no | Write the fetched tiles to this `.dzgeo` capture. |
| `range` | string | no | Tile range to build as `"x0,z0,x1,z1"` (inclusive, clamped to the world). |
| `base` | string | no | Patch the new tiles into this existing `.nm`. |
| `skip_existing` | boolean | no | Leave out the tiles that `base` already has (needs `base`). |
| `checkpoint` | integer (&ge; 0) | no | Save the target after every n finished tiles (0: off). |
| `threads` | integer (&ge; 0) | no | Builder threads, 1 to 256; 0 or absent: cores - 1, at least 1. |
| `connections` | integer (&ge; 0) | no | Connections to the data servers, 1 to 256; 0 or absent: one per server. |
| `sea_level` | number or string | no | Sea level in metres instead of the server's deep sea height. |
| `doors` | string | no | Door state baked into the mesh: `closed` (default), `open` or `enabled`. |
| `seed` | string | no | Island filter seed as `"x,y,z"` instead of the world's seed position. |
| `no_links` | boolean | no | No jump, climb or ladder links. |
| `no_island_filter` | boolean | no | Do not flag polygons that the seed cannot reach. |
| `force` | boolean | no | Overwrite existing target and record files. |

Result: the summary of `dayzmake navmesh generate` (`built <n> tiles, ...`, `wrote <target>`), after the warnings. The tool reports no progress. A run that stopped or that lost tiles gives an error result. This result starts with the same summary. Then, when a continuation is possible, it has the `navmesh_generate` arguments that continue the run (`to continue with navmesh_generate: target=..., base=..., skip_existing=true, force=true, ...`). It ends with `failed: <reason>`. The tool saves the partial mesh in all cases. Without `force`, the tool does not replace a file that another process made during the run. It saves the mesh to a new file next to `target`, and the error names that file. See [A file that comes during the run](navmesh.md#a-file-that-comes-during-the-run). More than 256 `threads` or `connections` gives an error. See [navmesh](navmesh.md).

### navmesh_info

Summarise a `.nm` navmesh: the grid and the totals, with `tiles` one line per tile.

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `source` | string | yes | The `.nm` file. |
| `tiles` | boolean | no | One line (or JSON object) per tile. |
| `json` | boolean | no | Return JSON instead of text. |

Result: the text of `dayzmake navmesh info` (JSON with `json`).
