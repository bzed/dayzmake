//! `dayzmake model serve`: keeps a catalogue of models current and serves it.
//!
//! The catalogue is that of `model sheet`. [`Serving`](crate::commands::model_serve::Serving) keeps it in the folder
//! of the catalogue below the `sheet` folder of the cache: the pictures, and `versions/<n>/`, one complete folder
//! for each version. A version is never written again. The server gets a new [`Version`](crate::serve::Version)
//! when its folder is finished, so it never gives a file that is being written. A file that did not change is a hard
//! link to the file of the version before, or to the picture in the folder of the catalogue.
//!
//! A run makes a first version with the stored pictures only, then draws the others and makes a new version at
//! most once in [`Settings::publish_every`](crate::commands::model_serve::Settings::publish_every), and one when
//! all are drawn. A version is complete when no model waits for its pictures. A run that fails keeps the last
//! version. A file of the game or of a mod that changes during a run ends the run, so that no version is of mixed
//! files.
//!
//! The current version and the one before it stay, also the newest complete version, and for
//! [`Settings::keep_complete`](crate::commands::model_serve::Settings::keep_complete) the complete version before
//! that one.
//!
//! [`Watch`](crate::commands::model_serve::Watch) says from the sizes and times of the PBOs when the catalogue is
//! to be made again. A folder of the game or of a mod that is new counts at the second check in a row, so a game
//! that moves to another library and a mod that is installed later are found too.

mod kept;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, TryLockError};
use std::io::{Error, ErrorKind};
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sha1::{Digest, Sha1};

use self::kept::{Kept, Published, remove_others};
use super::model::LANGUAGE;
use super::model_sheet::{self, Chosen, catalogue_folder, make_own_folder, own_folder};
use crate::api::ApiContext;
use crate::api::models::{
    Catalogue, Loaded, load_catalogue_with_build, locate_source_folders, locate_sources,
};
use crate::serve::{Limits, Server, Version, serve};
use crate::sheet::{Manifest, Store};
use dayzmake_core::error;
use dayzmake_core::error::printable;
use dayzmake_core::index::cache::InputStamp;
use dayzmake_core::index::load::Inputs;
use dayzmake_core::sheet::{
    ModelRecord, PictureOptions, PictureState, Shot, UnusedOptions, remove_unused_pictures, select,
    sheet,
};
use dayzmake_core::warning::{Warning, WarningKind, WarningSink};

/// The address without `--listen`.
const LISTEN: &str = "127.0.0.1:8765";
/// The seconds between two checks without `--interval`, and the smallest number.
const INTERVAL: u64 = 60;
const SHORTEST_INTERVAL: u64 = 5;
/// How long the complete version before the newest complete one stays.
const KEEP_COMPLETE: Duration = Duration::from_mins(10);
/// The bytes of the disk of the cache that stay free.
const KEEP_FREE: u64 = 1_000_000_000;
/// About the bytes of the pictures and pages of one model: of a building, and on the average of all models.
const PER_BUILDING: u64 = 450_000;
const PER_MODEL: u64 = 220_000;
/// The models between two looks at the free disk while pictures are drawn.
const DISK_CHECK_EVERY: usize = 16;
/// The most different warnings that are remembered so that they are not said again: 2 MB of hashes.
const MOST_REMEMBERED: usize = 100_000;
/// The most new warnings of one name that a run passes on, without `--verbose`.
const MOST_OF_A_NAME: u32 = 10;
/// The start of the error of a disk that is too full.
const NO_DISK: &str = "not enough disk";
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
    /// How long the complete version before the newest complete one stays; 10 minutes by default.
    pub keep_complete: Duration,
    /// The models between two looks at the free disk while pictures are drawn; 16 by default.
    pub disk_check_every: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            free_space: |folder| fs4::available_space(folder),
            publish_every: Duration::from_mins(1),
            keep_complete: KEEP_COMPLETE,
            disk_check_every: DISK_CHECK_EVERY,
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

    /// Sets [`Settings::keep_complete`].
    #[must_use]
    pub fn with_keep_complete(mut self, keep_complete: Duration) -> Self {
        self.keep_complete = keep_complete;
        self
    }

    /// Sets [`Settings::disk_check_every`].
    #[must_use]
    pub fn with_disk_check_every(mut self, models: usize) -> Self {
        self.disk_check_every = models;
        self
    }

    /// Sets [`Settings::publish_every`].
    #[must_use]
    pub fn with_publish_every(mut self, publish_every: Duration) -> Self {
        self.publish_every = publish_every;
        self
    }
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
///
/// Each run gives the warnings that no earlier run found, at most ten of one name, and then for each name the number
/// of the others; with [`ServeArgs::verbose`] it gives all. A run that finds nothing new gives no warning. Give a
/// sink without a limit of its own, such as [`Warnings::unlimited`](dayzmake_core::warning::Warnings::unlimited): a
/// limit of the sink would count for the life of the server.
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
    kept: Kept,
    /// The number of the next version.
    next: u64,
    watch: Watch,
    /// The files of the last load.
    inputs: Option<Inputs>,
    /// The folders of the game and of the mods of the last completed load.
    folders: Vec<PathBuf>,
    /// The other folders of the last check.
    pending_folders: Option<Vec<PathBuf>>,
    /// The files of the last version that was published.
    published_for: Option<Vec<InputStamp>>,
    /// The number of models of the last note about the disk.
    disk_noted: usize,
    /// Draw all pictures again, until a run did it.
    redraw: bool,
    /// The warnings that were found, see [`Once`].
    said: BTreeSet<[u8; 20]>,
    /// The failure that was said last: whether there was a version, and the reason.
    failure: Option<(bool, String)>,
    _server: Server,
    /// Locked as long as this lives; [`None`] when it was lost and could not be taken again.
    lock: Option<Lock>,
}

/// Passes on the new warnings of one run: each warning once, so that a later version does not repeat those of an
/// earlier one, and at most [`MOST_OF_A_NAME`] of one name. [`Once::finish`] says how many of a name it did not
/// pass on. Those count as said too, so that a run that finds nothing new says nothing.
struct Once<'a> {
    inner: &'a mut dyn WarningSink,
    /// A SHA-1 of each warning that was found.
    said: &'a mut BTreeSet<[u8; 20]>,
    /// The number of new warnings of each name in this run.
    found: BTreeMap<&'static str, u32>,
    /// The most of one name that are passed on.
    most: u32,
}

impl<'a> Once<'a> {
    fn new(
        inner: &'a mut dyn WarningSink,
        said: &'a mut BTreeSet<[u8; 20]>,
        verbose: bool,
    ) -> Self {
        Self {
            inner,
            said,
            found: BTreeMap::new(),
            most: if verbose { u32::MAX } else { MOST_OF_A_NAME },
        }
    }

    /// Says for each name how many warnings were not passed on.
    fn finish(self) {
        for (name, found) in self.found {
            let more = found.saturating_sub(self.most);
            if more == 0 {
                continue;
            }
            let were = if more == 1 {
                "warning of type"
            } else {
                "warnings of type"
            };
            let was = if more == 1 { "was" } else { "were" };
            self.inner.warn(Warning::new(
                None,
                format!(
                    "{more} {were} \"{name}\" {was} suppressed to prevent spam. Use \"-v\" to see all, or \
                     \"-w {name}\" to disable these warnings entirely."
                ),
            ));
        }
    }
}

impl WarningSink for Once<'_> {
    fn warn(&mut self, warning: Warning) {
        // a note can have numbers that change; the caller says each one only when it is news
        if warning.kind == WarningKind::Note {
            self.inner.warn(warning);
            return;
        }
        // muted
        if self.inner.is_suppressed(warning.name) {
            return;
        }
        let key: [u8; 20] = Sha1::digest(format!(
            "{:?} {}{}",
            warning.name,
            warning.location(),
            warning.message
        ))
        .into();
        if self.said.contains(&key) {
            return;
        }
        if self.said.len() < MOST_REMEMBERED {
            self.said.insert(key);
        }
        if let Some(name) = warning.name {
            let found = self.found.entry(name).or_insert(0);
            *found = found.saturating_add(1);
            if *found > self.most {
                return;
            }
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
        let mut said = BTreeSet::new();
        let mut once = Once::new(warnings, &mut said, args.verbose);
        let sources = locate_sources(&ctx, &mut once);
        once.finish();
        let sources = sources?;
        let folder = catalogue_folder(&ctx, args.all, args.names, &sources.ids)?;
        let lock = Lock::take(&folder)?;
        let (kept, next) = restore(&folder, settings.keep_complete)?;
        let table = Arc::new(kept.table());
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
            kept,
            next,
            watch: Watch::default(),
            inputs: None,
            folders: Vec::new(),
            pending_folders: None,
            published_for: None,
            disk_noted: 0,
            said,
            failure: None,
            _server: running,
            lock: Some(lock),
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

    /// Whether the lock file is still the locked one.
    fn is_locked(&self) -> bool {
        self.lock.as_ref().is_some_and(Lock::is_own)
    }

    /// Whether there is a version to serve.
    fn has_version(&self) -> bool {
        self.kept.current().is_some()
    }

    /// One check: when the files of the game or of a mod changed and are still, or the last run failed, or the
    /// game or a mod is in another folder, makes the catalogue again. A new folder counts when two checks in a
    /// row see it, like a changed file. It does so too when the cache of the catalogue was removed. It gives a
    /// line to `out` for each new version. A run that fails gives one note to `warnings`, and the same note not
    /// again until a check finds all in order.
    pub fn check(&mut self, out: &mut dyn FnMut(String), warnings: &mut dyn WarningSink) {
        self.expire(Instant::now());
        let removed = match self.hold(warnings) {
            Ok(removed) => removed,
            Err(why) => {
                self.fail(&why, warnings);
                return;
            }
        };
        // nothing was loaded yet
        let action = if removed || self.inputs.is_none() {
            Action::Generate
        } else {
            self.observe_folders(warnings)
        };
        match action {
            Action::Nothing => self.failure = None,
            Action::Generate => {
                if let Err(why) = self.update(out, warnings) {
                    self.fail(&why, warnings);
                }
            }
            Action::Wait => {}
        }
    }

    /// What the folders of the game and of the mods, and then the sizes and times of their files, say now. A
    /// folder that is new makes the catalogue again when the check before saw it too.
    fn observe_folders(&mut self, warnings: &mut dyn WarningSink) -> Action {
        // taken out, so that the sink can be used beside `self`; the warnings of the search come again at each
        // check
        let mut said = std::mem::take(&mut self.said);
        let mut once = Once::new(&mut *warnings, &mut said, self.verbose);
        let found = locate_source_folders(&self.ctx, &mut once);
        once.finish();
        self.said = said;
        let now = match found {
            Ok(folders) => folders,
            Err(why) => {
                self.fail(&why, warnings);
                self.pending_folders = None;
                return self.watch.observe(None);
            }
        };
        if now != self.folders {
            self.watch.observe(None);
            if self.pending_folders.as_ref() == Some(&now) {
                return Action::Generate;
            }
            self.pending_folders = Some(now);
            return Action::Wait;
        }
        self.pending_folders = None;
        let current = match &self.inputs {
            Some(inputs) => inputs.current(),
            None => return Action::Generate,
        };
        match current {
            Ok(stamps) => self.watch.observe(Some(stamps)),
            Err(why) => {
                self.fail(&why, warnings);
                self.watch.observe(None)
            }
        }
    }

    /// Drops the complete version whose time is over at `now`, see [`Settings::keep_complete`].
    pub fn expire(&mut self, now: Instant) {
        if self.is_locked() && self.kept.expire(now) {
            self.serve_kept();
            remove_others(&self.folder.join(VERSIONS), &self.kept.folders());
        }
    }

    /// Makes sure that the lock file and the current version are the own ones. When the cache was removed, takes
    /// the lock again and reads what is there; true then.
    fn hold(&mut self, warnings: &mut dyn WarningSink) -> Result<bool, Error> {
        let own = self.is_locked();
        if own && self.kept.current().is_none_or(Published::is_there) {
            return Ok(false);
        }
        // another process can have written here, so nothing of before is served
        self.lock = None;
        self.kept = Kept::default();
        self.serve_kept();
        let lock = Lock::take(&self.folder)?;
        let (kept, next) = restore(&self.folder, self.settings.keep_complete)?;
        self.lock = Some(lock);
        self.kept = kept;
        self.next = self.next.max(next);
        self.published_for = None;
        self.watch = Watch::default();
        self.pending_folders = None;
        self.serve_kept();
        warnings.warn(Warning::note(
            "The cache of the catalogue was removed or changed; the catalogue is made again.",
        ));
        Ok(true)
    }

    /// Gives the server the table of the versions that stay.
    fn serve_kept(&self) {
        *self.served.lock().unwrap_or_else(PoisonError::into_inner) = Arc::new(self.kept.table());
    }

    /// Says why the run failed and whether a version stays, once for each reason and state.
    fn fail(&mut self, why: &Error, warnings: &mut dyn WarningSink) {
        let why = printable(&why.to_string());
        let reason = (self.has_version(), reason_of(&why));
        if self.failure.as_ref() != Some(&reason) {
            let state = if reason.0 {
                "the last version stays"
            } else {
                "there is no version to serve"
            };
            warnings.warn(Warning::note(format!(
                "The update failed, and {state}: {why}"
            )));
            self.failure = Some(reason);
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
        self.hold(warnings)?;
        // taken out, so that the sink can be used beside `self`
        let mut said = std::mem::take(&mut self.said);
        let mut once = Once::new(&mut *warnings, &mut said, self.verbose);
        let made = self.run(out, &mut once);
        once.finish();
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
        let folders = locate_source_folders(&self.ctx, warnings)?;
        let Catalogue { loaded, build, .. } =
            load_catalogue_with_build(&self.ctx, LANGUAGE, self.verbose, &mut lines, warnings)?;
        if !same_game(&loaded, &folders) {
            return Ok(false);
        }
        if self.verbose {
            // standard output has the address and the versions only
            for line in lines {
                warnings.warn(Warning::note(line));
            }
        }
        // inputs and folders advance together so a failed run never compares new folders against old inputs
        self.inputs = Some(loaded.inputs.clone());
        self.folders = folders;
        self.pending_folders = None;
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
        self.check_disk(waiting.len())?;
        self.note_disk(waiting.len(), warnings);
        // a run that is tried again must not replace a version with one that has not more
        self.publish_if_news(&source, &records, &stamps, waiting.is_empty(), out)?;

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
                    if done.is_multiple_of(self.settings.disk_check_every.max(1)) {
                        self.check_disk(0)?;
                    }
                    if done < todo.len() && published.elapsed() >= self.settings.publish_every {
                        if !loaded.inputs.unchanged() {
                            changed = true;
                            return Err(error!("the files changed"));
                        }
                        self.publish_if_news(&source, &records, &stamps, false, out)?;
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
            self.publish_if_news(&source, &records, &stamps, true, out)?;
        }
        self.redraw = false;
        self.ctx.refresh = false;
        self.watch.built(stamps);
        self.remove_pictures(models, warnings);
        Ok(true)
    }

    /// The bytes that the pictures of `models` models need.
    fn needed(&self, models: usize) -> u64 {
        let each = if self.all { PER_MODEL } else { PER_BUILDING };
        u64::try_from(models)
            .unwrap_or(u64::MAX)
            .saturating_mul(each)
    }

    fn free(&self) -> Result<u64, Error> {
        (self.settings.free_space)(&self.folder)
            .map_err(|why| error!("cannot read the free space of the cache: {why}"))
    }

    /// An error when the disk of the cache has not room for the pictures of `models` models and the space that
    /// stays free.
    fn check_disk(&self, models: usize) -> Result<(), Error> {
        let (needed, free) = (self.needed(models), self.free()?);
        if free < needed.saturating_add(KEEP_FREE) {
            let pictures = match needed {
                0 => String::new(),
                _ => format!("the pictures need about {} and ", size(needed)),
            };
            return Err(error!(
                "{NO_DISK}: {pictures}{} stay free, but the disk of the cache has only {} free",
                size(KEEP_FREE),
                size(free)
            ));
        }
        Ok(())
    }

    /// Says how much disk the pictures of `models` models need, when their number is news.
    fn note_disk(&mut self, models: usize, warnings: &mut dyn WarningSink) {
        if models == 0 || models == self.disk_noted {
            return;
        }
        // the check before this one read the free space; a failure now takes only the note
        let Ok(free) = self.free() else {
            return;
        };
        self.disk_noted = models;
        warnings.warn(Warning::note(format!(
            "Note: the pictures of {} need about {} of disk; {} are free.",
            count(models, "model"),
            size(self.needed(models)),
            size(free)
        )));
    }

    /// Publishes `records`, unless they were published for the same files before and have not more pictures than
    /// the current version and still wait for some.
    fn publish_if_news(
        &mut self,
        source: &Source<'_>,
        records: &[ModelRecord],
        stamps: &[InputStamp],
        complete: bool,
        out: &mut dyn FnMut(String),
    ) -> Result<(), Error> {
        let drawn: usize = records.iter().map(|r| r.pictures.len()).sum();
        let repeated = self.published_for.as_deref() == Some(stamps);
        let more = self.kept.current().is_none_or(|c| drawn > c.drawn);
        if complete || !repeated || more {
            self.publish(source, records, complete, out)?;
            self.published_for = Some(stamps.to_vec());
        }
        Ok(())
    }

    /// Writes the version of `records` into a new folder, gives it to the server and removes the versions that
    /// do not stay.
    fn publish(
        &mut self,
        source: &Source<'_>,
        records: &[ModelRecord],
        complete: bool,
        out: &mut dyn FnMut(String),
    ) -> Result<(), Error> {
        let removed = || error!("the cache of the catalogue was removed during the run");
        if !self.is_locked() {
            return Err(removed());
        }
        let versions = self.folder.join(VERSIONS);
        make_own_folder(&versions)?;
        // a failed run can have left the folder of the next number: a version is always written into a new folder
        let (number, folder) = loop {
            let folder = versions.join(self.next.to_string());
            match model_sheet::folder_builder().create(&folder) {
                Ok(()) => break (self.next, folder),
                Err(why) if why.kind() == ErrorKind::AlreadyExists => {
                    self.next = self.next.saturating_add(1);
                }
                Err(why) => return Err(error!("cannot make {}: {why}", shown(&folder))),
            }
        };
        let written = self.write_version(&folder, source, records, complete);
        // a write takes long; without the lock, the paths below the folder can be those of another process
        if !self.is_locked() {
            return Err(removed());
        }
        let manifest = written.inspect_err(|_| {
            // what stays is removed after the next version
            let _ = fs::remove_dir_all(&folder);
        })?;
        let drawn = records.iter().map(|r| r.pictures.len()).sum();
        let version = Published {
            folder,
            manifest,
            complete,
            drawn,
        };
        let now = Instant::now();
        self.kept.add(version, now, self.settings.keep_complete);
        self.kept.expire(now);
        self.serve_kept();
        self.next = number.saturating_add(1);
        remove_others(&versions, &self.kept.folders());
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
        complete: bool,
    ) -> Result<Manifest, Error> {
        self.check_disk(0)?;
        let earlier = self
            .kept
            .current()
            .map(|c| (c.folder.as_path(), &c.manifest));
        let mut store = Store::open(folder, false)?.sharing(earlier);
        let mut pages = model_sheet::pages(source.loaded, source.title, source.build, source.cut);
        for record in records {
            model_sheet::write_record(&mut store, &mut pages, record)?;
        }
        let manifest = model_sheet::finish_site(store, pages)?;
        if complete {
            Published::mark_complete(folder)
                .map_err(|why| error!("cannot write in {}: {why}", shown(folder)))?;
        }
        Ok(manifest)
    }

    /// Removes the pictures that the run and the kept versions do not use.
    fn remove_pictures(&self, models: Vec<String>, warnings: &mut dyn WarningSink) {
        if !self.is_locked() {
            return;
        }
        let keep = self
            .kept
            .files()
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

/// Whether the game folder that `loaded` read matches the first folder of `folders`.
fn same_game(loaded: &Loaded, folders: &[PathBuf]) -> bool {
    let Some(dir) = loaded.roots.get("vanilla") else {
        return true;
    };
    let resolved = dir.canonicalize().unwrap_or_else(|_| dir.clone());
    folders.first() == Some(&resolved)
}

/// Takes the write bit of all users from each file and folder that this process makes from now on: they are what
/// the server gives to its visitors, so no other user must change them, whatever the umask of the caller is. The
/// other bits of the umask stay.
fn close_new_files() {
    #[cfg(unix)]
    {
        use rustix::fs::Mode;
        let old = rustix::process::umask(Mode::WOTH);
        rustix::process::umask(old | Mode::WOTH);
    }
}

/// Makes the catalogue and serves it until the process ends. The lines of the address and of the versions go to
/// `out`.
///
/// On Unix, it first takes the write permission of all other users from the umask of the whole process, and it does
/// not give it back.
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
    close_new_files();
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

/// The locked lock file of a catalogue.
struct Lock {
    file: File,
    path: PathBuf,
}

impl Lock {
    /// The lock of the folder of a catalogue, which no other process holds.
    fn take(folder: &Path) -> Result<Self, Error> {
        make_own_folder(folder)?;
        let path = folder.join(LOCK);
        let mut options = File::options();
        options.write(true);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => {
                return Err(error!(
                    "{} is a symbolic link or no file; remove it",
                    shown(&path)
                ));
            }
            // fails for a symbolic link that another program makes now
            Err(why) if why.kind() == ErrorKind::NotFound => {
                options.create_new(true);
            }
            Err(why) => return Err(error!("{}: {why}", shown(&path))),
        }
        let file = options
            .open(&path)
            .map_err(|why| error!("cannot open {}: {why}", shown(&path)))?;
        match file.try_lock() {
            Ok(()) => Ok(Self { file, path }),
            Err(TryLockError::WouldBlock) => Err(error!(
                "another dayzmake serves this catalogue already: {}",
                shown(folder)
            )),
            Err(TryLockError::Error(why)) => Err(error!("cannot lock {}: {why}", shown(&path))),
        }
    }

    /// Whether the file at the path is still the locked one. Windows does not let another program replace it
    /// while it is open, so there it only has to be there.
    fn is_own(&self) -> bool {
        let Ok(there) = fs::symlink_metadata(&self.path) else {
            return false;
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            self.file
                .metadata()
                .is_ok_and(|held| (held.dev(), held.ino()) == (there.dev(), there.ino()))
        }
        #[cfg(not(unix))]
        {
            let _ = &self.file;
            there.is_file()
        }
    }
}

/// The versions that an earlier process left in the folder of a catalogue, see [`Kept::restore`].
fn restore(folder: &Path, stay: Duration) -> Result<(Kept, u64), Error> {
    let versions = folder.join(VERSIONS);
    own_folder(&versions)?;
    Kept::restore(&versions, Instant::now(), stay)
        .map_err(|why| error!("{}: {why}", shown(&versions)))
}

/// What of a failure says whether it is the same as the last one: without the numbers, which can be the time in
/// a name or the free space of a disk.
fn reason_of(why: &str) -> String {
    if why.starts_with(NO_DISK) {
        return NO_DISK.to_string();
    }
    why.chars().filter(|c| !c.is_ascii_digit()).collect()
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
