//! What modules export of each other.

use std::path::Path;

use lsdocs_apidoc::{Item, Visibility};
use lsdocs_apidoc_plugin::{Language, Run};
use serde_json::json;

use super::super::{Python, signature};
use super::site;

/// Extracts the package `pkg` of `files`: its public items, each with what
/// it is a re-export of, the files read, and the problems.
fn extract(label: &str, files: &[(&str, &str)]) -> (Vec<String>, Vec<String>, Vec<String>) {
    let dir = site(&format!("reexports-{label}"), files);
    let found = items(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    let mut out = Vec::new();
    for item in &found.items {
        list(item, &mut out);
    }
    let problems = found.diagnostics.into_iter().map(|d| d.message).collect();
    (out, found.files, problems)
}

fn items(dir: &Path) -> lsdocs_apidoc_plugin::Extracted {
    Python
        .extract(&json!({"paths": ["pkg"]}), dir, &Run::detached())
        .unwrap()
}

fn list(item: &Item, out: &mut Vec<String>) {
    if item.visibility != Visibility::Public {
        return;
    }
    out.push(match &item.reexport_of {
        Some(of) => format!(
            "{} -> {}: {}",
            item.qualified("."),
            of.join("."),
            signature(item)
        ),
        None => item.qualified("."),
    });
    for member in &item.members {
        list(member, out);
    }
}

#[test]
fn all_says_what_is_exported() {
    let (items, files, problems) = extract(
        "all",
        &[
            (
                "pkg/__init__.py",
                "from pathlib import Path\nfrom ._impl import Circle, unused\nfrom .shapes import Square as Box\n\
                 from . import _native, shapes, _tools as tools\nfrom ._more import *\nimport pkg.shapes as sh\n\
                 __all__ = [\"Path\", \"Circle\", \"Box\", \"shapes\", \"tools\", \"sh\", \"extra\"]\n__all__ += [\"later\"]\ndef later(): ...\n",
            ),
            (
                "pkg/_impl.py",
                "from ._deep import Circle\ndef unused(): ...\n",
            ),
            ("pkg/_deep.py", "class Circle:\n    def area(self): ...\n"),
            ("pkg/_more.py", "def extra(): ...\ndef left(): ...\n"),
            ("pkg/_tools/__init__.py", "from .saw import cut\n"),
            ("pkg/_tools/saw.py", "def cut(): ...\n"),
            ("pkg/_unread.py", "syntax error\n"),
            ("pkg/shapes.py", "class Square: ...\n"),
        ],
    );
    assert_eq!(
        items,
        [
            "pkg",
            "pkg.later",
            "pkg.Path -> pathlib.Path: from pathlib import Path",
            "pkg.Circle",
            "pkg.Circle.area",
            "pkg.Box -> pkg.shapes.Square: from pkg.shapes import Square as Box",
            "pkg.tools",
            "pkg.tools.cut",
            "pkg.sh -> pkg.shapes: import pkg.shapes as sh",
            "pkg.extra",
            "pkg.shapes",
            "pkg.shapes.Square",
        ]
    );
    assert_eq!(problems, Vec::<String>::new());
    let mut files = files;
    files.sort();
    assert_eq!(
        files,
        [
            "pkg/__init__.py",
            "pkg/_deep.py",
            "pkg/_impl.py",
            "pkg/_more.py",
            "pkg/_tools/__init__.py",
            "pkg/_tools/saw.py",
            "pkg/shapes.py"
        ]
    );
}

/// Without `__all__`, by convention.
#[test]
fn conventions_say_what_is_exported() {
    let (items, _, _) = extract(
        "conventions",
        &[
            (
                "pkg/__init__.py",
                "from __future__ import annotations\nimport os\nfrom typing import Any\nfrom os import sep as sep\n\
                 from ._impl import A, _hidden\nfrom pkg._impl import B\nif TYPE_CHECKING:\n    from ._impl import C\n\
                 try:\n    from ._native import fast\nexcept ImportError:\n    from ._impl import fast\n",
            ),
            (
                "pkg/_impl.py",
                "class A: ...\nclass B: ...\nclass C: ...\ndef fast(): ...\ndef _hidden(): ...\n",
            ),
            // A module that is no package only uses what it imports.
            ("pkg/use.py", "from ._impl import A\nfrom pkg import B\n"),
            (
                "pkg/sub/__init__.py",
                "from .._impl import A\nfrom .a import *\n",
            ),
            ("pkg/sub/a.py", "from .._impl import B\nx = 1\n_y = 2\n"),
        ],
    );
    assert_eq!(
        items,
        [
            "pkg",
            "pkg.sep -> os.sep: from os import sep",
            "pkg.A",
            "pkg.B",
            "pkg.fast",
            "pkg.sub",
            "pkg.sub.x -> pkg.sub.a.x: from pkg.sub.a import x",
            "pkg.sub.a",
            "pkg.sub.a.x",
            "pkg.use",
        ]
    );
}

/// In a stub, only `x as x`, `*` and `__all__` export (PEP 484).
#[test]
fn stubs_say_what_is_exported() {
    let (items, _, _) = extract(
        "stubs",
        &[
            (
                "pkg/__init__.pyi",
                "from ._impl import A\nfrom ._impl import B as B\nfrom ._more import *\n",
            ),
            ("pkg/_impl.pyi", "class A: ...\nclass B: ...\n"),
            ("pkg/_more.pyi", "class C: ...\n"),
        ],
    );
    assert_eq!(items, ["pkg", "pkg.B", "pkg.C"]);
}

/// An item keeps its docstring's place, in the file it is in.
#[test]
fn hidden_items_are_located() {
    let dir = site(
        "reexports-located",
        &[
            ("pkg/__init__.py", "from ._impl import f\n"),
            ("pkg/_impl.py", "\ndef f():\n    \"\"\"Does it.\"\"\"\n"),
        ],
    );
    let found = items(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    let f = &found.items[0].members[0];
    assert_eq!(f.path, ["pkg", "f"]);
    assert_eq!(f.docs.as_deref(), Some("Does it."));
    let at = f.location.as_ref().unwrap();
    assert_eq!((at.file.as_str(), at.line), ("pkg/_impl.py", Some(2)));
    assert!(!f.docs_map.is_empty());
}
