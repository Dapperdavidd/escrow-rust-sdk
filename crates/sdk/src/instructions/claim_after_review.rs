use borsh::BorshSerialize;
use solana_instruction::Instruction;
use solana_pubkey::Pubkey;

use super::{
    encode, require_possible_milestone_index, token_account_or_ata, Accounts, InstructionBuilder,
};
use crate::error::Result;
use crate::pda;
use crate::token::TOKEN_PROGRAM_ID;

/// The seller takes what is left of a delivered milestone the buyer never
/// answered.
///
/// Without this a buyer could stall forever by neither releasing nor
/// disputing. The buyer keeps the whole review window to release part of it or
/// raise a dispute, and a dispute moves the milestone out of `Delivered`,
/// which closes this path.
///
/// There is no amount: the claim takes the whole remaining balance.
/// [`Escrow::claimable_at`] gives the moment it becomes available.
///
/// [`Escrow::claimable_at`]: crate::accounts::Escrow::claimable_at
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ClaimAfterReview {
    /// Signs, and gets paid. Must be the seller pinned at creation.
    pub seller: Pubkey,
    /// The buyer, used to derive the escrow. Not an account on this
    /// instruction.
    pub buyer: Pubkey,
    /// The buyer's name for this deal.
    pub escrow_id: u64,
    /// The mint the escrow deals in.
    pub mint: Pubkey,
    /// Which milestone to claim.
    pub index: u8,
    /// Where the money goes. Defaults to the seller's associated token account
    /// for `mint`.
    pub seller_token_account: Option<Pubkey>,
    /// The program that owns `mint`.
    pub token_program: Pubkey,
}

impl Default for ClaimAfterReview {
    fn default() -> Self {
        Self {
            seller: Pubkey::default(),
            buyer: Pubkey::default(),
            escrow_id: 0,
            mint: Pubkey::default(),
            index: 0,
            seller_token_account: None,
            token_program: TOKEN_PROGRAM_ID,
        }
    }
}

#[derive(BorshSerialize)]
struct Args {
    index: u8,
}

impl InstructionBuilder for ClaimAfterReview {
    const DISCRIMINATOR: [u8; 8] = [114, 16, 249, 229, 128, 156, 74, 198];
    const NAME: &'static str = "claim_after_review";

    fn build_for(&self, program_id: &Pubkey) -> Result<Instruction> {
        require_possible_milestone_index(self.index)?;
        let addresses =
            pda::EscrowAddresses::derive_for_program(program_id, &self.buyer, self.escrow_id);

        Ok(Instruction {
            program_id: *program_id,
            accounts: Accounts::new()
                .signer(self.seller)
                .writable(addresses.escrow)
                .writable(addresses.vault)
                .writable(token_account_or_ata(
                    self.seller_token_account,
                    &self.seller,
                    &self.mint,
                    &self.token_program,
                ))
                .readonly(self.mint)
                .readonly(self.token_program)
                .finish(program_id),
            data: encode(Self::NAME, Self::DISCRIMINATOR, &Args { index: self.index })?,
        })
    }
}
