//! stdin/stdout and file plumbing for the commands: an input that is a file or buffered stdin, an
//! output that is a file or stdout, and the creation of target files.

use std::cell::Cell;
use std::fs::File;
use std::io;
use std::io::{Cursor, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use dayzmake_core::error;
use dayzmake_core::error::ErrorExt;

/// Input source: a file, or an in-memory buffer (stdin).
pub enum Input {
    /// A file on disk.
    File(File),
    /// An in-memory buffer.
    Cursor(Cursor<Box<[u8]>>),
}

/// Output sink: a file, or stdout.
pub enum Output {
    /// A target file, written atomically (see [`AtomicTarget`]).
    File(AtomicTarget),
    /// Standard output.
    Standard(StdoutWriter),
}

/// Whether a write to stdout failed because the reader closed the pipe (`dayzmake inspect x.pbo | head`).
///
/// The error text is rewritten on its way up (`prepend_error`), so the kind cannot tell stdout from any other
/// `BrokenPipe` (stderr, a file target, a pipe to an external tool). The [`StdoutWriter`] therefore records it
/// here, and `run` quits quietly only when this is set.
#[derive(Clone, Debug, Default)]
pub struct StdoutState(Rc<Cell<bool>>);

impl StdoutState {
    /// A writer to the process's stdout that reports a closed pipe to this state.
    #[must_use]
    pub fn writer(&self) -> StdoutWriter {
        StdoutWriter {
            inner: std::io::stdout(),
            state: self.clone(),
        }
    }

    /// Whether stdout was found closed by its reader.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.0.get()
    }
}

/// Standard output that notes a `BrokenPipe` in its [`StdoutState`].
pub struct StdoutWriter {
    inner: std::io::Stdout,
    state: StdoutState,
}

impl StdoutWriter {
    fn note<T>(&self, result: io::Result<T>) -> io::Result<T> {
        if matches!(&result, Err(e) if e.kind() == io::ErrorKind::BrokenPipe) {
            self.state.0.set(true);
        }
        result
    }
}

impl Write for StdoutWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let result = self.inner.write(buf);
        self.note(result)
    }

    fn flush(&mut self) -> io::Result<()> {
        let result = self.inner.flush();
        self.note(result)
    }
}

impl Read for Input {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match *self {
            Input::File(ref mut f) => f.read(buf),
            Input::Cursor(ref mut c) => c.read(buf),
        }
    }
}

impl Seek for Input {
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
        match *self {
            Input::File(ref mut f) => f.seek(pos),
            Input::Cursor(ref mut c) => c.seek(pos),
        }
    }
}

impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match *self {
            Output::File(ref mut f) => f.write(buf),
            Output::Standard(ref mut s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match *self {
            Output::File(ref mut f) => f.flush(),
            Output::Standard(ref mut s) => s.flush(),
        }
    }
}

impl Output {
    /// The paths a build into this output must not pack: the target and its temp file (none for stdout).
    #[must_use]
    pub fn own_paths(&self) -> Vec<PathBuf> {
        match self {
            Output::File(f) => f.own_paths(),
            Output::Standard(_) => Vec::new(),
        }
    }

    /// Whether this output is the process's standard output, which can be redirected into the source folder.
    #[must_use]
    pub fn is_stdout(&self) -> bool {
        matches!(self, Output::Standard(_))
    }

    /// Makes a file output the real target file; stdout needs nothing. Call it only after the command succeeded:
    /// an output dropped without it leaves the target as it was.
    ///
    /// # Errors
    ///
    /// Returns an error if the target cannot be flushed or renamed into place.
    pub fn commit(self) -> io::Result<()> {
        match self {
            Output::File(f) => f.commit(),
            Output::Standard(_) => Ok(()),
        }
    }
}

/// A target file written atomically: data goes to a temp file next to `path`, which
/// [`commit`](AtomicTarget::commit) renames to `path`; dropped without `commit`, the temp file is removed.
///
/// With `force`, `commit` uses `std::fs::rename`, which replaces an existing file on every platform (on Windows it
/// uses `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING`). Without `force`, `commit` does not replace a file that
/// came after [`create`](AtomicTarget::create). On a file system that has neither a rename without replacement nor
/// hard links, it can only check again immediately before the rename. An existing target keeps its permissions; a symlink target is written
/// through (the link stays, the file it points to is replaced). Hard links to the target are detached:
/// they keep the old content.
pub struct AtomicTarget {
    path: PathBuf,
    /// the path as the caller gave it (a symlink there stays what it is)
    given: PathBuf,
    temp: PathBuf,
    file: Option<File>,
    done: bool,
    /// whether `commit` can replace a file at the target
    force: bool,
    /// a device, FIFO or pipe: written in place, no temp file, no rename
    direct: bool,
}

/// Where a write to `path` really lands: `path` itself, or what a symlink there points to.
///
/// # Errors
///
/// Returns an error for a symlink loop, or a chain that ends in a link that cannot be resolved.
fn resolve_link(path: &Path) -> io::Result<PathBuf> {
    let is_link = std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink());
    if !is_link {
        return Ok(path.to_path_buf());
    }
    if let Ok(real) = std::fs::canonicalize(path) {
        return Ok(real);
    }
    // a dangling link: its target, relative to the link's directory
    let Ok(link) = std::fs::read_link(path) else {
        return Ok(path.to_path_buf());
    };
    let target = path
        .parent()
        .map_or_else(|| link.clone(), |p| p.join(&link));
    if std::fs::symlink_metadata(&target).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(error!(
            "Target \"{}\" is a symlink loop or chain that cannot be resolved.",
            dayzmake_core::error::printable(&path.display().to_string())
        ));
    }
    Ok(target)
}

/// Opens `path` for writing when it is a device (`NUL`, `CON`, ...), else `None`: a disk file, a missing target or a
/// handle whose type cannot be read take the checked path. On Windows `Metadata::is_file` is also true for devices,
/// so the type of a probe handle (`GetFileType`) decides; the probe has no data access, so a read-only or locked
/// regular file is still reported as existing, not as "access denied".
#[cfg(windows)]
fn open_device(path: &Path, failure: &str) -> io::Result<Option<File>> {
    use std::os::windows::fs::OpenOptionsExt;
    // an unanswerable handle counts as a disk file: the worst case is an error, never an in-place overwrite
    let is_device = |file: &File| winapi_util::file::typ(file).is_ok_and(|t| !t.is_disk());
    let file = if let Ok(probe) = std::fs::OpenOptions::new().access_mode(0).open(path) {
        if !is_device(&probe) {
            return Ok(None);
        }
        drop(probe);
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .prepend_error(failure)?
    } else {
        // `CON` opens as `CONIN$` or `CONOUT$` depending on the requested access, so a probe without access can
        // fail for a device: ask again with write access (no create, no truncate) before giving up
        match std::fs::OpenOptions::new().write(true).open(path) {
            Ok(file) if is_device(&file) => file,
            _ => return Ok(None),
        }
    };
    Ok(Some(file))
}

/// Only Windows has device names that look like files.
#[cfg(not(windows))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "same signature as the Windows version, which can fail"
)]
fn open_device(_path: &Path, _failure: &str) -> io::Result<Option<File>> {
    Ok(None)
}

/// Creates the temp file next to `real`, owner-only with `private`. `path` is the target in the words of the
/// caller.
fn create_temp(
    real: &Path,
    path: &Path,
    private: bool,
    failure: &str,
) -> io::Result<(PathBuf, File)> {
    let name = real
        .file_name()
        .ok_or_else(|| error!("Invalid output file \"{}\"", path.display()))?
        .to_string_lossy()
        .into_owned();
    let pid = std::process::id();
    for n in 0_u32..1000 {
        let temp = real.with_file_name(format!(
            "{}{pid}-{n}",
            dayzmake_core::pbo::atomic_temp_prefix(&name)
        ));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        // only unix has modes
        #[cfg(not(unix))]
        let _ = private;
        #[cfg(unix)]
        if private {
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        }
        match options.open(&temp) {
            Ok(file) => return Ok((temp, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => {
                // a bare file name has the empty parent: the current directory
                let dir = real
                    .parent()
                    .filter(|d| !d.as_os_str().is_empty())
                    .map_or_else(
                        || ".".to_string(),
                        |d| dayzmake_core::error::printable(&d.display().to_string()),
                    );
                return Err(e).prepend_error(format!(
                    "{failure} cannot create a temporary file in \"{dir}\":"
                ));
            }
        }
    }
    Err(error!(
        "{failure} no free temp file name next to \"{}\"",
        path.display()
    ))
}

impl AtomicTarget {
    /// The target as given, its resolved path and the temp file next to it (a device or FIFO: just the path).
    #[must_use]
    pub fn own_paths(&self) -> Vec<PathBuf> {
        if self.direct {
            vec![self.path.clone()]
        } else {
            vec![self.given.clone(), self.path.clone(), self.temp.clone()]
        }
    }

    /// Prepares the target: an existing file is an error unless `force`; nothing at `path` is touched.
    ///
    /// # Errors
    ///
    /// Returns an error if the file exists without `force`, is a directory, or the temp file cannot be created.
    pub fn create(path: &Path, force: bool) -> io::Result<AtomicTarget> {
        Self::create_with(path, force, false, "Failed to open output file:")
    }

    /// Like [`create`](AtomicTarget::create), with the message that starts an open failure and, with
    /// `private`, the file created owner-only (`0600` on unix, also over an existing file).
    ///
    /// # Errors
    ///
    /// As [`create`](AtomicTarget::create).
    pub fn create_with(
        path: &Path,
        force: bool,
        private: bool,
        failure: &str,
    ) -> io::Result<AtomicTarget> {
        Self::open_target(path, force, private, true, failure)
    }

    /// A target that replaces the file or the link at `path` itself: [`commit`](AtomicTarget::commit) never writes
    /// through a symbolic link there. A device or a FIFO is no such target.
    ///
    /// # Errors
    ///
    /// Returns an error if `path` is a directory, a device or a FIFO, or the temp file cannot be created.
    pub fn create_no_follow(path: &Path) -> io::Result<AtomicTarget> {
        Self::open_target(path, true, false, false, "Failed to open output file:")
    }

    fn open_target(
        path: &Path,
        force: bool,
        private: bool,
        follow: bool,
        failure: &str,
    ) -> io::Result<AtomicTarget> {
        // what is at `path`: with `follow`, what a link there points to
        let meta = |path: &Path| {
            if follow {
                std::fs::metadata(path)
            } else {
                std::fs::symlink_metadata(path)
            }
        };
        // On Windows a device (`NUL`, `CON`, ...) counts as a regular file, so it is recognised by name. Opened
        // write-only without truncation, which would corrupt a regular file that merely has such a name (a
        // verbatim `\\?\C:\out\NUL`): the opened handle says what it is, and a disk file takes the checked path.
        let mut device = None;
        if cfg!(windows)
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(dayzmake_core::pbo::is_device_name)
            && !meta(path).is_ok_and(|m| m.is_dir() || m.file_type().is_symlink())
        {
            // a disk file or a missing target: nothing was written, the normal path below applies
            device = open_device(path, failure)?;
        }
        if !force && device.is_none() && path.exists() {
            return Err(existing_target(path));
        }
        if meta(path).is_ok_and(|m| m.is_dir()) {
            return Err(error!("Target \"{}\" is a directory.", path.display()));
        }
        // with `follow`, `metadata` follows links, so `/dev/stdout` onto a pipe is found too
        let special = |m: std::fs::Metadata| !m.is_file() && !m.file_type().is_symlink();
        if device.is_some() || meta(path).is_ok_and(special) {
            if !follow {
                // an open by path could follow a link that came after the look at it
                return Err(error!("Target \"{}\" is no regular file.", path.display()));
            }
            // no truncate: a device or FIFO has nothing to truncate
            let file = match device {
                Some(file) => file,
                None => std::fs::OpenOptions::new()
                    .write(true)
                    .open(path)
                    .prepend_error(failure)?,
            };
            return Ok(AtomicTarget {
                path: path.to_path_buf(),
                given: path.to_path_buf(),
                temp: PathBuf::new(),
                file: Some(file),
                done: true,
                force,
                direct: true,
            });
        }
        let real = if follow {
            resolve_link(path)?
        } else {
            path.to_path_buf()
        };
        let (temp, file) = create_temp(&real, path, private, failure)?;
        let target = AtomicTarget {
            path: real,
            given: path.to_path_buf(),
            temp,
            file: Some(file),
            done: false,
            force,
            direct: false,
        };
        if !private
            && let Ok(meta) = meta(&target.path)
            && meta.is_file()
        {
            // on error `target` is dropped, which removes the temp file
            std::fs::set_permissions(&target.temp, meta.permissions()).prepend_error(failure)?;
        }
        Ok(target)
    }

    /// Flushes the data to disk and renames the temp file to the target. A device, FIFO or pipe is written in
    /// place and is only flushed; anything else non-regular (a socket) is opened directly and fails.
    ///
    /// # Errors
    ///
    /// Returns an error if syncing or renaming fails, or if, without `force`, a file is now at the target; the temp
    /// file is removed then.
    pub fn commit(self) -> io::Result<()> {
        self.commit_to(false).map(drop)
    }

    /// Like [`commit`](AtomicTarget::commit), but returns the file, still open for writing at its end. So a caller
    /// that writes more does not open the path again, where a link can be by then. [`None`] for a device.
    ///
    /// # Errors
    ///
    /// As [`commit`](AtomicTarget::commit).
    pub fn commit_and_keep(self) -> io::Result<Option<File>> {
        self.commit_to(true)
    }

    fn commit_to(mut self, keep: bool) -> io::Result<Option<File>> {
        if self.direct {
            // devices, FIFOs and pipes cannot be synced; flushing is all there is
            return self
                .file
                .take()
                .map_or(Ok(()), |mut f| f.flush())
                .map(|()| None)
                .prepend_error("Failed to write output file:");
        }
        if let Some(file) = self.file.take() {
            file.sync_all()
                .prepend_error("Failed to write output file:")?;
            // closed before the rename. A kept handle shares delete access, as std opens it, so Windows can rename.
            let kept = keep.then_some(file);
            if self.force {
                rename_over(&self.temp, &self.path)?;
            } else {
                rename_new(&self.temp, &self.path, &self.given)?;
            }
            self.done = true;
            return Ok(kept);
        }
        Ok(None)
    }
}

/// The error for a target that is there, without `--force`.
pub(crate) fn existing_target(path: &Path) -> io::Error {
    error!(
        "Target file \"{}\" already exists. Use --force to overwrite.",
        path.display()
    )
}

fn replace_failure(target: &Path) -> String {
    format!("Failed to replace output file \"{}\":", target.display())
}

fn rename_over(temp: &Path, target: &Path) -> io::Result<()> {
    std::fs::rename(temp, target).prepend_error(replace_failure(target))
}

/// Renames `temp` to `target` and does not replace what is there. `given` is the target in the words of the
/// caller, for the error.
fn rename_new(temp: &Path, target: &Path, given: &Path) -> io::Result<()> {
    match dayzmake_core::persist::rename_new(temp, target) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(existing_target(given)),
        result => result.prepend_error(replace_failure(target)),
    }
}

impl Write for AtomicTarget {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.file.as_mut().map_or(Ok(0), |f| f.write(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.as_mut().map_or(Ok(()), Write::flush)
    }
}

impl Drop for AtomicTarget {
    fn drop(&mut self) {
        // without a successful commit the temp file goes
        if !self.done {
            // a failed cleanup leaves a hidden temp file; nothing more can be done in a destructor
            let _ = std::fs::remove_file(&self.temp);
        }
    }
}

/// The first line of an open error: `Failed to open <what> "<path>":`, the path made printable.
#[must_use]
pub fn open_failure(path: &Path, what: &str) -> String {
    format!(
        "Failed to open {what} \"{}\":",
        dayzmake_core::error::printable(&path.display().to_string())
    )
}

/// Opens a user-given input file; the error names the file: `Failed to open <what> "<path>":\n<os error>`.
///
/// # Errors
///
/// Returns an error if the file cannot be opened.
pub fn open_input(path: &Path, what: &str) -> io::Result<File> {
    File::open(path).prepend_error(open_failure(path, what))
}

#[cfg(all(test, unix))]
mod tests {
    use super::AtomicTarget;

    #[test]
    fn a_target_without_following_refuses_a_fifo() {
        let tmp = tempfile::tempdir().expect("tmp");
        let fifo = tmp.path().join("fifo");
        let made = std::process::Command::new("mkfifo").arg(&fifo).status();
        assert!(made.expect("mkfifo").success());
        // both ends are open, so an open for writing would not wait
        let mut both = std::fs::OpenOptions::new();
        let _held = both.read(true).write(true).open(&fifo).expect("open");
        let Err(why) = AtomicTarget::create_no_follow(&fifo) else {
            panic!("a FIFO is no target");
        };
        assert!(why.to_string().contains("is no regular file"), "{why}");
    }
}
