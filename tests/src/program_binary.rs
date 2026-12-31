//! Finding the compiled program to test against.
//!
//! The binary is a build output of the program repo, not of this one, so it is
//! fetched from that repo's releases rather than committed here. CI fetches
//! every supported version before running this suite; `scripts/fetch-program.sh`
//! does the same thing by hand.

use std::fs;
use std::path::{Path, PathBuf};

/// The program version the suite uses unless told otherwise.
///
/// The newest supported one, because that is the build a new user would be
/// talking to.
pub fn default_version() -> &'static str {
    milestone_escrow::program::SUPPORTED_PROGRAM_VERSIONS
        .last()
        .copied()
        .expect("the SDK supports at least one program version")
}

/// The root of this workspace.
fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// Where the binary for `version` is expected to be.
pub fn path(version: &str) -> PathBuf {
    // An explicit path wins, which is how you test against a build that has not
    // been released yet: point this at the program repo's target/deploy.
    if let Some(explicit) = std::env::var_os("ESCROW_PROGRAM_SO") {
        return PathBuf::from(explicit);
    }
    workspace_root()
        .join("programs")
        .join(format!("escrow-{version}.so"))
}

/// The compiled program, or a message saying how to get it.
///
/// This fails rather than skipping. A suite that quietly runs nothing when its
/// fixtures are missing is worse than one that fails, because it goes green in
/// exactly the situation where it has proven least.
pub fn load(version: &str) -> Vec<u8> {
    let path = path(version);
    fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "could not read the escrow program at {}: {error}\n\n\
             Fetch it with `scripts/fetch-program.sh {version}`, or point \
             ESCROW_PROGRAM_SO at a local build of the program.",
            Path::new(&path).display()
        )
    })
}
