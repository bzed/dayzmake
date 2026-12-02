//! Steam and DayZ install discovery: the core's lookup, with the locations this program reads from the
//! environment.
//!
//! The `.vdf` and `.acf` files are untrusted; [`dayzmake_core::index::steam`] reads them with a size cap and
//! rejects an unsafe `installdir`.

use std::path::PathBuf;

use dayzmake_core::index::steam::SteamOptions;
pub use dayzmake_core::index::steam::{
    AppInstall, Branch, find_app, find_game, libraries, vdf_values, vdf_values_unescaped,
    workshop_dir,
};

/// Steam roots of this machine: `$STEAM_ROOT` first, then the native, Debian/Ubuntu, Flatpak and Snap
/// locations and macOS below `$HOME`; on Windows also the registry's Steam path and `%ProgramFiles(x86)%\Steam`,
/// `%ProgramFiles%\Steam`. Only existing roots with a `steamapps` directory, deduplicated.
#[must_use]
pub fn steam_roots() -> Vec<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    #[cfg_attr(
        not(windows),
        expect(unused_mut, reason = "the extra roots are set on Windows only")
    )]
    let mut options = SteamOptions::new(var("STEAM_ROOT"), var("HOME"));
    #[cfg(windows)]
    {
        options.extra = windows_steam_roots();
    }
    dayzmake_core::index::steam::steam_roots(&options)
}

/// Steam locations on Windows: the registry's `SteamPath`, then the default install folders. This code is
/// only compiled on Windows.
#[cfg(windows)]
fn windows_steam_roots() -> Vec<PathBuf> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let mut out: Vec<PathBuf> = Vec::new();
    if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam")
        && let Ok(path) = key.get_value::<String, _>("SteamPath")
    {
        out.push(PathBuf::from(path));
    }
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(dir) = std::env::var_os(var).filter(|v| !v.is_empty()) {
            out.push(PathBuf::from(dir).join("Steam"));
        }
    }
    out
}
