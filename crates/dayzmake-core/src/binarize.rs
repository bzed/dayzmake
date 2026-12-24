//! This module calls BI's `binarize.exe`, natively on Windows or under Proton on Linux.
//!
//! [`Binarizer`] holds the tool and the sandbox it needs. Use [`Binarizer::new`] to select a backend
//! ([`BinarizeBackend`]) and [`Binarizer::binarize`] to convert one model. Call [`Binarizer::close`] at the end, so
//! that the sandbox is removed and its notes reach your sink. `Drop` also cleans up, but it cannot report.
//! [`is_binarized`] and [`binarized_description`] read the magic of a file without a binarizer.
//!
//! `binarize.exe` copies the data of a material into the model, so it must find the material. Under Proton it sees only
//! the addon and the files that [`GameFiles`] gives; see [`Binarizer::with_game_files`].
//!
//! The module reads five environment variables to find the tools: `BIOUTPUT` (show the output of the tool),
//! `STEAM_ROOT`, `HOME`, `DAYZ_TOOLS` and `PROTON`.

#[cfg(windows)]
use std::env::temp_dir;
use std::env::var;
use std::fs::File;
#[cfg(windows)]
use std::fs::{create_dir_all, remove_dir_all};
use std::io::{Error, Read};
use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;
#[cfg(windows)]
use std::process::{Command, Stdio};

#[cfg(windows)]
use winreg::RegKey;
#[cfg(windows)]
use winreg::enums::HKEY_CURRENT_USER;

use crate::error;
#[cfg(windows)]
use crate::error::ErrorExt;
use crate::warning::WarningSink;

#[cfg(unix)]
mod drive;

/// The files of the game, and of mods, for the models that name them.
///
/// `index::files::LookupFiles` (feature `index`) reads them from the PBOs of an install.
pub trait GameFiles {
    /// The whole file at `path`: a game path in lower case, with `\\` as the separator and without a leading
    /// separator. [`None`]: there is no such file. The binarizer asks for a file only when the addon does not have it.
    ///
    /// # Errors
    ///
    /// The implementor returns an error when the file is there but cannot be read.
    fn read(
        &mut self,
        path: &str,
        warnings: &mut dyn WarningSink,
    ) -> Option<Result<Vec<u8>, Error>>;
}

#[cfg(windows)]
fn find_binarize_exe() -> Result<PathBuf, Error> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let binarize = hkcu.open_subkey("Software\\Bohemia Interactive\\binarize")?;
    let value: String = binarize.get_value("path")?;

    Ok(PathBuf::from(value).join("binarize_x64.exe"))
}

/// Which tool binarizes models.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum BinarizeBackend {
    /// BI's binarize.exe found through the Windows registry (Windows only).
    Native,
    /// BI's binarize.exe under Proton (unix only, see `--proton-binarize`).
    Proton,
}

/// Binarizes models with BI's binarize.exe. Owns the Proton sandbox (if any) and removes it on drop.
pub struct Binarizer {
    #[cfg(unix)]
    sandbox: Option<proton::Sandbox>,
    #[cfg(unix)]
    game_files: Option<Box<dyn GameFiles + Send + Sync>>,
}

impl std::fmt::Debug for Binarizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = f.debug_struct("Binarizer");
        #[cfg(unix)]
        shown
            .field("sandbox", &self.sandbox)
            .field("game_files", &self.game_files.is_some());
        shown.finish()
    }
}

impl Binarizer {
    /// Creates a binarizer; the Proton sandbox is only built when the first model is binarized.
    ///
    /// # Errors
    ///
    /// Returns an error if the backend is not available on this platform.
    pub fn new(backend: BinarizeBackend) -> Result<Binarizer, Error> {
        match (backend, cfg!(windows)) {
            (BinarizeBackend::Native, false) => Err(error!(
                "The native binarize.exe is only available on Windows; on Linux use --proton-binarize (see README) or rapify to binarize configs."
            )),
            (BinarizeBackend::Proton, true) => Err(error!(
                "Proton is not used on Windows; the native binarize.exe is used there (do not pass --proton-binarize)."
            )),
            _ => Ok(Binarizer {
                #[cfg(unix)]
                sandbox: None,
                #[cfg(unix)]
                game_files: None,
            }),
        }
    }

    /// The same binarizer with the files of the game.
    ///
    /// Under Proton, `binarize.exe` sees only the addon. A material of the game, for example
    /// `dz\\data\\data\\penetration\\wood.rvmat`, then loses its data in the binarized model, such as the surface for
    /// bullets. With `files`, the binarizer copies the materials that a model names, the textures of these materials
    /// and the textures of the model into its sandbox. A file of the addon always wins. The copies have a limit of
    /// 4096 files and 2 GiB.
    ///
    /// On Windows, `binarize.exe` uses the drive `P:` of the user, and `files` has no effect.
    #[must_use]
    #[cfg_attr(
        windows,
        expect(
            unused_variables,
            unused_mut,
            clippy::needless_pass_by_value,
            reason = "Windows has the drive of the user"
        )
    )]
    pub fn with_game_files(mut self, files: Box<dyn GameFiles + Send + Sync>) -> Self {
        #[cfg(unix)]
        {
            self.game_files = Some(files);
        }
        self
    }

    /// Binarizes the given path with BI's binarize.exe.
    ///
    /// `addon_root` is the folder the addon is built from and `prefix` its PBO prefix: binarize.exe
    /// resolves texture references (`prefix\data\x.paa`) relative to its current directory, so the
    /// addon is made available at `P:\<prefix>`. The files of [`Binarizer::with_game_files`] are there too.
    ///
    /// # Warnings
    ///
    /// - `binarize-missing-file` (Proton): a material of the model is not found, a file of the game or an entry of the
    ///   addon in its place does not read, or the models need too many files of the game.
    /// - `binarize-missing-texture` (Proton): `binarize.exe` says that it cannot find a texture.
    ///
    /// # Errors
    ///
    /// Returns an error if Proton or binarize.exe fails.
    pub fn binarize(
        &mut self,
        input: &Path,
        addon_root: &Path,
        prefix: &str,
        warnings: &mut dyn WarningSink,
    ) -> Result<Vec<u8>, Error> {
        #[cfg(unix)]
        {
            if self.sandbox.is_none() {
                self.sandbox = Some(proton::create_sandbox(warnings)?);
            }
            let sb = self
                .sandbox
                .as_mut()
                .ok_or_else(|| error!("Binarize sandbox not initialized."))?;
            let files = self.game_files.as_deref_mut();
            proton::binarize(sb, input, addon_root, prefix, files, warnings)
        }
        #[cfg(windows)]
        {
            native_binarize(input, addon_root, prefix, warnings)
        }
    }
}

impl Binarizer {
    /// Removes the Proton sandbox now. A sandbox that cannot be removed is reported as a note in
    /// `warnings` (the build is not failed for it). Call this on every exit path: `Drop` is only
    /// the silent fallback.
    ///
    /// # Errors
    ///
    /// Never fails today; the result leaves room for backends whose cleanup can fail.
    #[cfg_attr(
        windows,
        expect(unused_variables, reason = "nothing to clean up on Windows")
    )]
    pub fn close(self, warnings: &mut dyn WarningSink) -> Result<(), Error> {
        #[cfg(unix)]
        {
            use crate::warning::Warning;
            let mut this = self;
            if let Some(message) = this.sandbox.take().and_then(|sb| proton::destroy(&sb)) {
                warnings.warn(Warning::note(message));
            }
        }
        Ok(())
    }
}

impl Drop for Binarizer {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(sb) = self.sandbox.take() {
            // Drop has no warning sink and must not print; a sandbox that cannot be removed is
            // left in the temp directory.
            let _ = proton::destroy(&sb);
        }
    }
}

#[cfg(windows)]
fn create_temp_directory(name: &str) -> Result<PathBuf, Error> {
    let dir = temp_dir();
    let mut i = 0;

    let mut path;
    loop {
        path = dir.join(format!("dayzmake_{name}_{i}"));
        if !path.exists() {
            break;
        }

        i += 1;
    }

    create_dir_all(&path)?;

    Ok(path)
}

#[cfg(windows)]
fn native_binarize(
    input: &Path,
    _addon_root: &Path,
    _prefix: &str,
    _warnings: &mut dyn WarningSink,
) -> Result<Vec<u8>, Error> {
    let binarize_exe = find_binarize_exe().prepend_error("Failed to find BI's binarize.exe:")?;
    if !binarize_exe.exists() {
        return Err(error!(
            "BI's binarize.exe found in registry, but doesn't exist."
        ));
    }

    let input_dir = input
        .parent()
        .ok_or_else(|| error!("Invalid input path \"{}\".", input.display()))?
        .to_path_buf();
    let file_name = input
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| error!("Invalid file name \"{}\".", input.display()))?
        .to_string();
    let name = file_name.clone();
    let input_dir_str = input_dir
        .to_str()
        .ok_or_else(|| error!("Invalid path \"{}\".", input_dir.display()))?
        .to_string();
    let tempdir = create_temp_directory(&name).prepend_error("Failed to create tempfolder:")?;

    let piped = var("BIOUTPUT").unwrap_or_else(|_| "0".to_string()) == "1";

    let mut command = Command::new(binarize_exe);
    // binarize.exe looks up textures relative to its current directory (the P: drive root)
    if Path::new("P:\\").is_dir() {
        command.current_dir("P:\\");
    }
    let binarize_output = command
        .args([
            "-norecurse",
            "-always",
            "-silent",
            "-maxProcesses=0",
            input_dir_str.as_str(),
            tempdir
                .to_str()
                .ok_or_else(|| error!("Invalid path \"{}\".", tempdir.display()))?,
            file_name.as_str(),
        ])
        // The child must never write to our stdout: `dayzmake mcp` uses it for JSON-RPC frames only.
        // It does not read our stdin either (that is the MCP request stream).
        .stdin(Stdio::null())
        .stdout(if piped {
            Stdio::from(std::io::stderr())
        } else {
            Stdio::null()
        })
        .stderr(if piped {
            Stdio::inherit()
        } else {
            Stdio::null()
        })
        .output()
        .prepend_error("Failed to run binarize.exe:")?;

    if !binarize_output.status.success() {
        let msg = match binarize_output.status.code() {
            Some(code) => format!("binarize.exe terminated with exit code: {code}"),
            None => "binarize.exe terminated by signal.".to_string(),
        };
        let outputhint = if piped {
            ""
        } else {
            "\nUse BIOUTPUT=1 to see binarize.exe's output."
        };

        return Err(error!("{}{}", msg, outputhint));
    }

    let result_path = tempdir.join(&file_name);
    let mut buffer: Vec<u8> = Vec::new();

    {
        let mut file =
            File::open(result_path).prepend_error("Failed to open binarize.exe output:")?;
        file.read_to_end(&mut buffer)
            .prepend_error("Failed to read binarize.exe output:")?;
    }

    remove_dir_all(&tempdir).prepend_error("Failed to remove temp directory:")?;

    Ok(buffer)
}

/// Whether the file is already binarized (ODOL model or BMTR animation), judged by its magic.
///
/// # Errors
///
/// Returns an error if the file cannot be opened.
pub fn is_binarized(path: &Path) -> Result<bool, Error> {
    Ok(binarized_description(path)?.is_some())
}

/// For an already binarized file, e.g. "ODOL v56" or "BMTR v1" (the version is left out if the
/// file is too short to have one). The version is only reported: any version is copied as-is.
///
/// # Errors
///
/// Returns an error, naming the file, if it cannot be read.
pub fn binarized_description(path: &Path) -> Result<Option<String>, Error> {
    use crate::error::{ErrorExt, printable};
    let mut header = Vec::with_capacity(8);
    File::open(path)
        .and_then(|f| f.take(8).read_to_end(&mut header))
        .prepend_error(format!(
            "Failed to read \"{}\":",
            printable(&path.display().to_string())
        ))?;
    let Some(magic) = header.get(..4) else {
        return Ok(None);
    };
    if magic != b"ODOL" && magic != b"BMTR" {
        return Ok(None);
    }
    let format = String::from_utf8_lossy(magic).into_owned();
    Ok(Some(
        match header.get(4..8).and_then(|b| <[u8; 4]>::try_from(b).ok()) {
            Some(bytes) if header.len() == 8 => {
                format!("{} v{}", format, u32::from_le_bytes(bytes))
            }
            _ => format,
        },
    ))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn native_backend_is_refused_off_windows() {
        let err = Binarizer::new(BinarizeBackend::Native).err().unwrap();
        assert!(err.to_string().contains("--proton-binarize"));
    }

    #[test]
    fn dropping_a_binarizer_removes_its_sandbox() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("sandbox");
        std::fs::create_dir_all(root.join("P")).unwrap();
        let mut b = Binarizer::new(BinarizeBackend::Proton).unwrap();
        b.sandbox = Some(proton::Sandbox::for_test(root.clone()));
        drop(b);
        assert!(!root.exists());
    }
}

#[cfg(unix)]
mod proton {
    use std::collections::BTreeSet;
    use std::fs::{File, create_dir_all, read_to_string, remove_dir_all, remove_file};
    use std::io::{Error, Read};
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::thread::sleep;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use super::GameFiles;
    use super::drive::{Staged, link_addon, stage_references};
    use crate::error;
    use crate::error::{ErrorExt, printable};
    use crate::warning::{Warning, WarningSink};

    const APP_ID: &str = "830640";
    const PREFIX_TIMEOUT: Duration = Duration::from_secs(300);
    const BINARIZE_TIMEOUT: Duration = Duration::from_secs(600);

    #[derive(Debug)]
    pub struct Sandbox {
        pub(super) root: PathBuf,
        proton_dir: PathBuf,
        steam_root: PathBuf,
        counter: u32,
        /// The addons on drive P:, with their prefixes.
        addons: BTreeSet<(String, PathBuf)>,
        staged: Staged,
    }

    impl Sandbox {
        #[cfg(test)]
        pub(super) fn for_test(root: PathBuf) -> Sandbox {
            Sandbox {
                root,
                proton_dir: PathBuf::from("/nonexistent"),
                steam_root: PathBuf::new(),
                counter: 0,
                addons: BTreeSet::new(),
                staged: Staged::default(),
            }
        }
    }

    /// The first candidate that has `steamapps/common`.
    pub fn find_steam_root(candidates: &[PathBuf]) -> Option<PathBuf> {
        candidates
            .iter()
            .find(|c| c.join("steamapps").join("common").is_dir())
            .cloned()
    }

    fn steam_candidates() -> Vec<PathBuf> {
        let mut c: Vec<PathBuf> = Vec::new();
        if let Some(r) = std::env::var_os("STEAM_ROOT")
            && !r.is_empty()
        {
            c.push(PathBuf::from(r));
        }
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            c.push(home.join(".steam/debian-installation"));
            c.push(home.join(".steam/steam"));
            c.push(home.join(".local/share/Steam"));
        }
        c
    }

    /// `override_dir` is `DAYZ_TOOLS`; returns the directory holding Bin/Binarize/binarize.exe.
    pub fn find_dayz_tools(
        steam_root: Option<&Path>,
        override_dir: Option<PathBuf>,
    ) -> Result<PathBuf, Error> {
        let tools = match (override_dir, steam_root) {
            (Some(d), _) => d,
            (None, Some(s)) => s.join("steamapps/common/DayZ Tools"),
            (None, None) => {
                return Err(error!(
                    "No Steam installation found (set STEAM_ROOT, or DAYZ_TOOLS to the DayZ Tools folder)."
                ));
            }
        };
        if !tools.join("Bin/Binarize/binarize.exe").is_file() {
            return Err(error!(
                "binarize.exe not found in \"{}\". Install DayZ Tools (Steam app {}) or set DAYZ_TOOLS.",
                tools.display(),
                APP_ID
            ));
        }
        Ok(tools)
    }

    /// `override_dir` is PROTON (the Proton directory); returns the directory containing the `proton` script.
    pub fn find_proton(
        steam_root: Option<&Path>,
        override_dir: Option<PathBuf>,
    ) -> Result<PathBuf, Error> {
        if let Some(d) = override_dir {
            if d.join("proton").is_file() {
                return Ok(d);
            }
            return Err(error!("No proton script in PROTON=\"{}\".", d.display()));
        }
        let common = match steam_root {
            Some(s) => s.join("steamapps/common"),
            None => {
                return Err(error!(
                    "No Steam installation found (set STEAM_ROOT, or PROTON to a Proton folder)."
                ));
            }
        };
        for name in &[
            "Proton Hotfix",
            "Proton - Experimental",
            "Proton Experimental",
        ] {
            if common.join(name).join("proton").is_file() {
                return Ok(common.join(name));
            }
        }
        let mut others: Vec<PathBuf> = match std::fs::read_dir(&common) {
            Ok(rd) => rd
                .filter_map(std::result::Result::ok)
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("Proton"))
                        && p.join("proton").is_file()
                })
                .collect(),
            Err(_) => Vec::new(),
        };
        others.sort();
        others.pop().ok_or_else(|| {
            error!(
                "No Proton found under \"{}\". Install one in Steam or set PROTON.",
                common.display()
            )
        })
    }

    /// Windows path (drive Z: is the sandbox root) of a path inside the sandbox.
    pub fn win_path(root: &Path, path: &Path) -> String {
        let rel = path.strip_prefix(root).unwrap_or(path);
        let parts: Vec<&str> = rel.iter().filter_map(|c| c.to_str()).collect();
        format!("Z:\\{}", parts.join("\\"))
    }

    fn copy_dir(src: &Path, dst: &Path) -> Result<(), Error> {
        create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            let target = dst.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                copy_dir(&entry.path(), &target)?;
            } else {
                std::fs::copy(entry.path(), &target)?;
            }
        }
        Ok(())
    }

    /// Textures that are not on drive P: can't be resolved; their alpha flags stay unset.
    fn warn_missing_textures(log: &Path, model: &str, warnings: &mut dyn WarningSink) {
        let text = read_to_string(log).unwrap_or_default();
        for line in text.lines() {
            let lower = line.to_ascii_lowercase();
            if lower.contains("texture")
                && (lower.contains("cannot")
                    || lower.contains("can't")
                    || lower.contains("not found")
                    || lower.contains("failed"))
            {
                warnings.warn(Warning::new(
                    Some("binarize-missing-texture"),
                    format!("{}: {}", printable(model), printable(line.trim())),
                ));
            }
        }
    }

    /// Joins log lines for display; binarize.exe echoes names from the model, so control
    /// characters are escaped.
    fn printable_lines(lines: &[&str]) -> String {
        lines
            .iter()
            .map(|l| printable(l))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn tail(path: &Path, lines: usize) -> String {
        let text = read_to_string(path).unwrap_or_default();
        let all: Vec<&str> = text.lines().collect();
        let start = all.len().saturating_sub(lines);
        printable_lines(all.get(start..).unwrap_or(&[]))
    }

    /// Runs a proton command with output captured in `log`; kills it after `timeout`.
    fn run_proton(
        sb: &Sandbox,
        args: &[&str],
        cwd: &Path,
        log: &Path,
        timeout: Duration,
        warnings: &mut dyn WarningSink,
    ) -> Result<(), Error> {
        let logfile = File::create(log)?;
        let mut child = Command::new(sb.proton_dir.join("proton"))
            .arg("run")
            .args(args)
            .current_dir(cwd)
            .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", &sb.steam_root)
            .env("STEAM_COMPAT_DATA_PATH", sb.root.join("prefix"))
            .env("SteamAppId", APP_ID)
            .env("SteamGameId", APP_ID)
            .env("STEAM_COMPAT_APP_ID", APP_ID)
            .stdin(Stdio::null())
            .stdout(Stdio::from(logfile.try_clone()?))
            .stderr(Stdio::from(logfile))
            .spawn()
            .prepend_error("Failed to run proton:")?;

        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if start.elapsed() > timeout {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error!(
                    "Timed out after {} s.\n{}",
                    timeout.as_secs(),
                    tail(log, 15)
                ));
            }
            sleep(Duration::from_millis(100));
        };

        if super::var("BIOUTPUT").unwrap_or_else(|_| "0".to_string()) == "1" {
            // the log line by line, with control characters escaped
            let text = read_to_string(log).unwrap_or_default();
            let lines: Vec<&str> = text.lines().collect();
            warnings.warn(Warning::note(printable_lines(&lines)));
        }

        if !status.success() {
            let msg = match status.code() {
                Some(code) => format!("proton terminated with exit code: {code}"),
                None => "proton terminated by signal.".to_string(),
            };
            return Err(error!("{}\n{}", msg, tail(log, 15)));
        }
        Ok(())
    }

    pub fn create_sandbox(warnings: &mut dyn WarningSink) -> Result<Sandbox, Error> {
        let steam_root = find_steam_root(&steam_candidates());
        let tools = find_dayz_tools(
            steam_root.as_deref(),
            std::env::var_os("DAYZ_TOOLS")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
        )?;
        let proton_dir = find_proton(
            steam_root.as_deref(),
            std::env::var_os("PROTON")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
        )?;
        let steam_root = steam_root.unwrap_or_else(|| {
            // only reachable with both overrides set: Proton wants some client install path
            proton_dir
                .parent()
                .and_then(|p| p.parent())
                .and_then(|p| p.parent())
                .map(Path::to_path_buf)
                .unwrap_or_default()
        });

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let root = std::env::temp_dir().join(format!(
            "dayzmake-binarize-{}-{}",
            std::process::id(),
            nanos
        ));
        std::fs::create_dir(&root).prepend_error("Failed to create sandbox directory:")?;
        let mut sb = Sandbox {
            root,
            proton_dir,
            steam_root,
            counter: 0,
            addons: BTreeSet::new(),
            staged: Staged::default(),
        };

        // from here on the sandbox exists on disk, so a failure must remove it again
        let result = (|| -> Result<(), Error> {
            for d in &["prefix", "in", "out", "P"] {
                create_dir_all(sb.root.join(d))?;
            }
            copy_dir(&tools.join("Bin/Binarize"), &sb.root.join("Binarize"))
                .prepend_error("Failed to copy Binarize:")?;

            warnings.warn(Warning::note(
                "Creating a Wine prefix for binarize.exe (the first run takes a while)...",
            ));
            let log = sb.root.join("prefix-init.log");
            run_proton(
                &sb,
                &["cmd.exe", "/c", "exit"],
                &sb.root,
                &log,
                PREFIX_TIMEOUT,
                warnings,
            )
            .prepend_error("Failed to create the Wine prefix:")?;

            let dosdevices = sb.root.join("prefix/pfx/dosdevices");
            if !dosdevices.is_dir() {
                return Err(error!(
                    "Proton did not create a prefix in \"{}\".",
                    sb.root.join("prefix").display()
                ));
            }
            // Wine's default Z: is /, and binarize.exe walks directory trees from the drive root
            let z = dosdevices.join("z:");
            let _ = remove_file(&z);
            symlink(&sb.root, &z).prepend_error("Failed to confine drive Z:")?;
            // P: is the project root; binarize.exe resolves texture paths relative to it
            let p = dosdevices.join("p:");
            let _ = remove_file(&p);
            symlink(sb.root.join("P"), &p).prepend_error("Failed to create drive P:")?;
            Ok(())
        })();

        match result {
            Ok(()) => Ok(sb),
            Err(e) => {
                sb.counter = 0;
                if let Some(message) = destroy(&sb) {
                    warnings.warn(Warning::note(message));
                }
                Err(e)
            }
        }
    }

    /// Removes the sandbox; returns the message to show if that failed.
    pub fn destroy(sb: &Sandbox) -> Option<String> {
        // wineserver keeps the prefix busy after the last run; stop it before deleting
        let _ = Command::new(sb.proton_dir.join("files/bin/wineserver"))
            .arg("-k")
            .env("WINEPREFIX", sb.root.join("prefix/pfx"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        sleep(Duration::from_secs(1));
        remove_dir_all(&sb.root)
            .err()
            .map(|e| format!("Warning: failed to remove \"{}\": {}", sb.root.display(), e))
    }

    /// The prefix as safe path parts. An empty prefix (an addon without `$PBOPREFIX$`) has no parts;
    /// anything `safe_relative_path` rejects (`..`, `.`, absolute, drive letter, control characters) is an error.
    fn prefix_parts(prefix: &str) -> Result<Vec<String>, Error> {
        if prefix.chars().all(|c| c == '\\' || c == '/') {
            return Ok(Vec::new());
        }
        let unsafe_prefix = || error!("Unsafe PBO prefix \"{}\" for binarize.", printable(prefix));
        // a trailing separator is harmless; a leading or doubled one is rejected by `safe_relative_path`
        let safe = crate::pbo::safe_relative_path(prefix.trim_end_matches(['\\', '/']))
            .ok_or_else(unsafe_prefix)?;
        safe.iter()
            .map(|c| c.to_str().map(String::from).ok_or_else(unsafe_prefix))
            .collect()
    }

    /// Makes the addon visible at `<sandbox>/P/<prefix>`: a link, or a link for each entry of the addon when the
    /// folder is already there (an empty prefix is drive P: itself).
    ///
    /// # Errors
    ///
    /// Returns an error if the prefix would leave the sandbox, or the link cannot be created.
    pub fn stage_addon(root: &Path, prefix: &str, addon_root: &Path) -> Result<(), Error> {
        link_addon(&root.join("P"), &prefix_parts(prefix)?, addon_root)
    }

    /// Windows path on the P: drive of `relative_dir` inside the addon with the given prefix.
    ///
    /// # Errors
    ///
    /// Returns an error if the prefix would leave the sandbox.
    pub fn p_win_path(prefix: &str, relative_dir: &Path) -> Result<String, Error> {
        let mut parts = prefix_parts(prefix)?;
        parts.extend(
            relative_dir
                .iter()
                .filter_map(|c| c.to_str())
                .map(String::from),
        );
        Ok(format!("P:\\{}", parts.join("\\")))
    }

    pub fn binarize(
        sb: &mut Sandbox,
        input: &Path,
        addon_root: &Path,
        prefix: &str,
        files: Option<&mut (dyn GameFiles + Send + Sync + 'static)>,
        warnings: &mut dyn WarningSink,
    ) -> Result<Vec<u8>, Error> {
        let name = input
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| error!("Invalid file name \"{}\".", input.display()))?
            .to_string();
        let relative_dir = input
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .strip_prefix(addon_root)
            .map_err(|_| {
                error!(
                    "\"{}\" is not inside the addon folder \"{}\".",
                    input.display(),
                    addon_root.display()
                )
            })?;
        if sb
            .addons
            .insert((prefix.to_lowercase(), addon_root.to_path_buf()))
        {
            stage_addon(&sb.root, prefix, addon_root)
                .prepend_error("Failed to map the addon onto drive P:")?;
            sb.staged.addon_added();
        }
        stage_references(&sb.root.join("P"), input, files, &mut sb.staged, warnings)
            .prepend_error("Failed to put the files of the game on drive P:")?;

        sb.counter += 1;
        let out_dir = sb.root.join("out").join(sb.counter.to_string());
        create_dir_all(&out_dir)?;

        let log = out_dir.join("binarize.log");
        let in_w = p_win_path(prefix, relative_dir)?;
        let out_w = win_path(&sb.root, &out_dir);
        run_proton(
            sb,
            &[
                "Z:\\Binarize\\binarize.exe",
                "-norecurse",
                "-always",
                "-silent",
                "-maxProcesses=0",
                &in_w,
                &out_w,
                &name,
            ],
            &sb.root.join("P"),
            &log,
            BINARIZE_TIMEOUT,
            warnings,
        )
        .prepend_error("binarize.exe failed:")?;

        warn_missing_textures(&log, &name, warnings);

        let mut buffer: Vec<u8> = Vec::new();
        if let Ok(mut f) = File::open(out_dir.join(&name)) {
            f.read_to_end(&mut buffer)
                .prepend_error("Failed to read binarize.exe output:")?;
        }
        if buffer.is_empty() {
            return Err(error!(
                "binarize.exe produced no output for \"{}\" (models referencing textures/materials may need a P: drive).\n{}",
                name,
                tail(&log, 15)
            ));
        }

        let _ = remove_dir_all(&out_dir);
        Ok(buffer)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::fs;
        use std::os::unix::fs::PermissionsExt;

        fn touch(p: &Path) {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, b"").unwrap();
            fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
        }

        #[test]
        fn sandbox_layout() {
            let root = tempfile::tempdir().unwrap();
            let src = tempfile::tempdir().unwrap();
            fs::create_dir_all(root.path().join("P")).unwrap();
            stage_addon(root.path(), "my\\mod", src.path()).unwrap();
            let link = root.path().join("P/my/mod");
            assert_eq!(
                fs::read_link(&link).unwrap(),
                src.path().canonicalize().unwrap()
            );
            // staging twice is fine
            stage_addon(root.path(), "my\\mod", src.path()).unwrap();
            assert_eq!(
                p_win_path("my\\mod", Path::new("sub/dir")).unwrap(),
                "P:\\my\\mod\\sub\\dir"
            );
            assert_eq!(p_win_path("my\\mod", Path::new("")).unwrap(), "P:\\my\\mod");
        }

        const BAD_PREFIXES: [&str; 10] = [
            "..\\..\\x",
            "a\\..\\..\\x",
            "/abs",
            "\\abs",
            "\\\\?\\x",
            "C:\\x",
            "C:x",
            "a\\.\\b",
            "a\\\\b",
            "a\u{1b}b",
        ];

        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                out.push(p.clone());
                if p.is_dir() && !p.is_symlink() {
                    walk(&p, out);
                }
            }
        }

        #[test]
        fn stage_addon_rejects_parent_components() {
            let outer = tempfile::tempdir().unwrap();
            let root = outer.path().join("root");
            let src = tempfile::tempdir().unwrap();
            fs::create_dir_all(root.join("P")).unwrap();
            let snapshot = || {
                let mut v = Vec::new();
                walk(outer.path(), &mut v);
                v.sort();
                v
            };
            let before = snapshot();
            for prefix in BAD_PREFIXES {
                let err = stage_addon(&root, prefix, src.path()).unwrap_err();
                assert!(
                    err.to_string().contains("Unsafe PBO prefix"),
                    "{prefix}: {err}"
                );
                assert_eq!(snapshot(), before, "{prefix}");
            }
        }

        #[test]
        fn p_win_path_rejects_parent_components() {
            for prefix in BAD_PREFIXES {
                assert!(p_win_path(prefix, Path::new("")).is_err(), "{prefix}");
            }
        }

        #[test]
        fn empty_and_trailing_separator_prefixes_are_accepted() {
            assert_eq!(p_win_path("", Path::new("")).unwrap(), "P:\\");
            assert_eq!(
                p_win_path("my\\mod\\", Path::new("")).unwrap(),
                "P:\\my\\mod"
            );
        }

        #[test]
        fn win_path_is_relative_to_sandbox() {
            let root = Path::new("/tmp/dayzmake-binarize-1-2");
            assert_eq!(win_path(root, &root.join("in/3")), "Z:\\in\\3");
            assert_eq!(win_path(root, &root.join("Binarize")), "Z:\\Binarize");
        }

        #[test]
        fn steam_root_needs_steamapps_common() {
            let t = tempfile::tempdir().unwrap();
            fs::create_dir_all(t.path().join("b/steamapps/common")).unwrap();
            fs::create_dir_all(t.path().join("a")).unwrap();
            let found = find_steam_root(&[t.path().join("a"), t.path().join("b")]);
            assert_eq!(found, Some(t.path().join("b")));
            assert_eq!(find_steam_root(&[t.path().join("a")]), None);
        }

        #[test]
        fn dayz_tools_discovery() {
            let t = tempfile::tempdir().unwrap();
            assert!(find_dayz_tools(Some(t.path()), None).is_err());
            assert!(find_dayz_tools(None, None).is_err());
            touch(
                &t.path()
                    .join("steamapps/common/DayZ Tools/Bin/Binarize/binarize.exe"),
            );
            assert_eq!(
                find_dayz_tools(Some(t.path()), None).unwrap(),
                t.path().join("steamapps/common/DayZ Tools")
            );
            let other = t.path().join("other");
            assert!(find_dayz_tools(Some(t.path()), Some(other.clone())).is_err());
            touch(&other.join("Bin/Binarize/binarize.exe"));
            assert_eq!(find_dayz_tools(None, Some(other.clone())).unwrap(), other);
        }

        #[test]
        fn proton_discovery_prefers_hotfix_then_experimental_then_any() {
            let t = tempfile::tempdir().unwrap();
            let common = t.path().join("steamapps/common");
            assert!(find_proton(Some(t.path()), None).is_err());
            touch(&common.join("Proton 9.0/proton"));
            assert_eq!(
                find_proton(Some(t.path()), None).unwrap(),
                common.join("Proton 9.0")
            );
            touch(&common.join("Proton - Experimental/proton"));
            assert_eq!(
                find_proton(Some(t.path()), None).unwrap(),
                common.join("Proton - Experimental")
            );
            touch(&common.join("Proton Hotfix/proton"));
            assert_eq!(
                find_proton(Some(t.path()), None).unwrap(),
                common.join("Proton Hotfix")
            );
            let custom = t.path().join("custom");
            assert!(find_proton(Some(t.path()), Some(custom.clone())).is_err());
            touch(&custom.join("proton"));
            assert_eq!(
                find_proton(Some(t.path()), Some(custom.clone())).unwrap(),
                custom
            );
        }
    }
}
