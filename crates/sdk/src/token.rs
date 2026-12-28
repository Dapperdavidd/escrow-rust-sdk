//! The token program addresses an escrow deals with.
//!
//! These are fixed network-wide, so they are consts rather than something to
//! look up. They are here so a caller does not have to depend on the `spl-*`
//! crates only to name a program it never calls directly.

use solana_pubkey::Pubkey;

/// The original SPL Token program, which is what USDC and most mints use.
pub const TOKEN_PROGRAM_ID: Pubkey =
    Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");

/// SPL Token-2022.
///
/// The escrow program accepts a Token-2022 mint only if every extension on it
/// is one that cannot change a balance or block a transfer; see the program's
/// `mint_policy`. A mint with a transfer fee, a transfer hook, a permanent
/// delegate or a pause authority is refused at creation with
/// [`UnsupportedMint`].
///
/// [`UnsupportedMint`]: crate::EscrowErrorCode::UnsupportedMint
pub const TOKEN_2022_PROGRAM_ID: Pubkey =
    Pubkey::from_str_const("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");

/// The Associated Token Account program, which owns the ATA derivation.
pub const ASSOCIATED_TOKEN_PROGRAM_ID: Pubkey =
    Pubkey::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");

/// Whether `program_id` is a token program this SDK knows how to build for.
pub fn is_token_program(program_id: &Pubkey) -> bool {
    *program_id == TOKEN_PROGRAM_ID || *program_id == TOKEN_2022_PROGRAM_ID
}
