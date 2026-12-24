//! Key generation, signing and verification commands.

use std::io::Error;
use std::path::{Path, PathBuf};

use crate::cli_io::{AtomicTarget, open_input};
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

    let mut private_key_path = keyname.clone();
    private_key_path.set_file_name(format!("{name}.biprivatekey"));
    if !force && private_key_path.exists() {
        return Err(error!(
            "Target file \"{}\" already exists. Use --force to overwrite.",
            private_key_path.display()
        ));
    }
    let mut private_file = AtomicTarget::create_with(
        &private_key_path,
        force,
        true,
        "Failed to create private key:",
    )?;
    private_key
        .write(&mut private_file)
        .prepend_error("Failed to write private key:")?;

    let mut public_key_path = keyname.clone();
    public_key_path.set_file_name(format!("{name}.bikey"));
    if !force && public_key_path.exists() {
        return Err(error!(
            "Target file \"{}\" already exists. Use --force to overwrite.",
            public_key_path.display()
        ));
    }
    let mut public_file = AtomicTarget::create_with(
        &public_key_path,
        force,
        false,
        "Failed to create public key:",
    )?;
    public_key
        .write(&mut public_file)
        .prepend_error("Failed to write public key:")?;
    commit_keys(public_file, private_file, &public_key_path, force)
}

/// The public key first: if the second rename fails, the old private key is kept. That can leave a new public key
/// without its private key, and the error says so.
fn commit_keys(
    public_file: AtomicTarget,
    private_file: AtomicTarget,
    public_key_path: &Path,
    force: bool,
) -> Result<(), Error> {
    public_file.commit()?;
    // without `force` there was no public key to replace
    let done = if force { "replaced" } else { "written" };
    private_file.commit().prepend_error(format!(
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

    if !force && sig_path.exists() {
        return Err(error!(
            "Target file \"{}\" already exists. Use --force to overwrite.",
            sig_path.display()
        ));
    }
    let sig = privatekey.sign(&pbo, version)?;
    let mut file =
        AtomicTarget::create_with(&sig_path, force, false, "Failed to open signature file:")?;
    sig.write(&mut file)
        .prepend_error("Failed to write signature:")?;
    file.commit()?;

    Ok(())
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

    /// `keygen` cannot be raced from outside, so this tests the step that it runs last.
    #[test]
    fn a_private_key_made_during_the_run_is_kept() {
        for (force, done) in [(false, "written"), (true, "replaced")] {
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
            assert!(text.contains(&format!("was already {done}:")), "{text}");
            assert_eq!(text.contains("Use --force"), !force, "{text}");
            assert!(public.is_file() && private.is_dir());
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        }
    }
}
