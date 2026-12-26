//! First-party plugin documenting Python APIs from their source code.
//!
//! Reads Python packages and modules statically, with ruff's parser (no
//! code runs, nothing is imported), and documents them with the API
//! framework (`lsdocs-apidoc-plugin`): the `py` domain's directives and
//! roles, which place items in hand-written pages, and references between
//! them.
//!
//! ```toml
//! [[plugins]]
//! name = "python"
//! builtin = "apidoc-python"
//! ```
//!
//! with its settings in `.config/lsdocs/python/settings.toml`:
//!
//! ```toml
//! paths = ["src/mypkg"]
//! ```
//!
//! - **Paths** (relative to the project directory): a table entry
//!   (`{ path = "src/pkg", doc_style = "numpy" }`) sets the syntax of the
//!   docstrings under it; an entry inside a directory another names
//!   documents nothing new. A directory is a package
//!   (`__init__.py`, its modules and subpackages; those whose names start
//!   with `_` are only read for what others export of them), a `.py` or `.pyi` file a module. A stub (`.pyi`) is read
//!   instead of the module next to it.
//! - **What is documented:** modules, classes (an `Enum` subclass is an
//!   enum, its assignments variants), functions and methods (async,
//!   `classmethod`, `staticmethod`), `@overload`s with the signature and
//!   the docstring of each (their implementation's docstring introduces
//!   them),
//!   properties, module and class variables (upper-case names are
//!   constants) with the docstring after them, `self.x` attributes
//!   assigned in `__init__` with an annotation or a docstring, and type
//!   aliases (`type X = ...`, `X: TypeAlias = ...`). A class's signature
//!   is its `__init__`'s; overloads of that are the class's.
//! - **Private items:** names starting with `_` (but not `__dunder__`
//!   ones), names a module's `__all__` leaves out, and undocumented
//!   special methods. The `private` option shows them.
//! - **Re-exports:** an item has every public name it is exported as.
//!   `pkg.Context`, imported in `pkg/__init__.py` from `pkg/_native.pyi`,
//!   is documented as that; `pkg.Square`, from the public module
//!   `pkg.shapes`, is `pkg.shapes.Square`, which both names lead to. A
//!   module exports the imports in its `__all__` (lists of strings, and
//!   `_impl.__all__` of a module it imports); without one, or besides
//!   what cannot be read of it, those
//!   written `import x as x` or `from m import x as x`, and in an
//!   `__init__.py` those from its own package. A stub without `__all__`
//!   exports only `x as x` and `from m import *`. What is imported under
//!   `if TYPE_CHECKING:` is exported by `__all__` or `x as x` only.
//! - **Docstrings** are reStructuredText in the Sphinx style by default
//!   (`doc_format = "md"` for Markdown; `doc_style = "google"` or
//!   `"numpy"` for those sections, plugin-wide or on a `paths` entry).
//! - **Groups:** `:group: name` on a line of its own in a docstring puts
//!   the item in a group, which `py:auto-group` places.
//! - **The `py` domain:** each construct has a describe directive
//!   (`py:<construct>`, documenting one by hand) and an auto directive
//!   (`py:auto-<construct>`, placing the generated documentation of the
//!   item named): `module`, `class`, `exception`, `function`, `method`,
//!   `class-method`, `static-method`, `property`, `attribute`, `variable`,
//!   `constant`, `type-alias`, `decorator`. A `py:module` without content
//!   is the current module until the next; `py:current-module` sets it
//!   without documenting anything. Roles: `py:func` (functions and
//!   methods of every kind), `py:class` and `py:exc` (classes and
//!   exceptions), `py:attr` (attributes and properties), `py:data`
//!   (variables and constants), `py:const` (variables, constants and
//!   attributes), `py:mod`, `py:type` (type aliases), `py:obj`
//!   (anything). Sphinx's names are aliases: `py:meth` for `py:func`,
//!   `py:currentmodule`, `py:data` (the directive, for `py:variable`),
//!   `py:classmethod`, `py:staticmethod`, and `py:automodule`,
//!   `py:autoclass`, ..., `py:autodata` (for `py:auto-variable`). Packages are modules, enums
//!   classes and their members attributes; ALL_CAPS module variables
//!   are constants (variables still: `py:auto-variable` takes them);
//!   `@classmethod` and `@staticmethod` methods are class and static
//!   methods.
//!
//! Settings: `paths` and those of the framework (`private`, `primary`,
//! `doc_format`, `doc_style`, `groups`, `auto_directive_defaults`).

mod extract;
mod imports;
mod names;
#[cfg(test)]
mod tests;

use std::path::Path;

use lsdocs_apidoc::{DocStyle, Item, ItemKind, ParamKind};
use lsdocs_apidoc_plugin::{
    Alias, Construct, Extracted, Language, RoleDecl, Run, ScopeKind, Vocabulary, default_describe,
};
use lsdocs_plugin_sdk::Plugin;
use serde_json::Value;

/// The plugin, as registered with the host.
pub fn plugin() -> Plugin {
    lsdocs_apidoc_plugin::plugin(Python, env!("CARGO_PKG_VERSION"))
}

/// The paths of the `paths` setting: each a string, or a table with a
/// `path` (and the syntax keys, which the framework reads).
fn paths(options: &Value) -> Result<Vec<String>, String> {
    const MESSAGE: &str =
        "`paths` must be a list of paths or `{ path, doc_format, doc_style }` tables";
    let Some(entries) = options.get("paths") else {
        return Err("the `paths` option is missing".into());
    };
    entries
        .as_array()
        .ok_or(MESSAGE)?
        .iter()
        .map(|entry| match entry {
            Value::String(path) => Ok(path.clone()),
            Value::Object(table) => table
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| format!("{MESSAGE}: an entry has no `path`")),
            _ => Err(MESSAGE.to_owned()),
        })
        .collect()
}

/// Python.
#[derive(Debug, Clone, Copy, Default)]
pub struct Python;

impl Language for Python {
    fn domain(&self) -> &str {
        "py"
    }

    fn name(&self) -> &str {
        "Python"
    }

    fn code_language(&self) -> &str {
        "python"
    }

    fn settings(&self) -> &[(&str, lsdocs_plugin_sdk::config::Kind)] {
        use lsdocs_plugin_sdk::config::Kind;
        &[("paths", Kind::Array)]
    }

    fn doc_format(&self) -> &str {
        "rst"
    }

    fn doc_style(&self) -> DocStyle {
        DocStyle::Sphinx
    }

    fn extract(&self, options: &Value, root: &Path, run: &Run) -> Result<Extracted, String> {
        let paths = paths(options)?;
        let found = extract::extract(&paths, root, run)?;
        Ok(Extracted {
            items: found.items,
            files: [found.files, found.looked_for].concat(),
            diagnostics: found.diagnostics,
            ..Extracted::default()
        })
    }

    fn cache_key(&self) -> String {
        "1".to_owned()
    }

    fn signature(&self, item: &Item) -> String {
        signature(item)
    }

    fn reexports_are_names(&self) -> bool {
        true
    }

    fn vocabulary(&self) -> Vocabulary {
        use ItemKind::*;
        let construct = Construct::new;
        Vocabulary {
            constructs: vec![
                construct("module", Module, "module").scope(ScopeKind::Names),
                construct("class", Class, "class"),
                construct("exception", Class, "exception"),
                construct("function", Function, "function"),
                construct("method", Method, "method"),
                construct("class-method", Method, "classmethod"),
                construct("static-method", Method, "staticmethod"),
                construct("property", Property, "property"),
                construct("attribute", Field, "attribute"),
                construct("variable", Variable, "data"),
                construct("constant", Variable, "data"),
                construct("type-alias", TypeAlias, "type"),
                construct("decorator", Function, "function"),
            ],
            scope_directive: Some("current-module".into()),
            roles: vec![
                RoleDecl::new(
                    "func",
                    &["function", "method", "classmethod", "staticmethod"],
                ),
                RoleDecl::new("class", &["class", "exception"]),
                RoleDecl::new("exc", &["exception", "class"]),
                RoleDecl::new("attr", &["attribute", "property"]),
                RoleDecl::new("data", &["data"]),
                RoleDecl::new("const", &["data", "attribute"]),
                RoleDecl::new("mod", &["module"]),
                RoleDecl::new("type", &["type"]),
                RoleDecl::new("obj", &[]),
            ],
            aliases: [
                ("currentmodule", "current-module"),
                ("data", "variable"),
                ("classmethod", "class-method"),
                ("staticmethod", "static-method"),
                ("automodule", "auto-module"),
                ("autoclass", "auto-class"),
                ("autoexception", "auto-exception"),
                ("autofunction", "auto-function"),
                ("automethod", "auto-method"),
                ("autoproperty", "auto-property"),
                ("autoattribute", "auto-attribute"),
                ("autodata", "auto-variable"),
                ("autodecorator", "auto-decorator"),
            ]
            .into_iter()
            .map(|(name, canonical)| Alias::directive(name, canonical))
            .chain([Alias::role("meth", "func")])
            .collect(),
            domain_alias: None,
            fallback: Vec::new(),
        }
    }

    fn describe(&self, construct: &Construct, signature: &str, scope: &[String]) -> Option<Item> {
        // Python's generics are in brackets: `f[T](x: T)`.
        let signature = match signature.find('[') {
            Some(open)
                if signature[..open]
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '.') =>
            {
                let close = signature[open..].find(']').map(|i| open + i)?;
                format!(
                    "{}<{}>{}",
                    &signature[..open],
                    &signature[open + 1..close],
                    &signature[close + 1..]
                )
            }
            _ => signature.to_owned(),
        };
        let mut item = default_describe(construct.kind.clone(), &signature, scope, ".")?;
        item.construct = Some(construct.name.clone());
        // Parameter kinds from `/` and `*`, which the generic reading drops.
        if let Some(sig) = &mut item.signature
            && let Some(open) = signature.find('(')
        {
            let mut depth = 0;
            let mut parts = vec![String::new()];
            for c in signature[open + 1..].chars() {
                match c {
                    '(' | '[' | '{' => depth += 1,
                    ')' if depth == 0 => break,
                    ')' | ']' | '}' => depth -= 1,
                    ',' if depth == 0 => {
                        parts.push(String::new());
                        continue;
                    }
                    _ => {}
                }
                if let Some(last) = parts.last_mut() {
                    last.push(c);
                }
            }
            let marks: Vec<&str> = parts
                .iter()
                .map(|p| p.trim())
                .filter(|p| !p.is_empty())
                .collect();
            let slash = marks.iter().position(|p| *p == "/");
            let star = marks
                .iter()
                .position(|p| *p == "*" || (p.starts_with('*') && !p.starts_with("**")));
            let mut index = 0;
            for (at, mark) in marks.iter().enumerate() {
                if *mark == "/" || *mark == "*" {
                    continue;
                }
                if let Some(param) = sig.params.get_mut(index) {
                    if slash.is_some_and(|s| at < s) && param.kind == ParamKind::Normal {
                        param.kind = ParamKind::PositionalOnly;
                    } else if star.is_some_and(|s| at > s) && param.kind == ParamKind::Normal {
                        param.kind = ParamKind::KeywordOnly;
                    }
                }
                index += 1;
            }
        }
        Some(item)
    }
}

/// A Python signature: `async classmethod name[T](a: int = 1, /, b, *,
/// c) -> R`, `class Name[T](Base)`, `name: T = value`, `type X = int`.
pub fn signature(item: &Item) -> String {
    let name = item.name();
    let generics = item
        .signature
        .as_ref()
        .filter(|s| !s.generics.is_empty())
        .map(|s| format!("[{}]", s.generics.join(", ")))
        .unwrap_or_default();
    let data = |prefix: &str| {
        let mut out = format!("{prefix}{name}");
        if let Some(ty) = &item.ty {
            out.push_str(": ");
            out.push_str(ty);
        }
        if let Some(value) = &item.value {
            out.push_str(" = ");
            out.push_str(value);
        }
        out
    };
    match &item.kind {
        kind if kind.is_module() => format!("{} {}", kind.label(), item.qualified(".")),
        ItemKind::Class | ItemKind::Enum => {
            let mut out = format!("class {name}{generics}");
            let params = item
                .signature
                .as_ref()
                .map(|s| params(&s.params))
                .filter(|p| !p.is_empty());
            match params {
                Some(params) => out.push_str(&format!("({params})")),
                None if !item.bases.is_empty() => {
                    out.push_str(&format!("({})", item.bases.join(", ")))
                }
                None => {}
            }
            out
        }
        ItemKind::Function | ItemKind::Method => {
            let sig = item.signature.clone().unwrap_or_default();
            let mut out = String::new();
            for modifier in &sig.modifiers {
                out.push_str(modifier);
                out.push(' ');
            }
            out.push_str(name);
            out.push_str(&generics);
            out.push('(');
            out.push_str(&params(&sig.params));
            out.push(')');
            if let Some(returns) = &sig.returns {
                out.push_str(" -> ");
                out.push_str(returns);
            }
            out
        }
        ItemKind::Property => data("property "),
        ItemKind::TypeAlias => match &item.ty {
            Some(ty) => format!("type {name}{generics} = {ty}"),
            None => format!("type {name}{generics}"),
        },
        _ if item.reexport_of.is_some() => item
            .signature
            .as_ref()
            .and_then(|s| s.text.clone())
            .unwrap_or_default(),
        _ => data(""),
    }
}

/// Parameters with Python's `/` and `*` markers.
fn params(params: &[lsdocs_apidoc::Param]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut positional_only = false;
    let mut starred = false;
    for p in params {
        if positional_only && p.kind != ParamKind::PositionalOnly && p.kind != ParamKind::Receiver {
            out.push("/".into());
            positional_only = false;
        }
        if p.kind == ParamKind::PositionalOnly {
            positional_only = true;
        }
        if p.kind == ParamKind::KeywordOnly && !starred {
            out.push("*".into());
            starred = true;
        }
        let mut text = match p.kind {
            ParamKind::Variadic => {
                starred = true;
                format!("*{}", p.name)
            }
            ParamKind::KeywordVariadic => format!("**{}", p.name),
            _ => p.name.clone(),
        };
        if let Some(ty) = &p.ty {
            text.push_str(": ");
            text.push_str(ty);
        }
        if let Some(default) = &p.default {
            text.push_str(if p.ty.is_some() { " = " } else { "=" });
            text.push_str(default);
        }
        out.push(text);
    }
    if positional_only {
        out.push("/".into());
    }
    out.join(", ")
}
