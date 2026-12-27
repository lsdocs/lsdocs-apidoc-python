"""Describes native extension modules as the text of stubs with docstrings.

Reads requests from stdin, one JSON object per line: `{"module": "pkg._core"}`.
Answers each with one line: `{"modules": [{"name", "stub"}], "file"}` (the
module, then the modules in it), or `{"error": "why it cannot be loaded"}`.
The arguments are directories to import from, before all others.

Standard library only, Python 3.11 and later.
"""

import ast
import enum
import importlib
import inspect
import json
import keyword
import os
import re
import sys
import textwrap
import types
from collections.abc import Mapping
from typing import Any

# What Python and the binding frameworks put in every class.
NOT_MEMBERS = {
    "__abstractmethods__",
    "__annotations__",
    "__annotate__",
    "__annotate_func__",
    "__annotations_cache__",
    "__class_getitem__",
    "__conditional_annotations__",
    "__dict__",
    "__doc__",
    "__entries",
    "__firstlineno__",
    "__getattribute__",
    "__getstate__",
    "__module__",
    "__new__",
    "__pybind11_module_local__",
    "__reduce__",
    "__reduce_cython__",
    "__reduce_ex__",
    "__setstate__",
    "__setstate_cython__",
    "__signature__",
    "__slots__",
    "__static_attributes__",
    "__text_signature__",
    "__weakref__",
    "_pybind11_conduit_v1_",
}
# What Python and Cython put in every module.
OF_MODULES = {
    "__all__",
    "__builtins__",
    "__cached__",
    "__conditional_annotations__",
    "__doc__",
    "__file__",
    "__loader__",
    "__name__",
    "__package__",
    "__path__",
    "__spec__",
    "__test__",
}
# Bases that are the framework's.
NOT_BASES = {"object", "pybind11_object", "nb_object", "instance"}
SIMPLE = (bool, int, float, complex, str, bytes, type(None))
GETTERS = (types.GetSetDescriptorType, types.MemberDescriptorType)

# A signature, or `None` for an unknown one, and its docstring.
Declaration = tuple[str | None, str]


class Raw:
    """A default shown as `text`."""

    def __init__(self, text: str) -> None:
        self.text = text

    def __repr__(self) -> str:
        return self.text


def is_expression(text: str) -> bool:
    try:
        ast.parse(text, mode="eval")
    except (SyntaxError, ValueError, RecursionError, MemoryError):
        return False
    return "\n" not in text


def text_of(value: Any) -> str:
    """The docstring `value`, or the empty string for what is none. To be
    done once: of a text it has laid out, it would lose the layout."""
    return inspect.cleandoc(value) if isinstance(value, str) else ""


def rest_of(text: str) -> str:
    """A part of a docstring, laid out as if it were one."""
    return textwrap.dedent(text).strip()


def attribute(owner: Any, name: str, default: Any = None) -> Any:
    """`getattr`, for objects whose attributes may raise anything."""
    try:
        return getattr(owner, name, default)
    except Exception:
        return default


# Signatures: (parameters and returns as text, e.g. `(a, b=1) -> int`).


def inspected(function: Any) -> str | None:
    """The signature `inspect` knows, or `None`."""
    try:
        signature = inspect.signature(function)
    except Exception:
        return None
    parameters = []
    for parameter in signature.parameters.values():
        default = parameter.default
        if default is not parameter.empty:
            parameter = parameter.replace(default=Raw(default_of(default)))
        parameters.append(parameter)
    try:
        shown = str(signature.replace(parameters=parameters))
    except Exception:
        return None
    if is_signature(shown):
        return shown
    # Annotations that are no expressions.
    bare = [p.replace(annotation=p.empty) for p in parameters]
    signature = signature.replace(parameters=bare, return_annotation=inspect.Signature.empty)
    return str(signature) if is_signature(str(signature)) else None


def default_of(value: Any) -> str:
    """How a signature shows `value`: a literal, a name, or else its type, as
    what an object says of itself is for debugging (`<Shape at 0x7f...>`)."""
    of = type(value)
    if of in SIMPLE:
        return safe_repr(value)
    if value is ...:
        return "..."
    if of in (list, tuple, set, frozenset, dict) and not value:
        return repr(value)
    if of in (list, tuple, set):
        items = ", ".join(default_of(one) for one in value)
        if of is tuple:
            return f"({items},)" if len(value) == 1 else f"({items})"
        return f"[{items}]" if of is list else f"{{{items}}}"
    if of is dict:
        items = ", ".join(f"{default_of(k)}: {default_of(v)}" for k, v in value.items())
        return f"{{{items}}}"
    if isinstance(value, type) or inspect.isroutine(value):
        name = attribute(value, "__qualname__")
        if isinstance(name, str) and is_expression(name):
            return name
    # Enums, those of pybind11 too.
    name = attribute(value, "name")
    if isinstance(name, str) and attribute(of, "__members__") and is_name(name):
        return f"{of.__qualname__}.{name}"
    name = of.__qualname__
    return f"InstanceOf[{name if is_expression(name) else of.__name__}]"


def of_text(signature: str) -> str:
    """`signature` with the defaults that are what an object says of itself
    as [`default_of`] shows them."""
    # `<Color.RED: 1>`.
    signature = re.sub(r"<([\w.]+\.\w+): [^<>]*>", r"\1", signature)
    # `<geo.Shape object at 0x7f...>`.
    signature = re.sub(r"<(?:\w+\.)*(\w+)(?: object)? at 0x\w+>", r"InstanceOf[\1]", signature)
    # Others: what the parameter takes.
    signature = re.sub(
        r"(: ?(?:\w+(?:\.|::))*(\w+)) ?= ?<[^<>]*>", r"\1 = InstanceOf[\2]", signature
    )
    return re.sub(r"= ?<[^<>]*>", "= ...", signature)


def safe_repr(value: Any) -> str:
    try:
        shown = repr(value)
    except Exception:
        return "..."
    return shown if is_expression(shown) else "..."


def parsed(signature: str) -> ast.FunctionDef | None:
    """A function with `signature`, if it is one."""
    try:
        body = ast.parse(f"def f{signature}: ...").body
    except (SyntaxError, ValueError, RecursionError, MemoryError):
        return None
    if len(body) != 1 or not isinstance(body[0], ast.FunctionDef):
        return None
    # The body of `() -> int: Counts` is not the `...` above.
    return body[0] if isinstance(body[0].body[0], ast.Expr) else None


def is_signature(text: str) -> bool:
    return "\n" not in text and parsed(text) is not None


def is_placeholder(signature: str) -> bool:
    """Whether `signature` says nothing: `(self, /, *args, **kwargs)`."""
    names = re.sub(r"\b(self|cls|type)\b,?|/,?|\s", "", signature)
    return names in ("(*args,**kwargs)", "(*args,**kwargs)->None")


def says_types(signature: str) -> bool:
    function = parsed(signature)
    if function is None:
        return False
    a = function.args
    every = [*a.posonlyargs, *a.args, *a.kwonlyargs, a.vararg, a.kwarg]
    return function.returns is not None or any(p and p.annotation for p in every)


def head_of(text: str, name: str, is_getter: bool = False) -> tuple[str, str] | None:
    """The signature `text` starts with, `name(...) -> ...` to the end of its
    line, and what is after it; `None` if there is none. The name may be
    qualified (Cython) or, of a getter, missing (pybind11)."""
    names = rf"(?:[\w.]+\.)?{re.escape(name)}(?=\()"
    match = re.match(rf"{names}|(?=\()" if is_getter else names, text)
    if not match:
        return None
    depth = 0
    quote = None
    at = match.end()
    while at < len(text):
        c = text[at]
        if quote:
            if c == "\\":
                at += 1
            elif c == quote:
                quote = None
        elif c in "\"'":
            quote = c
        elif c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
            if depth == 0:
                break
        elif c == "\n" and text[at + 1 : at + 2] == "\n":
            return None
        at += 1
    else:
        return None
    end = text.find("\n", at)
    end = len(text) if end < 0 else end
    after = text[at + 1 : end].strip().rstrip(":").strip()
    if after and not after.startswith("->"):
        return None
    signature = " ".join((text[match.end() : at + 1] + " " + after).split())
    return signature, text[end:].strip("\n")


def readable(signature: str) -> str | None:
    """`signature` as Python can read it, or `None`."""
    signature = without_receiver_type(signature)
    if is_signature(signature):
        return signature
    signature = of_text(signature)
    if is_signature(signature):
        return signature
    # Shapes of arrays: `shape=(*, 3)`, and `ndarray[]`.
    signature = re.sub(r"\bshape=\([^()]*\)", lambda m: m[0].replace("*", "..."), signature)
    signature = re.sub(r"(?<=\w)\[\]", "", signature)
    if is_signature(signature):
        return signature
    # Types of C++ without a name in Python: `geo::Vec<int>`.
    of_python = signature.replace("::", ".")
    while re.search(r"\w<[^<>]*>", of_python):
        of_python = re.sub(r"(\w)<([^<>]*)>", r"\1[\2]", of_python)
    if is_signature(of_python):
        return of_python
    # Those of C, before the name: `Py_ssize_t size=0`.
    names = re.sub(r"([(,]\s*)(?:\w+ )+(?=\w+\s*[=,)])", r"\1", signature)
    return names if is_signature(names) else None


def without_receiver_type(signature: str) -> str:
    """`(self: geo.Shape, n: int)` as `(self, n: int)`: its class is said by
    where it is."""
    if not signature.startswith("(self:"):
        return signature
    depth = 0
    for at, c in enumerate(signature):
        if c in ",)" and depth <= 1:
            return "(self" + signature[at:]
        depth += (c in "([{<") - (c in ")]}>")
    return signature


def documented(name: str, doc: str, is_getter: bool = False) -> tuple[list[Declaration], str]:
    """The signatures in docstring `doc` of `name`, as `(signature, text)`
    each, and the text they share. A signature that is no Python is `None`."""
    lines = []
    rest = doc
    while head := head_of(rest, name, is_getter):
        signature, rest = head
        lines.append(signature)
        if rest.startswith("\n") or not rest:
            break
    if not lines:
        return [], doc
    rest = rest.strip("\n")
    overloads = r"\AOverloaded function\.\n+(?=1\. )"
    if re.match(overloads, rest):
        # pybind11 and nanobind: `1. f(...) -> ...`, each with its text.
        rest = re.sub(overloads, "", rest)
        found = []
        number = 1
        while rest:
            marker = f"{number}. "
            following = re.search(rf"\n+(?={number + 1}\. `{{0,2}}{re.escape(name)}\()", rest)
            end = following.start() if following else len(rest)
            part = rest[len(marker) : end].strip("\n")
            first, _, others = part.partition("\n")
            head = head_of(first.strip("`"), name)
            if not rest.startswith(marker) or not head:
                break
            found.append((readable(head[0]), rest_of(others)))
            rest = rest[end:].strip("\n")
            number += 1
        if found and not rest:
            return found, ""
        return [], doc
    if len(lines) == 1:
        return [(readable(lines[0]), rest_of(rest))], ""
    return [(readable(line), "") for line in lines], rest_of(rest)


def signatures(name: str, function: Any, doc: Any) -> tuple[list[Declaration], str]:
    """`(signature, text)` of each overload, and the text they share."""
    known = inspected(function)
    if known and is_placeholder(known):
        known = None
    doc = text_of(doc)
    # What stays of a signature in it names no addresses.
    whole = of_text(doc)
    found, shared = documented(name, doc)
    said = [signature for signature, _ in found]
    if not found:
        return [(known, doc)], ""
    if known and len(found) == 1:
        better = said[0] and says_types(said[0]) and not says_types(known)
        return [(said[0] if better else known, found[0][1])], shared
    if None in said:
        # Not Python: the docstring stays whole.
        return [(known, whole)], ""
    return found, shared


# Stubs.


class Stub:
    """The text of the stub of one module."""

    def __init__(self, module: types.ModuleType) -> None:
        self.module = module
        self.name = module.__name__
        self.lines: list[str] = []
        # The first name of each class and function, by identity.
        self.known: dict[int, str] = {}
        # The names of the classes of the module itself, before those are read.
        self.classes = {
            id(value): name
            for name, value in reversed(list(vars(module).items()))
            if isinstance(value, type) and is_name(name)
        }
        self.inner: list[tuple[str, types.ModuleType]] = []

    def write(self, depth: int, line: str) -> None:
        self.lines.append("    " * depth + line)

    def docstring(self, depth: int, text: str) -> None:
        if text:
            # One line: no line of it may end the string, or a line of code.
            self.write(depth, ascii(text))

    def read(self) -> str:
        names = list(vars(self.module))
        listed = attribute(self.module, "__all__")
        if not isinstance(listed, (list, tuple)) or not all(
            isinstance(name, str) for name in listed
        ):
            listed = None
        self.docstring(0, text_of(self.module.__doc__))
        if listed is not None:
            self.write(0, f"__all__ = {list(listed)!r}")
        for name in names:
            if not is_name(name) or name in OF_MODULES or name.startswith("__pyx_"):
                continue
            value = vars(self.module).get(name)
            self.member(name, value)
        return "\n".join(self.lines) + "\n"

    def member(self, name: str, value: Any) -> None:
        if isinstance(value, types.ModuleType):
            if is_inner(value, self.module):
                self.inner.append((name, value))
            return
        is_class = isinstance(value, type)
        if is_class or is_function(value):
            home = self.home(name, value)
            if home:
                # Exported if `__all__` has it.
                own = attribute(value, "__name__", name)
                renamed = "" if own == name else f" as {name}"
                self.write(0, f"from {home} import {own}{renamed}")
                return
            if id(value) in self.known:
                self.write(0, f"{name} = {self.known[id(value)]}")
                return
            self.known[id(value)] = name
            if is_class:
                self.type(0, name, value)
            else:
                self.function(0, name, value, [])
            return
        self.variable(0, name, value)

    def home(self, name: str, value: Any) -> str | None:
        """The module `value` is of, if it is not this one."""
        home = attribute(value, "__module__")
        own = attribute(value, "__name__", name)
        if not isinstance(home, str) or not is_name(own):
            return None
        module = sys.modules.get(home)
        # Also `builtins`, which many say that make their own.
        if home == self.name or attribute(module, own) is not value:
            return None
        file = attribute(module, "__file__")
        if not isinstance(file, str) or not file.endswith((".py", ".pyc")):
            # Another native module, unless it is this one's package.
            return home
        # A Python module may only be where a native name is meant to be used.
        try:
            inspect.getsource(value)
        except Exception:
            return None
        return home

    def variable(self, depth: int, name: str, value: Any) -> None:
        is_simple = type(value) in SIMPLE
        shown = safe_repr(value) if is_simple else "..."
        of = type(value)
        kind = "None" if value is None else self.type_name(of)
        end = "" if shown == "..." else f" = {shown}"
        self.write(depth, f"{name}: {kind}{end}")

    def type_name(self, of: Any) -> str:
        name = of.__qualname__
        module = of.__module__
        if module not in ("builtins", self.name):
            name = f"{module}.{name}"
        return name if is_expression(name) else "object"

    def type(self, depth: int, name: str, value: Any) -> None:
        bases = [self.type_name(base) for base in value.__bases__ if base.__name__ not in NOT_BASES]
        self.write(depth, f"class {name}({', '.join(bases)}):" if bases else f"class {name}:")
        depth += 1
        members = ordered(vars(value))
        doc = vars(value).get("__doc__")
        init = members.pop("__init__", None)
        shared = self.constructor(depth, name, value, init, doc)
        is_enum = issubclass(value, enum.Enum)
        for member, what in members.items():
            if member in NOT_MEMBERS or member.startswith("__pyx_"):
                continue
            if is_name(member) and not (is_enum and is_enums(member)):
                self.class_member(depth, member, what, value, is_enum)
        if not shared and self.lines[-1].endswith(":"):
            self.write(depth, "pass")

    def place_of(self, value: Any, here: str) -> str | None:
        """The name the class `value` is written with, if not `here`."""
        own = attribute(value, "__qualname__")
        if isinstance(own, str) and "." in own:
            found: Any = self.module
            for part in own.split("."):
                found = vars(found).get(part) if hasattr(found, "__dict__") else None
            if found is value:
                return own if own != here else None
        return self.known.get(id(value)) or self.classes.get(id(value))

    def constructor(self, depth: int, name: str, value: Any, init: Any, doc: Any) -> bool:
        """Writes the docstring of a class and its `__init__`."""
        found: list[Declaration] = []
        shared = ""
        text = text_of(doc)
        # Python's own for a class of C, which may not even have one.
        is_slot = isinstance(init, types.WrapperDescriptorType)
        if init is not None and not is_slot:
            found, shared = signatures("__init__", init, attribute(init, "__doc__"))
        if not any(signature for signature, _ in found):
            # What is known of the class: `S(a, b)` in its docstring too.
            # One that has no constructor of its own has that of a base.
            is_told = not is_slot or attribute(value, "__text_signature__")
            is_own = (init is not None and is_told) or "__new__" in vars(value)
            is_own = is_own and not issubclass(value, enum.Enum)
            of_class, common = signatures(name, value if is_own else None, doc)
            if all(signature for signature, _ in of_class):
                found = [(with_self(s), t) for s, t in of_class]
                text = common
                if len(found) == 1:
                    text, found = found[0][1], [(found[0][0], "")]
        self.docstring(depth, text)
        if any(signature for signature, _ in found) or shared:
            self.define(depth, "__init__", found, shared, [])
        elif init is not None and not is_slot:
            self.define(depth, "__init__", [(None, "")], "", [])
        return bool(text)

    def class_member(self, depth: int, name: str, value: Any, owner: Any, is_enum: bool) -> None:
        if is_enum and isinstance(attribute(owner, name), owner):
            shown = safe_repr(attribute(attribute(owner, name), "_value_"))
            self.write(depth, f"{name} = {shown}")
        elif isinstance(value, type):
            known = self.place_of(value, f"{owner.__qualname__}.{name}")
            if known or self.home(name, value):
                self.write(depth, f"{name} = {known or self.type_name(value)}")
            else:
                self.known[id(value)] = value.__qualname__
                self.type(depth, name, value)
        elif isinstance(value, (property, *GETTERS)) or is_property(value):
            self.property(depth, name, value)
        elif isinstance(value, staticmethod):
            self.function(depth, name, value.__func__, ["@staticmethod"])
        elif isinstance(value, (classmethod, types.ClassMethodDescriptorType)):
            function = attribute(value, "__func__", value)
            self.function(depth, name, function, ["@classmethod"])
        elif isinstance(value, types.WrapperDescriptorType):
            # Its docstring is Python's, for every class.
            signature = inspected(value)
            self.define(depth, name, [(signature, "")], "", [])
        elif value is None and is_special(name):
            return
        elif is_function(value):
            self.function(depth, name, value, [])
        else:
            self.variable(depth, name, value)

    def property(self, depth: int, name: str, value: Any) -> None:
        getter = attribute(value, "fget")
        text = text_of(attribute(value, "__doc__"))
        returns = None
        for doc in (text, text_of(attribute(getter, "__doc__"))):
            found, _ = documented(name, doc, True)
            if len(found) != 1:
                continue
            signature, others = found[0]
            if signature is None:
                continue
            if doc is text:
                text = others
            _, arrow, after = signature.rpartition("->")
            returns = returns or after.strip() if arrow else returns
        known = inspected(getter) if getter and returns is None else None
        if known:
            _, arrow, after = known.rpartition("->")
            returns = after.strip() if arrow else None
        self.write(depth, "@property")
        self.write(depth, f"def {name}(self){f' -> {returns}' if returns else ''}:")
        self.docstring(depth + 1, text)
        self.write(depth + 1, "...")

    def function(self, depth: int, name: str, value: Any, decorators: list[str]) -> None:
        own = attribute(value, "__name__", name)
        own = own if isinstance(own, str) else name
        found, shared = signatures(own, value, attribute(value, "__doc__"))
        self.define(depth, name, found, shared, decorators)

    def define(
        self, depth: int, name: str, found: list[Declaration], shared: str, decorators: list[str]
    ) -> None:
        is_overloaded = len(found) > 1
        for signature, text in found:
            for decorator in decorators:
                self.write(depth, decorator)
            if is_overloaded:
                self.write(depth, "@overload")
            if signature is None:
                self.write(depth, "@__unknown_signature__")
            self.write(depth, f"def {name}{signature or '(*args, **kwargs)'}:")
            self.docstring(depth + 1, text)
            self.write(depth + 1, "...")
        if is_overloaded and shared:
            for decorator in decorators:
                self.write(depth, decorator)
            self.write(depth, f"def {name}(*args, **kwargs):")
            self.docstring(depth + 1, shared)
            self.write(depth + 1, "...")


def with_self(signature: str | None) -> str | None:
    """`(a)` as `(self, a)`, which has no returns."""
    function = parsed(signature) if signature else None
    if function is None:
        return None
    function.returns = None
    receiver = ast.arg("self")
    arguments = function.args
    (arguments.posonlyargs or arguments.args).insert(0, receiver)
    return f"({ast.unparse(arguments)})"


def ordered(members: Mapping[str, Any]) -> dict[str, Any]:
    """The members of a class in order, its getters by name: PyO3 has them
    in another order each time."""
    names = list(members)
    getters = iter(sorted(n for n in names if isinstance(members[n], GETTERS)))
    return {
        name: members[name]
        for name in (next(getters) if isinstance(members[n], GETTERS) else n for n in names)
    }


def is_name(name: Any) -> bool:
    return isinstance(name, str) and name.isidentifier() and not keyword.iskeyword(name)


def is_special(name: Any) -> bool:
    return isinstance(name, str) and name.startswith("__")


def is_enums(name: str) -> bool:
    """Whether `name` is what `enum` puts in each of its classes."""
    return (name.startswith("_") and name in vars(enum.Enum)) or name in {
        "_generate_next_value_",
        "_new_member_",
        "_use_args_",
        "_member_names_",
        "_member_map_",
        "_value2member_map_",
        "_hashable_values_",
        "_unhashable_values_",
        "_unhashable_values_map_",
        "_member_type_",
        "_value_repr_",
        "_ignore_",
        "_boundary_",
        "_flag_mask_",
        "_singles_mask_",
        "_all_bits_",
        "_inverted_",
    }


def is_function(value: Any) -> bool:
    """A function, a method, or an object of a framework that is one."""
    if isinstance(value, type) or not callable(value):
        return False
    if inspect.isroutine(value) or type(value).__name__ in (
        "cython_function_or_method",
        "fused_cython_function",
        "instancemethod",
        "nb_func",
        "nb_method",
        "ufunc",
    ):
        return True
    return isinstance(value, types.FunctionType)


def is_property(value: Any) -> bool:
    """The properties of a framework, and cached ones."""
    return type(value).__name__ in ("nb_static_property", "cached_property")


def is_inner(value: Any, module: types.ModuleType) -> bool:
    """Whether module `value` was made by `module`, and not imported."""
    name = value.__name__
    is_made = (
        attribute(value, "__file__") is None
        and attribute(value, "__spec__") is None
        and name not in sys.builtin_module_names
    )
    return value is not module and is_made


def describe(name: str) -> dict[str, Any]:
    module = importlib.import_module(name)
    out = []
    queue = [(name, module)]
    seen = {id(module)}
    while queue:
        path, one = queue.pop(0)
        stub = Stub(one)
        out.append({"name": path, "stub": stub.read()})
        for inner, value in stub.inner:
            if id(value) not in seen:
                seen.add(id(value))
                queue.append((f"{path}.{inner}", value))
    return {"modules": out, "file": attribute(module, "__file__")}


def answer(request: dict[str, str]) -> dict[str, Any]:
    try:
        return describe(request["module"])
    except KeyboardInterrupt:
        raise
    except BaseException as error:
        text = " ".join(str(error).split())
        return {"error": f"{type(error).__name__}: {text}" if text else type(error).__name__}


def main() -> None:
    # What an extension prints goes to stderr, not among the answers.
    answers = os.fdopen(os.dup(1), "w", encoding="utf-8", newline="\n")
    os.dup2(2, 1)
    requests = os.fdopen(os.dup(0), "r", encoding="utf-8")
    # Nor does it read the requests.
    nothing = os.open(os.devnull, os.O_RDONLY)
    os.dup2(nothing, 0)
    # `-c` puts the working directory first.
    if sys.path and sys.path[0] == "":
        del sys.path[0]
    sys.path[:0] = sys.argv[1:]
    for line in requests:
        answers.write(json.dumps(answer(json.loads(line))) + "\n")
        answers.flush()


if __name__ == "__main__":
    main()
