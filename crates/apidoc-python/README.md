# lsdocs-apidoc-python

First-party plugin documenting Python APIs from their source code. A plugin of [lsdocs](https://lsdocs.github.io), the documentation processor: what it does and its settings are in [Built-in plugins](https://lsdocs.github.io/plugins/#apidoc-python).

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
version. It needs nothing besides itself at run time, but a Python (3.11 or
later) to document native extension modules: that of the environment it is
installed in by pip, or the one its `python` setting names.

Source: https://github.com/lsdocs/lsdocs-apidoc-python. License: Apache-2.0 OR MIT.
