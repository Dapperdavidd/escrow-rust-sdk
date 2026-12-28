use solana_instruction::Instruction;
use solana_pubkey::Pubkey;

use super::{encode, token_account_or_ata, Accounts, InstructionBuilder};
use crate::error::Result;
use crate::pda;
use crate::token::TOKEN_PROGRAM_ID;

/// Backs out of a deal the buyer never funded, returning the rent.
///
/// Separate from [`CloseEscrow`] because the two have opposite preconditions:
/// this one requires that nothing has happened, that one that everything has.
/// One instruction accepting either end of the lifecycle is exactly the loose
/// check that lets an escrow be closed halfway through.
///
/// The vault is swept to the buyer's token account before it is closed, which
/// matters because anyone can send tokens to a vault: without the sweep a
/// stranger could strand the buyer's rent for the price of one base unit.
///
/// [`CloseEscrow`]: crate::instructions::CloseEscrow
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CancelUnfunded {
    /// Signs, and gets the rent back.
    pub buyer: Pubkey,
    /// The buyer's name for this deal.
    pub escrow_id: u64,
    /// The mint the escrow deals in.
    pub mint: Pubkey,
    /// Takes anything sitting in the vault. Defaults to the buyer's associated
    /// token account for `mint`.
    pub buyer_token_account: Option<Pubkey>,
    /// The program that owns `mint`.
    pub token_program: Pubkey,
}

impl Default for CancelUnfunded {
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

impl InstructionBuilder for CancelUnfunded {
    const DISCRIMINATOR: [u8; 8] = [7, 11, 92, 226, 201, 56, 156, 158];
    const NAME: &'static str = "cancel_unfunded";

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
