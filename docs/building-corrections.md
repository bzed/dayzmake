# Update the shipped building corrections

This document tells a person or an agent how to keep the building corrections current. You need no other context.

The finder and the rules of `dayzmake-core` compute the entrances, the category, the style and the storeys of each
building model of the game. They are not always right. The file
`crates/dayzmake-core/data/building-corrections.toml` has what a person corrects. The library compiles the file in.
The head of the file explains its format.

An entry has a fingerprint of the model version that a person looked at. When the model changes, its corrected
entrances and storeys do not count. Category, style and exclusion still count.

The tool is `building-corrections`. It is for developers and is not in the releases. It has three commands:

| Command | Work |
|---|---|
| `status [--json]` | lists the models that have work. Exit status 0 without work, 1 with work, 2 after an error |
| `show <model> [<folder>]` | prints the computed and the corrected values, and writes pictures of the model |
| `accept <model>...` | records that you looked at these models. It writes their fingerprints to the data file |

A `<model>` is a model path (`dz\structures\...\name.p3d`) or a class name. Put a path in single quotes. The options
`--dayz <dir>`, `--experimental` and `--data <file>` select another game folder, the experimental branch and another
data file. Without `--data`, the tool reads and writes the data file of this worktree. It reads the file at each
start, so you do not build the tool again after an edit.

## 1. When to do this

- After a game update.
- Before each release.
- After a change of the finder (`crates/dayzmake-core/src/building/`) or of its rules.

## 2. Preparation

1. Make sure that a current stable DayZ client is installed through Steam. A server install also works.
2. Read the build of the game: `grep buildid <library>/steamapps/appmanifest_221100.acf`. `<library>` is the Steam
   library with the game, often `~/.local/share/Steam`.
3. Do not edit or delete game files. The tool only reads them.
4. Make a branch of the repository, for example `fix/corrections-<build>`.
5. Build the tool: `cargo build --release --example building-corrections`.

In the steps below, `building-corrections` means `cargo run --release --example building-corrections --`.

## 3. List the work

Run `building-corrections status --json`. It reads all building models and takes less than a minute.

`current` is the number of models without work. `todo` is the number of models in the five lists below. Do the lists
in this order.

| List | Meaning | What to do |
|---|---|---|
| `outdated` | the entry is for another version of the model, or it is new | steps 4 to 7, then `accept` |
| `not_reviewed` | a building that nobody looked at, or a reviewed model that changed | steps 4 to 8 |
| `without_effect` | the entry gives only values that the computation gives | step 7 |
| `missing` | the data file names a model that the game does not have | step 7 |
| `unreadable` | the model cannot be read | see below |

An `unreadable` model is a fault of dayzmake or a damaged install. Run `show` on it to see the reason. Do not add an
entry for it. Report it.

The list `not_reviewed` can be long, because not all buildings of the game were reviewed. A release does not wait
for this list. Review the `not_reviewed` models that your task names. When your task names none, leave the list, and
give its length in your report.

## 4. Look at a model

For each model, run `building-corrections show '<model>'`. It prints the folder with the pictures. Then open
`plan.png`, `plan-computed.png` and the six other pictures.

| Picture | Content |
|---|---|
| `plan.png` | the plan with the entry. For a new or outdated entry, it shows what you get after `accept` |
| `plan-computed.png` | the plan without an entry |
| `front.png` | the side that points to -z (the bottom of the plan) |
| `back.png` | the side that points to +z (the top of the plan) |
| `left.png` | the side that points to +x (the right of the plan) |
| `right.png` | the side that points to -x (the left of the plan) |
| `angled.png`, `angled_back.png` | two views from above at an angle |

The names of the four side pictures are camera positions, not directions of the model. Read the axis letters in a
picture if you are not sure.

On a plan, x goes to the right and z goes up. The grid has a line for each metre. On a large plan, only each second
or fifth line has a number. The thick lines are the walls at 1.2 m. The thin lines are all edges of the collision
mesh. The shaded areas are floors. A higher floor is darker. The dashed line is the rectangle around the building.
The cross is the zero of the model.

A way in has a mark with the height of its sill:

- a solid bar and a filled arrow: an outside door;
- a broken bar and a hollow arrow: an opening without a door.

A bar with a tick at each end and no arrow is a door between two rooms. It is not a way in.

Answer these questions:

1. Does each arrow stand in a real way in, and does it point out of the building?
2. Is a way in missing? Compare the plan with the four side pictures.
3. Is the category right? Is the style right? Is the number of storeys right?
4. Is the model rubble, a wreck, a heap, an open machine or a second copy of another model?

## 5. Measure an entrance

Each way in is one line of `entrances`. The list replaces all computed ways in. So give all of them, also the ones
that the computation found correctly. `show` prints the computed lines. Copy the right ones.

| Key | Value |
|---|---|
| `at` | `[x, z]`, the middle of the way in, in metres. Take it on the wall line |
| `dir` | `[x, z]`, the direction out of the building, with the length 1. `[1, 0]` is to the right on the plan |
| `width` | the free width of the gap, in metres |
| `sill` | the height of its lower edge over the zero, in metres. Read it in a side picture |
| `stairs` | `true` when a stair or a ladder leads to the way in |
| `kind` | `"door"` when a door leaf closes it, else `"opening"` |

For a wall at an angle of 45 degrees, `dir` is `[0.707, 0.707]` (or with other signs). `entrances = []` means that
there is no way in.

### Example: `barn_metal_big`

1. Run `building-corrections show 'dz\structures\industrial\farms\barn_metal_big.p3d'`.
2. `show` prints `entrances = []` as the computed value: the finder sees no way in.
3. `front.png` and `angled.png` show a ramp and a gate on each long side of the barn.
4. On the plan, the long walls are at x = 11 and x = -11. The gate goes from z = 0 to z = -5.4.
5. The middle of the gate is z = -2.7 (the entry has -2.65). The width is 5.4 m. The ramp ends at the zero, so the
   sill is 0.
6. The arrow of the right gate points to +x, and that of the left gate to -x.

The entry is:

```toml
# A gate over a ramp on each long side.
[model.'dz\structures\industrial\farms\barn_metal_big.p3d']
made_for = [{ fingerprint = "1:...", build = "stable 27408730" }]
entrances = [
    { at = [11.0, -2.65], dir = [1, 0], width = 5.4, sill = 0.0, kind = "door" },
    { at = [-11.0, -2.65], dir = [-1, 0], width = 5.4, sill = 0.0, kind = "door" },
]
```

## 6. When not to correct

When more than three models have the same fault, the finder or a rule is wrong. Do not add an entry for each model.

1. Add a synthetic test that fails: boxes that have the fault, in `crates/dayzmake-core/tests/building.rs`. Do not
   use game data.
2. Fix the code in `crates/dayzmake-core/src/building/`.
3. Run `status` again. Entries that the fix makes unnecessary are now in `without_effect`.

## 7. Write the entry

Edit the data file with a text editor. `status`, `show` and `accept` read your edit at once.

- Each entry needs a comment above it that says the reason. Entries of the same reason stand together under one
  comment.
- A new entry has no `made_for`. Do not write one: `accept` adds it. Put the new table above the line `[reviewed]` at
  the end of the file.
- A model that gets a new entry can have a line in `[reviewed]`. Delete that line, because the file cannot have both.
- To leave a model out, write `exclude = true`.
- Do not correct a value that is right.

For an `outdated` entry, compare `plan.png` with the pictures. Change the entry when the model needs other values.
Then `accept` the model.

For a `without_effect` entry, delete the whole table, with its comment if no other entry uses it. Then `accept` the
model, so that it goes to `[reviewed]`. The test `the_shipped_file_parses_and_each_entry_has_a_fingerprint` in
`crates/dayzmake-core/tests/building_corrections.rs` names two entries. Change the test when you change them.

For a `missing` model, do not delete the entry at once, because the experimental branch can still have the model.
Write `# missing since stable build <n>` above it and keep it for one release. Delete it when the comment is from an
earlier release. With `--experimental`, models that only the stable branch has are `missing`: ignore them.

## 8. Accept

Run `building-corrections accept '<model>' '<model>'...` for the models that you looked at.

- Accept only models that you looked at. There is no command that accepts all models.
- Never write a fingerprint by hand.
- For a model with an entry, `accept` writes the fingerprint and the build to `made_for`. Else it writes them to
  `[reviewed]`.
- It replaces the version of the same branch and keeps the version of the other branch.
- It takes the build from the Steam install. With `--dayz`, the folder must be an install of Steam.

For more than 30 models, share them between agents. Give each agent a list of models and its own picture folder
(`show <model> <folder>`). The agents look at the models and report the entries and the accepted models. Only one
agent writes the data file and runs `accept`.

## 9. Verify and commit

1. Run `building-corrections status`. The lists `outdated`, `without_effect` and `unreadable` must be empty. A
   `missing` model that you keep for one release can stay. `not_reviewed` can have the models that step 3 lets you
   leave. `status` says `0 to do` and exits with 0 only when all five lists are empty.
2. Run `building-corrections show` again for each model with a changed entry, and look at `plan.png`.
3. Run `make test`.
4. Commit with the subject `fix(core): corrections for DayZ build <n>`. In the body, give the numbers of the changed,
   added, removed and accepted entries, and the lengths of the lists that are left.
