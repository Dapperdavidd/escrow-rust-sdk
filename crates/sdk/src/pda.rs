//! Program-derived addresses.
//!
//! Every account the program derives is derived here too, from the same seeds,
//! so a client never has to hold an address it cannot recompute. The seed
//! constants are checked against the program's IDL in this module's tests.
//!
//! # On panics
//!
//! These call [`Pubkey::find_program_address`], which panics if none of the
//! 256 candidate bumps yields an off-curve address. That is not a case a
//! caller can provoke: it needs all 256 hashes of the seeds to land on the
//! ed25519 curve at once, which happens with probability around `2^-256`. The
//! alternative is a `Result` on every address in the crate for an outcome that
//! will not occur before the sun does, so these return the address directly,
//! the way the rest of the Solana ecosystem does.

use solana_pubkey::Pubkey;

use crate::program::PROGRAM_ID;
use crate::token::{ASSOCIATED_TOKEN_PROGRAM_ID, TOKEN_PROGRAM_ID};

/// Seed prefix for the `Escrow` state account.
pub const ESCROW_SEED: &[u8] = b"escrow";

/// Seed prefix for the token vault the escrow PDA owns.
pub const VAULT_SEED: &[u8] = b"vault";

/// Seed for the event authority Anchor's `emit_cpi!` signs its events with.
///
/// The name is Anchor's, including the leading underscores. Every instruction
/// in this program emits an event, so every instruction carries this account.
pub const EVENT_AUTHORITY_SEED: &[u8] = b"__event_authority";

/// The escrow for one buyer and one of their escrow ids, with its bump.
///
/// The id is the buyer's to choose, which is how one buyer runs several deals
/// at once. Reusing an id whose escrow is still open will make
/// [`CreateEscrow`] fail on chain, because the account already exists.
///
/// [`CreateEscrow`]: crate::instructions::CreateEscrow
pub fn escrow_address(buyer: &Pubkey, escrow_id: u64) -> (Pubkey, u8) {
    escrow_address_for_program(&PROGRAM_ID, buyer, escrow_id)
}

/// [`escrow_address`], against a deployment other than [`PROGRAM_ID`].
pub fn escrow_address_for_program(
    program_id: &Pubkey,
    buyer: &Pubkey,
    escrow_id: u64,
) -> (Pubkey, u8) {
    Pubkey::find_program_address(
        &[ESCROW_SEED, buyer.as_ref(), &escrow_id.to_le_bytes()],
        program_id,
    )
}

/// The token vault belonging to an escrow, with its bump.
pub fn vault_address(escrow: &Pubkey) -> (Pubkey, u8) {
    vault_address_for_program(&PROGRAM_ID, escrow)
}

/// [`vault_address`], against a deployment other than [`PROGRAM_ID`].
pub fn vault_address_for_program(program_id: &Pubkey, escrow: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[VAULT_SEED, escrow.as_ref()], program_id)
}

/// The event authority, with its bump.
pub fn event_authority_address() -> (Pubkey, u8) {
    event_authority_address_for_program(&PROGRAM_ID)
}

/// [`event_authority_address`], against a deployment other than [`PROGRAM_ID`].
pub fn event_authority_address_for_program(program_id: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[EVENT_AUTHORITY_SEED], program_id)
}

/// Both of an escrow's addresses in one call, which is what most callers want.
///
/// ```
/// use milestone_escrow::pda;
/// # use solana_pubkey::Pubkey;
/// let buyer = Pubkey::new_unique();
/// let addresses = pda::EscrowAddresses::derive(&buyer, 42);
/// assert_eq!(addresses.escrow, pda::escrow_address(&buyer, 42).0);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct EscrowAddresses {
    /// The escrow state account.
    pub escrow: Pubkey,
    /// Its bump, which the program stores on the account.
    pub escrow_bump: u8,
    /// The token vault the escrow PDA owns.
    pub vault: Pubkey,
    /// Its bump, also stored on the account.
    pub vault_bump: u8,
}

impl EscrowAddresses {
    /// Derives both addresses for a buyer's escrow id.
    pub fn derive(buyer: &Pubkey, escrow_id: u64) -> Self {
        Self::derive_for_program(&PROGRAM_ID, buyer, escrow_id)
    }

    /// [`Self::derive`], against a deployment other than [`PROGRAM_ID`].
    pub fn derive_for_program(program_id: &Pubkey, buyer: &Pubkey, escrow_id: u64) -> Self {
        let (escrow, escrow_bump) = escrow_address_for_program(program_id, buyer, escrow_id);
        let (vault, vault_bump) = vault_address_for_program(program_id, &escrow);
        Self {
            escrow,
            escrow_bump,
            vault,
            vault_bump,
        }
    }
}

/// The associated token account for an owner and a mint.
///
/// `token_program` is the program that owns the *mint*: [`TOKEN_PROGRAM_ID`]
/// for a classic mint, [`TOKEN_2022_PROGRAM_ID`] for a Token-2022 one. Passing
/// the wrong one derives a real address that simply holds nothing.
///
/// An escrow never requires that a party's token account be their ATA — any
/// account they own with the right mint is accepted — but the ATA is what
/// wallets show people, so it is the sensible default for a client to reach
/// for.
///
/// [`TOKEN_2022_PROGRAM_ID`]: crate::token::TOKEN_2022_PROGRAM_ID
pub fn associated_token_address(owner: &Pubkey, mint: &Pubkey, token_program: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[owner.as_ref(), token_program.as_ref(), mint.as_ref()],
        &ASSOCIATED_TOKEN_PROGRAM_ID,
    )
    .0
}

/// [`associated_token_address`] for a classic SPL Token mint.
pub fn associated_token_address_default(owner: &Pubkey, mint: &Pubkey) -> Pubkey {
    associated_token_address(owner, mint, &TOKEN_PROGRAM_ID)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support;

    /// Pulls the constant seeds the IDL records for one instruction's account.
    fn idl_const_seeds(idl: &serde_json::Value, instruction: &str, account: &str) -> Vec<Vec<u8>> {
        idl["instructions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|ix| ix["name"] == instruction)
            .unwrap_or_else(|| panic!("the IDL has no `{instruction}`"))["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|acct| acct["name"] == account)
            .unwrap_or_else(|| panic!("`{instruction}` has no `{account}` account"))["pda"]["seeds"]
            .as_array()
            .unwrap_or_else(|| panic!("`{account}` is not a PDA in the IDL"))
            .iter()
            .filter(|seed| seed["kind"] == "const")
            .map(|seed| {
                seed["value"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|byte| u8::try_from(byte.as_u64().unwrap()).unwrap())
                    .collect()
            })
            .collect()
    }

    #[test]
    fn seeds_match_the_idl() {
        for (name, idl) in test_support::idls() {
            assert_eq!(
                idl_const_seeds(&idl, "create_escrow", "escrow"),
                vec![ESCROW_SEED.to_vec()],
                "escrow seed drifted in {name}"
            );
            assert_eq!(
                idl_const_seeds(&idl, "create_escrow", "vault"),
                vec![VAULT_SEED.to_vec()],
                "vault seed drifted in {name}"
            );
        }
    }

    #[test]
    fn every_vault_in_the_idl_uses_the_same_seeds() {
        // The vault is derived in seven instructions. If one of them ever
        // derived it differently, a builder here would quietly send the right
        // instruction to the wrong account.
        let idl = test_support::idl();
        for instruction in idl["instructions"].as_array().unwrap() {
            let name = instruction["name"].as_str().unwrap();
            let has_vault = instruction["accounts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|acct| acct["name"] == "vault");
            if has_vault {
                assert_eq!(
                    idl_const_seeds(&idl, name, "vault"),
                    vec![VAULT_SEED.to_vec()],
                    "vault seed differs in {name}"
                );
            }
        }
    }

    #[test]
    fn the_escrow_id_changes_the_address() {
        let buyer = Pubkey::new_unique();
        assert_ne!(escrow_address(&buyer, 1).0, escrow_address(&buyer, 2).0);
    }

    #[test]
    fn the_buyer_changes_the_address() {
        let (first, second) = (Pubkey::new_unique(), Pubkey::new_unique());
        assert_ne!(escrow_address(&first, 7).0, escrow_address(&second, 7).0);
    }

    #[test]
    fn the_program_id_changes_every_address() {
        let buyer = Pubkey::new_unique();
        let other = Pubkey::new_unique();
        assert_ne!(
            escrow_address(&buyer, 1).0,
            escrow_address_for_program(&other, &buyer, 1).0
        );
        assert_ne!(
            event_authority_address().0,
            event_authority_address_for_program(&other).0
        );
    }

    #[test]
    fn escrow_addresses_agrees_with_the_single_derivations() {
        let buyer = Pubkey::new_unique();
        let addresses = EscrowAddresses::derive(&buyer, 9);
        let (escrow, escrow_bump) = escrow_address(&buyer, 9);
        let (vault, vault_bump) = vault_address(&escrow);
        assert_eq!(
            addresses,
            EscrowAddresses {
                escrow,
                escrow_bump,
                vault,
                vault_bump,
            }
        );
    }

    /// A fixed buyer for the known-answer tests below.
    const BUYER: Pubkey = Pubkey::from_str_const("4Nd1mBQtrMJVYVfKf2PJy9NZUZdTAsp7D4xWLs4gDB4T");

    /// Mainnet USDC.
    const USDC: Pubkey = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");

    // The four tests below pin addresses that were derived by a second,
    // independent implementation of `find_program_address` rather than by this
    // crate. Properties like "a different id gives a different address" would
    // all still hold if the seed order were swapped or a seed dropped; these
    // would not.

    #[test]
    fn the_escrow_derivation_matches_the_known_answer() {
        let (escrow, bump) = escrow_address(&BUYER, 42);
        assert_eq!(
            escrow.to_string(),
            "9iRgLbrtbc8RvtbrUbUt7xtspee2Pzbnp4pkAtpwGfyZ"
        );
        assert_eq!(bump, 255);
    }

    #[test]
    fn the_vault_derivation_matches_the_known_answer() {
        let (escrow, _) = escrow_address(&BUYER, 42);
        let (vault, bump) = vault_address(&escrow);
        assert_eq!(
            vault.to_string(),
            "BUpWWZhmPXCNTucTKY2JmZT41XQ8NdQzBzVzTvgmRUAt"
        );
        assert_eq!(bump, 254);
    }

    #[test]
    fn the_event_authority_matches_the_known_answer() {
        let (authority, bump) = event_authority_address();
        assert_eq!(
            authority.to_string(),
            "5EXXnQC8sXHWDrewpgi9ZgSoFK7Xw9gvErex6VXTPpV6"
        );
        assert_eq!(bump, 254);
    }

    #[test]
    fn the_ata_derivation_matches_the_known_answer() {
        assert_eq!(
            associated_token_address_default(&BUYER, &USDC).to_string(),
            "F8biqkCRK2tHR6EncrcXDGgVTkGRrtojqyW39w41Qspn"
        );
    }

    #[test]
    fn the_token_program_changes_the_ata() {
        let owner = Pubkey::new_unique();
        let mint = Pubkey::new_unique();
        assert_ne!(
            associated_token_address(&owner, &mint, &TOKEN_PROGRAM_ID),
            associated_token_address(&owner, &mint, &crate::token::TOKEN_2022_PROGRAM_ID)
        );
    }
}
