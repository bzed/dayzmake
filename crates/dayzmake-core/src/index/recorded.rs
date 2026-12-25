//! The warnings of a piece of work, kept for a cache: the index cache and the picture cache store them next to
//! their result, and each later call gives them again.

use serde::{Deserialize, Serialize};

use crate::warning::{Warning, WarningKind, WarningSink};

/// A [`Warning`] in a cache file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Noted {
    note: bool,
    name: Option<String>,
    message: String,
    file: Option<String>,
    line: Option<u32>,
}

impl Noted {
    pub(crate) fn of(warning: &Warning) -> Noted {
        Noted {
            note: warning.kind == WarningKind::Note,
            name: warning.name.map(str::to_owned),
            message: warning.message.clone(),
            file: warning.file.clone(),
            line: warning.line,
        }
    }

    /// The name of the warning.
    #[cfg(feature = "render")]
    pub(crate) fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The warning again; [`None`] for a name that `names` does not have.
    pub(crate) fn warning<'a>(
        self,
        names: impl IntoIterator<Item = &'a &'static str>,
    ) -> Option<Warning> {
        let mut warning = if self.note {
            Warning::note(self.message)
        } else {
            Warning::new(None, self.message)
        };
        if let Some(name) = self.name {
            warning.name = Some(*names.into_iter().find(|have| **have == name)?);
        }
        warning.file = self.file;
        warning.line = self.line;
        Some(warning)
    }
}

/// What a cache keeps of the warnings, and up to which limit.
pub(crate) trait Keep {
    /// Takes one warning.
    fn keep(&mut self, warning: &Warning);

    /// True if the cache has all it needs to know about this name: one more warning changes nothing.
    fn is_full(&self, _name: Option<&str>) -> bool {
        false
    }
}

/// A sink that keeps the warnings for a cache and passes them on.
pub(crate) struct Recorded<'a, K> {
    pub(crate) inner: &'a mut dyn WarningSink,
    pub(crate) kept: K,
}

impl<K: Keep> WarningSink for Recorded<'_, K> {
    fn warn(&mut self, warning: Warning) {
        self.kept.keep(&warning);
        self.inner.warn(warning);
    }

    /// A warning that the sink of the caller drops can still be one that the cache keeps, for the next caller.
    fn is_suppressed(&self, name: Option<&str>) -> bool {
        self.kept.is_full(name) && self.inner.is_suppressed(name)
    }
}
