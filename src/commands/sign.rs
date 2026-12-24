//! Key generation, signing and verification commands.

use std::io::Error;
use std::path::{Path, PathBuf};

use crate::cli_io::{AtomicTarget, existing_target, open_input};
use dayzmake_core::error;
use dayzmake_core::error::ErrorExt;
use dayzmake_core::pbo::PBO;
use dayzmake_core::sign::{BIPrivateKey, BIPublicKey, BISign, BISignVersion};

/// Generates a key pair with the given name.
///
/// The output paths are created by appending extensions to the keyname.
///
/// # Errors
///
/// Returns an error if the key cannot be generated or a target file exists without `force`.
#[expect(
    clippy::needless_pass_by_value,
    reason = "public API: callers pass owned paths"
)]
pub fn cmd_keygen(keyname: PathBuf, force: bool) -> Result<(), Error> {
    let file_name = keyname
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| {
            error!(
                "Invalid key name \"{}\" (must be a UTF-8 file name).",
                keyname.display()
            )
        })?;
    let private_key = BIPrivateKey::generate(1024, file_name.to_string())?;
    let public_key = private_key.to_public_key()?;
    let name = file_name;

    let mut targets = key_targets(&keyname, name, force)?;
    private_key
        .write(&mut targets.private)
        .prepend_error("Failed to write private key:")?;
    public_key
        .write(&mut targets.public)
        .prepend_error("Failed to write public key:")?;
    commit_keys(targets.public, targets.private, &targets.public_path, force)
}

/// The two files of a key pair before they are written.
struct KeyTargets {
    public: AtomicTarget,
    private: AtomicTarget,
    public_path: PathBuf,
}

/// The targets `<keyname>.biprivatekey` and `<keyname>.bikey`, where `name` is the file name of `keyname`.
fn key_targets(keyname: &Path, name: &str, force: bool) -> Result<KeyTargets, Error> {
    let target = |extension: &str, private: bool, failure: &str| {
        let mut path = keyname.to_path_buf();
        path.set_file_name(format!("{name}.{extension}"));
        if !force && path.exists() {
            return Err(error!(
                "Target file \"{}\" already exists. Use --force to overwrite.",
                path.display()
            ));
        }
        Ok((
            AtomicTarget::create_with(&path, force, private, failure)?,
            path,
        ))
    };
    let (private, _) = target("biprivatekey", true, "Failed to create private key:")?;
    let (public, public_path) = target("bikey", false, "Failed to create public key:")?;
    Ok(KeyTargets {
        public,
        private,
        public_path,
    })
}

/// The public key first: if the second rename fails, the old private key is kept. Without `force`, the new public key
/// is removed then, so that no half of a pair stays. With `force`, the old public key is gone, and the error says so.
fn commit_keys(
    public_file: AtomicTarget,
    private_file: AtomicTarget,
    public_key_path: &Path,
    force: bool,
) -> Result<(), Error> {
    // a link at the given path stays: the file is where it leads
    let written = public_file.own_paths().into_iter().nth(1);
    public_file.commit()?;
    let Err(refused) = private_file.commit() else {
        return Ok(());
    };
    // without `force` this run made the public key
    if !force && written.is_some_and(|path| std::fs::remove_file(path).is_ok()) {
        return Err(refused);
    }
    let done = if force { "replaced" } else { "written" };
    Err(refused).prepend_error(format!(
        "The public key \"{}\" was already {done}:",
        public_key_path.display()
    ))
}

/// Signs a PBO with the given private key.
///
/// If the signature path is not given it is inferred from the PBO path.
///
/// # Errors
///
/// Returns an error if the key, PBO or signature file cannot be handled.
#[expect(
    clippy::needless_pass_by_value,
    reason = "public API: callers pass owned paths"
)]
pub fn cmd_sign(
    privatekey_path: PathBuf,
    pbo_path: PathBuf,
    signature_path: Option<PathBuf>,
    version: BISignVersion,
    force: bool,
) -> Result<(), Error> {
    let privatekey = BIPrivateKey::read(&mut open_input(&privatekey_path, "private key")?)
        .prepend_error("Failed to read private key:")?;
    let pbo = PBO::read(&mut open_input(&pbo_path, "PBO")?).prepend_error("Failed to read PBO:")?;

    let sig_path = if let Some(path) = signature_path {
        path
    } else {
        dayzmake_core::sign::signature_path(&pbo_path, privatekey.name())?
    };

    let target = signature_target(&sig_path, force)?;
    let sig = privatekey.sign(&pbo, version)?;
    let mut file = target()?;
    sig.write(&mut file)
        .prepend_error("Failed to write signature:")?;
    file.commit()?;

    Ok(())
}

/// The target of a signature file: fails for a file that is there without `force`, before the signing; the
/// returned function makes the target.
fn signature_target(
    path: &Path,
    force: bool,
) -> Result<impl FnOnce() -> std::io::Result<AtomicTarget>, Error> {
    if !force && path.exists() {
        return Err(existing_target(path));
    }
    let path = path.to_path_buf();
    Ok(move || AtomicTarget::create_with(&path, force, false, "Failed to open signature file:"))
}

/// Verifies a signature for a pbo against a given public key.
///
/// If the signature path is not given it is inferred from the PBO path.
///
/// # Errors
///
/// Returns an error if the key, PBO or signature file cannot be read, or a hash doesn't match.
#[expect(
    clippy::needless_pass_by_value,
    reason = "public API: callers pass owned paths"
)]
pub fn cmd_verify(
    publickey_path: PathBuf,
    pbo_path: PathBuf,
    signature_path: Option<PathBuf>,
) -> Result<(), Error> {
    let publickey = BIPublicKey::read(&mut open_input(&publickey_path, "public key")?)
        .prepend_error("Failed to read public key:")?;
    let pbo = PBO::read(&mut open_input(&pbo_path, "PBO")?).prepend_error("Failed to read PBO:")?;

    let sig_path = if let Some(path) = signature_path {
        path
    } else {
        dayzmake_core::sign::signature_path(&pbo_path, publickey.name())?
    };

    let sig = BISign::read(&mut open_input(&sig_path, "signature")?)
        .prepend_error("Failed to read signature:")?;

    publickey.verify(&pbo, &sig)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes a file at `path` and commits `target`, which was made before. Without `force` the file stays.
    fn commit_after_a_file_came(target: AtomicTarget, path: &Path) {
        std::fs::write(path, b"theirs").unwrap();
        let text = target.commit().unwrap_err().to_string();
        assert!(text.contains("already exists. Use --force"), "{text}");
        assert_eq!(std::fs::read(path).unwrap(), b"theirs");
    }

    /// `keygen` and `sign` cannot be raced from outside, so these test the targets that they make.
    #[test]
    fn the_key_targets_do_not_replace_a_file_that_comes_later() {
        let dir = tempfile::tempdir().unwrap();
        let targets = key_targets(&dir.path().join("k"), "k", false).unwrap();
        commit_after_a_file_came(targets.private, &dir.path().join("k.biprivatekey"));
        commit_after_a_file_came(targets.public, &targets.public_path);
    }

    #[test]
    fn the_signature_target_does_not_replace_a_file_that_comes_later() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.pbo.k.bisign");
        commit_after_a_file_came(signature_target(&path, false).unwrap()().unwrap(), &path);
    }

    /// `keygen` cannot be raced from outside, so this tests the step that it runs last.
    #[test]
    fn a_private_key_made_during_the_run_is_kept() {
        for force in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let public = dir.path().join("k.bikey");
            let private = dir.path().join("k.biprivatekey");
            let public_file = AtomicTarget::create(&public, force).unwrap();
            let private_file = AtomicTarget::create(&private, force).unwrap();
            // a directory cannot be replaced, with and without `force`
            std::fs::create_dir(&private).unwrap();
            let text = commit_keys(public_file, private_file, &public, force)
                .unwrap_err()
                .to_string();
            // without `force` no half of the pair stays
            assert_eq!(text.contains("was already replaced:"), force, "{text}");
            assert_eq!(text.contains("Use --force"), !force, "{text}");
            assert_eq!(public.is_file(), force);
            assert!(private.is_dir());
            let left = std::fs::read_dir(dir.path()).unwrap().count();
            assert_eq!(left, 1 + usize::from(force));
        }
    }
}
