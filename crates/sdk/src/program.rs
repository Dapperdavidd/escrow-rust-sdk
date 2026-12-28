//! Program identity: where the escrow program lives and which builds of it
//! this SDK speaks to.

use core::fmt;
use core::str::FromStr;

use solana_pubkey::Pubkey;

use crate::error::Error;

/// The escrow program's address on devnet and on a local validator.
///
/// Every builder in [`crate::instructions`] targets this by default. Pass a
/// different one to [`InstructionBuilder::build_for`] to drive a fork, a
/// staging deployment, or a program in somebody else's test validator.
///
/// [`InstructionBuilder::build_for`]: crate::instructions::InstructionBuilder::build_for
pub const PROGRAM_ID: Pubkey =
    Pubkey::from_str_const("HRzHDTzf8JGePsqPWykkMzRSP1W7HxC9sqQaLM8Y4Rcb");

/// The system program, which `create_escrow` needs in order to allocate the
/// escrow and the vault.
pub const SYSTEM_PROGRAM_ID: Pubkey = Pubkey::from_str_const("11111111111111111111111111111111");

/// Most milestones one escrow can carry.
///
/// The program stores milestones in a fixed-length array so an escrow's size
/// is known when it is created and never needs a realloc, which is why this is
/// a hard limit rather than a soft one.
pub const MAX_MILESTONES: usize = 8;

/// The account layout version this SDK decodes.
///
/// Written into every escrow at creation. [`Escrow::decode`] refuses anything
/// else rather than reading a layout it was not written for.
///
/// [`Escrow::decode`]: crate::accounts::Escrow::decode
pub const ESCROW_VERSION: u8 = 1;

/// The program releases this version of the SDK is tested against.
///
/// CI runs the whole suite against the binary from each of these releases, so
/// the list is a statement about what was proven, not an intention. See
/// `COMPATIBILITY.md`.
pub const SUPPORTED_PROGRAM_VERSIONS: &[&str] = &["0.1.0"];

/// A Solana cluster.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Cluster {
    /// Mainnet-beta.
    Mainnet,
    /// Devnet, where the program is deployed for testing.
    #[default]
    Devnet,
    /// A validator on the local machine, or LiteSVM in tests.
    Localnet,
}

impl Cluster {
    /// The escrow program's address on this cluster.
    ///
    /// `None` on mainnet, which is the honest answer: the program has not been
    /// audited and is not deployed there. A client that defaults to
    /// [`PROGRAM_ID`] on every cluster would happily build instructions for an
    /// address that holds nothing, and the transaction would fail far from the
    /// mistake.
    pub const fn program_id(self) -> Option<Pubkey> {
        match self {
            Cluster::Mainnet => None,
            Cluster::Devnet | Cluster::Localnet => Some(PROGRAM_ID),
        }
    }

    /// The public RPC endpoint for this cluster.
    ///
    /// The public endpoints are rate limited and are meant for development.
    /// Anything that sends transactions in anger wants its own provider.
    pub const fn rpc_url(self) -> &'static str {
        match self {
            Cluster::Mainnet => "https://api.mainnet-beta.solana.com",
            Cluster::Devnet => "https://api.devnet.solana.com",
            Cluster::Localnet => "http://127.0.0.1:8899",
        }
    }

    /// The name used on the command line and in `Anchor.toml`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Cluster::Mainnet => "mainnet",
            Cluster::Devnet => "devnet",
            Cluster::Localnet => "localnet",
        }
    }
}

impl FromStr for Cluster {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // The aliases are the ones the Solana and Anchor tools already accept,
        // so a cluster name copied from either works here too.
        match s.trim().to_ascii_lowercase().as_str() {
            "mainnet" | "mainnet-beta" | "m" => Ok(Cluster::Mainnet),
            "devnet" | "dev" | "d" => Ok(Cluster::Devnet),
            "localnet" | "localhost" | "local" | "l" => Ok(Cluster::Localnet),
            _ => Err(Error::UnknownCluster { name: s.to_owned() }),
        }
    }
}

impl fmt::Display for Cluster {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_id_matches_the_idl() {
        // The IDL is the program's published surface, and `address` in it is
        // the deployed program. If the two ever disagree, every instruction
        // this SDK builds goes to the wrong place.
        let idl = crate::test_support::idl();
        assert_eq!(idl["address"].as_str().unwrap(), PROGRAM_ID.to_string());
    }

    #[test]
    fn cluster_names_round_trip() {
        for cluster in [Cluster::Mainnet, Cluster::Devnet, Cluster::Localnet] {
            assert_eq!(cluster.as_str().parse::<Cluster>().unwrap(), cluster);
        }
    }

    #[test]
    fn cluster_accepts_the_aliases_the_solana_tools_use() {
        assert_eq!("mainnet-beta".parse::<Cluster>().unwrap(), Cluster::Mainnet);
        assert_eq!("  DevNet ".parse::<Cluster>().unwrap(), Cluster::Devnet);
        assert_eq!("localhost".parse::<Cluster>().unwrap(), Cluster::Localnet);
        assert!("mainnnet".parse::<Cluster>().is_err());
    }

    #[test]
    fn mainnet_has_no_program() {
        assert!(Cluster::Mainnet.program_id().is_none());
        assert_eq!(Cluster::Devnet.program_id(), Some(PROGRAM_ID));
    }
}
