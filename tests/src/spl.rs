//! The two SPL Token account layouts, written out by hand.
//!
//! The harness needs to put a mint and some token accounts on its chain, and
//! `spl-token` is built on an older generation of the Solana crates than this
//! workspace: its `Pubkey` is a different type to the compiler, so every
//! address would have to be converted through its bytes on the way in and out.
//! Both layouts are fixed, small and part of the token program's published
//! interface, so writing them here costs less than the conversions and makes
//! the test data explicit.

use solana_pubkey::Pubkey;

/// A classic SPL Token mint, in bytes.
pub const MINT_LEN: usize = 82;

/// A classic SPL Token account, in bytes.
pub const TOKEN_ACCOUNT_LEN: usize = 165;

/// `COption<T>` is a four-byte little-endian tag and then the value, with the
/// value's bytes still present when the tag says `None`.
fn c_option(tag: bool, value: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + value.len());
    out.extend_from_slice(&u32::from(tag).to_le_bytes());
    out.extend_from_slice(value);
    out
}

/// An initialised mint with no authorities and no supply recorded.
///
/// The escrow program reads only `decimals` off the mint, for
/// `transfer_checked`, and the mint policy reads the extensions, of which a
/// classic mint has none.
pub fn mint(decimals: u8) -> Vec<u8> {
    let mut data = Vec::with_capacity(MINT_LEN);
    data.extend_from_slice(&c_option(false, &[0u8; 32])); // mint_authority
    data.extend_from_slice(&0u64.to_le_bytes()); // supply
    data.push(decimals);
    data.push(1); // is_initialized
    data.extend_from_slice(&c_option(false, &[0u8; 32])); // freeze_authority
    debug_assert_eq!(data.len(), MINT_LEN);
    data
}

/// An initialised token account holding `amount` of `mint` for `owner`.
pub fn token_account(mint: &Pubkey, owner: &Pubkey, amount: u64) -> Vec<u8> {
    let mut data = Vec::with_capacity(TOKEN_ACCOUNT_LEN);
    data.extend_from_slice(mint.as_ref());
    data.extend_from_slice(owner.as_ref());
    data.extend_from_slice(&amount.to_le_bytes());
    data.extend_from_slice(&c_option(false, &[0u8; 32])); // delegate
    data.push(1); // state: Initialized
    data.extend_from_slice(&c_option(false, &0u64.to_le_bytes())); // is_native
    data.extend_from_slice(&0u64.to_le_bytes()); // delegated_amount
    data.extend_from_slice(&c_option(false, &[0u8; 32])); // close_authority
    debug_assert_eq!(data.len(), TOKEN_ACCOUNT_LEN);
    data
}

/// The balance on a token account, or `None` if the bytes are not one.
pub fn balance_of(data: &[u8]) -> Option<u64> {
    let bytes: [u8; 8] = data.get(64..72)?.try_into().ok()?;
    (data.len() >= TOKEN_ACCOUNT_LEN).then(|| u64::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_account_reads_back_its_own_balance() {
        let (mint, owner) = (Pubkey::new_unique(), Pubkey::new_unique());
        let data = token_account(&mint, &owner, 25_000_000_000);
        assert_eq!(balance_of(&data), Some(25_000_000_000));
        assert_eq!(&data[..32], mint.as_ref());
        assert_eq!(&data[32..64], owner.as_ref());
    }

    #[test]
    fn a_mint_keeps_its_decimals_where_the_token_program_looks() {
        // Offset 44 is past the mint authority's COption and the supply.
        assert_eq!(mint(6)[44], 6);
        assert_eq!(mint(6)[45], 1, "is_initialized");
    }

    #[test]
    fn balances_are_not_read_out_of_something_shorter() {
        assert_eq!(balance_of(&[0u8; 72]), None);
    }
}
