//! What a module imports, and which of it it exports: `__all__`, and the
//! conventions for a module without one.

use std::collections::BTreeSet;

use lsdocs_apidoc::{Item, Visibility};
use lsdocs_apidoc_plugin::reexports::{Import, Reexports};
use ruff_python_ast::{Expr, Stmt, StmtImportFrom};

use crate::extract::{Cx, visibility};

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
    pub all: Option<&'a BTreeSet<String>>,
}

impl Reader<'_> {
    /// The imports in `body`, the module's.
    pub fn read(&self, body: &[Stmt]) -> Vec<Import> {
        let mut out = Vec::new();
        self.body(body, false, &mut out);
        let Some(all) = self.all else {
            return out;
        };
        // What `__all__` has of `from x import *`.
        let mut named = Vec::new();
        for import in out.iter().filter(|i| i.name.is_none()) {
            for name in all {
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
                    exported: self.all.is_none() && (self.stub || self.own(&from) && !typing),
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
            return all.contains(name);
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

    /// Exporting a name makes it public, by the convention for names.
    fn visibility(&self, _item: &Item, name: &str) -> Visibility {
        visibility(name)
    }

    fn in_all(&self, name: &str) -> bool {
        visibility(name) == Visibility::Public
    }
}
