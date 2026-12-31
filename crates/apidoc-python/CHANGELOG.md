# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/lsdocs/lsdocs-apidoc-python/compare/lsdocs-apidoc-python/v0.1.0...lsdocs-apidoc-python/v0.2.0) - 2026-12-31

### Added

- mark the parts of an API item ([#55](https://github.com/lsdocs/lsdocs-apidoc-python/pull/55))
- document native extension modules ([#52](https://github.com/lsdocs/lsdocs-apidoc-python/pull/52))
- types in signatures are links ([#48](https://github.com/lsdocs/lsdocs-apidoc-python/pull/48))
- images in doc comments, and warnings at their place ([#47](https://github.com/lsdocs/lsdocs-apidoc-python/pull/47))
- show the comment of every overload ([#46](https://github.com/lsdocs/lsdocs-apidoc-python/pull/46))
- generate API pages and notice new files ([#43](https://github.com/lsdocs/lsdocs-apidoc-python/pull/43))
- follow re-exports ([#41](https://github.com/lsdocs/lsdocs-apidoc-python/pull/41))
- groups ([#38](https://github.com/lsdocs/lsdocs-apidoc-python/pull/38))
- [**breaking**] syntax keys on paths; nested paths override ([#37](https://github.com/lsdocs/lsdocs-apidoc-python/pull/37))
- [**breaking**] python vocabulary ([#33](https://github.com/lsdocs/lsdocs-apidoc-python/pull/33))
- the lsdocs-apidoc-python executable ([#30](https://github.com/lsdocs/lsdocs-apidoc-python/pull/30))
- record where docstring lines are ([#28](https://github.com/lsdocs/lsdocs-apidoc-python/pull/28))

### Fixed

- notice stubs, packages and modules that are added ([#44](https://github.com/lsdocs/lsdocs-apidoc-python/pull/44))
- count the group tags of every overload ([#39](https://github.com/lsdocs/lsdocs-apidoc-python/pull/39))
- a README for the PyPI package ([#32](https://github.com/lsdocs/lsdocs-apidoc-python/pull/32))

### Other

- bump lsdocs-apidoc ([#51](https://github.com/lsdocs/lsdocs-apidoc-python/pull/51))
- bump lsdocs-apidoc and document the directive options ([#42](https://github.com/lsdocs/lsdocs-apidoc-python/pull/42))
- py:const takes variables too ([#35](https://github.com/lsdocs/lsdocs-apidoc-python/pull/35))
- apidoc's hooks in the generate stage, with priorities ([#27](https://github.com/lsdocs/lsdocs-apidoc-python/pull/27))
- apidoc's stages ([#26](https://github.com/lsdocs/lsdocs-apidoc-python/pull/26))
- [**breaking**] collections and typed syntax items ([#25](https://github.com/lsdocs/lsdocs-apidoc-python/pull/25))
- build on the hook API ([#23](https://github.com/lsdocs/lsdocs-apidoc-python/pull/23))
- *(apidoc-python)* protocol 1.0-rc.1, project root in tests ([#19](https://github.com/lsdocs/lsdocs-apidoc-python/pull/19))
- parse generated pages with the parser-myst dialect ([#16](https://github.com/lsdocs/lsdocs-apidoc-python/pull/16))

## [0.1.0](https://github.com/lsdocs/lsdocs-apidoc-python/releases/tag/lsdocs-apidoc-python/v0.1.0) - 2026-11-23

### Added

- release automation ([#3](https://github.com/lsdocs/lsdocs-apidoc-python/pull/3))
- *(apidoc-plugin)* reject unknown settings
- *(host)* plugin settings in .config/ (Phase 13)
- *(apidoc-python)* Python API documentation (Phase 12c)

### Fixed

- settings of the wrong kind are errors; stale options wording

### Other

- *(deps)* update rust dependencies to v0.0.23 ([#11](https://github.com/lsdocs/lsdocs-apidoc-python/pull/11))
- plugin settings in .config/
- per-crate MSRV
