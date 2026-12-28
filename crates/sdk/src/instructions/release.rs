use borsh::BorshSerialize;
use solana_instruction::Instruction;
use solana_pubkey::Pubkey;

use super::{
    encode, require_possible_milestone_index, token_account_or_ata, Accounts, InstructionBuilder,
};
use crate::error::{Error, Result};
use crate::pda;
use crate::token::TOKEN_PROGRAM_ID;

/// The buyer pays out all or part of a milestone.
///
/// Partial amounts are allowed because half a shipment is a real outcome: the
/// milestone keeps its state and its remaining balance until the rest is
/// settled. A `Pending` milestone can be released too, which is how a buyer
/// pays a deposit before anything ships.
///
/// Use [`Escrow::remaining`] for the largest amount that will be accepted.
///
/// [`Escrow::remaining`]: crate::accounts::Escrow::remaining
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Release {
    /// Signs. Must be the buyer pinned at creation.
    pub buyer: Pubkey,
    /// Gets paid. Must be the seller pinned at creation; the program checks it
    /// against the escrow, so a wrong address here fails rather than pays.
    pub seller: Pubkey,
    /// The buyer's name for this deal.
    pub escrow_id: u64,
    /// The mint the escrow deals in.
    pub mint: Pubkey,
    /// Which milestone to pay.
    pub index: u8,
    /// How much, in base units. Must be greater than zero and no more than
    /// what is left on the milestone.
    pub amount: u64,
    /// Where the money goes. Defaults to the seller's associated token account
    /// for `mint`.
    pub seller_token_account: Option<Pubkey>,
    /// The program that owns `mint`.
    pub token_program: Pubkey,
}

impl Default for Release {
    fn default() -> Self {
        Self {
            buyer: Pubkey::default(),
            seller: Pubkey::default(),
            escrow_id: 0,
            mint: Pubkey::default(),
            index: 0,
            amount: 0,
            seller_token_account: None,
            token_program: TOKEN_PROGRAM_ID,
        }
    }
}

#[derive(BorshSerialize)]
struct Args {
    index: u8,
    amount: u64,
}

impl InstructionBuilder for Release {
    const DISCRIMINATOR: [u8; 8] = [253, 249, 15, 206, 28, 127, 193, 241];
    const NAME: &'static str = "release";

    fn build_for(&self, program_id: &Pubkey) -> Result<Instruction> {
        require_possible_milestone_index(self.index)?;
        if self.amount == 0 {
            return Err(Error::ZeroAmount { what: "amount" });
        }

        let addresses =
            pda::EscrowAddresses::derive_for_program(program_id, &self.buyer, self.escrow_id);

        Ok(Instruction {
            program_id: *program_id,
            accounts: Accounts::new()
                .signer(self.buyer)
                .writable(addresses.escrow)
                .writable(addresses.vault)
                .readonly(self.seller)
                .writable(token_account_or_ata(
                    self.seller_token_account,
                    &self.seller,
                    &self.mint,
                    &self.token_program,
                ))
                .readonly(self.mint)
                .readonly(self.token_program)
                .finish(program_id),
            data: encode(
                Self::NAME,
                Self::DISCRIMINATOR,
                &Args {
                    index: self.index,
                    amount: self.amount,
                },
            )?,
        })
    }
}
