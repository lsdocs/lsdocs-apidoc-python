//! The links of the types that signatures name.

#![allow(clippy::unwrap_used, clippy::panic)]

use lsdocs_apidoc::Item;
use lsdocs_plugin_sdk::doctree::{Node, plain_text};

use super::super::signature;
use super::{build_files, extract, find};

/// The links of `item`: names in its signature as shown, and targets.
fn links_of(item: &Item) -> Vec<String> {
    let text = signature(item);
    let links = item.signature.iter().flat_map(|s| &s.links);
    links
        .map(|l| {
            let name = &text[l.at[0] as usize..l.at[1] as usize];
            format!("{name}: {} {}", l.role, l.target.join("."))
        })
        .collect()
}

fn links(items: &[Item], path: &str) -> Vec<String> {
    links_of(find(items, path))
}

fn items(files: &[(&str, &str)], paths: &[&str]) -> Vec<Item> {
    let (items, _, problems) = extract(files, paths);
    assert!(problems.is_empty(), "{problems:?}");
    items
}

const SHAPES: &str = r#"
import typing as t
import collections.abc
from typing import Annotated, Literal, overload

type Pair[A, B: Point] = tuple[A, B, Pair]
Alias: t.TypeAlias = "list[Point] | None"
ORIGIN: Point = Point(0, 0)

class Point: ...

class Base[T]:
    """A base."""

class Circle[T: Point](Base[T], Mixin, metaclass=Meta):
    center: "Point"
    Point: Point = None

    class Inner:
        def back(self) -> "Circle[Inner]": ...

    def __init__(self, at: Point, *rest: Base["Point"], by: int = Point.x, **more: t.Any) -> None:
        self.inner: Inner = at
        """Inner."""

    async def move[P](self, é: P, by: Inner, /, *, to: Point | None = Point()) -> T: ...

    @property
    def area(self) -> collections.abc.Sequence[Point]: ...

def lit(a: Literal["Point"], b: Annotated[Point, Base()], c: t.Callable[[Point], "Missing"], d: "not a type!") -> 'Base[Point]': ...

@overload
def over(a: Point) -> Point: ...
@overload
def over(a: Base) -> None: ...
def over(a): ...
"#;

#[test]
fn types_in_signatures_are_links() {
    let items = items(&[("shapes.py", SHAPES)], &["shapes.py"]);
    let links = |path: &str| links(&items, &format!("shapes.{path}"));
    let point = "Point: obj shapes.Point";
    let base = "Base: obj shapes.Base";
    let inner = "Inner: obj shapes.Circle.Inner";
    assert_eq!(
        links("Pair"),
        [point, "tuple: obj tuple", "Pair: obj shapes.Pair"]
    );
    assert_eq!(links("Alias"), ["list: obj list", point]);
    assert_eq!(links("ORIGIN"), [point]);
    // The parameters of the constructor are the class's.
    assert_eq!(
        links("Circle"),
        [
            point,
            point,
            base,
            point,
            "int: obj int",
            "t.Any: obj typing.Any"
        ]
    );
    assert_eq!(links("Circle.center"), [point]);
    // An attribute that has the name of a type does not stand for it.
    assert_eq!(links("Circle.Point"), [point]);
    assert_eq!(links("Circle.inner"), [inner]);
    assert_eq!(links("Circle.move"), [inner, point]);
    assert_eq!(
        links("Circle.area"),
        [
            "collections.abc.Sequence: obj collections.abc.Sequence",
            point
        ]
    );
    // A class is not in the scope of those in it.
    assert_eq!(
        links("Circle.Inner.back"),
        ["Circle: obj shapes.Circle", "Inner: obj Inner"]
    );
    assert_eq!(
        links("lit"),
        [
            "Literal: obj typing.Literal",
            "Annotated: obj typing.Annotated",
            point,
            "t.Callable: obj typing.Callable",
            point,
            "Missing: obj Missing",
            base,
            point
        ]
    );
    let over = find(&items, "shapes.over");
    let over: Vec<Vec<String>> = over.overloads.iter().map(links_of).collect();
    assert_eq!(over, [vec![point, point], vec![base]]);
    let all = serde_json::to_string(&items).unwrap();
    assert!(!all.contains(['\u{fdd0}', '\u{fdd1}', '\u{fdd2}']));
}

#[test]
fn bases_are_links() {
    let source = "class A: ...\nclass B(A, x.Y, Generic[A], make(A), metaclass=A): ...\nclass C(A):\n    def __init__(self): ...\n";
    let items = items(&[("m.py", source)], &["m.py"]);
    let a = "A: obj m.A";
    let generic = "Generic: obj Generic";
    assert_eq!(
        links(&items, "m.B"),
        [a, "x.Y: obj x.Y", generic, a, "make: obj make"]
    );
    assert_eq!(links(&items, "m.C"), [a]);
}

/// Long values are cut, and only text.
#[test]
fn cut_values_have_no_links() {
    let long = format!("X: TypeAlias = dict[Key, tuple[{}]]\n", "Key, ".repeat(20));
    let source = format!("{long}class Key: ...\nY: TypeAlias = Key\n");
    let items = items(&[("m.py", &source)], &["m.py"]);
    assert!(signature(find(&items, "m.X")).ends_with("..."));
    assert_eq!(links(&items, "m.X"), [""; 0]);
    assert_eq!(links(&items, "m.Y"), ["Key: obj m.Key"]);
}

#[test]
fn links_follow_imports_and_reexports() {
    let files = [
        (
            "pkg/__init__.py",
            "from ._impl import Shape, use as utilise\nfrom ._impl import Same as Same\n",
        ),
        (
            "pkg/_impl.py",
            "from pathlib import Path\nclass Shape: ...\nclass Same(Shape): ...\ndef use(a: Shape, p: Path) -> Shape: ...\n",
        ),
        (
            "pkg/other.py",
            "from . import Shape as S\nimport pkg.sub.deep\nfrom .sub import *\nif TYPE_CHECKING:\n    from .sub.deep import Deep as D\ndef f(a: S, b: pkg.sub.deep.Deep, c: D, d: Star, e: int) -> 'S': ...\n",
        ),
        ("pkg/sub/__init__.py", "class Star: ...\n"),
        ("pkg/sub/deep.py", "class Deep: ...\n"),
    ];
    let items = items(&files, &["pkg"]);
    let shape = "Shape: obj pkg.Shape";
    // By a longer name than it is defined by.
    let moved = find(&items, "pkg.utilise");
    assert_eq!(signature(moved), "utilise(a: Shape, p: Path) -> Shape");
    assert_eq!(links_of(moved), [shape, "Path: obj pathlib.Path", shape]);
    assert_eq!(links(&items, "pkg.Same"), [shape]);
    let s = "S: obj pkg.Shape";
    assert_eq!(
        links(&items, "pkg.other.f"),
        [
            s,
            "pkg.sub.deep.Deep: obj pkg.sub.deep.Deep",
            "D: obj pkg.sub.deep.Deep",
            "Star: obj pkg.sub.Star",
            "int: obj int",
            s
        ]
    );
}

/// The children of the code block starting with `start` on a page of the
/// module `shapes` with `source`.
async fn placed(source: &str, start: &str) -> Vec<String> {
    let page = ".. py:auto-module:: shapes\n";
    let out = build_files(&[("shapes.py", source)], "shapes.py", page).await;
    let (doc, diagnostics) = &out.documents[0];
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let block = doc
        .descendants()
        .find_map(|n| match n {
            Node::CodeBlock(c) if c.value.starts_with(start) => Some(c),
            _ => None,
        })
        .unwrap();
    block
        .children
        .iter()
        .map(|n| match n {
            Node::Link(l) => format!("{} -> {}", plain_text(&l.children), l.url),
            Node::PendingReference(p) => format!("{} ?> {}", plain_text(&p.children), p.target),
            other => plain_text(std::slice::from_ref(other)),
        })
        .collect()
}

#[tokio::test]
async fn placed_types_are_links() {
    let source = "class Point:\n    \"\"\"A point.\"\"\"\ndef move(p: Point) -> list[Point]:\n    \"\"\"Moves.\"\"\"\n";
    let point = "Point -> #py.shapes.Point";
    assert_eq!(
        placed(source, "move(").await,
        ["move(p: ", point, ") -> ", "list ?> list", "[", point, "]"]
    );
}

/// The overloads of a constructor are shown as the class's.
#[tokio::test]
async fn placed_constructors_have_links() {
    let source = r#"
class Point:
    """A point."""
class Circle(Point):
    """A circle."""
    @overload
    def __init__(self, a: Point) -> None: ...
    @overload
    def __init__(self) -> None: ...
    def __init__(self, a=None): ...
"#;
    let point = "Point -> #py.shapes.Point";
    assert_eq!(
        placed(source, "class Circle").await,
        ["class Circle(a: ", point, ")\nclass Circle(", point, ")"]
    );
}
