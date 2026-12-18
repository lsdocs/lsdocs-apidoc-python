//! `lsdocs-apidoc-python`: the plugin as an executable (`run-plugin`).

use std::process::ExitCode;

fn main() -> ExitCode {
    lsdocs_plugin_sdk::main(lsdocs_apidoc_python::plugin())
}
