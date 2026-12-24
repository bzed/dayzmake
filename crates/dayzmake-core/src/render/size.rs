//! The size of a picture folder, in its file `.size`, which all users of the folder share.
//!
//! The file holds `<total bytes> <unix seconds of the last scan>` and a new line. A user holds an exclusive lock
//! on it from the read to the write, also during a scan, so that users do not scan together. The system releases
//! the lock of a process that is stopped.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Error, Read, Seek, Write};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The name of the file. It is not the name of a picture, of notes or of a temporary file.
const NAME: &str = ".size";
/// The most bytes that are read; two numbers of 20 digits need less.
const MAX_READ: u64 = 64;
/// An older total is not used. It does not know the files that users of an older version stored.
const MAX_AGE: Duration = Duration::from_hours(24);
/// The longest wait for the lock. A user holds it for a scan at most, but a program can stop while it holds it.
const MAX_WAIT: Duration = Duration::from_secs(2);
/// The time between two tries to get the lock.
const RETRY: Duration = Duration::from_millis(1);
/// The Windows flag `FILE_FLAG_OPEN_REPARSE_POINT`: open a link itself, not the file that it names.
#[cfg(windows)]
const OPEN_LINK: u32 = 0x0020_0000;

/// Adds the `added` bytes of a stored picture to the size of the folder `dir`. Calls `scan`, which trims the folder
/// and returns the bytes that are left, when the size is not known, is over `max_bytes` with `added`, or is older
/// than [`MAX_AGE`]. Calls `scan` too when the file cannot be opened or locked.
pub(super) fn account(
    dir: &Path,
    max_bytes: u64,
    added: u64,
    scan: impl FnOnce() -> Result<u64, Error>,
) -> Result<(), Error> {
    let Ok(mut file) = locked(dir) else {
        return scan().map(drop);
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let known = read(&mut file).and_then(|(total, time)| {
        now.checked_sub(time)
            .filter(|age| *age <= MAX_AGE.as_secs())?;
        let sum = total.saturating_add(added);
        (sum <= max_bytes).then_some((sum, time))
    });
    let (total, time) = if let Some(known) = known {
        known
    } else {
        // Empty during the scan: a crash or a failed scan leads to a new one. An error leaves the old total,
        // which the scan replaces.
        let _ = file.set_len(0);
        (scan()?, now)
    };
    // A total that cannot be written only costs a scan; the file is then empty or has no new line.
    let _ = write(&mut file, total, time);
    Ok(())
}

/// Makes the size of the folder `dir` unknown, so that the next store scans it.
pub(super) fn forget(dir: &Path) {
    // best effort: the caller has an error to report already
    if let Ok(file) = locked(dir) {
        let _ = file.set_len(0);
    }
}

/// The file of `dir`, locked. The lock ends when the file is closed. An error after [`MAX_WAIT`].
fn locked(dir: &Path) -> io::Result<File> {
    let file = open(dir)?;
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if start.elapsed() < MAX_WAIT => thread::sleep(RETRY),
            Err(e) => return Err(e.into()),
        }
    }
}

/// Opens the file of `dir`, and creates it when it is missing. A link or another kind of file is an error: in a
/// folder that other users can write, a link could name a file that the write would destroy.
fn open(dir: &Path) -> io::Result<File> {
    let path = dir.join(NAME);
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(OPEN_LINK);
    }
    match options.clone().create_new(true).open(&path) {
        Ok(file) => {
            share(&file, dir);
            return Ok(file);
        }
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        Err(_) => {}
    }
    let not_a_file = || io::Error::other("not a regular file");
    if !fs::symlink_metadata(&path)?.is_file() {
        return Err(not_a_file());
    }
    let file = options.open(&path)?;
    // the path can change between the check and the open
    if !same_file(&file.metadata()?, &fs::symlink_metadata(&path)?) {
        return Err(not_a_file());
    }
    Ok(file)
}

/// Gives the new file the read and write bits of its folder, so that the users of a shared folder can use it.
#[cfg(unix)]
fn share(file: &File, dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    // without them, other users scan at each store
    if let Ok(folder) = fs::metadata(dir) {
        let mode = folder.permissions().mode() & 0o666;
        let _ = file.set_permissions(fs::Permissions::from_mode(mode));
    }
}

#[cfg(not(unix))]
fn share(_: &File, _: &Path) {}

#[cfg(unix)]
fn same_file(open: &fs::Metadata, path: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (open.dev(), open.ino()) == (path.dev(), path.ino())
}

/// On Windows, [`OPEN_LINK`] opens a link itself, which is not a file.
#[cfg(not(unix))]
fn same_file(open: &fs::Metadata, path: &fs::Metadata) -> bool {
    open.is_file() && path.is_file()
}

/// The total and the time of the last scan; [`None`] for a file that does not have both.
fn read(file: &mut File) -> Option<(u64, u64)> {
    let mut text = String::new();
    // a file that cannot be read is scanned
    file.take(MAX_READ + 1).read_to_string(&mut text).ok()?;
    if u64::try_from(text.len()).ok()? > MAX_READ {
        return None;
    }
    let (total, time) = text.strip_suffix('\n')?.split_once(' ')?;
    Some((total.parse().ok()?, time.parse().ok()?))
}

fn write(file: &mut File, total: u64, time: u64) -> io::Result<()> {
    file.set_len(0)?;
    file.rewind()?;
    file.write_all(format!("{total} {time}\n").as_bytes())
}
