# Native extension modules: plan

Spec: `docs/superpowers/specs/2026-12-26-native-modules-design.md`. Test
first, each step.

1. `inspect_native.py`: a module as the text of a stub. Tests run it on
   fixtures that say what each binding framework says, and on modules of
   CPython.
2. `runtime.rs`: find the interpreter, keep the process, time out, report a
   crash and go on.
3. `extract.rs`: native files in packages, module entries, items without
   lines of a source.
4. `compare.rs`: what differs from a stub, and the docstrings it lacks.
5. README, review, `nur ci`, `nur deny`, `nur msrv`.

Then lsdocs: the bump, the wheel, and the guide.
