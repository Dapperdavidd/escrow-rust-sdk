use solana_instruction::Instruction;
use solana_pubkey::Pubkey;

use super::{encode, token_account_or_ata, Accounts, InstructionBuilder};
use crate::error::Result;
use crate::pda;
use crate::token::TOKEN_PROGRAM_ID;

/// Closes a settled deal and returns the rent to the buyer.
///
/// Only works once every milestone has reached a terminal state, which is what
/// [`Escrow::is_complete`] reports. Like [`CancelUnfunded`], it sweeps whatever
/// is in the vault to the buyer before closing it.
///
/// [`Escrow::is_complete`]: crate::accounts::Escrow::is_complete
/// [`CancelUnfunded`]: crate::instructions::CancelUnfunded
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CloseEscrow {
    /// Signs, and gets the rent back.
    pub buyer: Pubkey,
    /// The buyer's name for this deal.
    pub escrow_id: u64,
    /// The mint the escrow deals in.
    pub mint: Pubkey,
    /// Takes any surplus left in the vault. Defaults to the buyer's associated
    /// token account for `mint`.
    pub buyer_token_account: Option<Pubkey>,
    /// The program that owns `mint`.
    pub token_program: Pubkey,
}

impl Default for CloseEscrow {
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

impl InstructionBuilder for CloseEscrow {
    const DISCRIMINATOR: [u8; 8] = [139, 171, 94, 146, 191, 91, 144, 50];
    const NAME: &'static str = "close_escrow";

    fn build_for(&self, program_id: &Pubkey) -> Result<Instruction> {
        let addresses =
            pda::EscrowAddresses::derive_for_program(program_id, &self.buyer, self.escrow_id);

        Ok(Instruction {
            program_id: *program_id,
            accounts: Accounts::new()
                .signer_mut(self.buyer)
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
