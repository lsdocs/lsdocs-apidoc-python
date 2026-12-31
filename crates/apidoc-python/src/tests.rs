#![allow(clippy::unwrap_used, clippy::panic)]

mod native;
mod own_names;
mod reexports;
mod signature_links;

use std::path::{Path, PathBuf};

use lsdocs_apidoc::{Item, ItemKind, Visibility};
use lsdocs_apidoc_plugin::{Language, Run};
use lsdocs_plugin_sdk::doctree::{Node, plain_text};
use lsdocs_plugin_sdk::protocol::{InitializeParams, ProjectInfo};
use lsdocs_plugin_sdk::testing::{context_with_parsers, run, run_hooks_in};
use serde_json::json;

use super::{Entry, Python, plugin, signature};

/// A fresh directory with `files` in it.
fn site(label: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lsdocs-py-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

/// What `paths` have, without a Python for native modules.
fn extract_paths(
    paths: &[String],
    root: &Path,
    run: &Run,
) -> Result<super::extract::Found, String> {
    let entries: Vec<Entry> = paths.iter().cloned().map(Entry::Path).collect();
    super::extract::extract(&entries, super::runtime::Python::Unknown, root, run)
}

const INIT: &str = r#""""The *shapes* package.

Use :py:class:`Circle`.
"""

__all__ = ["Circle", "area", "Color", "ORIGIN", "Point"]

from .util import helper

ORIGIN: tuple[int, int] = (0, 0)
"""Where everything starts."""

type Point = tuple[float, float]

hidden = 1


class Color(Enum):
    """Colors."""

    RED = 1
    """Warm."""
    BLUE = 2


class Circle(Shape):
    """A circle.

    Args:
        radius: How big, see :py:func:`area`.
    """

    def __init__(self, radius: float = 1.0, /, *, name: str | None = None) -> None:
        self.radius: float = radius
        self.name = name
        """Its name."""
        self._cache = None

    @property
    def diameter(self) -> float:
        """Twice the radius."""
        return 2 * self.radius

    @classmethod
    def unit(cls) -> "Circle":
        return cls()

    async def grow[T](self, by: T, *more: T, **opts) -> None:
        """Grow it.

        :param by: How much.
        :raises ValueError: If negative.
        """

    def _private(self): ...

    def __repr__(self): ...


def area(shape: Circle) -> float:
    """The area of a :py:class:`~shapes.Circle`."""
"#;

fn extract(files: &[(&str, &str)], paths: &[&str]) -> (Vec<Item>, Vec<String>, Vec<String>) {
    // A directory per call: tests run in parallel.
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = site(&format!("x{n}"), files);
    let found = extract_paths(
        &paths.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>(),
        &dir,
        &Run::detached(),
    )
    .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let problems = found
        .diagnostics
        .iter()
        .map(|d| d.message.clone())
        .collect();
    (found.items, found.files, problems)
}

/// The signature and docstring of each overload of `item`.
fn overloads(item: &Item) -> Vec<(String, Option<&str>)> {
    let shown = |o: &Item| {
        let mut o = o.clone();
        o.path.clone_from(&item.path);
        o.kind = item.kind.clone();
        super::signature(&o)
    };
    item.overloads
        .iter()
        .map(|o| (shown(o), o.docs.as_deref()))
        .collect()
}

#[test]
fn overloads_have_their_signatures_and_docstrings() {
    let over = |ty: &str, doc: &str| format!("@overload\ndef f(x: {ty}):\n    \"\"\"{doc}\"\"\"\n");
    let head = format!(
        "from typing import overload\n{}{}",
        over("int", "Int."),
        over("str", "Str.")
    );
    let each = [
        ("f(x: int)".to_owned(), Some("Int.")),
        ("f(x: str)".to_owned(), Some("Str.")),
    ];
    // In a stub that is all, ...
    let (items, _, _) = extract(&[("m.pyi", &head)], &["m.pyi"]);
    let f = find(&items, "m.f");
    assert_eq!((f.docs.as_deref(), &f.signature), (None, &None));
    assert_eq!(overloads(f), each);
    // ... in a module the implementation introduces them, ...
    let all = format!("{head}def f(x):\n    \"\"\"Any.\"\"\"\n");
    let (items, _, _) = extract(&[("m.py", &all)], &["m.py"]);
    let f = find(&items, "m.f");
    assert_eq!((f.docs.as_deref(), &f.signature), (Some("Any."), &None));
    assert!(!f.docs_map.is_empty());
    assert_eq!(overloads(f), each);
    // ... also of only one, or without a docstring, ...
    let one = format!("{}def f(x):\n    \"\"\"Any.\"\"\"\n", over("int", "Int."));
    let (items, _, _) = extract(&[("m.py", &one)], &["m.py"]);
    let f = find(&items, "m.f");
    assert_eq!(f.docs.as_deref(), Some("Any."));
    assert_eq!(overloads(f), each[..1]);
    let bare = format!("{head}def f(x): ...\n");
    let (items, _, _) = extract(&[("m.py", &bare)], &["m.py"]);
    let f = find(&items, "m.f");
    assert_eq!((f.docs.as_deref(), &f.signature), (None, &None));
    assert_eq!(overloads(f), each);
    // ... and a function defined again is another one.
    for again in [&all, &bare] {
        let again = format!("{again}def f(y):\n    \"\"\"New.\"\"\"\n");
        let (items, _, _) = extract(&[("m.py", &again)], &["m.py"]);
        let f = find(&items, "m.f");
        assert_eq!(f.docs.as_deref(), Some("New."));
        assert!(f.overloads.is_empty() && f.signature.is_some());
    }
    // So are overloads after a plain function.
    let after = format!("def f(y):\n    \"\"\"Old.\"\"\"\n{all}");
    let (items, _, _) = extract(&[("m.py", &after)], &["m.py"]);
    let f = find(&items, "m.f");
    assert_eq!(f.docs.as_deref(), Some("Any."));
    assert_eq!(overloads(f), each);
}

/// A class has the signatures of its constructor, and the attributes of
/// its implementation.
#[test]
fn overloaded_constructors_are_the_classes_overloads() {
    let init = |ty: &str, doc: &str| {
        format!(
            "    @overload\n    def __init__(self, x: {ty}) -> None:\n        \"\"\"{doc}\"\"\"\n"
        )
    };
    let text = |docs: &str| {
        format!(
            "class K(Base):\n    {docs}\n{}{}    def __init__(self, x) -> None:\n        \"\"\"Any.\"\"\"\n        self.x: int = x\n",
            init("int", "Int."),
            init("str", "Str.")
        )
    };
    for (docs, introduction) in [("\"\"\"The class.\"\"\"", "The class."), ("y: int", "Any.")] {
        let (items, _, _) = extract(&[("m.py", &text(docs))], &["m.py"]);
        let k = find(&items, "m.K");
        assert_eq!(k.docs.as_deref(), Some(introduction));
        assert_eq!(
            overloads(k),
            [
                ("class K(x: int)".to_owned(), Some("Int.")),
                ("class K(x: str)".to_owned(), Some("Str.")),
            ]
        );
        find(&items, "m.K.x");
        assert!(k.members.iter().all(|m| m.name() != "__init__"));
    }
}

fn find<'a>(items: &'a [Item], path: &str) -> &'a Item {
    items
        .iter()
        .flat_map(Item::walk)
        .find(|i| i.qualified(".") == path)
        .unwrap_or_else(|| panic!("no {path}"))
}

#[test]
fn extracts_packages_modules_and_members() {
    let (items, files, problems) = extract(
        &[
            ("src/shapes/__init__.py", INIT),
            (
                "src/shapes/util.py",
                "def helper(x):\n    \"\"\"Help.\"\"\"\n",
            ),
            ("src/shapes/_internal.py", "x = 1\n"),
            (
                "src/shapes/geo/__init__.pyi",
                "def dist(a: float, b: float) -> float: ...\n",
            ),
            ("src/shapes/geo/__init__.py", "this is not read\n"),
            (
                "src/shapes/stub.pyi",
                "from typing import overload\n@overload\ndef f(x: int) -> int:\n    \"\"\"Doc.\"\"\"\n@overload\ndef f(x: str) -> str: ...\n",
            ),
            ("src/broken.py", "def f(:\n"),
        ],
        &["src/shapes", "src/broken.py"],
    );
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].starts_with("src/broken.py:1: syntax error"),
        "{problems:?}"
    );
    assert_eq!(
        files,
        [
            "src/shapes/__init__.py",
            "src/shapes/geo/__init__.pyi",
            "src/shapes/stub.pyi",
            "src/shapes/util.py",
            "src/broken.py"
        ]
    );
    let pkg = &items[0];
    assert_eq!(pkg.kind, ItemKind::Package);
    assert!(
        pkg.docs
            .as_deref()
            .unwrap()
            .starts_with("The *shapes* package.")
    );
    let names: Vec<String> = pkg.members.iter().map(|m| m.qualified(".")).collect();
    assert_eq!(
        names,
        [
            "shapes.ORIGIN",
            "shapes.Point",
            "shapes.hidden",
            "shapes.Color",
            "shapes.Circle",
            "shapes.area",
            "shapes.geo",
            "shapes.stub",
            "shapes.util"
        ]
    );
    // `__all__` leaves `hidden` out.
    assert_eq!(
        find(&items, "shapes.hidden").visibility,
        Visibility::Private
    );
    assert_eq!(find(&items, "shapes.area").visibility, Visibility::Public);
    let origin = find(&items, "shapes.ORIGIN");
    assert_eq!(
        (
            origin.kind.clone(),
            origin.construct.as_deref(),
            origin.docs.as_deref()
        ),
        (
            ItemKind::Variable,
            Some("constant"),
            Some("Where everything starts.")
        )
    );
    assert_eq!(signature(origin), "ORIGIN: tuple[int, int] = (0, 0)");
    assert_eq!(
        signature(find(&items, "shapes.Point")),
        "type Point = tuple[float, float]"
    );
    let color = find(&items, "shapes.Color");
    assert_eq!(color.kind, ItemKind::Enum);
    assert_eq!(
        find(&items, "shapes.Color.RED").docs.as_deref(),
        Some("Warm.")
    );
    let circle = find(&items, "shapes.Circle");
    assert_eq!(
        signature(circle),
        "class Circle(radius: float = 1.0, /, *, name: str | None = None)"
    );
    let members: Vec<(&str, Visibility)> = circle
        .members
        .iter()
        .map(|m| (m.name(), m.visibility))
        .collect();
    assert_eq!(
        members,
        [
            ("diameter", Visibility::Public),
            ("unit", Visibility::Public),
            ("grow", Visibility::Public),
            ("_private", Visibility::Private),
            ("__repr__", Visibility::Private),
            ("radius", Visibility::Public),
            ("name", Visibility::Public),
        ]
    );
    assert_eq!(
        signature(find(&items, "shapes.Circle.diameter")),
        "property diameter: float"
    );
    assert_eq!(
        signature(find(&items, "shapes.Circle.unit")),
        "classmethod unit(cls) -> \"Circle\""
    );
    assert_eq!(
        signature(find(&items, "shapes.Circle.grow")),
        "async grow[T](self, by: T, *more: T, **opts) -> None"
    );
    assert_eq!(
        signature(find(&items, "shapes.Circle.radius")),
        "radius: float = radius"
    );
    assert_eq!(
        find(&items, "shapes.Circle.name").docs.as_deref(),
        Some("Its name.")
    );
    // Stubs win over modules.
    assert_eq!(
        signature(find(&items, "shapes.geo.dist")),
        "dist(a: float, b: float) -> float"
    );
    assert_eq!(
        overloads(find(&items, "shapes.stub.f")),
        [
            ("f(x: int) -> int".to_owned(), Some("Doc.")),
            ("f(x: str) -> str".to_owned(), None),
        ]
    );
    assert_eq!(
        find(&items, "shapes.Circle.grow")
            .location
            .as_ref()
            .unwrap()
            .line,
        Some(48)
    );
}

#[tokio::test]
async fn documents_a_package_with_references() {
    let dir = site(
        "plugin",
        &[
            ("src/shapes/__init__.py", INIT),
            (
                "src/shapes/util.py",
                "def helper(x):\n    \"\"\"Help.\"\"\"\n",
            ),
        ],
    );
    let page = ".. py:currentmodule:: shapes\n\nSee :py:func:`area` and :py:meth:`Circle.grow`.\n\n.. py:auto-function:: shapes.util.helper\n\n.. py:auto-module:: shapes\n   :no-members:\n\n.. py:auto-class:: shapes.Circle\n\n.. py:auto-function:: shapes.area\n";
    let plugin = plugin();
    let init = lsdocs_plugin_sdk::Setup::with_settings(
        InitializeParams {
            project: ProjectInfo {
                root: Some(dir.to_string_lossy().into_owned()),
                ..ProjectInfo::default()
            },
            ..InitializeParams::default()
        },
        json!({"paths": ["src/shapes"]}),
    );
    let declared = declared_syntax(&plugin, &init);
    let (guide, diagnostics) = lsdocs_parser_rst::parse("guide.rst", page, None, &declared);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let ctx = context_with_parsers(
        &plugin,
        &init,
        vec![
            lsdocs_parser_rst::plugin(),
            lsdocs_parser_markdown::myst::plugin(),
        ],
    );
    let out = run_hooks_in(&plugin, &ctx, vec![guide]).await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    for (doc, diagnostics) in &out {
        assert!(diagnostics.is_empty(), "{}: {diagnostics:?}", doc.source);
    }
    let sources: Vec<&str> = out.iter().map(|(d, _)| d.source.as_str()).collect();
    assert_eq!(sources, ["guide.rst"]);
    let links = |nodes: &[Node]| -> Vec<String> {
        nodes
            .iter()
            .flat_map(Node::descendants)
            .filter_map(|n| match n {
                Node::Link(l) => Some(format!("{} -> {}", plain_text(&l.children), l.url)),
                _ => None,
            })
            .collect()
    };
    let (guide, _) = &out[0];
    let all = links(&guide.children);
    assert_eq!(
        all[..2],
        [
            "area() -> #py.shapes.area",
            "Circle.grow() -> #py.shapes.Circle.grow"
        ]
    );
    assert!(
        guide
            .descendants()
            .any(|n| matches!(n, Node::CodeBlock(c) if c.value == "helper(x)"))
    );
    let shapes = guide;
    // The package docstring is reStructuredText: emphasis, and a reference.
    assert!(
        shapes
            .descendants()
            .any(|n| matches!(n, Node::Emphasis(e) if plain_text(&e.children) == "shapes"))
    );
    assert!(
        all.contains(&"Circle -> #py.shapes.Circle".to_owned()),
        "{all:?}"
    );
    assert!(
        all.contains(&"area() -> #py.shapes.area".to_owned()),
        "{all:?}"
    );
    // Private members are left out.
    assert!(!shapes.descendants().any(
        |n| matches!(n, Node::Section(s) if s.id.as_deref() == Some("py.shapes.Circle._private"))
    ));
    let text = plain_text(&shapes.children);
    assert!(text.contains("If negative."), "{text}");
}

#[test]
fn hand_written_signatures() {
    let vocabulary = Python.vocabulary();
    let item = Python
        .describe(
            vocabulary.construct("function").unwrap(),
            "send[T](msg: T, /, *, retries=3) -> None",
            &["net".into()],
        )
        .unwrap();
    assert_eq!(item.path, ["net", "send"]);
    assert_eq!(signature(&item), "send[T](msg: T, /, *, retries=3) -> None");
    let missing = extract_paths(&["nope".to_owned()], Path::new("."), &Run::detached()).unwrap();
    assert_eq!(
        missing.diagnostics[0].message,
        "no such file or directory: nope"
    );
}

/// The directives and roles `plugin` defines for `init`, as the parsers
/// take them.
fn declared_syntax(
    plugin: &lsdocs_plugin_sdk::Plugin,
    init: &lsdocs_plugin_sdk::Setup,
) -> lsdocs_plugin_sdk::protocol::Syntax {
    let defines = serde_json::to_value(plugin.capabilities_for(init).defines).unwrap();
    serde_json::from_value(json!({
        "directives": defines["directives"],
        "roles": defines["roles"],
    }))
    .unwrap()
}

#[test]
fn declares_the_python_vocabulary() {
    assert_eq!(Python.vocabulary().problems(), Vec::<String>::new());
    let setup = lsdocs_plugin_sdk::testing::setup(&plugin(), InitializeParams::default());
    let defines = serde_json::to_value(plugin().capabilities_for(&setup).defines).unwrap();
    let names = |items: &serde_json::Value| -> Vec<String> {
        items
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let constructs = [
        "module",
        "class",
        "exception",
        "function",
        "method",
        "class-method",
        "static-method",
        "property",
        "attribute",
        "variable",
        "constant",
        "type-alias",
        "decorator",
    ];
    let mut directives: Vec<String> = constructs
        .iter()
        .flat_map(|c| [c.to_string(), format!("auto-{c}")])
        .collect();
    directives.extend(
        [
            "auto-group",
            "current-module",
            "currentmodule",
            "data",
            "classmethod",
            "staticmethod",
            "automodule",
            "autoclass",
            "autoexception",
            "autofunction",
            "automethod",
            "autoproperty",
            "autoattribute",
            "autodata",
            "autodecorator",
        ]
        .map(String::from),
    );
    let directives: Vec<String> = directives.iter().map(|d| format!("py:{d}")).collect();
    assert_eq!(names(&defines["directives"]), directives);
    assert_eq!(
        names(&defines["roles"]),
        [
            "py:func", "py:class", "py:exc", "py:attr", "py:data", "py:const", "py:mod", "py:type",
            "py:obj", "py:meth",
        ]
    );
    let vocabulary = Python.vocabulary();
    let takes = |role: &str| vocabulary.role(role).unwrap().takes.clone();
    assert_eq!(
        takes("func"),
        ["function", "method", "classmethod", "staticmethod"]
    );
    assert_eq!(takes("meth"), takes("func"));
    assert_eq!(takes("exc"), ["exception", "class"]);
    assert!(takes("obj").is_empty());
}

const METHODS: &str = "class C:\n    @classmethod\n    def m(cls):\n        \"\"\"Make one.\"\"\"\n\n    @staticmethod\n    def s():\n        \"\"\"Static.\"\"\"\n\n    def plain(self):\n        \"\"\"Plain.\"\"\"\n\n\ndef f():\n    \"\"\"F.\"\"\"\n";

/// Runs the plugin over the module `m` (`METHODS`) and the rST page `page`,
/// which has `m` placed after it.
async fn build(page: &str) -> lsdocs_plugin_sdk::testing::TestRun {
    let page = format!("{page}\n.. py:auto-module:: m\n");
    build_files(&[("src/m.py", METHODS)], "src/m.py", &page).await
}

/// Runs the plugin over `files`, documenting `path`, and the rST page
/// `page`.
async fn build_files(
    files: &[(&str, &str)],
    path: &str,
    page: &str,
) -> lsdocs_plugin_sdk::testing::TestRun {
    build_with(files, json!({"paths": [path]}), page).await
}

/// Runs the plugin with `settings` over `files` and the rST page `page`.
async fn build_with(
    files: &[(&str, &str)],
    settings: serde_json::Value,
    page: &str,
) -> lsdocs_plugin_sdk::testing::TestRun {
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = site(&format!("b{n}"), files);
    let plugin = plugin();
    let init = lsdocs_plugin_sdk::Setup::with_settings(
        InitializeParams {
            project: ProjectInfo {
                root: Some(dir.to_string_lossy().into_owned()),
                ..ProjectInfo::default()
            },
            ..InitializeParams::default()
        },
        settings,
    );
    let declared = declared_syntax(&plugin, &init);
    let (doc, diagnostics) = lsdocs_parser_rst::parse("page.rst", page, None, &declared);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let ctx = context_with_parsers(&plugin, &init, vec![lsdocs_parser_rst::plugin()]);
    let out = run(&plugin, &ctx, vec![doc]).await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    out
}

/// The links on the page `build` was given.
fn page_links(out: &lsdocs_plugin_sdk::testing::TestRun) -> Vec<String> {
    let (doc, diagnostics) = &out.documents[0];
    assert_eq!(doc.source, "page.rst");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    doc.descendants()
        .filter_map(|n| match n {
            Node::Link(l) => Some(format!("{} -> {}", plain_text(&l.children), l.url)),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn classmethod_has_its_construct() {
    let (items, _, problems) = extract(&[("src/m.py", METHODS)], &["src/m.py"]);
    assert!(problems.is_empty(), "{problems:?}");
    let construct = |path: &str| find(&items, path).construct.clone();
    assert_eq!(construct("m.C.m").as_deref(), Some("class-method"));
    assert_eq!(construct("m.C.s").as_deref(), Some("static-method"));
    assert_eq!(construct("m.C.plain"), None);
    let out = build("Nothing.\n").await;
    let kinds: Vec<(String, String)> = out
        .entries("link-targets")
        .into_iter()
        .map(|e| {
            (
                e.value["name"].as_str().unwrap().to_owned(),
                e.value["kind"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    for (name, kind) in [
        ("m.C.m", "classmethod"),
        ("m.C.s", "staticmethod"),
        ("m.C.plain", "method"),
        ("m.f", "function"),
    ] {
        assert!(
            kinds.contains(&(name.into(), kind.into())),
            "{name}: {kinds:?}"
        );
    }
}

#[tokio::test]
async fn py_func_resolves_a_method() {
    let out = build(
        ".. py:current-module:: m\n\nSee :py:func:`C.m`, :py:func:`C.s`, :py:func:`C.plain` and :py:func:`f`.\n",
    )
    .await;
    assert_eq!(
        page_links(&out)[..4],
        [
            "C.m() -> #py.m.C.m",
            "C.s() -> #py.m.C.s",
            "C.plain() -> #py.m.C.plain",
            "f() -> #py.m.f",
        ]
    );
}

/// Packages, enums and their members are the constructs Python calls
/// them: modules, classes and attributes.
#[tokio::test]
async fn packages_and_enums_are_python_constructs() {
    let files = [(
        "src/pkg/__init__.py",
        "class Color(Enum):\n    \"\"\"Colors.\"\"\"\n\n    RED = 1\n    \"\"\"Warm.\"\"\"\n",
    )];
    let page = ".. py:current-module:: pkg\n\nSee :py:mod:`pkg`, :py:class:`Color` and :py:attr:`Color.RED`.\n\n.. py:auto-module:: pkg\n   :no-members:\n\n.. py:auto-class:: pkg.Color\n\n.. py:auto-attribute:: pkg.Color.RED\n";
    let out = build_files(&files, "src/pkg", page).await;
    assert_eq!(
        page_links(&out)[..3],
        [
            "pkg -> #py.pkg",
            "Color -> #py.pkg.Color",
            "Color.RED -> #py.pkg.Color.RED",
        ]
    );
    let kinds: Vec<String> = out
        .entries("link-targets")
        .into_iter()
        .map(|e| {
            format!(
                "{} {}",
                e.value["name"].as_str().unwrap(),
                e.value["kind"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(
        kinds,
        ["pkg module", "pkg.Color class", "pkg.Color.RED attribute"]
    );
}

#[tokio::test]
async fn meth_alias_is_func() {
    let roles = |role: &str| {
        format!(
            ".. py:currentmodule:: m\n\nSee :py:{role}:`C.m`, :py:{role}:`C.plain` and :py:{role}:`f`.\n"
        )
    };
    let func = page_links(&build(&roles("func")).await);
    let meth = page_links(&build(&roles("meth")).await);
    assert_eq!(func[..3].len(), 3, "{func:?}");
    assert_eq!(meth, func);
}

#[test]
fn docs_map_points_at_docs_text() {
    let source = "\"\"\"Mod.\"\"\"\n\ndef f():\n    \"\"\"Sum.\n\n    More.\n    \"\"\"\n\nX = 1\nr\"\"\"Raw.\"\"\"\n\nY = 2\n\"a\\tb\"\n\nclass C:\n    def __init__(self):\n        self.z = 1\n        '''Zed.'''\n";
    let (items, _, problems) = extract(&[("src/m.py", source)], &["src/m.py"]);
    assert!(problems.is_empty(), "{problems:?}");
    let at = |path: &str| {
        let item = find(&items, path);
        let docs = item.docs.as_deref().unwrap();
        assert_eq!(item.docs_map.len(), docs.lines().count(), "{path}");
        for (line, span) in docs.lines().zip(&item.docs_map) {
            let [text, end] = span.text.map(|n| n as usize);
            assert_eq!(&docs[text..end], line, "{path}");
            let [start, end] = span.source.map(|n| n as usize);
            assert_eq!(&source[start..end], line, "{path}");
        }
        item.docs_map
            .iter()
            .map(|s| s.source[0])
            .collect::<Vec<_>>()
    };
    assert_eq!(at("m"), [3]);
    assert_eq!(at("m.f").len(), 4);
    assert_eq!(at("m.X").len(), 1);
    assert_eq!(at("m.C.z").len(), 1);
    // An escape: the text isn't the source's, so no line map.
    assert!(find(&items, "m.Y").docs_map.is_empty());
}

/// Python has no constants: an ALL_CAPS module name is a variable by
/// convention, so `py:autodata` takes it and `py:auto-constant` takes
/// only it.
#[tokio::test]
async fn constants_are_variables() {
    let files = [(
        "src/m.py",
        "MAX_SIZE = 10\n\"\"\"Biggest.\"\"\"\n\nsize = 1\n\"\"\"Now.\"\"\"\n",
    )];
    let page = ".. py:current-module:: m\n\nSee :py:data:`MAX_SIZE` and :py:const:`MAX_SIZE`.\n\n.. py:autodata:: m.MAX_SIZE\n\n.. py:auto-constant:: m.MAX_SIZE\n\n.. py:autodata:: m.size\n\n.. py:auto-constant:: m.size\n";
    let out = build_files(&files, "src/m.py", page).await;
    let (doc, diagnostics) = &out.documents[0];
    let messages: Vec<&str> = diagnostics.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(
        messages,
        ["py:auto-constant: \"m.size\" is a variable, not a constant"]
    );
    let links: Vec<String> = doc
        .descendants()
        .filter_map(|n| match n {
            Node::Link(l) => Some(format!("{} -> {}", plain_text(&l.children), l.url)),
            _ => None,
        })
        .collect();
    assert_eq!(
        links[..2],
        ["MAX_SIZE -> #py.m.MAX_SIZE", "MAX_SIZE -> #py.m.MAX_SIZE",]
    );
}

/// The `link-roles` entries other plugins (ext-ref's tests) copy.
#[tokio::test]
async fn link_roles_entries() {
    let out = build("Nothing.\n").await;
    let entries: Vec<serde_json::Value> = out
        .entries("link-roles")
        .into_iter()
        .map(|e| e.value)
        .collect();
    for role in ["func", "meth"] {
        let entry = json!({
            "domain": "py",
            "role": role,
            "kinds": ["function", "method", "classmethod", "staticmethod"],
            "domains": ["py"],
        });
        assert!(entries.contains(&entry), "no {entry} in {entries:#?}");
    }
}

const SPHINX_DOC: &str = "def f(x):\n    \"\"\"Do it.\n\n    :param x: The x.\n    \"\"\"\n";

const NUMPY_DOC: &str = "def f(x):\n    \"\"\"Do it.\n\n    Parameters\n    ----------\n    x : int\n        The x.\n    \"\"\"\n";

/// The text of the page `build_with` was given.
fn page_text(out: &lsdocs_plugin_sdk::testing::TestRun) -> String {
    let (doc, diagnostics) = &out.documents[0];
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    plain_text(&doc.children)
}

#[test]
fn default_style_is_sphinx() {
    assert_eq!(Python.doc_style(), lsdocs_apidoc::DocStyle::Sphinx);
}

#[tokio::test]
async fn sphinx_fields_become_a_parameter_section() {
    let out = build_with(
        &[("src/m.py", SPHINX_DOC)],
        json!({"paths": ["src/m.py"]}),
        ".. py:auto-function:: m.f\n",
    )
    .await;
    let text = page_text(&out);
    assert!(
        text.contains("Parameters") && text.contains("The x."),
        "{text}"
    );
    assert!(!text.contains(":param"), "{text}");
}

#[tokio::test]
async fn paths_take_syntax_tables() {
    let files = [("src/num/m.py", NUMPY_DOC), ("src/plain/m.py", NUMPY_DOC)];
    let page = ".. py:auto-function:: m.f\n";
    // Numpy by the entry: the section is built; elsewhere it stays text.
    let numpy = page_text(
        &build_with(
            &files,
            json!({"paths": [{"path": "src/num/m.py", "doc_style": "numpy"}]}),
            page,
        )
        .await,
    );
    let sphinx = page_text(&build_with(&files, json!({"paths": ["src/num/m.py"]}), page).await);
    assert!(
        numpy.contains("Parameters") && numpy.contains("The x."),
        "{numpy}"
    );
    assert_ne!(numpy, sphinx);
}

#[test]
fn nested_entry_is_no_second_package() {
    let files = [
        ("src/pkg/__init__.py", "\"\"\"Pkg.\"\"\"\n"),
        ("src/pkg/legacy/__init__.py", "\"\"\"Old.\"\"\"\n"),
        ("src/pkg/legacy/old.py", "def g():\n    pass\n"),
    ];
    let paths = ["src/pkg", "src/pkg/legacy"];
    let (items, found, problems) = extract(&files, &paths);
    assert!(problems.is_empty(), "{problems:?}");
    let names: Vec<String> = items
        .iter()
        .flat_map(Item::walk)
        .map(|i| i.qualified("."))
        .collect();
    assert!(names.contains(&"pkg.legacy.old.g".to_owned()), "{names:?}");
    assert!(names.iter().all(|n| !n.starts_with("legacy")), "{names:?}");
    assert_eq!(items.len(), 1);
    // Each file is read once.
    let mut sorted = found.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), found.len(), "{found:?}");
    // The other order, and a spelling that differs.
    let (items, _, _) = extract(&files, &["./src/pkg/legacy/", "src/pkg"]);
    assert_eq!(items.len(), 1);
}

#[tokio::test]
async fn group_tag_is_read_and_removed() {
    let source = "\"\"\"The module.\"\"\"\n\n\ndef scale(x):\n    \"\"\"Scales it.\n\n    :group: Unit helpers\n    :param x: The x.\n    \"\"\"\n\n\ndef other():\n    \"\"\"Another.\"\"\"\n";
    let out = build_with(
        &[("src/m.py", source)],
        json!({"paths": ["src/m.py"], "groups": {"rest": ["m.oth*"]}}),
        ".. py:auto-group:: Unit helpers\n\nBy pattern:\n\n.. py:auto-group:: rest\n",
    )
    .await;
    let text = page_text(&out);
    assert!(
        text.contains("Scales it.") && text.contains("The x."),
        "{text}"
    );
    assert!(!text.contains("group") && !text.contains("Unit"), "{text}");
    let (tagged, by_pattern) = text.split_once("By pattern:").unwrap();
    assert!(!tagged.contains("Another."), "{text}");
    assert!(by_pattern.contains("Another."), "{text}");
    assert!(!by_pattern.contains("Scales it."), "{text}");
}

/// What a new module or package would change.
#[test]
fn looks_for_new_files() {
    let dir = site(
        "looks",
        &[
            ("src/geo/__init__.py", ""),
            ("src/geo/shapes.py", ""),
            ("src/geo/io/__init__.py", ""),
            ("src/geo/io/data/x.txt", ""),
            ("src/geo/_in/__init__.py", ""),
        ],
    );
    let paths = ["src/geo".to_owned(), "src/later".to_owned()];
    let found = extract_paths(&paths, &dir, &Run::detached()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        found.looked_for,
        [
            "src/geo",
            "src/geo/io",
            "src/geo/io/data/__init__.pyi",
            "src/geo/io/data/__init__.py",
            "src/later",
        ]
    );
}

/// What would be read in place of a module that is only read for others:
/// the package of its name, and its stub. One in a directory that is not
/// there is looked for too.
#[test]
fn looks_for_better_sources() {
    let dir = site(
        "better",
        &[
            (
                "geo/__init__.py",
                "from ._in.x import a\nfrom ._no.way import b\nfrom ._st import c\nfrom ._ns import x\nfrom ._pk import y\n",
            ),
            ("geo/_ns/data.txt", ""),
            ("geo/_pk/__init__.pyi", ""),
            ("geo/_in/x.py", "def a(): ...\n"),
            ("geo/_st.pyi", "def c(): ...\n"),
        ],
    );
    let found = extract_paths(&["geo".to_owned()], &dir, &Run::detached()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let all = [found.files, found.looked_for].concat();
    for file in [
        "geo/_in/x/__init__.pyi",
        "geo/_in/x/__init__.py",
        "geo/_in/x.pyi",
        "geo/_in/x.py",
        "geo/_no/way.pyi",
        "geo/_no/way.py",
        "geo/_st/__init__.py",
        "geo/_st.pyi",
        "geo/_ns/x.py",
        "geo/_pk/y.py",
    ] {
        assert!(all.iter().any(|f| f == file), "no {file} in {all:?}");
    }
    // The stub is read, whatever is beside it.
    assert!(!all.iter().any(|f| f == "geo/_st.py"), "{all:?}");
}

#[tokio::test]
async fn generates_pages() {
    let files = [
        ("src/shapes/__init__.py", INIT),
        (
            "src/shapes/util.py",
            "def helper():\n    \"\"\"Helps.\"\"\"\n",
        ),
    ];
    let settings = json!({
        "paths": ["src/shapes"],
        "pages": {"root": "api", "split": "class", "markup": "rst"},
    });
    let out = build_with(
        &files,
        settings,
        "Guide\n=====\n\n:py:class:`shapes.Circle`\n",
    )
    .await;
    assert!(
        out.project_diagnostics.is_empty(),
        "{:?}",
        out.project_diagnostics
    );
    let mut sources: Vec<&str> = Vec::new();
    for (doc, diagnostics) in &out.documents {
        assert!(diagnostics.is_empty(), "{}: {diagnostics:?}", doc.source);
        sources.push(&doc.source);
    }
    assert_eq!(
        sources,
        [
            "page.rst",
            "api/index.rst",
            "api/shapes/index.rst",
            "api/shapes/Point.rst",
            "api/shapes/Color.rst",
            "api/shapes/Circle.rst",
            "api/shapes/util/index.rst",
        ]
    );
    assert_eq!(
        page_links(&out),
        ["shapes.Circle -> api/shapes/Circle.rst#py.shapes.Circle"]
    );
}

/// A name that is public where it is exported shows its overloads there.
#[test]
fn private_overloads_exported_as_public() {
    let source = "from typing import overload\n@overload\ndef _read(x: int):\n    \"\"\"Int.\"\"\"\n@overload\ndef _read(x: str):\n    \"\"\"Str.\"\"\"\ndef _read(x): ...\n\
                  class _Shape:\n    @overload\n    def __init__(self, x: int): ...\n    @overload\n    def __init__(self, x: str): ...\n";
    let init = "from ._impl import _read as read, _Shape as Shape\n";
    let files = [("pkg/__init__.py", init), ("pkg/_impl.py", source)];
    let (mut items, _, _) = extract(&files, &["pkg"]);
    lsdocs_apidoc::retain(&mut items, &|i| i.visibility == Visibility::Public);
    assert_eq!(find(&items, "pkg.read").overloads.len(), 2);
    assert_eq!(find(&items, "pkg.Shape").overloads.len(), 2);
    // Where they are not exported, they are private.
    let (items, _, _) = extract(&[("m.py", source)], &["m.py"]);
    assert_eq!(find(&items, "m._read").visibility, Visibility::Private);
}

/// What says nothing does not replace documented overloads.
#[test]
fn undocumented_definitions_after_overloads() {
    let head = "from typing import overload\n@overload\ndef f(x: int):\n    \"\"\"Int.\"\"\"\n@overload\ndef f(x: str): ...\n";
    for after in [
        "def f(x): ...\nf = cache(f)\n",
        "def f(x): ...\ndef f(x): ...\n",
        "f = g\n",
    ] {
        let (items, _, _) = extract(&[("m.py", &format!("{head}{after}"))], &["m.py"]);
        let f = find(&items, "m.f");
        assert_eq!(f.overloads.len(), 2, "{after}");
        assert_eq!(f.overloads[0].docs.as_deref(), Some("Int."));
    }
}

/// A stub has no implementation, so nothing introduces a class without a
/// docstring.
#[test]
fn overloaded_constructors_of_a_stub() {
    let init = |ty: &str| {
        format!("    @overload\n    def __init__(self, x: {ty}):\n        \"\"\"{ty}.\"\"\"\n")
    };
    let text = format!("class K:\n{}{}", init("int"), init("str"));
    let (items, _, _) = extract(&[("m.pyi", &text)], &["m.pyi"]);
    let k = find(&items, "m.K");
    assert_eq!((k.docs.as_deref(), k.overloads.len()), (None, 2));
}
