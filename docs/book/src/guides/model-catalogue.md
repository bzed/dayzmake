# A catalogue of models

A catalogue is a set of web pages with the floor plan, the pictures, the sizes and the doors of many models. Use it
to choose buildings for a map. [`model sheet`](../reference/model.md#dayzmake-model-sheet) writes the catalogue
into a folder.

## Make the catalogue

1. Run `dayzmake model sheet catalogue`. It makes the catalogue of the buildings of the game.
2. Open `catalogue/index.html` in a browser. The pages work from disk.
3. Use *Find* to search for a part of a model path or of a class name.
4. Follow *All pictures and measurements* of a model for its six pictures and its tables.

The first run draws six pictures of each model. For the buildings, it needs some minutes and about 0.3 GB of disk
space, and the same again in the cache. Later runs use the stored pictures.
They draw a model again only when a file of its pictures changed.

To select other models, do one of these:

- Give names: `dayzmake model sheet houses Land_House_2W03 'houses\\house_1w'`. A name is a class name, a model
  path or a regular expression on the model path. The catalogue has exactly these models.
- Give `--all` for all models of the game. It needs about 2 GB of disk space, and the same again in the cache.
- Give `-m <mods>` to read mods too.

## Update the catalogue

Run the same command with `-f` after an update of the game or of a mod:

```text
dayzmake model sheet -f catalogue
```

The command replaces and removes only the files of the earlier catalogue, and only when they are unchanged. It
leaves your other files in the folder. If you changed files of the catalogue, the command stops and names them.
Move these files, then run the command again.

If a run stops before its end, the folder has `sheet.partial` and no `sheet.json`. Run the command again with `-f`.
If the command still refuses the folder, for example after a loss of power, move the files that it names. Or give a
new folder.

## Publish the catalogue

The folder has all files of the site, and all links are relative. Upload the folder to a web server, at any path.
The upload copies the whole folder, also the files that are not of the catalogue. Use a folder for the catalogue only,
and move other files out of it before the upload.
Do not upload `sheet.partial`: it shows that the catalogue is not complete.

The pictures show models of Bohemia Interactive and of mod authors. Publish them only when you have the right to
show them. dayzmake does not decide this for you.

The pages name no path and no user of your computer. They name the build of the game and the names of the mods.
