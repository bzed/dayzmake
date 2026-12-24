//! The rename that puts a written temporary file in place and does not replace what is there.
//!
//! Feature `no-replace`; the feature `navmesh` enables it. A program that writes a file over a long time uses it,
//! so that a file that came at the target in the meantime is not lost.

use std::fs;
use std::io;
use std::path::Path;

use tempfile::TempPath;

/// Renames `from` to `to` and does not replace a file, a folder or a link at `to`. Give two paths in the same
/// folder.
///
/// On a file system that has neither a rename without replacement nor hard links, the function can only check
/// again immediately before the rename.
///
/// # Errors
///
/// An error of the kind [`io::ErrorKind::AlreadyExists`] when there is something at `to`; else the error of the
/// rename. After an error, `from` is still there.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    let source = TempPath::try_from_path(from)?;
    match source.persist_noclobber(to) {
        Ok(()) => Ok(()),
        Err(mut refused) => {
            // `from` stays: the fallback renames it, and the caller removes it after a failure
            refused.path.disable_cleanup(true);
            rename_after_refusal(&refused.error, from, to)
        }
    }
}

/// What to do when the rename without replacement failed. "Already exists" refuses. Any other error can mean that
/// the file system has neither such a rename nor hard links: check again for the target (a dangling link counts),
/// then rename. A real fault shows again in that rename.
fn rename_after_refusal(error: &io::Error, from: &Path, to: &Path) -> io::Result<()> {
    if error.kind() == io::ErrorKind::AlreadyExists || fs::symlink_metadata(to).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A temp file and a target in a new folder, with the error of a file system without the rename.
    fn refused() -> (tempfile::TempDir, PathBuf, PathBuf, io::Error) {
        let dir = tempfile::tempdir().unwrap();
        let temp = dir.path().join("temp");
        fs::write(&temp, b"mine").unwrap();
        let target = dir.path().join("target");
        (dir, temp, target, io::ErrorKind::Unsupported.into())
    }

    fn kind(result: io::Result<()>) -> io::ErrorKind {
        result.unwrap_err().kind()
    }

    #[test]
    fn a_free_target_is_renamed_to() {
        let (_dir, temp, target, _) = refused();
        rename_new(&temp, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"mine");
        assert!(!temp.exists());
    }

    #[test]
    fn a_taken_target_is_kept_and_so_is_the_source() {
        let (_dir, temp, target, _) = refused();
        fs::write(&target, b"theirs").unwrap();
        assert_eq!(
            kind(rename_new(&temp, &target)),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&target).unwrap(), b"theirs");
        assert_eq!(fs::read(&temp).unwrap(), b"mine");
    }

    #[test]
    fn without_the_rename_a_free_target_is_renamed_to() {
        let (_dir, temp, target, error) = refused();
        rename_after_refusal(&error, &temp, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"mine");
        assert!(!temp.exists());
    }

    #[test]
    fn without_the_rename_a_taken_target_is_kept() {
        let (_dir, temp, target, error) = refused();
        fs::write(&target, b"theirs").unwrap();
        assert_eq!(
            kind(rename_after_refusal(&error, &temp, &target)),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&target).unwrap(), b"theirs");
    }

    #[cfg(unix)]
    #[test]
    fn without_the_rename_a_dangling_link_is_kept() {
        let (_dir, temp, target, error) = refused();
        std::os::unix::fs::symlink("nowhere", &target).unwrap();
        assert!(rename_after_refusal(&error, &temp, &target).is_err());
        assert_eq!(fs::read_link(&target).unwrap(), Path::new("nowhere"));
    }

    #[test]
    fn already_exists_refuses_without_a_second_look() {
        let (_dir, temp, target, _) = refused();
        let error = io::ErrorKind::AlreadyExists.into();
        assert!(rename_after_refusal(&error, &temp, &target).is_err());
        assert!(!target.exists());
    }
}
