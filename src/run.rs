use std::io::{Cursor, Error, Read, Write, stdin};
use std::path::{Path, PathBuf};

use crate::api;
use crate::api::query::Query;
use crate::api::steam::Branch;
use crate::cli_io::{AtomicTarget, Input, Output, StdoutState, open_input};
use crate::cli_warnings::{PrintError, PrintWarnings};
use crate::commands::{
    binarize, config, extract, model, model_check, model_diff, model_edit, model_json, model_plan,
    model_serve, model_sheet, navmesh, p3d, paa, pbo, sign,
};
use dayzmake_core::error;
use dayzmake_core::error::ErrorExt;
use dayzmake_core::extract::ExtractOptions;
use dayzmake_core::p3d::model_magic;
use dayzmake_core::pbo::UnpackOptions;
use dayzmake_core::preprocess::IncludeFolders;
use dayzmake_core::sign::BISignVersion;
use dayzmake_core::warning::WarningSink;

use serde::Deserialize;

/// The docopt usage string: the CLI's `--help` text and command grammar.
pub const USAGE: &str = "
dayzmake

Usage:
    dayzmake rapify [-v] [-f] [-w <wname>]... [-i <includefolder>]... [<source> [<target>]]
    dayzmake preprocess [-v] [-f] [-w <wname>]... [-i <includefolder>]... [<source> [<target>]]
    dayzmake derapify [-v] [-f] [-d <indentation>] [<source> [<target>]]
    dayzmake binarize [-v] [-f] [-w <wname>]... <source> <target>
    dayzmake build [-v] [-f] [--proton-binarize] [--check-models] [-w <wname>]... [-i <includefolder>]... [-x <excludepattern>]... [-e <headerext>]... [-k <privatekey>] [-s <signature>] <sourcefolder> [<target>]
    dayzmake pack [-v] [-f] [-x <excludepattern>]... [-e <headerext>]... [-k <privatekey>] [-s <signature>] <sourcefolder> [<target>]
    dayzmake inspect [-v] [--json] [<source>]
    dayzmake unpack [-v] [-f] [--use-prefix] [-x <excludepattern>]... [--only <pattern>]... <source> <targetfolder>
    dayzmake extract [-v] [-f] [--derapify] [--only <pattern>]... [-x <excludepattern>]... <source> <targetfolder>
    dayzmake cat [-v] [-f] <source> <filename> [<target>]
    dayzmake keygen [-v] [-f] <keyname>
    dayzmake sign [-v] [-f] [--v2] <privatekey> <pbo> [<signature>]
    dayzmake paa2img [-v] [-f] <source> <target>
    dayzmake img2paa [-v] [-f] [-c] [-t <paatype>] <source> <target>
    dayzmake verify [-v] <publickey> <pbo> [<signature>]
    dayzmake api class [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--inherited] [--mods-only] [--json] <name>
    dayzmake api find [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--class <class>] [--json] <regex>
    dayzmake api sub [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--all] [--json] <name>
    dayzmake api enum [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--json] <name>
    dayzmake api chain [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--json] <name>
    dayzmake api src [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--cat] [--context <n>] [--lines <a-b>] [--json] <name>
    dayzmake api grep [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--max <n>] [--ignore-case] [--json] <regex>
    dayzmake api defines [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--json] [<regex>]
    dayzmake api config [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--json] <path>
    dayzmake api update [-v] [--experimental] [--dayz <dir>] [-m <mods>]
    dayzmake api mods [-v] [--experimental] [--dayz <dir>] [--json]
    dayzmake model check [-v] [--json] [--require-lod <lod>]... [--profile <profile>] [--config <file>] <model>...
    dayzmake model diff [-v] [--json] [--tolerance <m>] <a> <b>
    dayzmake model edit [-v] [-f] [--from-blender] [--remove-proxy <name>]... [--scale <factor>] [--rotate <axis=degrees>]... [--move <x,y,z>] [--only-lod <lod>]... [--only-selection <name>] [--weighted] [--double-sided] [--triangulate] [--remove-property <name>]... [--property <name=value>]... [--property-lod <lod>] [--add-box <lod=x,y,z;x,y,z>]... [--box-material <path>] [--copy-lod <source=target>]... [--material <path>] [--mass <kg>] [--memory-point <name=x,y,z[;x,y,z]>]... [--move-proxy <name=x,y,z>]... [--turn-proxy <name=fx,fy,fz;ux,uy,uz>]... [--add-proxy <model=x,y,z>]... <source> <target>
    dayzmake model export [-v] [-f] [--lod <lod>]... [--no-proxies] <source> [<target>]
    dayzmake model import [-v] [-f] <source> <target>
    dayzmake model info [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--at <x,y,z>] [--yaw <degrees>] [--only <pattern>]... [--json] <name>
    dayzmake model render [-v] [-f] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--view <view>] [--turn <degrees>] [--background <colour>] [--size <px>] <name> <target>
    dayzmake model plan [-v] [-f] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--cut <m|all>] [--size <px>] [--background <colour>] <name> <target>
    dayzmake model sheet [-v] [-f] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--all] [--threads <n>] <folder> [<name>]...
    dayzmake model serve [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--all] [--threads <n>] [--listen <address>] [--interval <s>] [<name>]...
    dayzmake model find [-v] [--experimental] [--dayz <dir>] [-m <mods>] [--refresh] [--max <n>] [--json] [--all] [--regex <regex>] [--min-size <WxHxL>] [--max-size <WxHxL>] [--source <name>] [<word>]...
    dayzmake navmesh probe [-v] [--json] [--server <host>] [--tile <x,z>]
    dayzmake navmesh generate [-v] [-f] [--server <host>]... [--capture <dzgeo>] [--record <dzgeo>] [--range <x0,z0,x1,z1>] [--base <nm>] [--skip-existing] [--checkpoint <n>] [--threads <n>] [--connections <n>] [--sea-level <m>] [--doors <state>] [--no-links] [--no-island-filter] [--seed <x,y,z>] <target>
    dayzmake navmesh info [-v] [--json] [--tiles] <source>
    dayzmake mcp [-v]
    dayzmake (-h | --help)
    dayzmake --version

Commands:
    rapify      Preprocess and rapify a config file.
    preprocess  Preprocess a file.
    derapify    Derapify a config.
    binarize    Binarize a file using BI's binarize.exe (Windows; on Linux through Proton).
                The model's folder is the addon and its name the prefix; use build
                for models whose textures are referenced by a longer prefix.
    build       Build a PBO from a folder.
    pack        Pack a folder into a PBO without any binarization or rapification.
    inspect     Inspect a PBO and list contained files, or a model (MLOD/ODOL v53-v56) and
                show its format, version, LODs, textures, materials, selections, mass,
                proxies and (MLOD only) memory points.
    unpack      Unpack a PBO into a folder.
    extract     Unpack every PBO of a DayZ install (with its maps), a mod folder or a single PBO into one tree by prefix,
                optionally derapified, with a prefix -> PBO map (pbo-map.tsv).
    cat         Read the named file from the target PBO to stdout.
    keygen      Generate a keypair with the specified path (extensions are added).
    sign        Sign a PBO with the given private key.
    verify      Verify a PBO's signature with the given public key.
    paa2img     Convert a PAA file to a standard image format (e.g. PNG).
    img2paa     Convert a standard image file to PAA.
    api         Query the DayZ script API from the installed scripts.pbo (vanilla) and,
                with -m, from mods: class, find, sub, enum, chain, src, grep, defines, update;
                config looks up a config class (inheritance chain, resolved properties);
                mods lists the installed mods.
    model       The size, the ground, the placement height, the pictures and the floor plans of
                models: info, render and plan for one class, model path or .p3d file, find to
                search all models of the game and of the mods. sheet writes a catalogue of
                models as web pages into a folder. serve keeps that catalogue current and serves it
                over HTTP, read-only. check finds the faults of MLOD
                models (files or folders) and diff lists what is different between two of them.
                edit changes one of them: its proxies, faces, mass and memory points. export
                writes one as JSON, or one LOD of it as a GLB file, and import makes a model from
                JSON. check, diff, edit, export and import need no DayZ install.
    navmesh     Generate DayZ navigation meshes (.nm) from a running DayZDiag navmesh data server
                or from a capture: probe shows the server's world parameters, generate builds the
                mesh, info summarises a .nm file.
    mcp         Run an MCP server on stdin/stdout (tools for the API index, the file commands and navmeshes).

Options:
    -v --verbose                Enable verbose output.
    -f --force                  Overwrite the target file/folder if it already exists.
    -w --warning <wname>        Warning to disable
    -i --include <includefolder>    Folder to search for includes; the CWD is only checked directly.
    -x --exclude <excludepattern>   Glob pattern to exclude from PBO.
                                      For unpack and extract: pattern of entries to leave out (matched against the
                                      entry path).
    -d --indent <indentation>   String to use for indentation. 4 spaces by default.
    -e --headerext <headerext>  Extension to add to PBO header as \"key=value\".
    -k --key <privatekey>       Sign the PBO with the given private key.
    -c --compress               LZO-compress DXT mipmaps wider than 128 px (always done; kept for compatibility).
    -t --type <paatype>         PAA compression type (e.g. dxt1, dxt5). [default: dxt5]
    -s --signature <signature>  Signature path to use when signing the PBO.
    --v2                     Generate an older v2 signature.
    --use-prefix                unpack: extract into <targetfolder>/<prefix>/.
    --only <pattern>            unpack, extract: write only the entries that match a pattern (-x wins).
                                model info: show only these sections, separated by commas: memory-points,
                                animations, doors, proxies, slots, seats, proxy-placements, ground,
                                placement, parts, roadway-heights, classes or properties. Repeat it to add
                                sections.
    --derapify                  extract: write every rapified .bin as a .cpp of the same name.
    --proton-binarize           Linux: binarize .p3d/.rtm with DayZ Tools' binarize.exe under Proton.
    --tolerance <m>             model diff: the largest difference of points, normals, UVs, masses and
                                animation points that are equal; 0 compares exactly; 0.00001 without it.
    --from-blender              model edit: convert the axes of Blender to the axes of DayZ. The edits run
                                in the order of the usage line.
    --remove-proxy <name>       model edit: remove the proxy with this selection name from all LODs.
    --scale <factor>            model edit: scale the model around its zero; the factor is above 0.
    --rotate <axis=degrees>     model edit: turn the model around its zero; the axis is x, y or z, and
                                the degrees are finite: y=90 takes +z to +x, x=90 takes +y to +z and
                                z=90 takes +x to +y.
    --move <x,y,z>              model edit: move the model in metres, after the scale and the turns.
    --only-lod <lod>            model edit: the LODs of the movement, by index, name or kind; all LODs
                                without it.
    --only-selection <name>     model edit: only the points of this selection move.
    --weighted                  model edit: a point of the selection goes the share of its weight of
                                the way.
    --double-sided              model edit: give each face of the visual LODs a twin.
    --triangulate               model edit: split the quads of all LODs into triangles.
    --remove-property <name>    model edit: remove this property from the LODs of --property-lod,
                                or else from the Geometry LOD.
    --property <name=value>     model edit: set the property in the LODs of --property-lod, or else in
                                the Geometry LOD.
    --property-lod <lod>        model edit: the LODs of --property and --remove-property, by index, name
                                or kind; the Geometry LOD without it.
    --add-box <lod=x,y,z;x,y,z>  model edit: add a box as a component to the first LOD of this kind,
                                or to a new one at the end; <lod> is geometry, view-geometry or
                                fire-geometry, and the corners are x,y,z;x,y,z or visual for the box
                                of the first visual LOD.
    --box-material <path>       model edit: the material of the faces of the new boxes.
    --copy-lod <source=target>  model edit: copy the first LOD of this kind to a LOD of another kind;
                                <source> and <target> are geometry, view-geometry or fire-geometry,
                                and they differ. The copy has the points, faces, normals and tags of
                                the source, without its mass and its \"class\" property. A target LOD
                                that has faces is an error. It runs after --add-box.
    --material <path>           model edit: the material of the faces of the copied LODs that have
                                none. It never goes on a proxy triangle.
    --mass <kg>                 model edit: the mass of the Geometry LOD; removes the masses of the
                                others.
    --memory-point <name=x,y,z[;x,y,z]>
                                model edit: set the points of a selection, one position x,y,z for each
                                point, separated by \";\"; makes the Memory LOD if necessary.
    --move-proxy <name=x,y,z>   model edit: move the proxy with this selection name to this position in
                                each LOD that has it. Its axes and its size stay.
    --turn-proxy <name=fx,fy,fz;ux,uy,uz>
                                model edit: turn the proxy with this selection name in each LOD that has
                                it. Its z axis points along fx,fy,fz and its y axis is as near to
                                ux,uy,uz as possible. Its position and its size stay.
    --add-proxy <model=x,y,z>   model edit: add a proxy of a model to all visual LODs, with the axes of
                                the model or with two directions after the position:
                                model=x,y,z;fx,fy,fz;ux,uy,uz.
    --lod <lod>                 model export: the LODs to write, by index, name or kind; all LODs
                                without it, or the first visual LOD of a GLB file. A value that
                                names no LOD is an error. A GLB file has one LOD, so more than one
                                LOD is an error too.
    --no-proxies                model export: leave out the proxies. A JSON export is then partial,
                                and `model import` refuses it.
    --check-models              build: warn about the faults of the MLOD models, as `model check` finds them.
    --require-lod <lod>         model check: a LOD that each model must have; a missing one is an error:
                                visual, view-gunner, view-pilot, view-cargo, shadow-volume, geometry,
                                memory, land-contact, roadway, paths, hit-points, view-geometry or
                                fire-geometry.
    --profile <profile>         model check: also use the rules for a kind of model: vehicle.
    --config <file>             model check: the config.cpp of the vehicle, for the slots of its
                                wheels. Needs --profile vehicle.
    --experimental              api, model: use the experimental branch instead of stable.
    --dayz <dir>                api, model: DayZ client/server directory (uses <dir>/dta/scripts.pbo).
    -m --mod <mods>             api, model: also query mods, comma separated: cf, cot, dabs, expansion, aliases
                                (those four, if installed), all (every installed mod with scripts; the
                                first run can take a while: each mod is indexed once, then cached), a
                                workshop id, a mod name or @dir name (see `api mods`) or a directory.
                                Without -m only vanilla is queried.
    --refresh                   api, model: rebuild the cached index. model render, sheet, serve: also draw
                                the pictures again.
    --max <n>                   api: print at most n lines (or JSON items). model: show at most n
                                      results, or n items of each list. [default: 120]
    --inherited                 api class: also show the base classes.
    --mods-only                 api class: show only what the mods declare.
    --class <class>             api find: search only the members of this class or enum.
    --all                       api sub: include indirect subclasses. model find: also list the classes
                                      that cannot be placed (scope 0 or missing). model sheet, serve: all models,
                                      not only the buildings.
    --regex <regex>             model find: a regular expression on the names, folders and descriptions.
    --min-size <WxHxL>          model find: the smallest width, height and length in metres; an empty
                                      part is no limit (x2x limits the height).
    --max-size <WxHxL>          model find: the largest width, height and length.
    --source <name>             model find: only vanilla or one mod.
    --at <x,y,z>                model info: the position of the object in the world, in metres. The answer
                                then also gives the world place of the memory points and the doors.
    --yaw <degrees>             model info: the turn of the object around the vertical axis, in degrees
                                clockwise seen from above. 0 without it; it needs --at.
    --view <view>               model render: one view (front, side, top or angled) in place of the
                                      sheet of all four.
    --turn <degrees>            model render: turn the camera around the vertical axis, clockwise seen
                                      from above. 180 shows the back. Only the angled view takes an
                                      angle that is not a multiple of 90.
    --cut <m|all>               model plan: the height over the zero of the model at which the walls
                                      are cut, -1000 to 1000 m, or all for one plan for each storey.
                                      Without it, 1.2 m over the lowest floor of the model. One plan
                                      for each storey writes <stem>-storey-<n>.<extension>.
    --background <colour>       model render, model plan (.png only): light or dark; light without it.
                                      model render: dark gives a black page with white labels, for an
                                      object with white parts.
    --size <px>                 model render, model plan (.png only): the width and height of the
                                      picture, 64 to 4096; 1024 without it.
    --ignore-case               api grep: match case-insensitively.
    --cat                       api src: print the full source files.
    --context <n>               api src: print n lines around each declaration, with line numbers.
    --lines <a-b>               api src: print lines a to b of each file, with line numbers.
    --json                      api, model, navmesh probe, navmesh info: print JSON instead of text.
    --server <host>             navmesh: data server, host or host:port (port 36533 by default, host 127.0.0.1).
                                A refused or reset connection is retried five times, 1, 2, 3 and 4 s apart.
                                generate: repeatable; each server gets its own connection.
    --tile <x,z>                navmesh probe: also fetch tile x,z and summarise it.
    --capture <dzgeo>           navmesh generate: read the tiles from a capture file instead of a server.
    --record <dzgeo>            navmesh generate: write the fetched tiles to a capture file.
    --range <x0,z0,x1,z1>       navmesh generate: tile range to build (inclusive, clamped to the world).
    --base <nm>                 navmesh generate: patch the new tiles into this existing mesh.
    --skip-existing             navmesh generate: leave out the tiles that --base already has.
    --checkpoint <n>            navmesh generate: save the target after every n finished tiles (0: off).
    --threads <n>               navmesh generate: builder threads, at most 256 (default: cores - 1, at least 1).
                                model sheet, serve: threads that read and draw (default: 4, or the number of
                                processors when that is smaller).
    --listen <address>          model serve: the IP address and port to listen on; 127.0.0.1:8765 without
                                it. Port 0 takes a free port.
    --interval <s>              model serve: seconds between two checks for changed files, at least 5; 60
                                without it.
    --connections <n>           navmesh generate: connections to the data servers, at most 256 (default: one per server).
    --sea-level <m>             navmesh generate: sea level in metres instead of the server's deep sea height.
    --doors <state>             navmesh generate: door state baked into the mesh: closed (default), open or enabled.
    --no-links                  navmesh generate: no jump, climb or ladder links.
    --no-island-filter          navmesh generate: do not flag polygons that the seed cannot reach.
    --seed <x,y,z>              navmesh generate: island filter seed instead of the world's seed position.
    --tiles                     navmesh info: one line per tile.
    -h --help                   Show usage information and exit.
       --version                Print the version number and exit.
";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Parsed command-line arguments (populated by docopt from [`USAGE`]).
#[derive(Debug, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "docopt requires one bool field per CLI flag"
)]
pub struct Args {
    /// Whether the `rapify` command was given.
    cmd_rapify: bool,
    cmd_preprocess: bool,
    cmd_derapify: bool,
    cmd_binarize: bool,
    cmd_build: bool,
    cmd_pack: bool,
    cmd_inspect: bool,
    cmd_unpack: bool,
    cmd_extract: bool,
    cmd_cat: bool,
    cmd_keygen: bool,
    cmd_sign: bool,
    cmd_paa2img: bool,
    cmd_img2paa: bool,
    cmd_verify: bool,
    cmd_api: bool,
    cmd_mcp: bool,
    cmd_navmesh: bool,
    cmd_model: bool,
    cmd_render: bool,
    cmd_plan: bool,
    cmd_sheet: bool,
    cmd_serve: bool,
    flag_listen: Option<String>,
    flag_interval: Option<String>,
    arg_folder: String,
    flag_cut: Option<String>,
    cmd_check: bool,
    flag_require_lod: Vec<String>,
    flag_profile: Option<String>,
    flag_config: Option<String>,
    cmd_diff: bool,
    cmd_edit: bool,
    cmd_export: bool,
    cmd_import: bool,
    flag_lod: Vec<String>,
    flag_no_proxies: bool,
    flag_from_blender: bool,
    flag_remove_proxy: Vec<String>,
    flag_scale: Option<String>,
    flag_rotate: Vec<String>,
    flag_move: Option<String>,
    flag_only_lod: Vec<String>,
    flag_only_selection: Option<String>,
    flag_weighted: bool,
    flag_double_sided: bool,
    flag_triangulate: bool,
    flag_property: Vec<String>,
    flag_remove_property: Vec<String>,
    flag_property_lod: Option<String>,
    flag_add_box: Vec<String>,
    flag_box_material: Option<String>,
    flag_copy_lod: Vec<String>,
    flag_material: Option<String>,
    flag_mass: Option<String>,
    flag_memory_point: Vec<String>,
    flag_move_proxy: Vec<String>,
    flag_turn_proxy: Vec<String>,
    flag_add_proxy: Vec<String>,
    cmd_probe: bool,
    cmd_generate: bool,
    cmd_info: bool,
    cmd_class: bool,
    cmd_find: bool,
    cmd_sub: bool,
    cmd_enum: bool,
    cmd_chain: bool,
    cmd_src: bool,
    cmd_grep: bool,
    cmd_defines: bool,
    cmd_config: bool,
    cmd_update: bool,
    cmd_mods: bool,
    flag_experimental: bool,
    flag_dayz: Option<String>,
    flag_mod: Option<String>,
    flag_refresh: bool,
    flag_max: String,
    flag_inherited: bool,
    flag_mods_only: bool,
    flag_class: Option<String>,
    flag_all: bool,
    flag_regex: Option<String>,
    flag_min_size: Option<String>,
    flag_max_size: Option<String>,
    flag_view: Option<String>,
    flag_turn: Option<String>,
    flag_background: Option<String>,
    flag_size: Option<String>,
    flag_at: Option<String>,
    flag_yaw: Option<String>,
    flag_source: Option<String>,
    arg_word: Vec<String>,
    arg_model: Vec<String>,
    arg_a: String,
    arg_b: String,
    flag_tolerance: Option<String>,
    flag_cat: bool,
    flag_ignore_case: bool,
    flag_context: Option<String>,
    flag_lines: Option<String>,
    flag_json: bool,
    flag_server: Vec<String>,
    flag_tile: Option<String>,
    flag_tiles: bool,
    flag_capture: Option<String>,
    flag_record: Option<String>,
    flag_range: Option<String>,
    flag_base: Option<String>,
    flag_skip_existing: bool,
    flag_checkpoint: Option<String>,
    flag_threads: Option<String>,
    flag_connections: Option<String>,
    flag_sea_level: Option<String>,
    flag_doors: Option<String>,
    flag_no_links: bool,
    flag_no_island_filter: bool,
    flag_seed: Option<String>,
    /// A list, because `model sheet` takes several; the other commands take [`Args::name`].
    arg_name: Vec<String>,
    arg_path: String,
    arg_regex: Option<String>,
    flag_verbose: bool,
    flag_force: bool,
    flag_use_prefix: bool,
    flag_derapify: bool,
    flag_only: Vec<String>,
    flag_warning: Vec<String>,
    flag_include: Vec<String>,
    flag_exclude: Vec<String>,
    flag_headerext: Vec<String>,
    flag_key: Option<String>,
    flag_signature: Option<String>,
    flag_indent: Option<String>,
    flag_v2: bool,
    flag_proton_binarize: bool,
    flag_check_models: bool,
    flag_compress: bool,
    flag_type: String,
    flag_version: bool,
    arg_source: Option<String>,
    arg_target: Option<String>,
    arg_filename: String,
    arg_sourcefolder: String,
    arg_targetfolder: String,
    arg_keyname: String,
    arg_privatekey: String,
    arg_publickey: String,
    arg_signature: Option<String>,
    arg_pbo: String,
}

impl Args {
    /// The `<name>` of a command that takes one.
    fn name(&self) -> &str {
        self.arg_name.first().map_or("", String::as_str)
    }
}

fn get_input(args: &Args) -> Result<Input, Error> {
    if let Some(ref source) = args.arg_source {
        Ok(Input::File(open_input(Path::new(source), "input file")?))
    } else {
        let mut buffer: Vec<u8> = Vec::new();
        stdin()
            .read_to_end(&mut buffer)
            .prepend_error("Failed to read from stdin:")?;
        Ok(Input::Cursor(Cursor::new(buffer.into_boxed_slice())))
    }
}

fn get_output(args: &Args, stdout: &StdoutState) -> Result<Output, Error> {
    if let Some(ref target) = args.arg_target {
        Ok(Output::File(AtomicTarget::create(
            Path::new(target),
            args.flag_force,
        )?))
    } else {
        Ok(Output::Standard(stdout.writer()))
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one branch per CLI command keeps the dispatch readable"
)]
fn run_command(
    args: &Args,
    stdout: &StdoutState,
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    // the working directory is only checked directly: it can be a whole disk (#66)
    let includefolders = IncludeFolders::new(args.flag_include.iter().map(PathBuf::from).collect())
        .with_direct(vec![PathBuf::from(".")]);

    if args.cmd_mcp {
        crate::mcp::serve(std::io::stdin().lock(), stdout.writer(), args.flag_verbose)
    } else if args.cmd_api {
        run_api(args, &mut stdout.writer(), warnings)
    } else if args.cmd_model {
        run_model(args, &mut stdout.writer(), warnings)
    } else if args.cmd_navmesh {
        run_navmesh(args, &mut stdout.writer(), warnings)
    } else if args.cmd_binarize {
        let source = required_source(args)?;
        let target = required_target(args)?;
        binarize::cmd_binarize(source, &target, args.flag_force, warnings)
    } else if args.cmd_rapify {
        let mut output = get_output(args, stdout)?;
        config::cmd_rapify(
            &mut get_input(args)?,
            &mut output,
            args.arg_source.as_ref().map(PathBuf::from),
            &includefolders,
            warnings,
        )?;
        output.commit()
    } else if args.cmd_derapify {
        let mut output = get_output(args, stdout)?;
        config::cmd_derapify(
            &mut get_input(args)?,
            &mut output,
            args.flag_indent.as_deref(),
        )?;
        output.commit()
    } else if args.cmd_preprocess {
        let mut output = get_output(args, stdout)?;
        config::cmd_preprocess(
            &mut get_input(args)?,
            &mut output,
            args.arg_source.as_ref().map(PathBuf::from),
            &includefolders,
            warnings,
        )?;
        output.commit()
    } else if args.cmd_build || args.cmd_pack {
        let flag_privatekey = args.flag_key.as_ref().map(PathBuf::from);
        let flag_signature = args.flag_signature.as_ref().map(PathBuf::from);

        if flag_privatekey.is_some() && args.arg_target.is_none() {
            return Err(error!("Cannot sign a pbo that is piped to stdout."));
        }

        if args.cmd_build {
            // `close()` below removes the Proton sandbox on success and failure alike, before any exit
            // the target first: no sandbox is set up for a target that is rejected
            let mut output = get_output(args, stdout)?;
            let mut binarizer = platform_binarizer(args.flag_proton_binarize)?;
            let own = output.own_paths();
            let to_stdout = output.is_stdout();
            let built = pbo::cmd_build(
                Path::new(&args.arg_sourcefolder),
                &mut output,
                &args.flag_headerext,
                &args.flag_exclude,
                &includefolders,
                &own,
                to_stdout,
                args.flag_check_models,
                binarizer.as_mut(),
                warnings,
            );
            // the build error wins over a cleanup error
            let closed = binarizer.map_or(Ok(()), |b| b.close(warnings));
            built?;
            closed?;
            output.commit()?;
        } else {
            let mut output = get_output(args, stdout)?;
            let own = output.own_paths();
            let to_stdout = output.is_stdout();
            pbo::cmd_pack(
                Path::new(&args.arg_sourcefolder),
                &mut output,
                &args.flag_headerext,
                &args.flag_exclude,
                &own,
                to_stdout,
                warnings,
            )?;
            output.commit()?;
        }

        if let Some(pkey) = flag_privatekey {
            let target = required_target(args)?;
            sign::cmd_sign(
                pkey,
                target,
                flag_signature,
                BISignVersion::V3,
                args.flag_force,
            )?;
        }

        Ok(())
    } else if args.cmd_inspect {
        let mut input = get_input(args)?;
        if model_magic(&mut input)?.is_some() {
            if args.flag_json {
                return Err(error!("--json is only supported for PBOs."));
            }
            p3d::cmd_inspect(&mut input, &mut stdout.writer())
        } else if args.flag_json {
            pbo::cmd_inspect_json(&mut input, &mut stdout.writer())
        } else {
            pbo::cmd_inspect(&mut input, &mut stdout.writer())
        }
    } else if args.cmd_cat {
        let mut output = get_output(args, stdout)?;
        pbo::cmd_cat(&mut get_input(args)?, &mut output, &args.arg_filename)?;
        output.commit()
    } else if args.cmd_unpack {
        let mut options = UnpackOptions::default();
        options.force = args.flag_force;
        options.use_prefix = args.flag_use_prefix;
        options.exclude.clone_from(&args.flag_exclude);
        options.only.clone_from(&args.flag_only);
        pbo::cmd_unpack(
            &mut get_input(args)?,
            &PathBuf::from(&args.arg_targetfolder),
            &options,
            warnings,
        )
    } else if args.cmd_extract {
        let mut options = ExtractOptions::default();
        options.force = args.flag_force;
        options.derapify = args.flag_derapify;
        options.exclude.clone_from(&args.flag_exclude);
        options.only.clone_from(&args.flag_only);
        let target = PathBuf::from(&args.arg_targetfolder);
        let summary = extract::cmd_extract(&required_source(args)?, &target, &options, warnings)?;
        if args.flag_verbose {
            writeln!(
                stdout.writer(),
                "extracted {} files from {} PBOs to {}",
                summary.files(),
                summary.pbos(),
                target.display()
            )?;
        }
        Ok(())
    } else if args.cmd_keygen {
        sign::cmd_keygen(PathBuf::from(&args.arg_keyname), args.flag_force)
    } else if args.cmd_sign {
        let version = if args.flag_v2 {
            BISignVersion::V2
        } else {
            BISignVersion::V3
        };
        sign::cmd_sign(
            PathBuf::from(&args.arg_privatekey),
            PathBuf::from(&args.arg_pbo),
            args.arg_signature.as_ref().map(PathBuf::from),
            version,
            args.flag_force,
        )
    } else if args.cmd_paa2img {
        paa::cmd_paa2img(
            &required_source(args)?,
            &required_target(args)?,
            args.flag_force,
        )
    } else if args.cmd_img2paa {
        paa::cmd_img2paa(
            &required_source(args)?,
            &required_target(args)?,
            &args.flag_type,
            args.flag_compress,
            args.flag_force,
        )
    } else if args.cmd_verify {
        sign::cmd_verify(
            PathBuf::from(&args.arg_publickey),
            PathBuf::from(&args.arg_pbo),
            args.arg_signature.as_ref().map(PathBuf::from),
        )
    } else {
        Err(error!("no command given"))
    }
}

/// `dayzmake api grep`: one line per hit, or the JSON array.
fn run_grep(
    args: &Args,
    ctx: &api::ApiContext,
    max: usize,
    out: &mut dyn Write,
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    for line in api::grep_lines(
        ctx,
        args.arg_regex.as_deref().unwrap_or_default(),
        args.flag_ignore_case,
        max,
        args.flag_json,
        warnings,
    )? {
        writeln!(out, "{line}")?;
    }
    Ok(())
}

/// What the `api` options select.
fn api_context(args: &Args) -> api::ApiContext {
    api::ApiContext {
        branch: if args.flag_experimental {
            Branch::Experimental
        } else {
            Branch::Stable
        },
        dayz: args.flag_dayz.as_ref().map(PathBuf::from),
        mods: args.flag_mod.clone().unwrap_or_default(),
        refresh: args.flag_refresh || args.cmd_update,
    }
}

/// `dayzmake api config`: the class, its chain and resolved properties, or the JSON object.
fn run_config(
    args: &Args,
    ctx: &api::ApiContext,
    max: usize,
    out: &mut dyn Write,
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    for line in api::config_answer(
        ctx,
        &args.arg_path,
        max,
        args.flag_json,
        args.flag_verbose,
        warnings,
    )? {
        writeln!(out, "{line}")?;
    }
    Ok(())
}

/// `dayzmake api ...`: load the indexes (rebuilding stale caches), run the query and print the answer.
fn run_api(args: &Args, out: &mut dyn Write, warnings: &mut dyn WarningSink) -> Result<(), Error> {
    let ctx = api_context(args);
    {
        if args.cmd_mods {
            let text = api::mods_text(&ctx, args.flag_json, warnings)?;
            if !text.is_empty() {
                writeln!(out, "{text}")?;
            }
            return Ok(());
        }
        if args.cmd_update {
            for line in api::update_lines(&ctx, warnings)? {
                writeln!(out, "{line}")?;
            }
            return Ok(());
        }
        let max: usize = args
            .flag_max
            .parse()
            .map_err(|_| error!("--max must be a number, not \"{}\"", args.flag_max))?;
        if args.cmd_grep {
            return run_grep(args, &ctx, max, out, warnings);
        }
        if args.cmd_src
            && let Some(range) = api::SrcRange::parse(
                args.flag_cat,
                args.flag_context.as_deref(),
                args.flag_lines.as_deref(),
            )?
        {
            let text = api::src_range(&ctx, args.name(), range, args.flag_json, warnings)?;
            if args.flag_json {
                writeln!(out, "{text}")?;
            } else {
                write!(out, "{text}")?;
            }
            return Ok(());
        }
        if args.cmd_src && args.flag_cat {
            let text = api::src_cat(&ctx, args.name(), args.flag_json, warnings)?;
            if args.flag_json {
                writeln!(out, "{text}")?;
            } else {
                write!(out, "{text}")?;
            }
            return Ok(());
        }
        if args.cmd_config {
            return run_config(args, &ctx, max, out, warnings);
        }
        let name = args.name().to_string();
        let query = if args.cmd_class {
            Query::Class {
                name,
                inherited: args.flag_inherited,
                mods_only: args.flag_mods_only,
            }
        } else if args.cmd_find {
            Query::Find {
                regex: args.arg_regex.clone().unwrap_or_default(),
                class: args.flag_class.clone(),
            }
        } else if args.cmd_sub {
            Query::Sub {
                name,
                all: args.flag_all,
            }
        } else if args.cmd_enum {
            Query::Enum { name }
        } else if args.cmd_chain {
            Query::Chain { name }
        } else if args.cmd_src {
            Query::Src { name }
        } else if args.cmd_defines {
            Query::Defines {
                regex: args.arg_regex.clone(),
            }
        } else {
            return Err(error!("no api command given"));
        };
        for line in api::answer(
            &ctx,
            &query,
            max,
            args.flag_json,
            args.flag_verbose,
            warnings,
        )? {
            writeln!(out, "{line}")?;
        }
    }
    Ok(())
}

/// `dayzmake model check`: the report goes to the output, then the reason of status 1 is the error.
fn run_check(
    args: &Args,
    out: &mut dyn Write,
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    let models: Vec<PathBuf> = args.arg_model.iter().map(PathBuf::from).collect();
    let options = model_check::CheckArgs {
        json: args.flag_json,
        notes: args.flag_verbose,
        require_lods: args.flag_require_lod.clone(),
        profile: args.flag_profile.clone(),
        config: args.flag_config.clone().map(PathBuf::from),
    };
    let report = model_check::cmd_check(&models, &options, warnings)?;
    writeln!(out, "{}", report.text)?;
    out.flush()?;
    report.failed.map_or(Ok(()), |why| Err(error!("{why}")))
}

/// `dayzmake model diff`: the differences are the output; the status is 1 when there are some.
fn run_diff(args: &Args, out: &mut dyn Write) -> Result<(), Error> {
    let tolerance = model_diff::parse_tolerance(args.flag_tolerance.as_deref(), "--tolerance")?;
    let report = model_diff::cmd_diff(
        Path::new(&args.arg_a),
        Path::new(&args.arg_b),
        tolerance,
        args.flag_json,
    )?;
    writeln!(out, "{}", report.text)?;
    out.flush()?;
    report.failed.map_or(Ok(()), |why| Err(error!("{why}")))
}

/// `dayzmake model edit`: one line for each edit.
fn run_edit(args: &Args, out: &mut dyn Write) -> Result<(), Error> {
    let edits = model_edit::Edits {
        from_blender: args.flag_from_blender,
        remove_proxies: args.flag_remove_proxy.clone(),
        scale: args.flag_scale.clone(),
        rotations: args.flag_rotate.clone(),
        moved: args.flag_move.clone(),
        only_lods: args.flag_only_lod.clone(),
        only_selection: args.flag_only_selection.clone(),
        weighted: args.flag_weighted,
        double_sided: args.flag_double_sided,
        triangulate: args.flag_triangulate,
        properties: args.flag_property.clone(),
        remove_properties: args.flag_remove_property.clone(),
        property_lod: args.flag_property_lod.clone(),
        add_boxes: args.flag_add_box.clone(),
        box_material: args.flag_box_material.clone(),
        copy_lods: args.flag_copy_lod.clone(),
        material: args.flag_material.clone(),
        mass: args.flag_mass.clone(),
        memory_points: args.flag_memory_point.clone(),
        move_proxies: args.flag_move_proxy.clone(),
        turn_proxies: args.flag_turn_proxy.clone(),
        add_proxies: args.flag_add_proxy.clone(),
    };
    let lines = model_edit::cmd_edit(
        &required_source(args)?,
        &required_target(args)?,
        args.flag_force,
        &edits,
    )?;
    for line in lines {
        writeln!(out, "{line}")?;
    }
    Ok(())
}

/// `dayzmake model export`: the JSON goes to the target, or to the output without one.
fn run_export(args: &Args, out: &mut dyn Write) -> Result<(), Error> {
    let target = args.arg_target.as_ref().map(PathBuf::from);
    let export = model_json::ExportArgs {
        lods: args.flag_lod.clone(),
        no_proxies: args.flag_no_proxies,
    };
    let text = model_json::cmd_export(
        &required_source(args)?,
        target.as_deref(),
        args.flag_force,
        &export,
    )?;
    if let Some(text) = text {
        out.write_all(text.as_bytes())?;
        out.flush()?;
    }
    Ok(())
}

/// `dayzmake model ...`.
fn run_model(
    args: &Args,
    out: &mut dyn Write,
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    // a check, a diff, an edit and the JSON need no DayZ install
    if args.cmd_check {
        return run_check(args, out, warnings);
    }
    if args.cmd_diff {
        return run_diff(args, out);
    }
    if args.cmd_edit {
        return run_edit(args, out);
    }
    if args.cmd_export {
        return run_export(args, out);
    }
    if args.cmd_import {
        let (source, target) = (required_source(args)?, required_target(args)?);
        return model_json::cmd_import(&source, &target, args.flag_force);
    }
    let ctx = api_context(args);
    if args.cmd_sheet {
        return run_sheet(args, &ctx, out, warnings);
    }
    if args.cmd_serve {
        return run_serve(args, ctx, out, warnings);
    }
    if args.cmd_render {
        return run_render(args, &ctx, out, warnings);
    }
    if args.cmd_plan {
        return run_plan(args, &ctx, out, warnings);
    }
    let output = model::Output {
        max: args
            .flag_max
            .parse()
            .map_err(|_| error!("--max must be a number, not \"{}\"", args.flag_max))?,
        json: args.flag_json,
        verbose: args.flag_verbose,
        mcp: false,
    };
    let lines = if args.cmd_info {
        // `--only` can be given more than once: the sections add up
        let only = (!args.flag_only.is_empty()).then(|| args.flag_only.join(","));
        model::info(
            &ctx,
            args.name(),
            &info_args(args, only.as_deref()),
            output,
            warnings,
        )?
    } else {
        let query = model::FindArgs {
            words: args.arg_word.clone(),
            regex: args.flag_regex.clone(),
            min_size: args.flag_min_size.clone(),
            max_size: args.flag_max_size.clone(),
            source: args.flag_source.clone(),
            all: args.flag_all,
        };
        model::search(&ctx, &query, output, warnings)?
    };
    for line in lines {
        writeln!(out, "{line}")?;
    }
    Ok(())
}

/// The value of `--at`, `--yaw` and `--only` for `model info`; `only` is the list of the sections, which
/// [`Args::flag_only`] holds one value of each.
fn info_args<'a>(args: &'a Args, only: Option<&'a str>) -> model::InfoArgs<'a> {
    model::InfoArgs {
        at: args.flag_at.as_deref(),
        yaw: args.flag_yaw.as_deref(),
        only,
    }
}

/// `dayzmake model plan`: the plan goes to the target, or one plan for each storey next to it; with `-v` the
/// sources are printed.
fn run_plan(
    args: &Args,
    ctx: &api::ApiContext,
    out: &mut dyn Write,
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    let path = required_target(args)?;
    let request = model_plan::Request::new(
        Some(&path),
        model_plan::PlanArgs {
            cut: args.flag_cut.as_deref(),
            size: args.flag_size.as_deref(),
            background: args.flag_background.as_deref(),
        },
    )?;
    let drawn = model_plan::plan(ctx, args.name(), &request, args.flag_verbose, warnings)?;
    let paths: Vec<PathBuf> = (0..drawn.storeys())
        .map(|at| drawn.path(&path, at))
        .collect();
    // the targets are checked before any of them is written, so that a failure leaves the old files whole
    let mut targets: Vec<AtomicTarget> = paths
        .iter()
        .map(|path| AtomicTarget::create(path, args.flag_force))
        .collect::<Result<_, _>>()?;
    for (at, target) in targets.iter_mut().enumerate() {
        target
            .write_all(&drawn.file(at)?)
            .prepend_error("Failed to write output:")?;
    }
    let targets = std::mem::take(&mut targets);
    for target in targets {
        target.commit()?;
    }
    let header = if args.flag_verbose {
        drawn.header.as_slice()
    } else {
        &[]
    };
    for line in header.iter().chain(&drawn.notes()) {
        writeln!(out, "{line}")?;
    }
    if paths.len() > 1 {
        for (at, path) in paths.iter().enumerate() {
            let number = at.saturating_add(1);
            let storey = match drawn.cut(at) {
                Some(cut) => format!("storey {number}, cut {cut:.2} m"),
                None => format!("storey {number}"),
            };
            writeln!(
                out,
                "Wrote:      {} ({storey})",
                dayzmake_core::error::printable(&path.display().to_string()),
            )?;
        }
    }
    Ok(())
}

/// `dayzmake model sheet`.
fn run_sheet(
    args: &Args,
    ctx: &api::ApiContext,
    out: &mut dyn Write,
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    let lines = model_sheet::cmd_sheet(
        ctx,
        Path::new(&args.arg_folder),
        model_sheet::SheetArgs {
            names: &args.arg_name,
            all: args.flag_all,
            threads: args.flag_threads.as_deref(),
            force: args.flag_force,
        },
        args.flag_verbose,
        warnings,
    )?;
    for line in lines {
        writeln!(out, "{line}")?;
    }
    Ok(())
}

/// `dayzmake model serve`: it ends only with the process.
fn run_serve(
    args: &Args,
    ctx: api::ApiContext,
    out: &mut dyn Write,
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    model_serve::cmd_serve(
        ctx,
        model_serve::ServeArgs {
            names: &args.arg_name,
            all: args.flag_all,
            threads: args.flag_threads.as_deref(),
            listen: args.flag_listen.as_deref(),
            interval: args.flag_interval.as_deref(),
            verbose: args.flag_verbose,
        },
        &mut |line| {
            // a reader of stdout that is gone does not stop the server
            let _ = writeln!(out, "{line}").and_then(|()| out.flush());
        },
        warnings,
    )
}

/// `dayzmake model render`: the picture goes to the target; with `-v` the sources and the cache file are
/// printed.
fn run_render(
    args: &Args,
    ctx: &api::ApiContext,
    out: &mut dyn Write,
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    // the target is checked first, and a failure leaves the old file whole
    let mut target = AtomicTarget::create(&required_target(args)?, args.flag_force)?;
    let picture = model::render(
        ctx,
        args.name(),
        model::PictureArgs {
            view: args.flag_view.as_deref(),
            turn: args.flag_turn.as_deref(),
            background: args.flag_background.as_deref(),
            size: args.flag_size.as_deref(),
        },
        args.flag_verbose,
        warnings,
    )?;
    target
        .write_all(&picture.png)
        .prepend_error("Failed to write output:")?;
    target.commit()?;
    if args.flag_verbose {
        for line in &picture.header {
            writeln!(out, "{line}")?;
        }
        if let Some(cached) = &picture.cached {
            writeln!(
                out,
                "# picture {}",
                dayzmake_core::error::printable(&cached.display().to_string())
            )?;
        }
    }
    for line in picture.notes() {
        writeln!(out, "{line}")?;
    }
    Ok(())
}

/// `dayzmake navmesh ...`.
fn run_navmesh(
    args: &Args,
    out: &mut dyn Write,
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    if args.cmd_probe {
        navmesh::cmd_navmesh_probe(
            args.flag_server.first().map(String::as_str),
            args.flag_tile.as_deref(),
            args.flag_json,
            out,
        )
    } else if args.cmd_generate {
        let generate = navmesh::GenerateArgs {
            force: args.flag_force,
            servers: args.flag_server.clone(),
            capture: args.flag_capture.clone(),
            record: args.flag_record.clone(),
            range: args.flag_range.clone(),
            base: args.flag_base.clone(),
            skip_existing: args.flag_skip_existing,
            checkpoint: args.flag_checkpoint.clone(),
            threads: args.flag_threads.clone(),
            connections: args.flag_connections.clone(),
            sea_level: args.flag_sea_level.clone(),
            doors: args.flag_doors.clone(),
            no_links: args.flag_no_links,
            no_island_filter: args.flag_no_island_filter,
            seed: args.flag_seed.clone(),
        };
        navmesh::cmd_navmesh_generate(&generate, &required_target(args)?, out, warnings)
    } else if args.cmd_info {
        navmesh::cmd_navmesh_info(
            &required_source(args)?,
            args.flag_tiles,
            args.flag_json,
            out,
        )
    } else {
        Err(error!("no navmesh command given"))
    }
}

/// Returns the `<source>` argument, which docopt guarantees for these commands.
fn required_source(args: &Args) -> Result<PathBuf, Error> {
    args.arg_source
        .as_ref()
        .map(PathBuf::from)
        .ok_or_else(|| error!("missing <source> argument"))
}

/// Returns the `<target>` argument, which docopt guarantees for these commands.
fn required_target(args: &Args) -> Result<PathBuf, Error> {
    args.arg_target
        .as_ref()
        .map(PathBuf::from)
        .ok_or_else(|| error!("missing <target> argument"))
}

/// The binarizer for this platform: native on Windows, Proton on unix when `proton` is set,
/// otherwise none (models are then copied with a warning).
///
/// # Errors
///
/// Returns an error if the backend cannot be created.
pub fn platform_binarizer(
    proton: bool,
) -> Result<Option<dayzmake_core::binarize::Binarizer>, Error> {
    if cfg!(windows) {
        Ok(Some(dayzmake_core::binarize::Binarizer::new(
            dayzmake_core::binarize::BinarizeBackend::Native,
        )?))
    } else if proton {
        Ok(Some(
            dayzmake_core::binarize::Binarizer::new(
                dayzmake_core::binarize::BinarizeBackend::Proton,
            )?
            .with_game_files(Box::new(crate::api::game_files::InstalledGame::default())),
        ))
    } else {
        Ok(None)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn platform_binarizer_follows_the_proton_flag_on_unix() {
        assert!(platform_binarizer(false).unwrap().is_none());
        assert!(platform_binarizer(true).unwrap().is_some());
    }
}

/// Entry point driving the CLI: handles `--version`, then dispatches to the command.
pub fn args(args: &mut Args) {
    if args.flag_version {
        // a closed pipe is not worth a message here either
        let _ = writeln!(StdoutState::default().writer(), "v{VERSION}");
        std::process::exit(0);
    }

    // `model serve` limits the warnings of each run itself, because it does not end
    let unlimited = args.flag_verbose || args.cmd_serve;
    let mut warnings = PrintWarnings::new(args.flag_warning.clone(), unlimited);
    let stdout = StdoutState::default();
    let result = run_command(args, &stdout, &mut warnings);
    warnings.print_summary();
    // The reader closed stdout (`dayzmake inspect x.pbo | head`): like other tools, stop quietly with status 0.
    // Only a failed write to stdout counts; a BrokenPipe on stderr, a target file or a tool is still an error.
    if result.is_err() && stdout.is_closed() {
        std::process::exit(0);
    }
    result.print_error(true);
}
