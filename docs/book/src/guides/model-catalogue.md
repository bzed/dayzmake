# A catalogue of models

A catalogue is a set of web pages with the floor plans, the pictures, the sizes and the doors of many models. A
building with several storeys has one floor plan for each storey. Use the catalogue to choose buildings for a map.
There are two commands:

- [`model sheet`](../reference/model.md#dayzmake-model-sheet) writes the catalogue into a folder. You can upload the
  folder to a web server.
- [`model serve`](../reference/model.md#dayzmake-model-serve) serves the catalogue over HTTP and keeps it current.

## Make the catalogue

1. Run `dayzmake model sheet catalogue`. It makes the catalogue of the buildings of the game.
2. Open `catalogue/index.html` in a browser. The pages work from disk.
3. Use *Find* to search for a part of a model path or of a class name.
4. Follow *All pictures and measurements* of a model for its six pictures and its tables.

The first run draws six pictures of each model. For the buildings, it needs some minutes and about 0.3 GB of disk
space, and the same again in the cache. Later runs use the stored pictures.
They draw a model again when a file of its pictures changed, and when its part of the work limit of its mod gives
another verdict now: pictures, or no pictures. A model of the game keeps its pictures when a mod adds a proxy model
to it, unless it needs more than a quarter of the limit of one model.

The pictures stay in the cache when the game or a mod moves to another Steam library. A move that gives a PBO a new
time draws the models of that PBO again.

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

## Serve the catalogue

1. Run `dayzmake model serve`. It prints `Serving http://127.0.0.1:8765/`.
2. Open this address in a browser.
3. Wait until no page says `Not drawn yet`. The `Version` lines show the number of drawn pictures. A model that cannot
   be drawn has no pictures, so the last number can be lower, for example `3,948 of 3,960 pictures`. The page of such a
   model says why.
4. Press Ctrl-C to stop the server.

The command does not start when the game or a mod of `-m` is not there. Put the cache on a local disk. The server
reads each file on one thread, and a network share that does not answer stops all answers.

The pages are there after some seconds, without the pictures that are not drawn yet. Load a page again to see the
new pictures. You select models with names, `--all` and `-m` as for `model sheet`. These options control the server:

- `--listen <address>`: the IP address and the port. The default is `127.0.0.1:8765`.
- `--interval <s>`: the seconds between two checks for changed files. The default is 60.
- `--threads <n>`: the threads that draw. The default is 4.

### After an update of the game or of a mod

The server finds changed PBOs itself. It waits until two checks see the same files. Then it makes the catalogue
again and draws only the models that changed. During this time it serves the earlier version. You do not have to do
anything.

In a test, the time of one small mod PBO changed. The server drew only the 35 models of this mod again, and the
catalogue was complete 14 seconds later (`--interval 5`).

### After a restart

The server serves the last version of the earlier run at once. Then it reads the game again and makes a new version.
For the buildings, this took about 10 seconds.

### A service that restarts the server

This systemd unit runs the server as its own user. Give this user the right to read the game, and no other right to
it.

1. Make the user: `useradd --system --no-create-home dayzmodels`.
2. Write the unit to `/etc/systemd/system/dayzmake-models.service`. Change the path of Steam and of dayzmake.
3. Run `systemctl daemon-reload`.
4. Run `systemctl enable --now dayzmake-models`.

```ini
[Unit]
Description=dayzmake model catalogue
After=network.target
StartLimitIntervalSec=0

[Service]
User=dayzmodels
Environment=STEAM_ROOT=/srv/steam
Environment=DAYZMAKE_CACHE=/var/cache/dayzmake
CacheDirectory=dayzmake
ExecStart=/usr/local/bin/dayzmake model serve --listen 127.0.0.1:8765
Restart=on-failure
RestartSec=60
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=read-only
PrivateTmp=yes

[Install]
WantedBy=multi-user.target
```

`STEAM_ROOT` is the Steam folder that has `steamapps`. The user must be able to read this folder and each folder
above it. `ProtectSystem=strict` lets the service write only into its cache folder. If the command fails before the
first version, for example during a Steam update, systemd starts it again after 60 seconds.

## Publish with a reverse proxy

`model serve` has no TLS, no login and no limit for one client. Keep it on a loopback address and put a reverse proxy
in front of it. Do not give it a public address: one client can then hold all of its 128 connections, and no other
visitor gets a page.

This example for nginx publishes the catalogue at `https://maps.example.org/models/`:

```nginx
limit_conn_zone $binary_remote_addr zone=models:1m;

server {
    listen 443 ssl;
    listen [::]:443 ssl;
    server_name maps.example.org;

    ssl_certificate     /etc/ssl/maps.example.org/fullchain.pem;
    ssl_certificate_key /etc/ssl/maps.example.org/privkey.pem;

    location /models/ {
        proxy_pass http://127.0.0.1:8765/;
        limit_except GET { deny all; }
        limit_conn models 12;
        limit_conn_status 429;
    }
}
```

- The `/` at the end of `proxy_pass` removes `/models/` from the path. All links of the pages are relative, so the
  catalogue works below each path.
- `limit_except GET` permits `GET` and `HEAD` only.
- `limit_conn` permits 12 requests at the same time for each client address.
- Do not add `http2` without a new limit. With HTTP/2, nginx counts each request as a connection, and a page with
  many pictures then loses some of them.
- Do not add `limit_req`. A list page can have 600 pictures, and a limit of the request rate breaks it.
- Do not add `add_header Content-Security-Policy` for this location. dayzmake sends its own policy and cache headers,
  and nginx passes them on. A second policy can break the pages.
- To show the catalogue to some persons only, add a login, for example with `auth_basic`.

## Publish a folder

A web server can also serve the folder of `model sheet`, without dayzmake. The folder has all files of the site, and
all links are relative. Upload the folder to a web server, at any path. The upload copies the whole folder, also the
files that are not of the catalogue. Use a folder for the catalogue only, and move other files out of it before the
upload. Do not upload `sheet.partial`: it shows that the catalogue is not complete. For example, with `rsync`:

```text
rsync -a --delete --exclude sheet.partial --exclude sheet.json catalogue/ user@maps.example.org:/var/www/models/
```

Use a target folder that has only the catalogue: `--delete` removes all other files there.

## The pictures of the models

The pictures show models of Bohemia Interactive and of mod authors. Publish them only when you have the right to
show them. dayzmake does not decide this for you. This applies to a public `model serve` too.

The pages name no path and no user of your computer. They name the build of the game and the names of the mods.

## Disk space, memory and time

These values are from one computer that also ran other work (load average 12 to 23). Your values will be different.

| Catalogue | Run | Time | Peak memory | Disk |
|---|---|---|---|---|
| buildings (660 models) | `model sheet`, first run, 2 threads | 134 s | 1.0 GB | 0.3 GB folder and 0.4 GB cache |
| buildings | `model sheet -f`, stored pictures | 13 s | 0.4 GB | no change |
| buildings | `model serve`, first run, 3 threads | 89 s | 1.3 GB | 0.4 GB cache |
| all (10,623 models) | `model serve --all`, first run, 3 threads | 10 min | 1.7 GB | 2.4 GB cache |

Between two checks, `model serve` uses about 0.6 GB of memory for the buildings and 1.2 GB with `--all`. A check of
unchanged files uses almost no processor time.
