//! Renders the bindings of the public API from its OpenRPC document into
//! `OUT_DIR`, with a list of each rendered file that the crate includes.
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use shoal_bindings::Error;

fn main() {
    writeln!(io::stdout(), "cargo::rerun-if-changed=build.rs")
        .expect("Cargo reads a build script's instructions from its stdout");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    let model =
        shoal_bindings::model(shoal_bindings::DOCUMENT).unwrap_or_else(|error| refuse(&error));
    let lua = shoal_bindings::lua_modules(&model).unwrap_or_else(|error| refuse(&error));
    embed(&out, "lua", &lua);
    let python = shoal_bindings::python::files(&model).unwrap_or_else(|error| refuse(&error));
    embed(&out, "python", &python);
}

fn refuse(error: &Error) -> ! {
    panic!("crates/shoal-bindings/openrpc.json gives no bindings: {error}")
}

/// Write each of `files` below the directory `name` in `out`, and beside it
/// a Rust array of each file's path and text, which `include!` reads.
fn embed(out: &Path, name: &str, files: &BTreeMap<String, String>) {
    let directory = out.join(name);
    let mut entries = String::new();
    for (path, text) in files {
        let file = directory.join(path);
        fs::create_dir_all(file.parent().expect("a file below the directory"))
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", directory.display()));
        write(&file, text);
        // Build output copied to another directory, as from Shoal's seed,
        // keeps this list without running the script again.
        let below_out = format!("/{name}/{path}");
        entries +=
            &format!("    ({path:?}, include_str!(concat!(env!(\"OUT_DIR\"), {below_out:?}))),\n");
    }
    write(&out.join(format!("{name}.rs")), &format!("[\n{entries}]\n"));
}

fn write(file: &Path, text: &str) {
    fs::write(file, text)
        .unwrap_or_else(|error| panic!("cannot write {}: {error}", file.display()));
}
