# lsdocs-apidoc-python

Part of [lsdocs](https://github.com/lsdocs), a documentation processor
built on an LSP-style protocol, whose parsers, transformers and renderers
are plugins.

`crates/apidoc-python` (`lsdocs-apidoc-python`, builtin `apidoc-python`):
documents Python packages from their source with ruff's parser (no Python
runtime), in the `py` domain. Its MSRV is 1.98 (ruff's crates).

The plugin's settings and output are described in the lsdocs
documentation (https://lsdocs.github.io, "apidoc-python").

## The `py` domain

Each construct has a describe directive (`py:<construct>`) and an auto
directive (`py:auto-<construct>`): `module`, `class`, `exception`,
`function`, `method`, `class-method`, `static-method`, `property`,
`attribute`, `variable`, `constant`, `type-alias`, `decorator`;
`py:current-module` sets the current module. Python has no constants: a
`constant` is a module variable named in ALL_CAPS, so `py:auto-variable`
takes it too, while `py:auto-constant` takes only those. Roles: `py:func`,
`py:class`, `py:exc`, `py:attr`, `py:data`, `py:const`, `py:mod`,
`py:type`, `py:obj`. Sphinx's names are aliases where they mean the same:
`py:meth` (`py:func`), `py:currentmodule`, `py:data` (the directive,
`py:variable`), `py:classmethod`, `py:staticmethod`, `py:automodule`,
`py:autoclass`, `py:autoexception`, `py:autofunction`, `py:automethod`,
`py:autoproperty`, `py:autoattribute`, `py:autodata`
(`py:auto-variable`), `py:autodecorator`.

## Settings

- `paths`: what to document. An entry is a path, or a table
  `{ path, doc_format, doc_style }` whose syntax keys apply to the files
  under `path`, over the plugin-wide `doc_format` and `doc_style`. An
  entry inside a directory another entry names documents nothing new (a
  `src/pkg/legacy` entry beside `src/pkg` is not a second top-level
  package); it only overrides the syntax keys there.
- Default syntax: `doc_format = "rst"` and `doc_style = "sphinx"` (there
  is no `auto` style). A Google or NumPy project sets `doc_style`,
  plugin-wide or on a `paths` entry, as a Sphinx project turns on
  napoleon.
- Place items in your pages with the `py:auto-*` directives, or have pages
  generated (below).

## Groups

A line of its own in a docstring tags the item with a group:

```python
def to_px(mm):
    """Converts to pixels.

    :group: helpers
    """
```

`py:auto-group` places the items of a group on a page. In a module's own
doc comment it places those among the module's members, so the comment can
lay them out under its headings; members it places are not listed again.
The setting `groups` gives items without a tag their groups, by pattern:

```toml
groups = { helpers = ["shapes.to_*"] }
```

## Options of the auto directives

```markdown
:::{py:auto-class} geo.Shape
:with-summary:
:dialect-preset: google
:::
```

- `:with-summary:` puts tables of the members, or of a group's items, before
  them: each name with a link and the first paragraph of its doc comment.
  With `:no-members:`, only the tables are shown.
- `:dialect-preset:` says how the doc comments shown are read, whatever the
  settings say: `plain`, `google`, `numpy`, `sphinx`, `doxygen` or `jsdoc`.
  `sphinx` is written in reStructuredText, `doxygen` and `jsdoc` in
  Markdown, and the others in the markup set.

The setting `auto_directive_defaults` gives them another default:

```toml
[auto_directive_defaults]
with-summary = true
dialect-preset = "google"
```

`:no-summary:` and `:with-members:` deviate from it on one directive.

## Generated pages

With the setting `pages`, the plugin makes the pages of the API:

```toml
paths = ["src/shapes"]

[pages]
root = "api"             # required: the directory of the pages
split = "class"          # a page per module (default), class or item
markup = "md"            # of the built-in templates, or "rst"
# templates = "templates"  # a directory of your own Jinja templates
exclude = ["shapes.internal"]
```

The module `shapes.util` is on `api/shapes/util/index`, and with `split =
"class"` the class `shapes.Circle` on `api/shapes/Circle`.

A template places items with the auto directives, `{{ auto(item) }}`; yours
are files named for what a page is about, such as `module.md.jinja`,
`class.md.jinja` or `item.md.jinja`. A pattern in `exclude` that fits a
module leaves out the pages below it too.

A page you write at the path of a generated one takes its place, and links
to an item go to the written page that places it.

## The executable

lsdocs has the plugin built in. The `lsdocs-apidoc-python` executable is
the same plugin on its own, for a version other than the one built into
lsdocs: install it with `cargo binstall lsdocs-apidoc-python`,
`pip install lsdocs-apidoc-python` or
`npm install -g @lsdocs/apidoc-python`, then use it in place of the
built-in with

```toml
[[plugins]]
name = "apidoc-python"
command = ["lsdocs-apidoc-python", "run-plugin"]
```

It has no commands; `--version` prints the plugin's version and protocol
version. It needs nothing besides itself at run time.

## Types in signatures

The types a signature names are links to where they are documented, by
whatever name a module imports them, also in strings (`"Shape"`). A type
that is not documented stays text, unless an inventory ext-ref reads has it:
with Python's own, `int` and `pathlib.Path` are links to its docs.

## Known limitations

- Exceptions and decorators are not told apart from classes and
  functions: a static read cannot tell reliably. Their items are classes
  and functions, which `py:auto-exception`, `py:auto-decorator`,
  `py:exc` and `py:func` take.

- **Native extension modules are not supported.** ruff's parser reads
  source; a compiled module (`.so`, `.pyd`) has none, so only a `.pyi`
  stub beside it is documented, with the stub's docstrings. Its own
  docstrings (`__doc__`, `__text_signature__`) need a Python runtime
  importing it.

## TODO

- [ ] Native extension modules: an optional runtime mode (or a plugin in
      Python) if `.pyi` stubs prove not enough.
