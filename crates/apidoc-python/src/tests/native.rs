//! Native extension modules, as a Python runtime describes them.
//!
//! The modules here are written in Python, with the docstrings and
//! signatures that functions of the binding frameworks have; Python loads
//! them as it does native ones. Those tests are skipped without a Python
//! (`LSDOCS_PYTHON`, `python3` or `python`).

use std::process::Command;
use std::time::Duration;

use super::super::native::{file_in, name_of};
use super::super::runtime::{Python as Interpreter, Runtime, of_environment};
use super::*;
use crate::extract::Found;

/// The interpreter tests use, if there is one that is recent enough.
fn python() -> Option<PathBuf> {
    let candidates = std::env::var("LSDOCS_PYTHON")
        .into_iter()
        .chain(["python3".to_owned(), "python".to_owned()]);
    let check = "import sys; sys.exit(sys.version_info < (3, 11))";
    let found = candidates.into_iter().find(|program| {
        let out = Command::new(program).args(["-c", check]).output();
        out.is_ok_and(|out| out.status.success())
    });
    if found.is_none() {
        eprintln!("skipped: no Python found");
    }
    found.map(PathBuf::from)
}

/// The stub Python gives of the module `source`, from its first member on.
fn described(label: &str, source: &str) -> Option<String> {
    let dir = site(label, &[("mod.py", source)]);
    let mut runtime = Runtime::new(python()?, &dir);
    let found = runtime.describe("mod", std::slice::from_ref(&dir), &Run::detached());
    drop(runtime);
    std::fs::remove_dir_all(&dir).unwrap();
    Some(found.unwrap().modules.remove(0).stub)
}

/// Functions without a signature, as native ones.
const NATIVE: &str = "\
def native(doc, name=None):
    def f(*args): pass
    f.__signature__ = 0
    f.__doc__ = doc
    f.__name__ = f.__qualname__ = name or doc.partition('(')[0].rpartition('.')[2]
    return f

";

#[test]
fn signatures_of_docstrings() {
    let source = format!(
        "{NATIVE}\
# pybind11.
scale = native('''scale(self: mod.Shape, by: typing.SupportsFloat = 1) -> mod.Shape

Scales it.''')
over = native('''over(*args, **kwargs)
Overloaded function.

1. over(a: int) -> int

Of an int.

2. over(a: str, b: str = 'x, (y') -> str

Of a str.
''')
# nanobind.
nano = native('''nano(a: int) -> int
nano(a: float) -> float

Both.''')
each = native('''each(a: int) -> int
each(a: float) -> float

Overloaded function.

1. ``each(a: int) -> int``

One.

2. ``each(a: float) -> float``''')
# Cython.
feed = native('''Unpacker.feed(self, Py_ssize_t size=0, bool raw=True)

Feeds.''')
# C++ types that have no name in Python.
cpp = native('cpp(v: geo::Vec3d, all: std::vector<std::pair<int, int>>) -> geo::Id')
# None.
start = native('start([begin,] stop)\\n\\nStarts.')
prose = native('Does things (well).', 'prose')
del native
"
    );
    let Some(stub) = described("docstrings", &source) else {
        return;
    };
    let expected = "\
def scale(self, by: typing.SupportsFloat = 1) -> mod.Shape:
    'Scales it.'
    ...
@overload
def over(a: int) -> int:
    'Of an int.'
    ...
@overload
def over(a: str, b: str = 'x, (y') -> str:
    'Of a str.'
    ...
@overload
def nano(a: int) -> int:
    ...
@overload
def nano(a: float) -> float:
    ...
def nano(*args, **kwargs):
    'Both.'
    ...
@overload
def each(a: int) -> int:
    'One.'
    ...
@overload
def each(a: float) -> float:
    ...
def feed(self, size=0, raw=True):
    'Feeds.'
    ...
def cpp(v: geo.Vec3d, all: std.vector[std.pair[int, int]]) -> geo.Id:
    ...
@__unknown_signature__
def start(*args, **kwargs):
    'start([begin,] stop)\\n\\nStarts.'
    ...
@__unknown_signature__
def prose(*args, **kwargs):
    'Does things (well).'
    ...
";
    assert_eq!(stub, expected);
}

/// What an object says of itself is not for readers.
#[test]
fn objects_as_defaults() {
    let source = format!(
        "{NATIVE}\
import enum
class Color(enum.Enum):
    RED = 1
class Style:
    def __repr__(self): return 'Style(<secret>)'
def f(a=Color.RED, b=Style(), c=[1, Style()], d=Style, e=(None,), g=object(), h={{'x': -1.5}}): pass
g = native('g(a: mod.Color = <Color.RED: 1>, b: mod.Style = <mod.Style object at 0x7F12>, c: mod.Style = <style>, d = <x>)')
del native, Color, Style
"
    );
    let Some(stub) = described("defaults", &source) else {
        return;
    };
    let expected = "\
def f(a=Color.RED, b=InstanceOf[Style], c=[1, InstanceOf[Style]], d=Style, e=(None,), g=InstanceOf[object], h={'x': -1.5}):
    ...
def g(a: mod.Color = Color.RED, b: mod.Style = InstanceOf[Style], c: mod.Style = InstanceOf[Style], d = ...):
    ...
";
    let shown = &stub[stub.find("def f(").unwrap()..];
    assert_eq!(shown, expected);
}

#[test]
fn members_of_modules() {
    let source = format!(
        "\"\"\"The module's.\"\"\"\n{NATIVE}\
import enum, os
from json import JSONDecoder
VERSION = (1, 2)
NAME = 'x'
class Mode(enum.Enum):
    '''Modes.'''
    ON = 1
    OFF = 2
class Shape:
    '''A shape.'''
    sides = 4
    __init__ = native('''__init__(self: mod.Shape, sides: int) -> None

Makes one.''')
    size = property(native('(self: mod.Shape) -> float', 'size'), None, None, 'How big.')
    make = staticmethod(native('make(n: int) -> mod.Shape'))
    __repr__ = object.__repr__
class Square(Shape):
    pass
Alias = Shape
mode = Mode.ON
del native
"
    );
    let Some(stub) = described("members", &source) else {
        return;
    };
    let expected = "\
\"The module's.\"
from json.decoder import JSONDecoder
VERSION: tuple
NAME: str = 'x'
class Mode(enum.Enum):
    'Modes.'
    ON = 1
    OFF = 2
class Shape:
    'A shape.'
    def __init__(self, sides: int) -> None:
        'Makes one.'
        ...
    sides: int = 4
    @property
    def size(self) -> float:
        'How big.'
        ...
    @staticmethod
    def make(n: int) -> mod.Shape:
        ...
    def __repr__(self, /):
        ...
class Square(Shape):
    pass
Alias = Shape
mode: Mode
";
    assert_eq!(stub, expected);
}

/// One of CPython's own, in C.
#[test]
fn a_native_module() {
    let Some(python) = python() else {
        return;
    };
    let mut runtime = Runtime::new(python, Path::new("."));
    let found = runtime.describe("unicodedata", &[], &Run::detached());
    let stub = found.unwrap().modules.remove(0).stub;
    assert!(
        stub.contains("def category(chr, /):\n    'Return"),
        "{stub}"
    );
}

/// What a module does as it loads ends neither the build nor the reading.
#[test]
fn modules_that_misbehave() {
    let Some(python) = python() else {
        return;
    };
    let files = [
        (
            "prints.py",
            "import os\nprint('{}')\nos.write(1, b'raw\\n')\nX = 1\n",
        ),
        (
            "reads.py",
            "import sys\ntry: input()\nexcept EOFError: pass\nY = 1\n",
        ),
        ("fails.py", "raise ValueError('no\\nluck')\n"),
        ("exits.py", "import sys\nsys.exit(3)\n"),
        (
            "dies.py",
            "import os, sys\nprint('bye', file=sys.stderr, flush=True)\nos._exit(7)\n",
        ),
        ("hangs.py", "import time\ntime.sleep(60)\n"),
        ("fine.py", "Z = 1\n"),
        // Not Python's own.
        ("json.py", "raise ValueError\n"),
    ];
    let dir = site("misbehave", &files);
    let mut runtime = Runtime::new(python, &dir).with_limit(Duration::from_secs(5));
    let dirs = [dir.join(".")];
    let mut ask = |name: &str| {
        let found = runtime.describe(name, &dirs, &Run::detached());
        found.map(|mut found| found.modules.remove(0).stub)
    };
    assert_eq!(ask("prints").unwrap(), "X: int = 1\n");
    assert!(ask("reads").unwrap().ends_with("Y: int = 1\n"));
    assert_eq!(ask("fails").unwrap_err(), "ValueError: no luck");
    assert_eq!(ask("exits").unwrap_err(), "SystemExit: 3");
    let died = ask("dies").unwrap_err();
    assert!(
        died.starts_with("Python ended (") && died.ends_with("7): bye"),
        "{died}"
    );
    assert_eq!(ask("fine").unwrap(), "Z: int = 1\n");
    assert_eq!(ask("hangs").unwrap_err(), "it took over 5 seconds to load");
    assert_eq!(ask("fine").unwrap(), "Z: int = 1\n");
    assert!(
        ask("nowhere")
            .unwrap_err()
            .starts_with("ModuleNotFoundError: ")
    );
    drop(runtime);
    let mut none = Runtime::new("no-such-python".into(), &dir);
    let error = none.describe("fine", &[], &Run::detached()).unwrap_err();
    assert!(
        error.starts_with("cannot run `no-such-python`: "),
        "{error}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn names_of_extension_files() {
    for (file, name) in [
        ("_core.cp314-win_amd64.pyd", Some("_core")),
        ("_core.pyd", Some("_core")),
        ("_core.abi3.so", Some("_core")),
        ("core.cpython-314-x86_64-linux-gnu.so", Some("core")),
        ("libgeo-1.2.so", None),
        ("_core.pyi", None),
        ("_core.dll", None),
    ] {
        assert_eq!(name_of(Path::new(file)).as_deref(), name, "{file}");
    }
    let dir = site(
        "extensions",
        &[
            ("a.cp315.pyd", "PyInit_a\0"),
            ("a.abi3.so", "\0PyInit_a\0"),
            ("ab.pyd", "PyInit_ab"),
            // A library, and what mypyc shares.
            ("lib.so", "PyInit_libs"),
            ("m__mypyc.pyd", "PyInit_m__mypyc"),
        ],
    );
    assert_eq!(file_in(&dir, "a"), Some(dir.join("a.abi3.so")));
    for none in ["b", "lib", "m__mypyc"] {
        assert_eq!(file_in(&dir, none), None);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The environment of a program is that it was installed in by pip, and not
/// one with a Python beside it.
#[test]
fn python_of_the_environment() {
    let dir = site(
        "environment",
        &[
            ("venv/Scripts/lsdocs.exe", ""),
            ("venv/Scripts/python.exe", ""),
            ("venv/Lib/site-packages/lsdocs-0.1.0.dist-info/METADATA", ""),
            ("unix/bin/lsdocs-apidoc-python", ""),
            ("unix/bin/python3", ""),
            (
                "unix/lib/python3.14/site-packages/lsdocs_apidoc_python-0.1.0.dist-info/METADATA",
                "",
            ),
            ("python/geo/__init__.py", ""),
            ("cargo/bin/lsdocs", ""),
            ("cargo/bin/python3", ""),
            (
                "cargo/lib/python3.14/site-packages/lsdocs_rst-0.1.0.dist-info/METADATA",
                "",
            ),
        ],
    );
    let of = |exe: &str| {
        let found = of_environment(&dir.join(exe))?;
        Some(found.file_name()?.to_string_lossy().into_owned())
    };
    assert_eq!(of("venv/Scripts/lsdocs.exe").as_deref(), Some("python.exe"));
    assert_eq!(
        of("unix/bin/lsdocs-apidoc-python").as_deref(),
        Some("python3")
    );
    assert_eq!(of("cargo/bin/lsdocs"), None);

    let named = |value: serde_json::Value| Interpreter::of(&json!({ "python": value }), &dir);
    assert_eq!(named(json!("")), Ok(Interpreter::Off));
    assert_eq!(
        named(json!("python3")),
        Ok(Interpreter::Named("python3".into()))
    );
    // Not the directory `python`, which has none.
    assert_eq!(
        named(json!("python")),
        Ok(Interpreter::Named("python".into()))
    );
    assert!(named(json!("./python")).is_err());
    let in_venv = dir.join("venv").join("Scripts/python.exe");
    assert_eq!(named(json!("venv")), Ok(Interpreter::Named(in_venv)));
    let itself = dir.join("unix/bin/python3");
    assert_eq!(
        named(json!("unix/bin/python3")),
        Ok(Interpreter::Named(itself))
    );
    assert_eq!(named(json!("cargo")).map(|_| ()), Ok(()));
    assert_eq!(
        named(json!("no/python")),
        Err("`python`: there is no `no/python`".to_owned())
    );
    assert!(named(json!(3)).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A project whose native modules are Python's `source`s: an extension file
/// says that there is one, and the module is on the path of the runtime.
fn project(
    label: &str,
    files: &[(&str, &str)],
    entries: &[Entry],
    has_python: bool,
) -> Option<(Found, PathBuf)> {
    let python = python()?;
    let dir = site(label, files);
    let python = if has_python {
        Interpreter::Named(python)
    } else {
        Interpreter::Unknown
    };
    let found = crate::extract::extract(entries, python, &dir, &Run::detached()).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    Some((found, dir))
}

fn messages(found: &Found) -> Vec<&str> {
    found
        .diagnostics
        .iter()
        .map(|d| d.message.as_str())
        .collect()
}

/// The paths and first docstring lines of `items`, and what is in them.
fn listed(items: &[Item]) -> Vec<String> {
    items
        .iter()
        .flat_map(Item::walk)
        .map(|i| {
            let docs = i.docs.as_deref().unwrap_or("-");
            format!(
                "{}: {}",
                i.qualified("."),
                docs.lines().next().unwrap_or_default()
            )
        })
        .collect()
}

const CORE: &str = "\
class Shape:
    '''A shape.'''
    def grow(self, by): '''Grows.'''
    def area(self, arg0): '''Its area.'''
    side = property(lambda self: 1, doc='A side.')
def make(n): '''Makes.'''
def extra(): pass
";

const STUB: &str = "\
from typing import TypeVar
T = TypeVar('T')
class Shape:
    def __init__(self, n: int) -> None: ...
    def grow(self, by: float) -> None: ...
    def area(self, unit: str) -> float:
        '''The stub's.'''
    @property
    def side(self) -> float: ...
def make(n: int) -> Shape: ...
";

/// An installed module: Python finds it, and the project only has a stub.
#[test]
fn docstrings_for_stubs() {
    let entries = [
        Entry::Path("geo".into()),
        Entry::Module("json.scanner".into()),
    ];
    // `json.scanner` stands for a module of the environment.
    let files = [("geo/__init__.py", "'''G.'''\n")];
    let Some((found, _)) = project("installed", &files, &entries, true) else {
        return;
    };
    assert_eq!(messages(&found), [""; 0]);
    let scanner = found.items.iter().find(|i| i.name() == "scanner").unwrap();
    assert_eq!(scanner.path, ["json", "scanner"]);
    assert!(scanner.location.is_none());
    assert!(
        scanner
            .members
            .iter()
            .any(|m| m.name() == "py_make_scanner")
    );
}

#[test]
fn a_stub_and_its_native_module() {
    let read = |stub: &str, core: &str| {
        let parse = |text: &str| {
            let dir = site("compare", &[("m.pyi", text)]);
            let found = extract_paths(&["m.pyi".to_owned()], &dir, &Run::detached()).unwrap();
            std::fs::remove_dir_all(&dir).unwrap();
            found.items.into_iter().next().unwrap()
        };
        let mut stub = parse(stub);
        let native = parse(&described("compare-native", core)?);
        let differences = crate::compare::differences(&stub, &native, &[]);
        if differences.is_empty() {
            crate::compare::add_docs(&mut stub, &native);
        }
        Some((differences, listed(&[stub])))
    };
    let Some((differences, docs)) = read(STUB, CORE) else {
        return;
    };
    assert_eq!(differences, [""; 0]);
    assert_eq!(
        docs,
        [
            "m: -",
            "m.T: -",
            "m.Shape: A shape.",
            "m.Shape.grow: Grows.",
            "m.Shape.area: The stub's.",
            "m.Shape.side: A side.",
            "m.make: Makes.",
        ]
    );
    // Each difference is told, and nothing is taken.
    let stub = "\
class Shape:
    def grow(self, factor: float) -> None: ...
    def shrink(self) -> None: ...
    def area(self) -> float: ...
def Other(): ...
class make: ...
def _private(): ...
";
    let core = format!("{CORE}class Other: pass\n");
    let (differences, docs) = read(stub, &core).unwrap();
    assert_eq!(
        differences,
        [
            "`Shape.grow` takes `(by)`, not `(factor)`",
            "`Shape.shrink` is not in the module",
            "`Shape.area` takes `(arg0)`, not `()`",
            "`Other` is a class, not a function",
            "`make` is a function, not a class",
        ]
    );
    assert!(docs.contains(&"m.Shape: -".to_owned()), "{docs:?}");
    // What a class has from a base is there.
    let stub = "class A(B):\n    def go(self): ...\n    def no(self): ...\nclass C(X):\n    def go(self): ...\n";
    let core = "class B:\n    def go(self): pass\nclass A(B): pass\nclass C(dict): pass\n";
    let (differences, _) = read(stub, core).unwrap();
    assert_eq!(differences, ["`A.no` is not in the module"]);
}

/// Without a stub, and no Python that can load it.
#[test]
fn native_modules_that_are_not_read() {
    let files = [
        (
            "geo/__init__.py",
            "from ._core import Shape\n__all__ = ['Shape']\n",
        ),
        ("geo/_core.pyd", "PyInit__core"),
        ("geo/_core.abi3.so", "PyInit__core"),
        ("geo/_unused.pyd", "PyInit__unused"),
        ("geo/_unused.so", "PyInit__unused"),
        ("geo/stubbed.pyi", "def f(): ...\n"),
        ("geo/stubbed.pyd", "PyInit_stubbed"),
        ("geo/pure.py", "def g(): ...\n"),
        ("geo/pure.pyd", "PyInit_pure"),
    ];
    let entries = [Entry::Path("geo".into())];
    let Some((found, _)) = project("unread", &files, &entries, false) else {
        return;
    };
    assert_eq!(
        messages(&found),
        [
            "the native module `geo._core` has no stub: name a Python that can load it with the `python` setting, or none with `python = \"\"`"
        ]
    );
    let names = listed(&found.items);
    assert!(names.contains(&"geo.stubbed.f: -".to_owned()), "{names:?}");
    assert!(names.contains(&"geo.pure.g: -".to_owned()), "{names:?}");
    let (found, _) = project("unloadable", &files, &entries, true).unwrap();
    let mut said = messages(&found);
    said.sort_unstable();
    assert_eq!(said.len(), 2, "{said:?}");
    let start = "cannot load the native module `geo.";
    assert!(said.iter().all(|m| m.starts_with(start)), "{said:?}");
}

/// An extension file in a package: a copy of one of CPython's.
#[test]
fn an_extension_in_a_package() {
    let Some(python) = python() else {
        return;
    };
    let ask = "import unicodedata as u; print(getattr(u, '__file__', ''))";
    let out = Command::new(&python).args(["-c", ask]).output().unwrap();
    let from = PathBuf::from(String::from_utf8(out.stdout).unwrap().trim());
    if !from.is_file() {
        eprintln!("skipped: `unicodedata` is built into this Python");
        return;
    }
    let read = |stub: Option<&str>| {
        let init = "from .unicodedata import category as kind\n__all__ = ['kind']\n";
        let dir = site("extension", &[("geo/__init__.py", init)]);
        let file = from.file_name().unwrap();
        std::fs::copy(&from, dir.join("geo").join(file)).unwrap();
        if let Some(stub) = stub {
            std::fs::write(dir.join("geo/unicodedata.pyi"), stub).unwrap();
        }
        let entries = [Entry::Path("geo".into())];
        let python = Interpreter::Named(python.clone());
        let found = crate::extract::extract(&entries, python, &dir, &Run::detached()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        found
    };
    let docs = "Returns the general category assigned to the character chr as string.";
    let found = read(None);
    assert_eq!(messages(&found), [""; 0]);
    let names = listed(&found.items);
    assert!(
        names.contains(&format!("geo.unicodedata.category: {docs}")),
        "{names:?}"
    );
    let of_native = found.items[0]
        .members
        .iter()
        .find(|m| m.name() == "unicodedata");
    let location = of_native.unwrap().members[0].location.clone().unwrap();
    assert!(location.file.starts_with("geo/unicodedata"), "{location:?}");
    assert_eq!(location.line, None);

    let found = read(Some("def category(chr: str, /) -> str: ...\n"));
    assert_eq!(messages(&found), [""; 0]);
    let names = listed(&found.items);
    assert!(
        names.contains(&format!("geo.unicodedata.category: {docs}")),
        "{names:?}"
    );
    assert!(!names.iter().any(|n| n.contains("decimal")), "{names:?}");

    let found = read(Some(
        "def category(chr: str, /) -> str: ...\ndef gone(): ...\n",
    ));
    assert_eq!(
        messages(&found),
        [
            "the native module `geo.unicodedata` is not as this stub says, and is left out: \
          `gone` is not in the module"
        ]
    );
    let names = listed(&found.items);
    assert!(
        names.contains(&"geo.unicodedata.category: -".to_owned()),
        "{names:?}"
    );
}

/// What is after a signature keeps its layout, and only a signature is one.
#[test]
fn texts_of_docstrings() {
    let source = format!(
        "{NATIVE}\
load = native('load(path: str) -> int\\n\\nArgs:\\n    path: the file')
many = native('''many(*args, **kwargs)
Overloaded function.

1. many(a: int) -> int

    Raw::

        code

2. many(a: str) -> str
''')
count = native('count() -> int: Counts')
soon = native('(experimental) Does.', 'soon')
back = native('back(self: std::vector<geo::Id, int>, n: int) -> None')
grid = native('grid(points: Annotated[NDArray, dict(shape=(*, 3))], out: numpy.ndarray[]) -> None')
odd = native('odd(a: int = 1, b: int, c: mod.T = <mod.T object at 0x7F12>) -> None')
class S:
    '''Makes.

    Args:
        n: how many'''
    __init__ = native('__init__(self: mod.S, n: int) -> None')
del native
"
    );
    let Some(stub) = described("texts", &source) else {
        return;
    };
    let expected = "\
def load(path: str) -> int:
    'Args:\\n    path: the file'
    ...
@overload
def many(a: int) -> int:
    'Raw::\\n\\n    code'
    ...
@overload
def many(a: str) -> str:
    ...
@__unknown_signature__
def count(*args, **kwargs):
    'count() -> int: Counts'
    ...
@__unknown_signature__
def soon(*args, **kwargs):
    '(experimental) Does.'
    ...
def back(self, n: int) -> None:
    ...
def grid(points: Annotated[NDArray, dict(shape=(..., 3))], out: numpy.ndarray) -> None:
    ...
@__unknown_signature__
def odd(*args, **kwargs):
    'odd(a: int = 1, b: int, c: mod.T = InstanceOf[T]) -> None'
    ...
class S:
    'Makes.\\n\\nArgs:\\n    n: how many'
    def __init__(self, n: int) -> None:
        ...
";
    assert_eq!(stub, expected);
}

/// What a module only has, and what it makes.
#[test]
fn names_of_others() {
    let source = format!(
        "{NATIVE}\
from json import JSONDecodeError as Bad, JSONDecoder
from unicodedata import category
error = OSError
__version__ = '1.2'
__author__ = 'them'
class Node:
    item = int
class Tree:
    node_type = Node
    class Leaf:
        up = None
Node.tree_type = Tree
Node.leaf = Tree.Leaf
Tree.Leaf.again = Tree.Leaf
class Closed:
    __init__ = int.__init__
c = native('c(a=[<X.a: 1>], b={{1}}) -> None')
def sets(s={{'aa', 'bb', 'cc', 'dd'}}): pass
del native
"
    );
    let Some(stub) = described("others", &source) else {
        return;
    };
    let shown = stub.replace(" as category", "");
    for line in [
        "from json.decoder import JSONDecodeError as Bad\n",
        "from json.decoder import JSONDecoder\n",
        "from unicodedata import category\n",
        "from builtins import OSError as error\n",
        "__version__: str = '1.2'\n",
        "class Node:\n    item = int\n    tree_type = Tree\n    leaf = Tree.Leaf\n",
        "class Tree:\n    node_type = Node\n    class Leaf:\n        up: None = None\n        again = Tree.Leaf\n",
        "class Closed:\n    pass\n",
        "def c(a=[X.a], b={1}) -> None:\n",
    ] {
        assert!(shown.contains(line), "{line}\n{stub}");
    }
    assert_eq!(described("others-again", &source).unwrap(), stub);
}

#[test]
fn docstrings_for_overloads() {
    let Some(core) = described(
        "overloads",
        &format!(
            "{NATIVE}\
f = native('''f(*args, **kwargs)
Overloaded function.

1. f(a: int) -> int

Of an int.

2. f(a: str) -> str

Of a str.

3. f(a: str, b: int) -> str

Of both.
''')
from json import JSONDecodeError
def kw(*, a, b): '''Kw.'''
del native
"
        ),
    ) else {
        return;
    };
    let stub = "\
@overload
def f(a: str, b: int) -> str: ...
@overload
def f(a: str) -> str: ...
@overload
def f(a: SupportsInt) -> int: ...
def kw(*, b, a): ...
class JSONDecodeError(ValueError): ...
";
    let dir = site("overloads-stub", &[("m.pyi", stub), ("n.pyi", &core)]);
    let paths = ["m.pyi".to_owned(), "n.pyi".to_owned()];
    let found = extract_paths(&paths, &dir, &Run::detached()).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let mut items = found.items;
    let native = items.pop().unwrap();
    let mut stub = items.pop().unwrap();
    let others = ["JSONDecodeError".to_owned()];
    assert_eq!(
        crate::compare::differences(&stub, &native, &others),
        [""; 0]
    );
    crate::compare::add_docs(&mut stub, &native);
    let docs: Vec<_> = stub.members[0]
        .overloads
        .iter()
        .map(|o| o.docs.as_deref().unwrap_or("-"))
        .collect();
    assert_eq!(docs, ["Of both.", "Of a str.", "Of an int."]);
    assert_eq!(stub.members[1].docs.as_deref(), Some("Kw."));
}

/// An installed module of a package that is in `paths`.
#[test]
fn installed_modules_of_a_package() {
    let files = [
        ("json/__init__.py", "from ._more import x as x\n"),
        ("json/decoder.pyi", "class JSONDecoder: ...\n"),
    ];
    let entries = ["json.scanner", "json.decoder", "json.gone"].map(|m| Entry::Module(m.into()));
    let entries = [vec![Entry::Path("json".into())], entries.to_vec()].concat();
    let Some((found, _)) = project("in-package", &files, &entries, true) else {
        return;
    };
    let said = messages(&found);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].starts_with("cannot load the native module `json.gone`: ModuleNotFoundError"),
        "{said:?}"
    );
    let names = listed(&found.items);
    assert!(
        names.contains(&"json.scanner.py_make_scanner: -".to_owned()),
        "{names:?}"
    );
    // The stub, with what Python says.
    let decoder = names
        .iter()
        .find(|n| n.starts_with("json.decoder.JSONDecoder:"));
    assert_eq!(
        decoder.unwrap(),
        "json.decoder.JSONDecoder: Simple JSON <https://json.org> decoder"
    );
    assert!(
        !names
            .iter()
            .any(|n| n.starts_with("json.decoder.scanstring")),
        "{names:?}"
    );
    // Both files it was told of are watched.
    let watched = found.looked_for.join("\n").replace('\\', "/");
    assert!(
        watched.contains("json/decoder.py") && watched.contains("json/scanner.py"),
        "{watched}"
    );
}
