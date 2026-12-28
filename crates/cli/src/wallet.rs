//! Finding and loading the keypair that signs.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use solana_keypair::{read_keypair_file, Keypair};

/// Loads the keypair at `path`, or the Solana CLI's default one.
///
/// The default is `~/.config/solana/id.json`, which is where `solana-keygen`
/// puts it, so anyone with the Solana tools installed needs no `--keypair`.
pub fn load(path: Option<&Path>) -> Result<Keypair> {
    let path = match path {
        Some(path) => path.to_path_buf(),
        None => default_path()?,
    };

    // `read_keypair_file` returns a boxed error that is not `Send`, so it
    // cannot go into an `anyhow::Error` directly.
    read_keypair_file(&path)
        .map_err(|error| anyhow!("{error}"))
        .with_context(|| format!("reading the keypair at {}", path.display()))
}

/// Where the Solana CLI keeps its keypair.
fn default_path() -> Result<PathBuf> {
    let home = std::env::var_os("HOME")
        .context("no --keypair was given and HOME is not set, so there is nowhere to look")?;
    Ok(PathBuf::from(home)
        .join(".config")
        .join("solana")
        .join("id.json"))
}
