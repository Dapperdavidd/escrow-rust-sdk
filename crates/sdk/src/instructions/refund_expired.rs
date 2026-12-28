use solana_instruction::Instruction;
use solana_pubkey::Pubkey;

use super::{encode, token_account_or_ata, Accounts, InstructionBuilder};
use crate::error::Result;
use crate::pda;
use crate::token::TOKEN_PROGRAM_ID;

/// Returns every undelivered milestone to the buyer once the deadline passes.
///
/// Note what is missing from the fields: a signer. The money can only go to the
/// buyer's own token account, so the program lets anyone trigger this, which
/// means a buyer who has lost their keys, or who simply is not watching, still
/// gets paid back by a keeper bot. Whoever sends the transaction pays its fee
/// and nothing else.
///
/// Only `Pending` milestones are refunded. The seller has done something on a
/// delivered or disputed one, so those belong to the review window or to the
/// arbiter rather than to a blanket refund, and the program refuses the whole
/// instruction when there is no pending milestone left to refund.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RefundExpired {
    /// Gets the money back. Must be the buyer pinned at creation.
    pub buyer: Pubkey,
    /// The buyer's name for this deal.
    pub escrow_id: u64,
    /// The mint the escrow deals in.
    pub mint: Pubkey,
    /// Where the refund goes. Defaults to the buyer's associated token account
    /// for `mint`.
    pub buyer_token_account: Option<Pubkey>,
    /// The program that owns `mint`.
    pub token_program: Pubkey,
}

impl Default for RefundExpired {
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

impl InstructionBuilder for RefundExpired {
    const DISCRIMINATOR: [u8; 8] = [118, 153, 164, 244, 40, 128, 242, 250];
    const NAME: &'static str = "refund_expired";

    fn build_for(&self, program_id: &Pubkey) -> Result<Instruction> {
        let addresses =
            pda::EscrowAddresses::derive_for_program(program_id, &self.buyer, self.escrow_id);

        Ok(Instruction {
            program_id: *program_id,
            accounts: Accounts::new()
                .writable(addresses.escrow)
                .writable(addresses.vault)
                .readonly(self.buyer)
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
