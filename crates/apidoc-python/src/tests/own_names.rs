//! An item's own name in its signature.

#![allow(clippy::unwrap_used, clippy::panic)]

use lsdocs_apidoc::Item;
use lsdocs_apidoc_plugin::Language;

use super::super::Python;
use super::extract;

/// Each item with its signature, the name marked in it as `[name]`.
fn marked(items: &[Item]) -> Vec<String> {
    let all = items.iter().flat_map(Item::walk);
    all.map(|item| {
        let mut text = Python.signature(item);
        for [start, end] in Python.signature_names(item).into_iter().rev() {
            text.insert(end as usize, ']');
            text.insert(start as usize, '[');
        }
        text
    })
    .collect()
}

const SHAPES: &str = r#"
"""Shapes."""
from enum import Enum

type Pair[A] = tuple[A, Pair]
"""A."""
origin: int = 0
"""B."""

class Circle(Base["Circle"]):
    """C."""
    def __init__(self, Circle: int) -> None:
        """D."""
    async def move(self, move: "Circle") -> "Circle":
        """E."""
    @classmethod
    def make(cls) -> "Circle":
        """F."""
    @property
    def area(self) -> float:
        """G."""
    @property
    def property(self) -> int:
        """K."""
    @staticmethod
    def staticmethod(cls) -> None:
        """L."""

class Color(Enum):
    """H."""
    RED = 1
    """I."""

def größe(größe_: int) -> int:
    """J."""
"#;

#[test]
fn the_own_name_is_marked() {
    let (items, _, problems) = extract(&[("shapes.py", SHAPES)], &["shapes.py"]);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        marked(&items),
        [
            "module [shapes]",
            "type [Pair][A] = tuple[A, Pair]",
            "[origin]: int = 0",
            "class [Circle](Circle: int)",
            "async [move](self, move: \"Circle\") -> \"Circle\"",
            "classmethod [make](cls) -> \"Circle\"",
            "property [area]: float",
            "property [property]: int",
            "staticmethod [staticmethod](cls) -> None",
            "class [Color](Enum)",
            "[RED] = 1",
            "[größe](größe_: int) -> int",
        ]
    );
}

#[test]
fn the_own_name_is_marked_where_scopes_have_it_too() {
    let files = [
        (
            "shapes/__init__.py",
            "from shapes.shapes import shapes\n__all__ = [\"shapes\"]\n",
        ),
        ("shapes/shapes.py", "def shapes(shapes): ...\n"),
    ];
    let (items, _, problems) = extract(&files, &["shapes"]);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        marked(&items),
        [
            "package [shapes]",
            "from shapes.shapes import [shapes]",
            "module shapes.[shapes]",
            "[shapes](shapes)",
        ]
    );
}
