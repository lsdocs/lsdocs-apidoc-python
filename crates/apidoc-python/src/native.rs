//! The native modules of an extraction: where they are, and their text.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use lsdocs_apidoc_plugin::Run;

use crate::runtime::{Python, Runtime};

/// The name of the module in the native extension file `file`
/// (`_core.cp314-win_amd64.pyd`, `_core.abi3.so`: `_core`), if it is one.
pub(crate) fn name_of(file: &Path) -> Option<String> {
    let extension = file.extension()?.to_str()?;
    if !["pyd", "so"].contains(&extension) {
        return None;
    }
    let name = file.file_name()?.to_str()?.split('.').next()?;
    let is_name = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    is_name.then(|| name.to_owned())
}

/// The extension file of the module `stem` in `dir`. Of those for several
/// Pythons, the first: which one it loads is for Python to say.
pub(crate) fn file_in(dir: &Path, stem: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let files = entries.flatten().map(|entry| entry.path());
    files
        .filter(|file| name_of(file).as_deref() == Some(stem) && is_module(file, stem))
        .min()
}

/// Whether the library `file` has the module `name`, and is not only one
/// that others load. What mypyc shares between modules is none to document.
fn is_module(file: &Path, name: &str) -> bool {
    if name.ends_with("__mypyc") {
        return false;
    }
    let start = format!("PyInit_{name}");
    let is_start = |at: usize, bytes: &[u8]| {
        let end = bytes.get(at + start.len());
        end.is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_')
    };
    std::fs::read(file).is_ok_and(|bytes| {
        let mut windows = bytes.windows(start.len()).enumerate();
        windows.any(|(at, window)| window == start.as_bytes() && is_start(at, &bytes))
    })
}

/// The text of a native module.
#[derive(Debug, Clone)]
pub(crate) struct Text {
    pub stub: String,
    /// The names of the modules in it.
    pub inner: Vec<String>,
    /// The file it was loaded from.
    pub file: Option<String>,
}

/// Why a native module is not read.
#[derive(Debug, Clone)]
pub(crate) enum Failure {
    /// There is no Python: none is known, or none is wanted.
    NoPython { is_wanted: bool },
    /// Python cannot load it. Whether the settings name that Python.
    NotLoaded { why: String, is_named: bool },
}

impl Failure {
    /// What to say of it, if anything: of the module `name`, which has no
    /// stub if it is `needed`.
    pub fn message(&self, name: &str, needed: bool) -> Option<String> {
        match self {
            Self::NoPython { is_wanted } => (*is_wanted && needed).then(|| {
                format!(
                    "the native module `{name}` has no stub: name a Python that can load it \
                     with the `python` setting, or none with `python = \"\"`"
                )
            }),
            // Python of the environment may have nothing to do with the
            // project; a stub does without.
            Self::NotLoaded { why, is_named } => (*is_named || needed)
                .then(|| format!("cannot load the native module `{name}`: {why}")),
        }
    }
}

/// The native modules read so far, and what reads them.
pub(crate) struct Native {
    runtime: Option<Runtime>,
    is_named: bool,
    is_wanted: bool,
    /// Those the settings name.
    installed: Vec<Vec<String>>,
    read: BTreeMap<Vec<String>, Result<Text, Failure>>,
}

impl Native {
    pub fn new(python: Python, root: &Path, installed: Vec<Vec<String>>) -> Self {
        let is_named = matches!(python, Python::Named(_));
        let is_wanted = python != Python::Off;
        let runtime = match python {
            Python::Named(python) | Python::Own(python) => Some(Runtime::new(python, root)),
            Python::Unknown | Python::Off => None,
        };
        Self {
            runtime,
            is_named,
            is_wanted,
            installed,
            read: BTreeMap::new(),
        }
    }

    pub fn is_installed(&self, path: &[String]) -> bool {
        self.installed.iter().any(|one| one == path)
    }

    /// How to show the module at `path`, if it is an installed one or in
    /// one that is read.
    pub fn locate(&self, path: &[String]) -> Option<String> {
        let is_known = self.is_installed(path) || matches!(self.read.get(path), Some(Ok(_)));
        is_known.then(|| path.join("."))
    }

    /// The text of the module at `path`, imported from `dir` or, without
    /// one, from the environment.
    pub fn text(
        &mut self,
        path: &[String],
        dir: Option<PathBuf>,
        run: &Run,
    ) -> Result<Text, Failure> {
        if let Some(read) = self.read.get(path) {
            return read.clone();
        }
        let is_wanted = self.is_wanted;
        let Some(runtime) = &mut self.runtime else {
            return Err(Failure::NoPython { is_wanted });
        };
        let dirs: Vec<PathBuf> = dir.into_iter().collect();
        match runtime.describe(&path.join("."), &dirs, run) {
            Err(why) => {
                let is_named = self.is_named;
                let failure = Failure::NotLoaded { why, is_named };
                self.read.insert(path.to_vec(), Err(failure));
            }
            Ok(described) => {
                let names: Vec<Vec<String>> = described
                    .modules
                    .iter()
                    .map(|m| m.name.split('.').map(str::to_owned).collect())
                    .collect();
                for (module, name) in described.modules.into_iter().zip(&names) {
                    let inner = names.iter().filter_map(|other| {
                        let (last, within) = other.split_last()?;
                        (within == name).then(|| last.clone())
                    });
                    let text = Text {
                        stub: module.stub,
                        inner: inner.collect(),
                        file: described.file.clone(),
                    };
                    self.read.insert(name.clone(), Ok(text));
                }
            }
        }
        self.read
            .get(path)
            .cloned()
            .unwrap_or(Err(Failure::NoPython { is_wanted: false }))
    }
}
