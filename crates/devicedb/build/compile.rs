// SPDX-License-Identifier: GPL-3.0-or-later
// The definition compiler: TOML in, Rust tables out. build.rs includes this
// file, and so does tests/compile.rs, so the refusals are tested directly.

/// Compiles every definition file, given as (path from `devices/`, text),
/// into Rust source for the tables: `FAMILIES`. An error names the file.
pub fn compile(files: &[(String, String)]) -> Result<String, String> {
    let _ = files;
    // Not yet: the definitions are refused or accepted at the next commit.
    Ok("pub static FAMILIES: &[famulus_devicedb::Family] = &[];\n".into())
}
