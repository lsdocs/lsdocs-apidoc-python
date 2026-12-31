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
        if let Some([start, end]) = Python.signature_name(item) {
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
            "class [Color](Enum)",
            "[RED] = 1",
            "[größe](größe_: int) -> int",
        ]
    );
}
