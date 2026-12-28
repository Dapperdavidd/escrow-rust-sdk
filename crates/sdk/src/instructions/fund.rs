use solana_instruction::Instruction;
use solana_pubkey::Pubkey;

use super::{encode, token_account_or_ata, Accounts, InstructionBuilder};
use crate::error::Result;
use crate::pda;
use crate::token::TOKEN_PROGRAM_ID;

/// Moves the whole total into the vault.
///
/// There is no amount to pass: the program funds an escrow in one go, for
/// exactly `total`, or not at all. A half-funded escrow would mean every later
/// instruction had to ask whether the money behind a milestone was actually
/// there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fund {
    /// Signs, and the tokens come from their account.
    pub buyer: Pubkey,
    /// The buyer's name for this deal.
    pub escrow_id: u64,
    /// The mint the escrow deals in. Must be the one pinned at creation.
    pub mint: Pubkey,
    /// Where the tokens come from. Defaults to the buyer's associated token
    /// account for `mint`.
    pub buyer_token_account: Option<Pubkey>,
    /// The program that owns `mint`.
    pub token_program: Pubkey,
}

impl Default for Fund {
    fn default() -> Self {
        Self {
            buyer: Pubkey::default(),
            escrow_id: 0,
            mint: Pubkey::default(),
            buyer_token_account: None,
            token_program: TOKEN_PROGRAM_ID,
        }
    }
}

impl InstructionBuilder for Fund {
    const DISCRIMINATOR: [u8; 8] = [218, 188, 111, 221, 152, 113, 174, 7];
    const NAME: &'static str = "fund";

    fn build_for(&self, program_id: &Pubkey) -> Result<Instruction> {
        let addresses =
            pda::EscrowAddresses::derive_for_program(program_id, &self.buyer, self.escrow_id);

        Ok(Instruction {
            program_id: *program_id,
            accounts: Accounts::new()
                .signer(self.buyer)
                .writable(addresses.escrow)
                .writable(addresses.vault)
                .writable(token_account_or_ata(
                    self.buyer_token_account,
                    &self.buyer,
                    &self.mint,
                    &self.token_program,
                ))
                .readonly(self.mint)
                .readonly(self.token_program)
                .finish(program_id),
            data: encode(Self::NAME, Self::DISCRIMINATOR, &())?,
        })
    }
}
