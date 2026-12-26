# Update the shipped building corrections

This document tells a person or an agent how to keep the building corrections current. You need no other context.

The finder and the rules of `dayzmake-core` compute the entrances, the category, the style and the storeys of each
building model of the game. They are not always right. The file
`crates/dayzmake-core/data/building-corrections.toml` has what a person corrects. The library compiles the file in.
The head of the file explains its format. The file has LF line ends (`.gitattributes` keeps them).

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
data file. `--size <px>` sets the size of the six pictures of `show`. Without `--data`, the tool reads and writes the
data file of this worktree. It reads the file at each start, so you do not build the tool again after an edit.

## 1. When to do this

- After a game update.
- Before each release.
- After a change of the finder (`crates/dayzmake-core/src/building/`) or of its rules.

## 2. Preparation

1. Make sure that a current stable DayZ client is installed through Steam. A server install also works.
2. Read the build of the game: `grep buildid <library>/steamapps/appmanifest_221100.acf` for the client, or
   `appmanifest_223350.acf` for the server. `<library>` is the Steam library with the game, often
   `~/.local/share/Steam`. The tool takes the client when both are there.
3. Make sure that Steam does not update the game while you work. When the build changes between `show` and `accept`,
   run `show` again for the models that you want to accept.
4. Do not edit or delete game files. The tool only reads them.
5. Make a branch of the repository, for example `fix/corrections-<build>`.
6. Build the tool: `cargo build --release --example building-corrections`.

In the steps below, `building-corrections` means `cargo run --release --example building-corrections --`.

## 3. List the work

Run `building-corrections status --json`. It reads all building models and takes less than a minute.

`current` is the number of models without work. `todo` is the number of models in the six lists below. Do the lists
in this order.

| List | Meaning | What to do |
|---|---|---|
| `outdated` | the entry is for another version of the model, or it is new | steps 4 to 7, then `accept` |
| `not_reviewed` | a building that nobody looked at, or a reviewed model that changed | steps 4 to 8 |
| `without_effect` | the entry gives only values that the computation gives | step 7 |
| `missing` | the data file names a model that the game does not have | step 7 |
| `unreadable` | the model cannot be read | see below |
| `other_branch_only` | the version is current, but only the experimental branch is its label: it became stable | `accept` the model |

`status` also lists `redundant`: entries with some values that are not necessary, with the names of these values.
This work has a low priority. It does not count in `todo` and in the exit status. Delete such a value when you edit
the entry.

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
| `plan-computed.png` | the plan without the entry. It is there only when the model has an entry |
| `front.png` | the side that points to -z (the bottom of the plan) |
| `back.png` | the side that points to +z (the top of the plan) |
| `left.png` | the side that points to +x (the right of the plan) |
| `right.png` | the side that points to -x (the left of the plan) |
| `angled.png`, `angled_back.png` | two views from above at an angle |

The names of the four side pictures are camera positions, not directions of the model. Read the axis letters in a
picture if you are not sure.

When a picture is too small, use these:

- `building-corrections --size 1200 show '<model>'` for larger side pictures.
- `cargo run --release -- model render --view front --turn <degrees> --size 1600 '<model>' out.png` for one view from
  any side.
- `cargo run --release -- model info '<model path>'` for the memory points. The points `doors<n>`, `doors<n>_action`
  and `doors<n>_axis` are at the door leaves. `ladder<n>` marks a ladder.

The plan counts from the zero of the model. `model info` of a binarized model counts from its centre, which the line
`Origin:` shows. Add the centre to a point of `model info`: x to x, y to y, z to z. For example, the centre of
`barn_metal_big` is (-0.56, 5.44, -1.37), and its point `doors3` (11.63, -4.20, -1.40) is at x = 11.07, z = -2.77 on
the plan, 1.24 m over the zero. An MLOD model needs no conversion. Give `model info` a model path: for a class that
the game turns, it gives other axes.

On a plan, x goes to the right and z goes up. The grid has a line for each metre. On a large plan, only each second
or fifth line has a number. The thick lines are the walls at 1.2 m, so a door and a window that reaches this height
are both gaps in the wall line. The thin lines are all edges of the collision mesh. The shaded areas are floors (the
Roadway LOD): also a ramp, a porch or a walkway outside of the walls. A higher floor is darker. The dashed line is the
rectangle around the building. The cross is the zero of the model.

`show` prints `floor at` with the height of the lowest floor inside the building. `unknown` says that the model has no
floor there. The game can still have the ground as its floor.

A way in has a mark with the height of its sill:

- a solid bar and a filled arrow: an outside door;
- a broken bar and a hollow arrow: an opening without a door.

A bar with a tick at each end and no arrow is a door between two rooms. It is not a way in.

Answer these questions:

1. Does each arrow stand in a real way in, and does it point out of the building?
2. Is a way in missing? Compare the plan with the four side pictures.
3. Are the category, the style and the number of storeys right? See below.
4. Is the model no building to use? Then write `exclude = true`. These are rubble, wrecks and heaps, and a second
   copy of another model that no class uses. Look at the pictures first: a name does not show that a model is a ruin.
   A `_nolc` model is no copy, because it stays level where the other one follows the slope. Do not leave out intact
   things in the folders of buildings such as silos, masts, machines, open frames and stores in the open. They are
   `special`.

### What a way in is

A way in is a place where a person walks from outside into the building.

- A door to outside, at each height that a person can get to. A door has a leaf of at least 1.4 m height and 0.5 m
  width.
- An opening without a door: a gap or a hole of at least 0.8 m width, free from 0.4 m to 1.2 m over its floor, with a
  roof over it and 1 m or more of floor behind it. The finder looks for openings on floors from -0.4 m to 1.6 m over
  the zero. Add a higher opening only when a person can walk to it: by a stair of the model, or by another model that
  the game puts beside it, such as separate stairs or a deck. In the second case, name that model in the comment of the
  entry. A ladder alone does not make one. Keep the higher openings of entries whose comment gives such a reason.
- A window is no way in: its lower edge is more than 0.4 m over the floor.
- A roof on posts has an opening on each open side.
- A door between two rooms is no way in.

### Category, style and storeys

Keep the computed value unless it is clearly wrong. The rules take the category from the words of the path, and the
size for houses.

| Category | Use |
|---|---|
| `house`, `row_house`, `apartment` | a home: for a family, made to stand wall to wall, a block of flats |
| `shop`, `office`, `hotel` | a shop, pub or market stand; offices and town halls; a hotel |
| `church`, `chapel`, `school`, `hospital` | as the name says. A doctor's house is a `hospital` |
| `fire_station`, `police`, `station` | a fire station, a police station, a railway station |
| `barn`, `stable`, `greenhouse` | farm buildings |
| `workshop`, `warehouse`, `industrial`, `garage`, `shed`, `hut` | work and storage buildings, small ones |
| `special` | all others, also military buildings, dams and parts of a plant |

A closed shed of corrugated iron in a slum is a `shed`. A patchwork hut of a slum stays `special`.

The style says where the building looks at home: `city`, `village`, `rural` (farms and open country) or `any`. The
rules read it from words such as `city`, `village` or `farm` in the path. A program with loot data can use other
information, so change the style only when the pictures show that it is wrong.

A storey is a floor that a person can stand on, as the name of a house counts: `house_1w...` has 1 storey also with a
room under the roof, and `houseblock_3f...` has 4. A church, a chapel, a barn, a shed, a garage, a hut, a stable, a
greenhouse, a workshop, a warehouse or an industrial building has 1 by the rules: it is one high room.

## 5. Measure an entrance

Each way in is one line of `entrances`. The list replaces all computed ways in. So give all of them, also the ones
that the computation found correctly. `show` prints the computed lines. Copy the right ones.

| Key | Value |
|---|---|
| `at` | `[x, z]` in metres. For a door, the middle of the leaf. For an opening, the middle of the gap, on the outer side of the wall |
| `dir` | `[x, z]`, the direction out of the building, with the length 1. `[1, 0]` is to the right on the plan |
| `width` | in metres. For a door, the width of the leaf, or of both leaves of a double door. For an opening, the free gap between its jambs |
| `sill` | the height of the floor at the way in over the zero, in metres. For a door, the lower edge of its leaf |
| `stairs` | `true` when a person climbs steps, a stair or a ramp of the model to get to the way in. Default `false` |
| `kind` | `"door"` when a door leaf closes it, else `"opening"` |

- Read `sill` in a side picture, or in a memory point. For a model without a floor of its own, the ground is the floor:
  `sill = 0.0`. Steps that go below the zero do not change the sill.
- A sill below 0.3 m is one step from the ground, so `stairs` stays `false`. A ladder is not a stair.
- For a wall at an angle of 45 degrees, `dir` is `[0.707, 0.707]` (or with other signs). `entrances = []` means that
  there is no way in.

### Example: `barn_metal_big`

1. Run `building-corrections --size 1200 show 'dz\structures\industrial\farms\barn_metal_big.p3d'`.
2. `show` prints `entrances = []` as the computed value: the finder sees no way in.
3. `left.png` and `right.png` show a gate with a ramp on each long side of the barn. `angled.png` shows one of them.
   `front.png` shows a short side, with the two ramps from the side.
4. On the plan, the long walls are at x = 11 and x = -11. Each gate goes from z = 0 to z = -5.4. `left.png` shows the
   same.
5. The middle of a gate is z = -2.7 (the entry has -2.65). The width is 5.4 m. The ramp ends at the zero, so the sill
   is 0.
6. The arrow of the right gate points to +x, and that of the left gate to -x.

The entry is (`accept` adds `made_for`):

```toml
# A gate over a ramp on each long side.
[model.'dz\structures\industrial\farms\barn_metal_big.p3d']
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

- Each entry needs a comment that says the reason. Entries of the same reason stand together under one comment.
- Put a new table below the last table of the comment that gives its reason. For a new reason, write a new comment and
  put both above the line `[reviewed]` at the end of the file. Do not put a table below a comment that does not say its
  reason.
- A new entry has no `made_for`. Do not write one: `accept` adds it.
- A model that gets a new entry can have a line in `[reviewed]`. Delete that line, because the file cannot have both.
- To leave a model out, write `exclude = true`.
- Do not correct a value that is right.
- The stable and the experimental branch can have other versions of a model, and one entry is for both. After you
  change `entrances` or `storeys`, check the other branch with `show --experimental`, or remove its version from
  `made_for`.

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
- It replaces the version of the same branch and keeps the version of the other branch. When that one is of another
  version of the model and the entry has `entrances` or `storeys`, `accept` prints a `note:` line. Then check that
  branch, or remove its version (step 7).
- When an experimental build becomes the stable one, run `accept` on the stable branch first and with
  `--experimental` after it. Else the version of the stable branch is lost, and `status` lists the model as `outdated`.
- It takes the build from the Steam install. With `--dayz`, the folder must be an install of Steam.

For more than 30 models, share them between agents. Give each agent a list of models and its own picture folder
(`show <model> <folder>`). The agents look at the models and report the entries and the accepted models. Only one
agent writes the data file and runs `accept`.

## 9. Verify and commit

1. Run `building-corrections status`. The lists `outdated`, `without_effect`, `unreadable` and `other_branch_only`
   must be empty. A `missing` model that you keep for one release can stay. `not_reviewed` can have the models that
   step 3 lets you leave. `status` says `0 to do` and exits with 0 only when all six lists are empty.
2. Run `building-corrections show` again for each model with a changed entry, and look at `plan.png`.
   For a view of all changed models, run `cargo run --release --bin dayzmake -- model sheet <folder> <model>...`
   and read their pages. An installed dayzmake has the old data.
3. Run `make test`.
4. Commit with the subject `fix(core): corrections for DayZ build <n>`. In the body, give the numbers of the changed,
   added, removed and accepted entries, and the lengths of the lists that are left.
