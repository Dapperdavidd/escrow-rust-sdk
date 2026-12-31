//! Helpers shared by this crate's unit tests. Not compiled into the library.
//!
//! The vendored IDLs in `idl/` are the program's published surface, and the
//! tests here read them rather than trusting the constants in this crate. Unit
//! tests use them for properties that belong to one module, such as a
//! discriminator; the exhaustive account-by-account cross-check lives in the
//! `milestone-escrow-tests` crate, which runs it against every supported version.

use std::fs;
use std::path::PathBuf;

use serde_json::Value;

/// The `idl/` directory at the root of the workspace.
pub fn idl_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../idl")
}

/// Every vendored IDL, oldest filename first.
pub fn idls() -> Vec<(String, Value)> {
    let mut entries: Vec<_> = fs::read_dir(idl_dir())
        .expect("the idl directory is part of the repo")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension()? == "json").then_some(path)
        })
        .collect();
    entries.sort();

    assert!(!entries.is_empty(), "no vendored IDLs found");

    entries
        .into_iter()
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let text = fs::read_to_string(&path).expect("vendored IDL is readable");
            let value = serde_json::from_str(&text).expect("vendored IDL is valid JSON");
            (name, value)
        })
        .collect()
}

/// The newest vendored IDL.
pub fn idl() -> Value {
    idls().pop().expect("at least one vendored IDL").1
}
