//! A tool for developers to keep the shipped corrections of building models current. It is not in the releases.
//! See `docs/building-corrections.md`.
//!
//! `cargo run --release --example building-corrections -- status`

mod work;

use std::io::{Error, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use dayzmake::api::ApiContext;
use dayzmake::api::models::load_catalogue;
use dayzmake::api::steam::{Branch, find_app, find_game, libraries, steam_roots};
use dayzmake::cli_warnings::PrintWarnings;
use dayzmake_core::error;
use dayzmake_core::index::load::Loaded;

use work::{Args, Command};

/// The data file of the worktree that built the tool.
const DATA: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/crates/dayzmake-core/data/building-corrections.toml"
);

/// `stable 27408730`: the build of the game, from the manifest of Steam.
fn build(branch: Branch, dayz: Option<&Path>) -> Result<String, Error> {
    let libs = libraries(&steam_roots());
    let install = match dayz {
        None => find_game(branch, &libs),
        Some(dir) => {
            let wanted = dir.canonicalize()?;
            [branch.client_app(), branch.server_app()]
                .into_iter()
                .filter_map(|app| find_app(&libs, app))
                .find(|app| app.dir.canonicalize().is_ok_and(|found| found == wanted))
        }
    };
    let id = install.and_then(|install| install.buildid).ok_or_else(|| {
        error!(
            "the build of the {} game is not known: use an install of Steam",
            branch.name()
        )
    })?;
    Ok(format!("{} {id}", branch.name()))
}

fn run() -> Result<(Vec<String>, u8), Error> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args = Args::parse(&args)?;
    let branch = if args.experimental {
        Branch::Experimental
    } else {
        Branch::Stable
    };
    let data = args.data.clone().unwrap_or_else(|| PathBuf::from(DATA));
    let mut warnings = PrintWarnings::new(Vec::new(), false);
    let context = ApiContext {
        branch,
        dayz: args.dayz.clone(),
        mods: String::new(),
        refresh: false,
    };
    let loaded: Loaded =
        load_catalogue(&context, "english", false, &mut Vec::new(), &mut warnings)?;
    let answer = match args.command {
        Command::Status { json } => {
            let status = work::status(&loaded, &data, &mut warnings)?;
            let lines = if json {
                vec![status.json()]
            } else {
                status.text()
            };
            (lines, status.exit_status())
        }
        Command::Show { model, folder } => {
            let folder = folder.unwrap_or_else(|| {
                // the last part of a model path, or the class
                let name = model.rsplit(['\\', '/']).next().unwrap_or_default();
                let name = name.trim_end_matches(".p3d");
                std::env::temp_dir().join("building-corrections").join(name)
            });
            (
                work::show(&loaded, &data, &model, &folder, &mut warnings)?,
                0,
            )
        }
        Command::Accept { models } => {
            let build = build(branch, args.dayz.as_deref())?;
            (work::accept(&loaded, &data, &models, &build)?, 0)
        }
    };
    warnings.print_summary();
    Ok(answer)
}

fn main() -> ExitCode {
    match run() {
        Ok((lines, status)) => {
            let out = std::io::stdout().write_all(format!("{}\n", lines.join("\n")).as_bytes());
            // a reader that is gone needs no message
            out.map_or(ExitCode::from(2), |()| ExitCode::from(status))
        }
        Err(why) => {
            // a failed write to stderr cannot be reported
            let _ = writeln!(std::io::stderr(), "error: {why}");
            ExitCode::from(2)
        }
    }
}
