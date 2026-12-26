# Native extension modules: design

Approved 2026-12-26. Issue: lsdocs/lsdocs-apidoc-python#14.

## Why

A native extension (`.pyd`, `.so`) has no source the plugin can read. Its
stub (`.pyi`) is documented instead, if there is one, and stubs seldom have
docstrings. The API with its docstrings is known to a Python runtime that
loads the module.

Tried on modules of PyO3, pybind11, nanobind, Cython and plain C: names and
docstrings are readable from all; signatures from `inspect` (PyO3, Argument
Clinic, Cython) or from the docstring (pybind11, nanobind), or not at all.
The stubs of lsdocs-rst (PyO3) and OpenImageIO (pybind11) have no docstring;
their modules have 12 for 20 names and 449 for 793.

## Goals

- Document a native module that has neither a stub nor a `.py` file.
- Give a stub the docstrings of its native module.
- Ruff's parser stays: pure Python and stubs are read without a runtime.
- Works for the plugin's executable and for the one built into lsdocs.

Not goals: reading pure Python by importing it; finding out which Python a
project uses.

## Approaches

- **The script in the executable. Chosen.** One pure Python script,
  embedded in the binary and handed to the interpreter. It is never out of
  step with the plugin, and any installation can use it with a Python.
- The script as a module in the wheels. People could run it themselves, but
  only installations by pip would have it.

## Design

**The script** (`src/inspect_native.py`, standard library only, Python 3.11
and later) imports a module and describes it as the text of a stub with
docstrings, which the plugin reads as it reads stubs. It runs as a process
of its own and answers one request per line. What an extension prints does
not get into its answers.

**Which Python.** The `python` setting: a command, the path of an
interpreter, or of an environment (`.venv`). Without it, the interpreter of
the environment lsdocs (or the plugin's executable) is installed in by pip.
Otherwise none: importing runs the project's code, so a Python is never
taken from `PATH` unasked. An empty string turns it off.

**Which modules.** Extension files in the packages of `paths`, a `paths`
entry that is one, and `{ module = "pkg._core" }` entries, for modules that
are only there once installed.

| There is | Documented |
|---|---|
| a stub, and a native module that matches | the stub, with the native docstrings where it has none |
| a stub, and a native module that does not | the stub; one warning lists what differs |
| a `.py` file and a native module | the `.py` file |
| only a native module | what the runtime says of it |
| only a native module, which cannot be loaded | nothing; a warning says why |

**What does not match:** a function, class or property of the stub that the
module lacks; a class that is a function in the other; other parameters
(their number, or a name). Not: placeholder names (`arg0`, `*args`),
parameters the runtime does not know, and what only the module has. One
difference leaves out the whole native module.

**Failures.** An extension that crashes the interpreter, or takes over a
minute to load, is a warning; the modules after it are read by a new
process.

**Packaging.** lsdocs gets a `pyproject.toml` for a wheel with its
executable (maturin, `bindings = "bin"`). Publishing it is another step.
