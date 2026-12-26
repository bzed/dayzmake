//! `dayzmake model serve`: keeps a catalogue of models current and serves it.
//!
//! The catalogue is that of `model sheet`. [`Serving`](crate::commands::model_serve::Serving) keeps it in the folder of the catalogue below the `sheet`
//! folder of the cache: the pictures, and `versions/<n>/`, one complete folder for each version. A version is
//! never written again. The server gets a new [`Version`](crate::serve::Version) when its folder is finished, so it never gives a file
//! that is being written. The current version and the one before it stay on the disk; a file that did not change
//! is a hard link to the file of the version before, or to the picture in the folder of the catalogue.
//!
//! A run makes a first version with the stored pictures only, then draws the others and makes a new version at
//! most once in [`Settings::publish_every`](crate::commands::model_serve::Settings::publish_every), and one when all are drawn. A run that fails keeps the last version.
//! A file of the game or of a mod that changes during a run ends the run, so that no version is of mixed files.
//!
//! [`Watch`](crate::commands::model_serve::Watch) says from the sizes and times of the PBOs when the catalogue is to be made again.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, TryLockError};
use std::io::Error;
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::model::LANGUAGE;
use super::model_sheet::{self, Chosen, catalogue_folder};
use crate::api::ApiContext;
use crate::api::models::{Loaded, load_catalogue_with_build, locate_sources};
use crate::serve::{Limits, Server, Version, serve};
use crate::sheet::{Manifest, Store, finished};
use dayzmake_core::error;
use dayzmake_core::error::printable;
use dayzmake_core::index::cache::InputStamp;
use dayzmake_core::index::load::Inputs;
use dayzmake_core::sheet::{
    ModelRecord, PictureOptions, PictureState, Shot, UnusedOptions, remove_unused_pictures, select,
    sheet,
};
use dayzmake_core::warning::{Warning, WarningSink};

/// The address without `--listen`.
const LISTEN: &str = "127.0.0.1:8765";
/// The seconds between two checks without `--interval`, and the smallest number.
const INTERVAL: u64 = 60;
const SHORTEST_INTERVAL: u64 = 5;
/// The bytes of the disk of the cache that stay free.
const KEEP_FREE: u64 = 1_000_000_000;
/// About the bytes of the pictures and pages of one model: of a building, and on the average of all models.
const PER_BUILDING: u64 = 450_000;
const PER_MODEL: u64 = 220_000;
/// The models between two looks at the free disk while pictures are drawn.
const DISK_CHECK_EVERY: usize = 16;
/// The most different warnings that are remembered so that they are not said again.
const MOST_REMEMBERED: usize = 10_000;
/// The name of the lock file in the folder of a catalogue, and of the folder of its versions.
const LOCK: &str = "serve.lock";
const VERSIONS: &str = "versions";

/// What a check of the files leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Action {
    /// The catalogue is of these files.
    Nothing,
    /// The files changed, or are not there; wait until they are still.
    Wait,
    /// The files changed and were the same at two checks: make the catalogue again.
    Generate,
}

/// Decides from the sizes and times of the files when the catalogue is made again. Steam writes for some time, so
/// a change counts only when two checks in a row see the same files.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct Watch {
    /// The files of the catalogue.
    built: Option<Vec<InputStamp>>,
    /// The other files of the last check.
    pending: Option<Vec<InputStamp>>,
}

impl Watch {
    /// What to do with the files that are there now; [`None`] when the game is not there.
    pub fn observe(&mut self, stamps: Option<Vec<InputStamp>>) -> Action {
        let Some(stamps) = stamps else {
            self.pending = None;
            return Action::Wait;
        };
        if self.built.as_ref() == Some(&stamps) {
            self.pending = None;
            return Action::Nothing;
        }
        if self.pending.as_ref() == Some(&stamps) {
            return Action::Generate;
        }
        self.pending = Some(stamps);
        Action::Wait
    }

    /// The catalogue is of these files.
    pub fn built(&mut self, stamps: Vec<InputStamp>) {
        self.built = Some(stamps);
        self.pending = None;
    }

    /// The catalogue is not of the files `stamps`, which were tried: the next check that sees them tries again.
    fn failed(&mut self, stamps: Option<Vec<InputStamp>>) {
        self.built = None;
        self.pending = stamps;
    }
}

/// The options of `model serve` as the user gives them.
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct ServeArgs<'a> {
    /// The models of the catalogue; without one, the buildings.
    pub names: &'a [String],
    /// All models.
    pub all: bool,
    /// The most threads; 4 without it, or the number of processors when that is smaller.
    pub threads: Option<&'a str>,
    /// The address and port to listen on; `127.0.0.1:8765` without it.
    pub listen: Option<&'a str>,
    /// The seconds between two checks for changes; 60 without it, at least 5.
    pub interval: Option<&'a str>,
    /// Also say what each run read.
    pub verbose: bool,
}

/// What a caller of [`Serving`] can set besides the options of the user.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct Settings {
    /// The free bytes of the file system of a folder.
    pub free_space: fn(&Path) -> Result<u64, Error>,
    /// The least time between two versions while pictures are drawn; one minute by default.
    pub publish_every: Duration,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            free_space: |folder| fs4::available_space(folder),
            publish_every: Duration::from_mins(1),
        }
    }
}

impl Settings {
    /// Sets [`Settings::free_space`].
    #[must_use]
    pub fn with_free_space(mut self, free_space: fn(&Path) -> Result<u64, Error>) -> Self {
        self.free_space = free_space;
        self
    }

    /// Sets [`Settings::publish_every`].
    #[must_use]
    pub fn with_publish_every(mut self, publish_every: Duration) -> Self {
        self.publish_every = publish_every;
        self
    }
}

/// A version on the disk.
struct Published {
    folder: PathBuf,
    manifest: Manifest,
    table: Arc<Version>,
}

/// What a run needs for each version.
struct Source<'a> {
    loaded: &'a Loaded,
    title: &'static str,
    build: &'a str,
    cut: f64,
}

/// A catalogue that is served: [`Serving::open`], then [`Serving::update`] once and [`Serving::check`] each
/// interval. The drop stops the server and frees the catalogue.
#[non_exhaustive]
pub struct Serving {
    ctx: ApiContext,
    all: bool,
    names: Vec<String>,
    verbose: bool,
    threads: Option<usize>,
    interval: Duration,
    settings: Settings,
    address: SocketAddr,
    /// The folder of the catalogue.
    folder: PathBuf,
    /// The table that the server reads.
    served: Arc<Mutex<Arc<Version>>>,
    current: Option<Published>,
    previous: Option<Published>,
    /// The number of the next version.
    next: u64,
    watch: Watch,
    /// The files of the last load.
    inputs: Option<Inputs>,
    /// Draw all pictures again, until a run did it.
    redraw: bool,
    /// The warnings that were given.
    said: BTreeSet<String>,
    /// The failure that was said last.
    failure: Option<String>,
    _server: Server,
    /// Locked as long as this lives.
    _lock: File,
}

/// Passes on each warning once, so that a later version does not repeat those of an earlier one.
struct Once<'a> {
    inner: &'a mut dyn WarningSink,
    said: &'a mut BTreeSet<String>,
}

impl WarningSink for Once<'_> {
    fn warn(&mut self, warning: Warning) {
        let key = format!(
            "{:?} {}{}",
            warning.name,
            warning.location(),
            warning.message
        );
        if self.said.contains(&key) {
            return;
        }
        if self.said.len() < MOST_REMEMBERED {
            self.said.insert(key);
        }
        self.inner.warn(warning);
    }

    fn is_suppressed(&self, name: Option<&str>) -> bool {
        self.inner.is_suppressed(name)
    }
}

impl Serving {
    /// Listens, takes the folder of the catalogue, starts to serve the last version that an earlier process
    /// finished there, and gives the line with the address to `out`. It reads no model.
    ///
    /// # Errors
    ///
    /// Returns an error for a bad option, an address that cannot be listened on, a game or mod that is not there,
    /// a catalogue that another process serves and a cache that cannot be written.
    pub fn open(
        ctx: ApiContext,
        args: ServeArgs<'_>,
        settings: Settings,
        out: &mut dyn FnMut(String),
        warnings: &mut dyn WarningSink,
    ) -> Result<Self, Error> {
        let threads = model_sheet::check_args(args.all, args.names, args.threads)?;
        let interval = interval(args.interval)?;
        let listen = args.listen.unwrap_or(LISTEN);
        let wanted: SocketAddr = listen.parse().map_err(|_| {
            error!(
                "--listen must be an IP address with a port, such as {LISTEN}, not \"{}\"",
                printable(listen)
            )
        })?;
        // before all work: a port in use ends the command at once
        let listener =
            TcpListener::bind(wanted).map_err(|why| error!("cannot listen on {wanted}: {why}"))?;
        let address = listener.local_addr()?;
        if !is_loopback(address.ip()) {
            warnings.warn(Warning::note(format!(
                "Note: {address} is not a loopback address. The page is visible for others and shows pictures of \
                 the models of the game and the mods."
            )));
        }
        let sources = locate_sources(&ctx, warnings)?;
        let roots = sources
            .iter()
            .map(|(name, root)| (name.as_str(), Some(root.as_path())));
        let folder = catalogue_folder(&ctx, args.all, args.names, roots)?;
        let lock = lock(&folder)?;
        let (current, previous, next) = restore(&folder.join(VERSIONS))?;
        let table = current.as_ref().map_or_else(
            || Arc::new(Version::new(Path::new(""), &Manifest::default(), None)),
            |published| Arc::clone(&published.table),
        );
        let served = Arc::new(Mutex::new(table));
        let running = serve(listener, Arc::clone(&served), Limits::default())?;
        out(format!("Serving http://{address}/"));
        Ok(Self {
            redraw: ctx.refresh,
            ctx,
            all: args.all,
            names: args.names.to_vec(),
            verbose: args.verbose,
            threads,
            interval,
            settings,
            address,
            folder,
            served,
            current,
            previous,
            next,
            watch: Watch::default(),
            inputs: None,
            said: BTreeSet::new(),
            failure: None,
            _server: running,
            _lock: lock,
        })
    }

    /// The address that the server listens on.
    #[must_use]
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// The time between two calls of [`Serving::check`].
    #[must_use]
    pub fn interval(&self) -> Duration {
        self.interval
    }

    /// Whether there is a version to serve.
    fn has_version(&self) -> bool {
        self.current.is_some()
    }

    /// One check: when the files of the game or of a mod changed and are still, or the last run failed, makes the
    /// catalogue again. It gives a line to `out` for each new version. A run that fails gives one note to
    /// `warnings`, and the same note not again until a run succeeds.
    pub fn check(&mut self, out: &mut dyn FnMut(String), warnings: &mut dyn WarningSink) {
        let action = match &self.inputs {
            // nothing was loaded yet
            None => Action::Generate,
            Some(inputs) => match inputs.current() {
                Ok(stamps) => self.watch.observe(Some(stamps)),
                Err(why) => {
                    self.fail(&why, warnings);
                    self.watch.observe(None)
                }
            },
        };
        if action == Action::Generate
            && let Err(why) = self.update(out, warnings)
        {
            self.fail(&why, warnings);
        }
    }

    /// Says why the last version stays, once for each reason.
    fn fail(&mut self, why: &Error, warnings: &mut dyn WarningSink) {
        let why = printable(&why.to_string());
        if self.failure.as_ref() != Some(&why) {
            warnings.warn(Warning::note(format!(
                "The update failed, and the last version stays: {why}"
            )));
            self.failure = Some(why);
        }
    }

    /// Reads the game and the mods and makes the versions of the catalogue. A file that changes during the run
    /// ends it without an error, and a later [`Serving::check`] makes the catalogue again.
    ///
    /// # Errors
    ///
    /// The catalogue cannot be loaded, a name has no model, the disk is too full, or a file cannot be written. The
    /// last version stays.
    pub fn update(
        &mut self,
        out: &mut dyn FnMut(String),
        warnings: &mut dyn WarningSink,
    ) -> Result<(), Error> {
        // taken out, so that the sink can be used beside `self`
        let mut said = std::mem::take(&mut self.said);
        let mut once = Once {
            inner: warnings,
            said: &mut said,
        };
        let made = self.run(out, &mut once);
        self.said = said;
        match made {
            Ok(complete) => {
                if complete {
                    self.failure = None;
                } else {
                    warnings.warn(Warning::note(
                        "The files changed during the run; it starts again.",
                    ));
                }
                Ok(())
            }
            Err(why) => {
                let stamps = self.inputs.as_ref().and_then(|i| i.current().ok());
                self.watch.failed(stamps);
                Err(why)
            }
        }
    }

    /// One run; false when the files changed during it.
    fn run(
        &mut self,
        out: &mut dyn FnMut(String),
        warnings: &mut dyn WarningSink,
    ) -> Result<bool, Error> {
        let mut lines = Vec::new();
        let (loaded, build) =
            load_catalogue_with_build(&self.ctx, LANGUAGE, self.verbose, &mut lines, warnings)?;
        if self.verbose {
            // standard output has the address and the versions only
            for line in lines {
                warnings.warn(Warning::note(line));
            }
        }
        self.inputs = Some(loaded.inputs.clone());
        let stamps = loaded.inputs.stamps();
        // a file that changes from here on is seen at a later check
        self.watch.failed(Some(stamps.clone()));

        let chosen = Chosen::new(self.all, &self.names, self.threads);
        let models = select(&loaded, &chosen.selection, &chosen.select)?;
        let pictures = PictureOptions::new(self.folder.clone(), env!("CARGO_PKG_VERSION"));
        let options = chosen.sheet;
        let source = Source {
            loaded: &loaded,
            title: chosen.title,
            build: &build,
            cut: options.plan.cut,
        };

        // the first version, with the stored pictures
        let mut records = Vec::with_capacity(models.len());
        sheet(
            &loaded,
            &models,
            &options
                .clone()
                .with_pictures(pictures.clone().with_draw(false)),
            &mut |record| {
                records.push(record);
                Ok(())
            },
            warnings,
        )?;
        if !loaded.inputs.unchanged() {
            return Ok(false);
        }
        let waiting: Vec<usize> = (0..records.len())
            .filter(|&at| {
                self.redraw
                    || records
                        .get(at)
                        .is_some_and(|r| r.picture_state == PictureState::Waiting)
            })
            .collect();
        self.check_disk(waiting.len(), warnings)?;
        self.publish(&source, &records, out)?;

        if !waiting.is_empty() {
            let todo: Vec<String> = waiting
                .iter()
                .filter_map(|&at| models.get(at).cloned())
                .collect();
            let options = options.with_pictures(pictures.with_refresh(self.redraw));
            let mut places = waiting.iter();
            let (mut done, mut changed) = (0_usize, false);
            let mut published = Instant::now();
            let drawn = sheet(
                &loaded,
                &todo,
                &options,
                &mut |record| {
                    if let Some(there) = places.next().and_then(|&at| records.get_mut(at)) {
                        *there = record;
                    }
                    done = done.saturating_add(1);
                    if done % DISK_CHECK_EVERY == 0 {
                        self.check_disk(0, &mut Silent)?;
                    }
                    if done < todo.len() && published.elapsed() >= self.settings.publish_every {
                        if !loaded.inputs.unchanged() {
                            changed = true;
                            return Err(error!("the files changed"));
                        }
                        self.publish(&source, &records, out)?;
                        published = Instant::now();
                    }
                    Ok(())
                },
                warnings,
            );
            if changed || !loaded.inputs.unchanged() {
                return Ok(false);
            }
            drawn?;
            self.publish(&source, &records, out)?;
        }
        self.redraw = false;
        self.ctx.refresh = false;
        self.watch.built(stamps);
        self.remove_pictures(models, warnings);
        Ok(true)
    }

    /// An error when the disk of the cache has not room for the pictures of `models` models and the space that
    /// stays free. Says how much the pictures need.
    fn check_disk(&self, models: usize, warnings: &mut dyn WarningSink) -> Result<(), Error> {
        let each = if self.all { PER_MODEL } else { PER_BUILDING };
        let needed = u64::try_from(models)
            .unwrap_or(u64::MAX)
            .saturating_mul(each);
        let free = (self.settings.free_space)(&self.folder)
            .map_err(|why| error!("cannot read the free space of the cache: {why}"))?;
        if needed > 0 {
            warnings.warn(Warning::note(format!(
                "Note: the pictures of {} need about {} of disk; {} are free.",
                count(models, "model"),
                size(needed),
                size(free)
            )));
        }
        if free < needed.saturating_add(KEEP_FREE) {
            return Err(error!(
                "not enough disk: the pictures need about {} and {} stay free, but the disk of the cache has \
                 only {} free",
                size(needed),
                size(KEEP_FREE),
                size(free)
            ));
        }
        Ok(())
    }

    /// Writes the version of `records` into a new folder, gives it to the server and removes the versions that
    /// are not the last two.
    fn publish(
        &mut self,
        source: &Source<'_>,
        records: &[ModelRecord],
        out: &mut dyn FnMut(String),
    ) -> Result<(), Error> {
        let number = self.next;
        let versions = self.folder.join(VERSIONS);
        let folder = versions.join(number.to_string());
        let manifest = self
            .write_version(&folder, source, records)
            .inspect_err(|_| {
                // what stays is removed at the next start
                let _ = fs::remove_dir_all(&folder);
            })?;
        let table = Arc::new(Version::new(
            &folder,
            &manifest,
            self.current.as_ref().map(|c| &*c.table),
        ));
        *self.served.lock().unwrap_or_else(PoisonError::into_inner) = Arc::clone(&table);
        self.next = number.saturating_add(1);
        self.previous = self.current.replace(Published {
            folder,
            manifest,
            table,
        });
        let keep: Vec<&Path> = self
            .current
            .iter()
            .chain(&self.previous)
            .map(|p| p.folder.as_path())
            .collect();
        remove_others(&versions, &keep);
        let drawn = records.iter().map(|r| r.pictures.len()).sum();
        let all = records.len().saturating_mul(Shot::SIX.len());
        out(format!(
            "Version {number}: {}, {} of {} pictures",
            count(records.len(), "model"),
            grouped(drawn),
            grouped(all)
        ));
        Ok(())
    }

    fn write_version(
        &self,
        folder: &Path,
        source: &Source<'_>,
        records: &[ModelRecord],
    ) -> Result<Manifest, Error> {
        self.check_disk(0, &mut Silent)?;
        if folder.exists() {
            fs::remove_dir_all(folder)
                .map_err(|why| error!("cannot remove {}: {why}", shown(folder)))?;
        }
        let earlier = self
            .current
            .as_ref()
            .map(|c| (c.folder.as_path(), &c.manifest));
        let mut store = Store::open(folder, false)?.sharing(earlier);
        let mut pages = model_sheet::pages(source.loaded, source.title, source.build, source.cut);
        for record in records {
            model_sheet::write_record(&mut store, &mut pages, record)?;
        }
        model_sheet::finish_site(store, pages)
    }

    /// Removes the pictures that the run and the two versions do not use.
    fn remove_pictures(&self, models: Vec<String>, warnings: &mut dyn WarningSink) {
        let keep = self
            .current
            .iter()
            .chain(&self.previous)
            .flat_map(|p| p.manifest.files.keys())
            .filter_map(|path| path.strip_prefix("img/")?.strip_suffix(".webp"))
            .map(ToString::to_string);
        let options = UnusedOptions::new(models).with_keep(keep);
        if let Err(why) = remove_unused_pictures(&self.folder, &options) {
            warnings.warn(Warning::new(
                Some("api-cache"),
                format!(
                    "cannot remove the unused pictures: {}",
                    printable(&why.to_string())
                ),
            ));
        }
    }
}

/// A sink for a check whose note is said already.
struct Silent;

impl WarningSink for Silent {
    fn warn(&mut self, _: Warning) {}
}

/// Makes the catalogue and serves it until the process ends. The lines of the address and of the versions go to
/// `out`.
///
/// # Errors
///
/// The errors of [`Serving::open`], and those of the first run when no version is there to serve. After that, a
/// run that fails gives a note and the command goes on.
pub fn cmd_serve(
    ctx: ApiContext,
    args: ServeArgs<'_>,
    out: &mut dyn FnMut(String),
    warnings: &mut dyn WarningSink,
) -> Result<(), Error> {
    let mut serving = Serving::open(ctx, args, Settings::default(), out, warnings)?;
    if let Err(why) = serving.update(out, warnings) {
        if !serving.has_version() {
            return Err(why);
        }
        serving.fail(&why, warnings);
    }
    loop {
        std::thread::sleep(serving.interval());
        serving.check(out, warnings);
    }
}

/// The time of `--interval`.
fn interval(given: Option<&str>) -> Result<Duration, Error> {
    let Some(given) = given else {
        return Ok(Duration::from_secs(INTERVAL));
    };
    let seconds = given.parse().ok().filter(|&s: &u64| s >= SHORTEST_INTERVAL);
    seconds.map(Duration::from_secs).ok_or_else(|| {
        error!(
            "--interval must be a number of seconds from {SHORTEST_INTERVAL}, not \"{}\"",
            printable(given)
        )
    })
}

/// Whether only programs of this machine reach the address.
fn is_loopback(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => address.is_loopback(),
        IpAddr::V6(address) => address
            .to_ipv4_mapped()
            .map_or_else(|| address.is_loopback(), |mapped| mapped.is_loopback()),
    }
}

fn shown(path: &Path) -> String {
    printable(&path.display().to_string())
}

/// The lock of the folder of a catalogue, which no other process holds.
fn lock(folder: &Path) -> Result<File, Error> {
    fs::create_dir_all(folder).map_err(|why| error!("cannot make {}: {why}", shown(folder)))?;
    let path = folder.join(LOCK);
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|why| error!("cannot open {}: {why}", shown(&path)))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(error!(
            "another dayzmake serves this catalogue already: {}",
            shown(folder)
        )),
        Err(TryLockError::Error(why)) => Err(error!("cannot lock {}: {why}", shown(&path))),
    }
}

/// The last two finished versions below `versions`, the newest first, and the number of the next one. All else
/// below it is removed. Call it only with the lock.
fn restore(versions: &Path) -> Result<(Option<Published>, Option<Published>, u64), Error> {
    let failed = |why: Error| error!("{}: {why}", shown(versions));
    match fs::symlink_metadata(versions) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err(error!("{} is no folder", shown(versions))),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok((None, None, 1)),
        Err(why) => return Err(failed(why)),
    }
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(versions).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let number: Option<u64> = entry.file_name().to_str().and_then(|n| n.parse().ok());
        if let Some(number) = number
            && entry.file_type().map_err(failed)?.is_dir()
            && let Some(manifest) = finished(&entry.path())
        {
            found.insert(number, (entry.path(), manifest));
        }
    }
    let next = found.keys().next_back().map_or(1, |n| n.saturating_add(1));
    let mut newest = found.into_values().rev();
    let (last, before) = (newest.next(), newest.next());
    let publish = |(folder, manifest): (PathBuf, Manifest), earlier: Option<&Version>| {
        let table = Arc::new(Version::new(&folder, &manifest, earlier));
        Published {
            folder,
            manifest,
            table,
        }
    };
    let previous = before.map(|version| publish(version, None));
    let current = last.map(|version| publish(version, previous.as_ref().map(|p| &*p.table)));
    let keep: Vec<&Path> = current
        .iter()
        .chain(&previous)
        .map(|p| p.folder.as_path())
        .collect();
    remove_others(versions, &keep);
    Ok((current, previous, next))
}

/// Removes all that is in `versions` but `keep`. A file that is open on Windows stays until a later start.
fn remove_others(versions: &Path, keep: &[&Path]) {
    let Ok(entries) = fs::read_dir(versions) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if keep.contains(&path.as_path()) {
            continue;
        }
        // neither follows a symbolic link; what cannot be removed now is tried again
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            let _ = fs::remove_dir_all(&path);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
}

/// `600 models`, `1 model`.
fn count(number: usize, word: &str) -> String {
    let s = if number == 1 { "" } else { "s" };
    format!("{} {word}{s}", grouped(number))
}

/// The number with a comma after each three digits from the right.
fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// The bytes as `900 kB`, `500 MB` or `1.0 GB`.
fn size(bytes: u64) -> String {
    let tenths = |unit: u64| {
        let tenths = bytes.saturating_add(unit / 20) / (unit / 10);
        format!("{}.{}", tenths / 10, tenths % 10)
    };
    if bytes >= 1_000_000_000 {
        format!("{} GB", tenths(1_000_000_000))
    } else if bytes >= 1_000_000 {
        format!("{} MB", bytes.saturating_add(500_000) / 1_000_000)
    } else {
        format!("{} kB", bytes.saturating_add(500) / 1000)
    }
}

#[cfg(test)]
mod tests {
    use super::{grouped, size};

    #[test]
    fn numbers_and_sizes() {
        assert_eq!(grouped(1), "1");
        assert_eq!(grouped(600), "600");
        assert_eq!(grouped(3600), "3,600");
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(size(0), "0 kB");
        assert_eq!(size(900_000), "900 kB");
        assert_eq!(size(500_000_000), "500 MB");
        assert_eq!(size(2_340_000_000), "2.3 GB");
        assert_eq!(size(1_000_000_000), "1.0 GB");
    }
}
