use borsh::BorshSerialize;
use solana_instruction::Instruction;
use solana_pubkey::Pubkey;

use super::{encode, require_possible_milestone_index, Accounts, InstructionBuilder};
use crate::error::Result;
use crate::pda;

/// Freezes one milestone until the arbiter rules on it.
///
/// A dispute is deliberately narrow: it stops this milestone and nothing else,
/// so a buyer cannot freeze a whole deal by objecting to one shipment. It also
/// closes the seller's claim path for that milestone, since the claim only
/// applies to a `Delivered` one.
///
/// Either the buyer or the seller may open one, which is why `party` is a
/// single field rather than a role: the program checks the signer against both
/// pinned addresses.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct OpenDispute {
    /// Signs. Must be the buyer or the seller pinned at creation.
    pub party: Pubkey,
    /// The buyer, used to derive the escrow. The same as `party` when it is
    /// the buyer who is objecting.
    pub buyer: Pubkey,
    /// The buyer's name for this deal.
    pub escrow_id: u64,
    /// Which milestone is in dispute.
    pub index: u8,
}

#[derive(BorshSerialize)]
struct Args {
    index: u8,
}

impl InstructionBuilder for OpenDispute {
    const DISCRIMINATOR: [u8; 8] = [137, 25, 99, 119, 23, 223, 161, 42];
    const NAME: &'static str = "open_dispute";

    fn build_for(&self, program_id: &Pubkey) -> Result<Instruction> {
        require_possible_milestone_index(self.index)?;
        let (escrow, _) = pda::escrow_address_for_program(program_id, &self.buyer, self.escrow_id);

        Ok(Instruction {
            program_id: *program_id,
            accounts: Accounts::new()
                .signer(self.party)
                .writable(escrow)
                .finish(program_id),
            data: encode(Self::NAME, Self::DISCRIMINATOR, &Args { index: self.index })?,
        })
    }
}
