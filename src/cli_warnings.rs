//! The CLI's warning sink: prints every warning to stderr as it is raised, and the error line.

use std::io::{self, Error, Write};

use colored::Colorize;
use dayzmake_core::warning::{Warning, WarningKind, WarningSink, Warnings};

/// Prints each warning to stderr immediately, unless it is muted or over its quota; counts the warnings of each
/// name for [`print_summary`]. It keeps no message, so it does not grow in a command that does not end.
///
/// [`print_summary`]: PrintWarnings::print_summary
pub struct PrintWarnings {
    /// Has the muted names and the counts. It gets named warnings without their text, and only with a quota.
    inner: Warnings,
    verbose: bool,
}

fn print_line(location: &str, message: &str, name: Option<&str>) {
    let name = name.map_or_else(String::new, |n| format!(" [{n}]"));
    // a failed write to stderr (the reader is gone) cannot be reported anywhere; `eprintln!` would panic on it
    let _ = writeln!(
        io::stderr(),
        "{location}{}: {message}{name}",
        "warning".yellow().bold()
    );
}

fn print_note(message: &str) {
    // a failed write to stderr (the reader is gone) cannot be reported anywhere; `eprintln!` would panic on it
    let _ = writeln!(io::stderr(), "{message}");
}

impl PrintWarnings {
    /// Mutes the given warning names; with `verbose`, lifts the per-name quota.
    #[must_use]
    pub fn new(muted: Vec<String>, verbose: bool) -> Self {
        let mut inner = Warnings::new();
        for name in muted {
            inner.mute(name);
        }
        PrintWarnings { inner, verbose }
    }

    /// Prints one line per warning type that hit its quota.
    pub fn print_summary(&self) {
        for (name, excess) in self.inner.suppressed() {
            let msg = if excess > 1 {
                format!(
                    "{excess} warnings of type \"{name}\" were suppressed to prevent spam. Use \"-w {name}\" to disable these warnings entirely."
                )
            } else {
                format!(
                    "{excess} warning of type \"{name}\" was suppressed to prevent spam. Use \"-w {name}\" to disable these warnings entirely."
                )
            };
            print_line("", &msg, None);
        }
    }
}

impl WarningSink for PrintWarnings {
    fn warn(&mut self, warning: Warning) {
        if warning.kind == WarningKind::Note {
            print_note(&warning.message);
            return;
        }
        if let Some(name) = warning.name {
            let shown = if self.verbose {
                !self.inner.is_suppressed(Some(name))
            } else {
                // at most 10 empty entries for each name stay
                self.inner
                    .record(Warning::new(Some(name), String::new()))
                    .is_some()
            };
            if !shown {
                return;
            }
        }
        print_line(&warning.location(), &warning.message, warning.name);
    }

    fn is_suppressed(&self, name: Option<&str>) -> bool {
        self.inner.is_suppressed(name)
    }
}

/// Prints the error of a `Result` for the user.
pub trait PrintError {
    /// Prints `error: <message>` to stderr in red; exits with status 1 if `exit`. Print the
    /// warning summary before calling it.
    fn print_error(self, exit: bool);
}

impl<T> PrintError for Result<T, Error> {
    fn print_error(self, exit: bool) {
        if let Err(error) = self {
            // a failed write to stderr cannot be reported anywhere; the exit status stays 1
            let _ = writeln!(io::stderr(), "{}: {}", "error".red().bold(), error);
            if exit {
                std::process::exit(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `model serve` does not end, so the sink must not keep what it prints.
    #[test]
    fn printed_messages_are_not_kept() {
        for verbose in [false, true] {
            let mut sink = PrintWarnings::new(vec!["muted".to_string()], verbose);
            // few, because the lines go to the standard error of the test run
            for at in 0..12 {
                sink.warn(Warning::note(format!("note {at}")));
                sink.warn(Warning::new(None, format!("unnamed {at}")));
                sink.warn(Warning::new(Some("named"), format!("named {at}")));
                sink.warn(Warning::new(Some("muted"), format!("muted {at}")));
            }
            let kept = sink.inner.warnings();
            assert!(kept.iter().all(|w| w.message.is_empty()), "{kept:?}");
            assert!(kept.len() <= 10, "{}", kept.len());
            let over = if verbose {
                Vec::new()
            } else {
                vec![("named".to_string(), 2)]
            };
            assert_eq!(sink.inner.suppressed(), over);
            assert!(sink.is_suppressed(Some("muted")));
            assert_eq!(sink.is_suppressed(Some("named")), !verbose);
        }
    }
}
