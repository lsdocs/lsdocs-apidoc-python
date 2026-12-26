//! Python source to API items, statically (no code runs), with ruff's
//! parser.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use lsdocs_apidoc::marks::plain;
use lsdocs_apidoc::{
    Item, ItemKind, Location, Param, ParamKind, Signature, Visibility, docs_map_of_lines,
};
use lsdocs_apidoc_plugin::Run;
use lsdocs_apidoc_plugin::reexports::{self, Module};
use lsdocs_plugin_sdk::protocol::{Diagnostic, Severity};
use ruff_python_ast::{Expr, Parameters, Stmt, StmtClassDef, StmtFunctionDef, TypeParams};
use ruff_text_size::{Ranged, TextRange};

use crate::imports::{self, All};
use crate::names::Names;
use crate::native::{self, Native};
use crate::runtime::Python;
use crate::{Entry, compare};

/// Values longer than this are cut (`...`) in signatures.
const MAX_VALUE: usize = 80;

/// What extraction found.
#[derive(Debug, Default)]
pub(crate) struct Found {
    pub items: Vec<Item>,
    pub files: Vec<String>,
    /// The directories walked, what is not there yet, and the native
    /// modules beside stubs: a change to one is a reason to extract again.
    pub looked_for: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
}

/// Extracts the packages and modules of `entries` (paths relative to
/// `root`): a directory is a package (its `__init__` and every module below
/// it), a `.py` or `.pyi` file a module, and so is a native one, which
/// `python` loads. A path inside another one documents
/// nothing new (it is there for its settings); a repeated one is read
/// once. A module whose name starts with `_` is only read for what others
/// export of it. Reports progress per file through `run`, and is `Err` once it
/// is cancelled.
pub(crate) fn extract(
    entries: &[Entry],
    python: Python,
    root: &Path,
    run: &Run,
) -> Result<Found, String> {
    let mut paths = Vec::new();
    let mut installed: Vec<Vec<String>> = Vec::new();
    for entry in entries {
        match entry {
            Entry::Path(path) => paths.push(path.clone()),
            Entry::Module(name) => {
                let path = name.split('.').map(str::to_owned).collect();
                if !installed.contains(&path) {
                    installed.push(path);
                }
            }
        }
    }
    let paths = top_level(&paths, root);
    let mut walk = Walk {
        found: Found::default(),
        run,
        total: paths.iter().map(|p| count(&root.join(p))).sum(),
        read: 0,
        modules: Vec::new(),
        parents: Vec::new(),
        roots: BTreeMap::new(),
        native: Native::new(python, root, installed.clone()),
    };
    for path in &paths {
        let full = root.join(path);
        let name = match native::name_of(&full) {
            Some(name) if full.is_file() => name,
            _ => full
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        };
        if full.is_dir() {
            walk.roots
                .entry(name.clone())
                .or_insert((full.clone(), path.clone()));
            package(&full, vec![name], path, None, &mut walk);
        } else if full.is_file() {
            module_file(
                &full,
                vec![name],
                path,
                ItemKind::Module,
                true,
                None,
                &mut walk,
            );
        } else {
            walk.found.looked_for.push(path.clone());
            walk.found.diagnostics.push(problem(
                path,
                None,
                format!("no such file or directory: {path}"),
            ));
        }
        if run.cancelled() {
            return Err("cancelled".into());
        }
    }
    for path in installed {
        // One with a source or a stub is read as that.
        if walk.locate(&path).is_some_and(|(file, ..)| {
            !file.as_os_str().is_empty() && native::name_of(&file).is_none()
        }) || walk.modules.iter().any(|m| m.item.path == path)
        {
            continue;
        }
        let parent = path
            .split_last()
            .and_then(|(_, within)| walk.modules.iter().position(|m| m.item.path == within));
        // As one of the package: only read for what others export of it.
        let is_private = path
            .last()
            .is_some_and(|n| visibility(n) == Visibility::Private);
        let documented = parent.is_none() || !is_private;
        let shown = path.join(".");
        module_file(
            Path::new(""),
            path,
            &shown,
            ItemKind::Module,
            documented,
            parent,
            &mut walk,
        );
        if run.cancelled() {
            return Err("cancelled".into());
        }
    }
    let mut modules = std::mem::take(&mut walk.modules);
    reexports::resolve(&mut modules, &imports::Python, &mut |path| {
        let Some((file, shown, init)) = walk.locate(path) else {
            walk.miss(path);
            return None;
        };
        if walk.found.files.contains(&shown) {
            return None; // Read already, and reported.
        }
        let sources = walk.sources(path);
        let better = sources.into_iter().take_while(|s| *s != shown);
        walk.found.looked_for.extend(better);
        let kind = if init {
            ItemKind::Package
        } else {
            ItemKind::Module
        };
        let had = walk.parents.len();
        let at = module_file(&file, path.to_vec(), &shown, kind, false, None, &mut walk)?;
        // Those in it are asked for on their own.
        walk.modules.truncate(at + 1);
        walk.parents.truncate(had + 1);
        walk.modules.pop()
    });
    if run.cancelled() {
        return Err("cancelled".into());
    }
    // Each into the package it is in: those in it come after it.
    let mut members: Vec<Vec<Item>> = modules.iter().map(|_| Vec::new()).collect();
    // Those only read for others, which have no package here, are last.
    for (i, (module, parent)) in modules.into_iter().zip(walk.parents).enumerate().rev() {
        if !module.documented {
            continue;
        }
        let mut item = module.item;
        item.members.extend(members[i].drain(..).rev());
        match parent {
            Some(parent) => members[parent].push(item),
            None => walk.found.items.push(item),
        }
    }
    walk.found.items.reverse();
    Ok(walk.found)
}

/// The state of one extraction: what is found, and how far it is.
struct Walk<'a> {
    found: Found,
    run: &'a Run,
    /// The Python files there are, and how many are read.
    total: usize,
    read: usize,
    /// The modules read, a package before those in it, and the package
    /// each is in.
    modules: Vec<Module>,
    parents: Vec<Option<usize>>,
    /// The directories of the top-level packages, with how `paths` writes
    /// them.
    roots: BTreeMap<String, (PathBuf, String)>,
    native: Native,
}

impl Walk<'_> {
    /// The text of the native module at `path`, whose file is `file` (none
    /// for one that is installed), and those in it.
    fn describe(&mut self, file: &Path, path: &[String]) -> Result<native::Text, native::Failure> {
        let dir = match self.roots.get(&path[0]) {
            Some((dir, _)) => dir.parent().map(Path::to_owned),
            None => file.parent().map(Path::to_owned),
        };
        let dir = dir.filter(|_| !file.as_os_str().is_empty());
        self.run
            .progress(&format!("Loading `{}`", path.join(".")), None);
        self.native.text(path, dir, self.run)
    }

    /// Adds a module, and returns its number.
    fn add(&mut self, module: Module, parent: Option<usize>) -> usize {
        self.modules.push(module);
        self.parents.push(parent);
        self.modules.len() - 1
    }

    /// Notes where the module at `path`, which is not there, would be: it
    /// is read once it is. What is in a module, or in what was looked for
    /// and has no directory either, is an item.
    fn miss(&mut self, path: &[String]) {
        if let Some((_, within)) = path.split_last() {
            let is_file = matches!(self.locate(within), Some((_, _, false)));
            let dir = within.split_first().and_then(|(first, rest)| {
                let (dir, _) = self.roots.get(first)?;
                Some(rest.iter().fold(dir.clone(), |dir, part| dir.join(part)))
            });
            let is_dir = dir.is_some_and(|dir| dir.is_dir());
            let first = self.sources(within).into_iter().next();
            let missed = first.is_some_and(|f| self.found.files.contains(&f));
            if is_file || missed && !is_dir {
                return;
            }
        }
        let sources = self.sources(path);
        self.found.files.extend(sources);
    }

    /// The files the module at `path` may be, the first of which there is
    /// being the one. What is in no package of `paths` is none.
    fn sources(&self, path: &[String]) -> Vec<String> {
        let Some((first, rest)) = path.split_first() else {
            return Vec::new();
        };
        let Some((stem, within)) = rest.split_last() else {
            return Vec::new();
        };
        let Some((_, shown)) = self.roots.get(first) else {
            return Vec::new();
        };
        let within: String = within.iter().map(|p| format!("/{p}")).collect();
        ["/__init__.pyi", "/__init__.py", ".pyi", ".py"]
            .map(|end| format!("{shown}{within}/{stem}{end}"))
            .to_vec()
    }

    /// The source of the module at `path`, how to show it, and whether it
    /// is a package's.
    fn locate(&self, path: &[String]) -> Option<(PathBuf, String, bool)> {
        let (first, rest) = path.split_first()?;
        let (dir, shown) = self.roots.get(first)?;
        let shown = |dir: &str, file: &Path| {
            let name = file.file_name()?.to_string_lossy().into_owned();
            Some(format!("{shown}{dir}/{name}"))
        };
        let dir_of = |parts: &[String]| parts.iter().map(|p| format!("/{p}")).collect::<String>();
        let package = rest.iter().fold(dir.clone(), |dir, part| dir.join(part));
        if let Some(init) = module_source(&package, "__init__") {
            let shown = shown(&dir_of(rest), &init)?;
            return Some((init, shown, true));
        }
        let (stem, within) = rest.split_last()?;
        let dir = package.parent()?;
        let source = module_source(dir, stem).or_else(|| native::file_in(dir, stem));
        if let Some(source) = source {
            let shown = shown(&dir_of(within), &source)?;
            return Some((source, shown, false));
        }
        self.native
            .locate(path)
            .map(|shown| (PathBuf::new(), shown, false))
    }
}

/// `paths` without those inside a directory another one names (or
/// repeating one), in order. A path that does not exist is kept: it is
/// reported.
fn top_level(paths: &[String], root: &Path) -> Vec<String> {
    let normal: Vec<String> = paths.iter().map(|p| normalise(p)).collect();
    paths
        .iter()
        .enumerate()
        .filter(|(i, _)| {
            let own = &normal[*i];
            !normal.iter().enumerate().any(|(j, other)| {
                let inside = own
                    .strip_prefix(other.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
                    && root.join(other).is_dir();
                inside || (own == other && j < *i)
            })
        })
        .map(|(_, p)| p.clone())
        .collect()
}

/// `path` with `/` separators, without `.` segments or a trailing `/`,
/// and with each `..` folded into the segment before it.
fn normalise(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|p| *p != "..") => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// The Python files `extract` reads at `path`.
fn count(path: &Path) -> usize {
    if path.is_dir() {
        let (init, children) = children(path);
        usize::from(init.is_some())
            + children
                .iter()
                .map(|c| match c {
                    Child::Package(dir, _) => count(dir),
                    Child::Module(..) => 1,
                    Child::Directory(_) => 0,
                })
                .sum::<usize>()
    } else {
        usize::from(path.is_file())
    }
}

/// What a package directory holds besides its `__init__`.
enum Child {
    /// A subpackage: its directory and name.
    Package(PathBuf, String),
    /// A module: its source and stem.
    Module(PathBuf, String),
    /// A directory that is no package without an `__init__`: its name.
    Directory(String),
}

/// The `__init__` source of the package at `dir`, and its subpackages and
/// modules in name order. Names starting with `_` (but not `__`) are left
/// out, so are dot directories, and a `.py` beside a `.pyi`.
fn children(dir: &Path) -> (Option<PathBuf>, Vec<Child>) {
    let init = module_source(dir, "__init__");
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for entry in entries {
        let Some(name) = entry.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if entry.is_dir() {
            let is_package = module_source(&entry, "__init__").is_some();
            if !name.starts_with(['.', '_']) {
                out.push(if is_package {
                    Child::Package(entry, name)
                } else {
                    Child::Directory(name)
                });
            }
            continue;
        }
        let Some(stem) = name
            .strip_suffix(".pyi")
            .or_else(|| name.strip_suffix(".py"))
            .map(str::to_owned)
            .or_else(|| native::name_of(&entry))
        else {
            continue;
        };
        if stem == "__init__"
            || stem.starts_with('_') && !stem.starts_with("__")
            || !seen.insert(stem.clone())
        {
            continue;
        }
        if let Some(source) = module_source(dir, &stem).or_else(|| native::file_in(dir, &stem)) {
            out.push(Child::Module(source, stem));
        }
    }
    (init, out)
}

fn problem(file: &str, line: Option<u32>, message: String) -> Diagnostic {
    Diagnostic {
        severity: Severity::Warning,
        message: match line {
            Some(line) => format!("{file}:{line}: {message}"),
            None => message,
        },
        code: Some("apidoc-python".into()),
        ..Diagnostic::default()
    }
}

/// The module source for `stem` in `dir`: the stub if there is one.
fn module_source(dir: &Path, stem: &str) -> Option<PathBuf> {
    ["pyi", "py"]
        .iter()
        .map(|ext| dir.join(format!("{stem}.{ext}")))
        .find(|p| p.is_file())
}

/// A package directory: its `__init__` as the package's own module, and
/// its modules and subpackages. `parent` is the package it is in.
fn package(
    dir: &Path,
    path: Vec<String>,
    shown: &str,
    parent: Option<usize>,
    walk: &mut Walk,
) -> Option<()> {
    walk.found.looked_for.push(shown.to_owned());
    let (init, children) = children(dir);
    let own = match init {
        Some(init) => {
            let shown = format!("{shown}/{}", init.file_name()?.to_string_lossy());
            module_file(
                &init,
                path.clone(),
                &shown,
                ItemKind::Package,
                true,
                parent,
                walk,
            )?
        }
        None => {
            let mut item = Item::new(ItemKind::Package, path.clone());
            item.construct = Some("module".to_owned());
            walk.add(
                Module {
                    item,
                    all: None,
                    whole: None,
                    documented: true,
                    imports: Vec::new(),
                },
                parent,
            )
        }
    };
    for child in children {
        let mut sub = path.clone();
        match child {
            Child::Package(entry, name) => {
                let shown = format!("{shown}/{name}");
                sub.push(name);
                package(&entry, sub, &shown, Some(own), walk);
            }
            Child::Directory(name) => {
                let files = ["pyi", "py"].map(|e| format!("{shown}/{name}/__init__.{e}"));
                walk.found.looked_for.extend(files);
            }
            Child::Module(source, stem) => {
                sub.push(stem);
                let shown = format!("{shown}/{}", source.file_name()?.to_string_lossy());
                module_file(
                    &source,
                    sub,
                    &shown,
                    ItemKind::Module,
                    true,
                    Some(own),
                    walk,
                );
            }
        }
    }
    Some(())
}

/// Reads one module file, and returns its number among those read.
/// `documented` is whether it is documented itself, and `parent` the
/// package it is in.
fn module_file(
    file: &Path,
    path: Vec<String>,
    shown: &str,
    kind: ItemKind,
    documented: bool,
    parent: Option<usize>,
    walk: &mut Walk,
) -> Option<usize> {
    if walk.run.cancelled() {
        return None;
    }
    walk.read += 1;
    if let Some(percent) = (walk.read * 100).checked_div(walk.total) {
        walk.run
            .progress("Reading Python files", u8::try_from(percent.min(100)).ok());
    }
    let is_installed = file.as_os_str().is_empty();
    if !is_installed {
        walk.found.files.push(shown.to_owned());
    }
    if is_installed || native::name_of(file).is_some() {
        return native_module(file, path, shown, documented, parent, walk);
    }
    let source = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) => {
            let message = format!("cannot read: {e}");
            walk.found.diagnostics.push(problem(shown, None, message));
            return None;
        }
    };
    let is_stub = file.extension().is_some_and(|e| e == "pyi");
    let mut module = match read_module(&source, shown, Place::File, kind, &path, is_stub) {
        Ok(module) => module,
        Err((line, message)) => {
            let message = format!("syntax error: {message}");
            walk.found
                .diagnostics
                .push(problem(shown, Some(line), message));
            return None;
        }
    };
    if is_stub {
        with_native(&mut module.item, file, shown, walk);
    }
    module.documented = documented;
    Some(walk.add(module, parent))
}

/// Reads the native module in `file` (empty for an installed one), and those
/// in it; as [`module_file`].
fn native_module(
    file: &Path,
    path: Vec<String>,
    shown: &str,
    documented: bool,
    parent: Option<usize>,
    walk: &mut Walk,
) -> Option<usize> {
    let text = match walk.describe(file, &path) {
        Ok(text) => text,
        Err(failure) => {
            if let Some(message) = failure.message(&path.join("."), true) {
                walk.found.diagnostics.push(problem(shown, None, message));
            }
            return None;
        }
    };
    walk.found.looked_for.extend(text.file.clone());
    let place = match file.as_os_str().is_empty() {
        true => Place::Nowhere,
        false => Place::Native,
    };
    // Of the files for several Pythons, the one that is loaded.
    let loaded = text.file.as_deref().and_then(|f| Path::new(f).file_name());
    let shown = &match (shown.rsplit_once('/'), loaded) {
        (Some((dir, _)), Some(loaded)) if place == Place::Native => {
            format!("{dir}/{}", loaded.to_string_lossy())
        }
        _ => shown.to_owned(),
    };
    let read = read_module(&text.stub, shown, place, ItemKind::Module, &path, true);
    let mut module = match read {
        Ok(module) => module,
        Err((line, message)) => {
            let message = format!(
                "the description of `{}` cannot be read, line {line}: {message}",
                path.join(".")
            );
            walk.found.diagnostics.push(problem(shown, None, message));
            return None;
        }
    };
    module.documented = documented;
    let at = walk.add(module, parent);
    for name in text.inner {
        let mut inner = path.clone();
        let is_private = visibility(&name) == Visibility::Private;
        inner.push(name);
        native_module(
            file,
            inner,
            shown,
            documented && !is_private,
            Some(at),
            walk,
        );
    }
    Some(at)
}

/// Adds to `item`, of the stub `file`, the docstrings it lacks and its
/// native module has, if there is one that is as the stub says.
fn with_native(item: &mut Item, file: &Path, shown: &str, walk: &mut Walk) {
    let path = item.path.clone();
    let beside = file
        .file_stem()
        .and_then(|stem| native::file_in(file.parent()?, &stem.to_string_lossy()));
    let source = match beside {
        Some(beside) => {
            if let (Some((dir, _)), Some(name)) = (shown.rsplit_once('/'), beside.file_name()) {
                let shown = format!("{dir}/{}", name.to_string_lossy());
                walk.found.looked_for.push(shown);
            }
            beside
        }
        None if walk.native.is_installed(&path) => PathBuf::new(),
        None => return,
    };
    let name = path.join(".");
    let text = match walk.describe(&source, &path) {
        Ok(text) => text,
        Err(failure) => {
            if let Some(message) = failure.message(&name, false) {
                walk.found.diagnostics.push(problem(shown, None, message));
            }
            return;
        }
    };
    walk.found.looked_for.extend(text.file.clone());
    let kind = item.kind.clone();
    let read = read_module(&text.stub, shown, Place::Native, kind, &path, true);
    let native = match read {
        Ok(native) => native,
        Err((line, message)) => {
            let message =
                format!("the description of `{name}` cannot be read, line {line}: {message}");
            walk.found.diagnostics.push(problem(shown, None, message));
            return;
        }
    };
    let others: Vec<String> = native
        .imports
        .iter()
        .filter_map(|i| i.name.clone())
        .collect();
    let differences = compare::differences(item, &native.item, &others);
    if differences.is_empty() {
        compare::add_docs(item, &native.item);
        return;
    }
    const SHOWN: usize = 5;
    let mut listed = differences[..differences.len().min(SHOWN)].join("; ");
    if differences.len() > SHOWN {
        listed.push_str(&format!("; and {} more", differences.len() - SHOWN));
    }
    walk.found.diagnostics.push(problem(
        shown,
        None,
        format!("the native module `{name}` is not as this stub says, and is left out: {listed}"),
    ));
}

/// Reads the module at `path` from its `source`, or says on which line what
/// is wrong with it.
fn read_module(
    source: &str,
    shown: &str,
    place: Place,
    kind: ItemKind,
    path: &[String],
    stub: bool,
) -> Result<Module, (u32, String)> {
    let parsed = ruff_python_parser::parse_module(source)
        .map_err(|e| (line_of(source, e.location), e.error.to_string()))?;
    let cx = Cx {
        source,
        file: shown,
        place,
        names: RefCell::default(),
    };
    let body = &parsed.syntax().body;
    let init = kind == ItemKind::Package;
    let mut item = Item::new(kind, path.to_vec());
    if init {
        // A package is a module, to Python.
        item.construct = Some("module".to_owned());
    }
    cx.set_docs(&mut item, doc_of(body.first()));
    item.location = (place != Place::Nowhere).then(|| Location {
        file: shown.to_owned(),
        line: None,
    });
    let all = All::read(body);
    item.members = cx.body(body, path, Scope::Module);
    cx.names.borrow().link(&mut item);
    if let Some(all) = &all {
        for member in &mut item.members {
            if !all.open && !all.names.contains(member.name()) {
                member.visibility = Visibility::Private;
            }
        }
    }
    let imports = imports::Reader {
        cx: &cx,
        path,
        init,
        stub,
        all: all.as_ref(),
    }
    .read(body);
    let all = all.and_then(|all| all.of_star(&imports));
    Ok(Module {
        item,
        all,
        whole: None,
        documented: true,
        imports,
    })
}

/// Where the text of a module is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// A source file.
    File,
    /// What a native module in a file is described as.
    Native,
    /// That of an installed one, which has no file in the project.
    Nowhere,
}

/// The decorator of a function whose parameters Python does not know.
const UNKNOWN: &str = "__unknown_signature__";

/// The line (from 1) of `range`'s start.
fn line_of(source: &str, range: TextRange) -> u32 {
    let at = usize::from(range.start()).min(source.len());
    let line = source[..at].bytes().filter(|b| *b == b'\n').count() + 1;
    u32::try_from(line).unwrap_or(u32::MAX)
}

/// A docstring: a string literal statement.
fn doc_of(stmt: Option<&Stmt>) -> Option<&Expr> {
    match stmt? {
        Stmt::Expr(e) if matches!(&*e.value, Expr::StringLiteral(_)) => Some(&e.value),
        _ => None,
    }
}

/// Where each line of docstring `value` starts in `source`, for a single
/// literal whose lines are the source's own (no escapes, no implicit
/// concatenation); empty otherwise, as the text isn't the source's.
fn lines_of(source: &str, expr: &Expr, value: &str) -> Vec<u32> {
    let Expr::StringLiteral(s) = expr else {
        return Vec::new();
    };
    let mut parts = s.value.iter();
    let (Some(part), None) = (parts.next(), parts.next()) else {
        return Vec::new();
    };
    let (start, end) = (
        usize::from(part.range().start()),
        usize::from(part.range().end()),
    );
    let Some(text) = source.get(start..end) else {
        return Vec::new();
    };
    let unprefixed = text.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let quote = if unprefixed.starts_with("\"\"\"") || unprefixed.starts_with("'''") {
        3
    } else {
        1
    };
    let open = text.len() - unprefixed.len() + quote;
    let Some(content) = text.get(open..text.len().saturating_sub(quote)) else {
        return Vec::new();
    };
    let mut at = start + open;
    let mut out = Vec::new();
    let mut source_lines = content.split('\n');
    for line in value.split('\n') {
        let Some(original) = source_lines.next() else {
            return Vec::new();
        };
        let trim = |l: &str| l.strip_suffix('\r').unwrap_or(l).to_owned();
        let Ok(offset) = u32::try_from(at) else {
            return Vec::new();
        };
        if trim(original) != trim(line) {
            return Vec::new();
        }
        out.push(offset);
        at += original.len() + 1;
    }
    if source_lines.next().is_some() {
        return Vec::new();
    }
    // `str::lines` drops a final empty line: so does the map.
    out.truncate(value.lines().count());
    out
}

pub(crate) fn string(expr: &Expr) -> Option<String> {
    match expr {
        Expr::StringLiteral(s) => Some(s.value.to_str().to_owned()),
        _ => None,
    }
}

/// What a body belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    Module,
    Class,
    /// An enum class: its assignments are variants.
    Enum,
}

pub(crate) struct Cx<'a> {
    source: &'a str,
    file: &'a str,
    place: Place,
    names: RefCell<Names>,
}

/// The visibility a name has by Python's conventions: `_name` is
/// private, `__dunder__` public.
pub(crate) fn visibility(name: &str) -> Visibility {
    if name.starts_with('_') && !(name.starts_with("__") && name.ends_with("__")) {
        Visibility::Private
    } else {
        Visibility::Public
    }
}

impl Cx<'_> {
    fn text(&self, node: &impl Ranged) -> String {
        self.source[node.range()].to_owned()
    }

    /// A type's text, with the names in it marked.
    fn ty(&self, expr: &Expr) -> String {
        self.names.borrow_mut().marked(self.source, expr)
    }

    /// [`Self::ty`], or [`Self::short`] if that cuts it.
    fn short_ty(&self, expr: &Expr) -> String {
        let marked = flat(&self.ty(expr));
        let short = self.short(expr);
        if plain(&marked) == short {
            marked
        } else {
            short
        }
    }

    /// The type parameters `params`, with the names in them marked.
    fn generics(&self, params: Option<&TypeParams>) -> Vec<String> {
        let mut names = self.names.borrow_mut();
        let params = params.into_iter().flat_map(|p| p.iter());
        params.map(|p| names.marked_param(self.source, p)).collect()
    }

    /// An expression's text, cut if long (for values).
    fn short(&self, node: &impl Ranged) -> String {
        let flat = flat(&self.text(node));
        if flat.chars().count() > MAX_VALUE {
            let cut: String = flat.chars().take(MAX_VALUE).collect();
            format!("{cut}...")
        } else {
            flat
        }
    }

    /// Sets `item`'s docs to docstring `doc`, with where its lines are.
    fn set_docs(&self, item: &mut Item, doc: Option<&Expr>) {
        item.docs = doc.and_then(string);
        item.docs_map = match (doc, &item.docs) {
            (Some(doc), Some(text)) if self.place == Place::File => {
                docs_map_of_lines(text, &lines_of(self.source, doc, text))
            }
            _ => Vec::new(),
        };
    }

    pub(crate) fn location(&self, node: &impl Ranged) -> Option<Location> {
        let is_source = self.place == Place::File;
        (self.place != Place::Nowhere).then(|| Location {
            file: self.file.to_owned(),
            line: is_source.then(|| line_of(self.source, node.range())),
        })
    }

    /// The items a body defines.
    fn body(&self, body: &[Stmt], path: &[String], scope: Scope) -> Vec<Item> {
        let mut items: Vec<Item> = Vec::new();
        // The paths whose item is an overload, so far.
        let mut overloads: HashSet<Vec<String>> = HashSet::new();
        for (i, stmt) in body.iter().enumerate() {
            // A string right after an assignment documents it (Sphinx's
            // attribute docstrings).
            let next_doc = doc_of(body.get(i + 1));
            let made = match stmt {
                Stmt::FunctionDef(f) => Some(self.function(f, path, scope)),
                Stmt::ClassDef(c) => Some(self.class(c, path)),
                Stmt::AnnAssign(a) => match &*a.target {
                    Expr::Name(name) => {
                        let kind = if self.text(&*a.annotation).ends_with("TypeAlias") {
                            ItemKind::TypeAlias
                        } else {
                            data_kind(scope)
                        };
                        let mut item = self.named(kind.clone(), path, name.id.as_str(), stmt);
                        if kind == ItemKind::TypeAlias {
                            item.ty = a.value.as_ref().map(|v| self.short_ty(v));
                        } else {
                            item.ty = Some(self.ty(&a.annotation));
                            item.value = a.value.as_ref().map(|v| self.short(&**v));
                        }
                        self.set_docs(&mut item, next_doc);
                        Some(item)
                    }
                    _ => None,
                },
                Stmt::Assign(a) => match a.targets.as_slice() {
                    [Expr::Name(name)] if name.id.as_str() != "__all__" => {
                        let mut item = self.named(data_kind(scope), path, name.id.as_str(), stmt);
                        item.value = Some(self.short(&*a.value));
                        self.set_docs(&mut item, next_doc);
                        Some(item)
                    }
                    _ => None,
                },
                Stmt::TypeAlias(t) => match &*t.name {
                    Expr::Name(name) => {
                        let mut item =
                            self.named(ItemKind::TypeAlias, path, name.id.as_str(), stmt);
                        let params = t.type_params.as_deref();
                        self.names.borrow_mut().enter(params, None);
                        item.ty = Some(self.short_ty(&t.value));
                        if params.is_some() {
                            item.signature = Some(Signature {
                                generics: self.generics(params),
                                ..Signature::default()
                            });
                        }
                        self.names.borrow_mut().leave();
                        self.set_docs(&mut item, next_doc);
                        Some(item)
                    }
                    _ => None,
                },
                _ => None,
            };
            let Some(item) = made else {
                continue;
            };
            // A later definition replaces an earlier one, but overloads are
            // one item, which their implementation introduces.
            let overload = is_overload(stmt);
            let path = item.path.clone();
            match items.iter_mut().find(|i| i.path == path) {
                Some(existing) if overload => {
                    if overloads.insert(path) {
                        // After a definition: the function defined again.
                        *existing = item;
                    } else {
                        existing.add_overload(item);
                    }
                }
                Some(existing) if overloads.remove(&path) && item.kind.is_callable() => {
                    let mut declared = std::mem::replace(existing, item);
                    existing.signature = None;
                    existing.overloads = if declared.overloads.is_empty() {
                        vec![declared]
                    } else {
                        std::mem::take(&mut declared.overloads)
                    };
                }
                Some(existing) if is_documented(existing) && !is_documented(&item) => {}
                Some(existing) => *existing = item,
                None => {
                    items.push(item);
                    if overload {
                        overloads.insert(path);
                    }
                }
            }
        }
        // Whether they are shown goes by the name they are exported as,
        // which is for the item to say.
        for item in &mut items {
            for overload in &mut item.overloads {
                overload.visibility = Visibility::Public;
            }
        }
        items
    }

    fn named(&self, kind: ItemKind, path: &[String], name: &str, node: &impl Ranged) -> Item {
        let mut full = path.to_vec();
        full.push(name.to_owned());
        // Python calls an enum a class, and its members attributes. It
        // has no constants: an ALL_CAPS module variable is one by
        // convention, a variable all the same.
        let construct = match kind {
            ItemKind::Enum => Some("class"),
            ItemKind::Variant => Some("attribute"),
            ItemKind::Variable if is_constant(name) => Some("constant"),
            ItemKind::Variable => Some("variable"),
            _ => None,
        };
        let mut item = Item::new(kind, full);
        item.construct = construct.map(str::to_owned);
        item.visibility = visibility(name);
        item.location = self.location(node);
        item
    }

    fn decorators(&self, f: &StmtFunctionDef) -> Vec<String> {
        f.decorator_list
            .iter()
            .map(|d| self.text(&d.expression))
            .collect()
    }

    fn function(&self, f: &StmtFunctionDef, path: &[String], scope: Scope) -> Item {
        let decorators = self.decorators(f);
        let has = |name: &str| {
            decorators
                .iter()
                .any(|d| d == name || d.ends_with(&format!(".{name}")))
        };
        let in_class = scope != Scope::Module;
        let kind = if in_class && (has("property") || has("cached_property")) {
            ItemKind::Property
        } else if in_class {
            ItemKind::Method
        } else {
            ItemKind::Function
        };
        let mut item = self.named(kind.clone(), path, f.name.as_str(), f);
        self.set_docs(&mut item, doc_of(f.body.first()));
        if kind == ItemKind::Property {
            item.ty = f.returns.as_ref().map(|r| self.ty(r));
            return item;
        }
        let mut modifiers = Vec::new();
        if f.is_async {
            modifiers.push("async".to_owned());
        }
        for special in ["classmethod", "staticmethod", "abstractmethod"] {
            if has(special) {
                modifiers.push(special.to_owned());
            }
        }
        if in_class {
            item.construct = if has("classmethod") {
                Some("class-method".to_owned())
            } else if has("staticmethod") {
                Some("static-method".to_owned())
            } else {
                None
            };
        }
        let receiver = in_class && !has("staticmethod");
        let type_params = f.type_params.as_deref();
        self.names.borrow_mut().enter(type_params, None);
        item.signature = Some(Signature {
            generics: self.generics(type_params),
            params: match has(UNKNOWN) {
                true => vec![compare::unknown()],
                false => self.params(&f.parameters, receiver),
            },
            returns: f.returns.as_ref().map(|r| self.ty(r)),
            modifiers,
            ..Signature::default()
        });
        self.names.borrow_mut().leave();
        let other: Vec<String> = decorators
            .into_iter()
            .filter(|d| {
                ![
                    "classmethod",
                    "staticmethod",
                    "abstractmethod",
                    "overload",
                    UNKNOWN,
                ]
                .contains(&d.as_str())
            })
            .collect();
        if !other.is_empty() {
            item.extra.insert("decorators".into(), other.join(", "));
        }
        item
    }

    fn params(&self, p: &Parameters, receiver: bool) -> Vec<Param> {
        let mut out = Vec::new();
        let with_default = |p: &ruff_python_ast::ParameterWithDefault, kind: ParamKind| Param {
            name: p.parameter.name.as_str().to_owned(),
            ty: p.parameter.annotation.as_ref().map(|a| self.ty(a)),
            default: p.default.as_ref().map(|d| self.short(&**d)),
            kind,
        };
        for a in &p.posonlyargs {
            out.push(with_default(a, ParamKind::PositionalOnly));
        }
        for a in &p.args {
            out.push(with_default(a, ParamKind::Normal));
        }
        if let Some(v) = &p.vararg {
            out.push(Param {
                name: v.name.as_str().to_owned(),
                ty: v.annotation.as_ref().map(|a| self.ty(a)),
                default: None,
                kind: ParamKind::Variadic,
            });
        }
        for a in &p.kwonlyargs {
            out.push(with_default(a, ParamKind::KeywordOnly));
        }
        if let Some(k) = &p.kwarg {
            out.push(Param {
                name: k.name.as_str().to_owned(),
                ty: k.annotation.as_ref().map(|a| self.ty(a)),
                default: None,
                kind: ParamKind::KeywordVariadic,
            });
        }
        if receiver && let Some(first) = out.first_mut() {
            first.kind = ParamKind::Receiver;
        }
        out
    }

    fn class(&self, c: &StmtClassDef, path: &[String]) -> Item {
        let type_params = c.type_params.as_deref();
        self.names.borrow_mut().enter(type_params, None);
        let arguments = c.arguments.as_deref();
        let bases = arguments.map(|a| &*a.args).unwrap_or_default();
        let is_enum = bases
            .iter()
            .map(|b| self.text(b))
            .any(|b| b.ends_with("Enum") || b.ends_with("Flag"));
        let kind = if is_enum {
            ItemKind::Enum
        } else {
            ItemKind::Class
        };
        let mut item = self.named(kind, path, c.name.as_str(), c);
        self.set_docs(&mut item, doc_of(c.body.first()));
        item.bases = bases.iter().map(|b| self.ty(b)).collect();
        let mut generics = self.generics(type_params);
        self.names.borrow_mut().leave();
        self.names.borrow_mut().enter(type_params, Some(&item.path));
        let scope = if is_enum { Scope::Enum } else { Scope::Class };
        let mut members = self.body(&c.body, &item.path, scope);
        // The constructor's parameters are the class's signature, and its
        // `self.x: T` assignments (documented ones too) its fields.
        let init = c.body.iter().rev().find_map(|s| match s {
            Stmt::FunctionDef(f) if f.name.as_str() == "__init__" => Some(f),
            _ => None,
        });
        if let Some(init) = init {
            let is_unknown = self.decorators(init).iter().any(|d| d == UNKNOWN);
            let mut params = match is_unknown {
                true => vec![compare::unknown()],
                false => self.params(&init.parameters, true),
            };
            params.retain(|p| p.kind != ParamKind::Receiver);
            item.signature = Some(Signature {
                generics: std::mem::take(&mut generics),
                params,
                ..Signature::default()
            });
            for (i, stmt) in init.body.iter().enumerate() {
                let (target, ty, value) = match stmt {
                    Stmt::AnnAssign(a) => (
                        &*a.target,
                        Some(self.ty(&a.annotation)),
                        a.value.as_ref().map(|v| self.short(&**v)),
                    ),
                    Stmt::Assign(a) if a.targets.len() == 1 => (&a.targets[0], None, None),
                    _ => continue,
                };
                let Expr::Attribute(attr) = target else {
                    continue;
                };
                if !matches!(&*attr.value, Expr::Name(n) if n.id.as_str() == "self") {
                    continue;
                }
                let doc = doc_of(init.body.get(i + 1));
                // Annotated or documented ones only, as autodoc does.
                if ty.is_none() && doc.is_none() {
                    continue;
                }
                let name = attr.attr.as_str();
                if members.iter().any(|m| m.name() == name) {
                    continue;
                }
                let mut field = self.named(ItemKind::Field, &item.path, name, stmt);
                field.ty = ty;
                field.value = value;
                self.set_docs(&mut field, doc);
                members.push(field);
            }
        }
        self.names.borrow_mut().leave();
        let constructor = members.iter().position(|m| m.name() == "__init__");
        if let Some(constructor) = constructor.map(|at| members.remove(at)) {
            if item.docs.is_none() {
                item.docs = constructor.docs;
                item.docs_map = constructor.docs_map;
            }
            let generics = item.signature.as_ref().map(|s| s.generics.clone());
            let generics = generics.unwrap_or_default();
            if !constructor.overloads.is_empty() {
                item.signature = None;
            }
            for mut overload in constructor.overloads {
                // Shown as the class.
                overload.kind = item.kind.clone();
                overload.construct.clone_from(&item.construct);
                overload.path.clone_from(&item.path);
                overload.bases.clone_from(&item.bases);
                if let Some(signature) = &mut overload.signature {
                    signature.generics.clone_from(&generics);
                    signature.params.retain(|p| p.kind != ParamKind::Receiver);
                    signature.returns = None;
                }
                item.overloads.push(overload);
            }
        }
        if !generics.is_empty() {
            item.signature = Some(Signature {
                generics,
                ..Signature::default()
            });
        }
        // Other special methods are private unless documented.
        for member in &mut members {
            let name = member.name().to_owned();
            if name.starts_with("__") && name.ends_with("__") && !is_documented(member) {
                member.visibility = Visibility::Private;
            }
        }
        item.members = members;
        item
    }
}

/// `text` with whitespace runs (newlines too) made single spaces.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn data_kind(scope: Scope) -> ItemKind {
    match scope {
        Scope::Enum => ItemKind::Variant,
        Scope::Class => ItemKind::Field,
        Scope::Module => ItemKind::Variable,
    }
}

/// Whether `name` is a constant's by Python's convention: ALL_CAPS.
fn is_constant(name: &str) -> bool {
    name.chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Whether `item` or an overload of it has a docstring.
fn is_documented(item: &Item) -> bool {
    item.declarations().any(|one| one.docs.is_some())
}

fn is_overload(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::FunctionDef(f) => f.decorator_list.iter().any(|d| match &d.expression {
            Expr::Name(n) => n.id.as_str() == "overload",
            Expr::Attribute(a) => a.attr.as_str() == "overload",
            _ => false,
        }),
        _ => false,
    }
}
