//! What a module imports, and which of it it exports: `__all__`, and the
//! conventions for a module without one.

use std::collections::BTreeSet;

use lsdocs_apidoc::{Item, Visibility};
use lsdocs_apidoc_plugin::reexports::{Import, Reexports};
use ruff_python_ast::{Expr, Operator, Stmt, StmtImportFrom};

use crate::extract::{Cx, string, visibility};

/// A module's `__all__`.
#[derive(Debug, Default)]
pub(crate) struct All {
    /// The names it has.
    pub names: BTreeSet<String>,
    /// The modules whose `__all__` it has too, by their names here.
    others: BTreeSet<String>,
    /// Whether it has more, that cannot be read: what the conventions
    /// export is then exported too.
    pub open: bool,
}

impl All {
    /// The one of the module `body`: `__all__ = [...]` (or a tuple), with
    /// what `+=`, `extend` and `append` add.
    pub fn read(body: &[Stmt]) -> Option<Self> {
        let mut all = None;
        Self::read_in(body, &mut all);
        all
    }

    fn read_in(body: &[Stmt], out: &mut Option<Self>) {
        for stmt in body {
            match stmt {
                Stmt::Assign(a) if a.targets.iter().any(is_all) => {
                    let mut all = Self::default();
                    all.add(&a.value);
                    *out = Some(all);
                }
                Stmt::AnnAssign(a) if is_all(&a.target) => {
                    if let Some(value) = &a.value {
                        let mut all = Self::default();
                        all.add(value);
                        *out = Some(all);
                    }
                }
                Stmt::AugAssign(a) if is_all(&a.target) => {
                    out.get_or_insert_default().add(&a.value);
                }
                Stmt::Expr(e) => {
                    let Expr::Call(call) = &*e.value else {
                        continue;
                    };
                    let Expr::Attribute(method) = &*call.func else {
                        continue;
                    };
                    let [value] = &*call.arguments.args else {
                        continue;
                    };
                    if !is_all(&method.value) {
                        continue;
                    }
                    let all = out.get_or_insert_default();
                    match (method.attr.as_str(), string(value)) {
                        ("append", Some(name)) => {
                            all.names.insert(name);
                        }
                        ("extend", _) => all.add(value),
                        ("append", None) => all.open = true,
                        _ => {}
                    }
                }
                Stmt::If(i) => {
                    Self::read_in(&i.body, out);
                    for clause in &i.elif_else_clauses {
                        Self::read_in(&clause.body, out);
                    }
                }
                Stmt::Try(t) => {
                    Self::read_in(&t.body, out);
                    Self::read_in(&t.orelse, out);
                }
                _ => {}
            }
        }
    }

    /// Adds the names of `value`, a list of them.
    fn add(&mut self, value: &Expr) {
        let elements: &[Expr] = match value {
            Expr::List(l) => &l.elts,
            Expr::Tuple(t) => &t.elts,
            Expr::BinOp(b) if b.op == Operator::Add => {
                self.add(&b.left);
                self.add(&b.right);
                return;
            }
            Expr::Attribute(a) if a.attr.as_str() == "__all__" => {
                match &*a.value {
                    Expr::Name(n) => {
                        self.others.insert(n.id.as_str().to_owned());
                    }
                    Expr::Attribute(module) => {
                        self.others.insert(module.attr.as_str().to_owned());
                    }
                    _ => self.open = true,
                }
                return;
            }
            Expr::Name(_) if is_all(value) => return,
            _ => {
                self.open = true;
                return;
            }
        };
        for element in elements {
            match element {
                Expr::Starred(s) => self.add(&s.value),
                _ => match string(element) {
                    Some(name) => {
                        self.names.insert(name);
                    }
                    None => self.open = true,
                },
            }
        }
    }

    /// The names `*` takes, if they are known: `None` for one with those
    /// of other modules.
    pub fn of_star(self, imports: &[Import]) -> Option<BTreeSet<String>> {
        let mut names = self.names;
        if self.open {
            return None;
        }
        if !self.others.is_empty() {
            if imports.iter().any(|i| i.exported && i.name.is_none()) {
                return None;
            }
            let exported = imports.iter().filter(|i| i.exported);
            names.extend(exported.filter_map(|i| i.name.clone()));
        }
        Some(names)
    }
}

fn is_all(target: &Expr) -> bool {
    matches!(target, Expr::Name(n) if n.id.as_str() == "__all__")
}

/// The module whose imports are read.
pub(crate) struct Reader<'a> {
    pub cx: &'a Cx<'a>,
    /// Its path.
    pub path: &'a [String],
    /// Whether it is a package's `__init__`.
    pub init: bool,
    /// Whether it is a stub (`.pyi`).
    pub stub: bool,
    /// Its `__all__`.
    pub all: Option<&'a All>,
}

impl Reader<'_> {
    /// The imports in `body`, the module's.
    pub fn read(&self, body: &[Stmt]) -> Vec<Import> {
        let mut out = Vec::new();
        self.body(body, false, &mut out);
        let Some(all) = self.all else {
            return out;
        };
        // Those of the modules whose `__all__` it has.
        let modules: Vec<Vec<String>> = out
            .iter()
            .filter_map(|import| {
                let mut module = import.from.clone();
                let name = match (&import.name, &import.item) {
                    (Some(name), Some(item)) => {
                        module.push(item.clone());
                        name
                    }
                    (Some(name), None) => name,
                    (None, _) => module.last()?,
                };
                all.others.contains(name).then_some(module)
            })
            .collect();
        for import in &mut out {
            let public = import
                .name
                .as_ref()
                .is_none_or(|name| visibility(name) == Visibility::Public);
            import.exported |= public && modules.contains(&import.from);
        }
        // What `__all__` has of `from x import *`.
        let mut named = Vec::new();
        for import in out.iter().filter(|i| i.name.is_none()) {
            for name in &all.names {
                if !out.iter().any(|i| i.name.as_ref() == Some(name)) {
                    named.push(Import {
                        name: Some(name.clone()),
                        item: Some(name.clone()),
                        exported: true,
                        ..import.clone()
                    });
                }
            }
        }
        out.extend(named);
        out
    }

    fn body(&self, body: &[Stmt], typing: bool, out: &mut Vec<Import>) {
        for stmt in body {
            match stmt {
                Stmt::ImportFrom(i) => self.import_from(i, typing, out),
                Stmt::Import(i) => {
                    for alias in &i.names {
                        // `import a.b` is `a`: what `a` is for, not a name
                        // of its own.
                        let Some(name) = &alias.asname else { continue };
                        let from = parts(alias.name.as_str());
                        out.push(Import {
                            exported: self.exports(
                                name.as_str(),
                                Some(alias.name.as_str()),
                                &from,
                                typing,
                            ),
                            name: Some(name.as_str().to_owned()),
                            written: from.join("."),
                            from,
                            item: None,
                            location: self.cx.location(i),
                        });
                    }
                }
                Stmt::If(i) => {
                    self.body(&i.body, typing || is_type_checking(&i.test), out);
                    for clause in &i.elif_else_clauses {
                        self.body(&clause.body, typing, out);
                    }
                }
                Stmt::Try(t) => {
                    self.body(&t.body, typing, out);
                    for handler in &t.handlers {
                        let ruff_python_ast::ExceptHandler::ExceptHandler(h) = handler;
                        self.body(&h.body, typing, out);
                    }
                    self.body(&t.orelse, typing, out);
                    self.body(&t.finalbody, typing, out);
                }
                _ => {}
            }
        }
    }

    fn import_from(&self, i: &StmtImportFrom, typing: bool, out: &mut Vec<Import>) {
        let mut from = Vec::new();
        if i.level > 0 {
            // `.` is the package: the module itself, or what holds it.
            let up = i.level as usize - usize::from(self.init);
            let Some(depth) = self.path.len().checked_sub(up).filter(|d| *d > 0) else {
                return; // Above what is read.
            };
            from.extend_from_slice(&self.path[..depth]);
        }
        from.extend(i.module.iter().flat_map(|m| parts(m.as_str())));
        for alias in &i.names {
            let item = alias.name.as_str();
            let location = self.cx.location(i);
            if item == "*" {
                out.push(Import {
                    name: None,
                    exported: self.all.is_none_or(|all| all.open)
                        && (self.stub || self.own(&from) && !typing),
                    written: from.join("."),
                    from: from.clone(),
                    item: None,
                    location,
                });
                continue;
            }
            let name = alias.asname.as_ref().map_or(item, |n| n.as_str());
            let written = alias.asname.as_ref().map(|_| item);
            out.push(Import {
                exported: self.exports(name, written, &from, typing),
                name: Some(name.to_owned()),
                written: from.join("."),
                from: from.clone(),
                item: Some(item.to_owned()),
                location,
            });
        }
    }

    /// Whether the module exports what it imports as `name`: what `__all__`
    /// has, or else `x as x`, and in an `__init__` what is of the package.
    /// `written` is the name before `as`, if there is one.
    fn exports(&self, name: &str, written: Option<&str>, from: &[String], typing: bool) -> bool {
        if let Some(all) = self.all {
            if all.names.contains(name) {
                return true;
            }
            if !all.open {
                return false;
            }
        }
        visibility(name) == Visibility::Public
            && (written == Some(name) || !self.stub && !typing && self.own(from))
    }

    /// Whether the module is an `__init__`, and `from` is in its package.
    fn own(&self, from: &[String]) -> bool {
        self.init && from.starts_with(self.path)
    }
}

fn parts(name: &str) -> Vec<String> {
    name.split('.').map(str::to_owned).collect()
}

/// Whether `test` is `TYPE_CHECKING`, or `typing.TYPE_CHECKING`.
fn is_type_checking(test: &Expr) -> bool {
    match test {
        Expr::Name(n) => n.id.as_str() == "TYPE_CHECKING",
        Expr::Attribute(a) => a.attr.as_str() == "TYPE_CHECKING",
        _ => false,
    }
}

/// How Python writes and names re-exports.
pub(crate) struct Python;

impl Reexports for Python {
    fn text(&self, name: &str, module: &str, item: Option<&str>) -> String {
        let (mut text, own) = match item {
            Some(item) => (format!("from {module} import {item}"), item),
            None => (format!("import {module}"), module),
        };
        if own != name {
            text.push_str(" as ");
            text.push_str(name);
        }
        text
    }

    /// The signature starts with the name: what is after it moves.
    fn rename(&self, item: &mut Item, name: &str) {
        let old = item.name().len();
        for one in std::iter::once(&mut item.signature)
            .chain(item.overloads.iter_mut().map(|o| &mut o.signature))
            .flatten()
        {
            for at in one.links.iter_mut().flat_map(|l| &mut l.at) {
                let moved = *at as usize + name.len() - old;
                *at = u32::try_from(moved).unwrap_or(u32::MAX);
            }
        }
    }

    /// Exporting a name makes it public, by the convention for names.
    fn visibility(&self, _item: &Item, name: &str) -> Visibility {
        visibility(name)
    }

    fn in_all(&self, name: &str) -> bool {
        !name.starts_with('_')
    }
}
