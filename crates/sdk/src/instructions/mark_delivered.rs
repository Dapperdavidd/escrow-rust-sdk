use borsh::BorshSerialize;
use solana_instruction::Instruction;
use solana_pubkey::Pubkey;

use super::{encode, require_possible_milestone_index, Accounts, InstructionBuilder};
use crate::error::Result;
use crate::pda;

/// The seller records that a milestone shipped, with the hash of the paperwork
/// behind it.
///
/// The program never looks at the document: it anchors the hash on chain and
/// starts the buyer's review window. What the hash is of is between the two
/// parties, and whatever they agree on should be hashed the same way by both
/// of them.
///
/// Only works before the deadline. Past it the buyer is entitled to a refund,
/// so a late delivery cannot open a fresh review window.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct MarkDelivered {
    /// Signs. Must be the seller pinned at creation.
    pub seller: Pubkey,
    /// The buyer, which is half of the escrow's address. Not an account on
    /// this instruction; it is only used to derive the escrow.
    pub buyer: Pubkey,
    /// The buyer's name for this deal.
    pub escrow_id: u64,
    /// Which milestone shipped.
    pub index: u8,
    /// Hash of the delivery evidence. All zeroes is accepted by the program
    /// but means "no evidence", since that is what an undelivered milestone
    /// holds.
    pub evidence_hash: [u8; 32],
}

#[derive(BorshSerialize)]
struct Args {
    index: u8,
    evidence_hash: [u8; 32],
}

impl InstructionBuilder for MarkDelivered {
    const DISCRIMINATOR: [u8; 8] = [240, 118, 188, 142, 64, 85, 107, 18];
    const NAME: &'static str = "mark_delivered";

    fn build_for(&self, program_id: &Pubkey) -> Result<Instruction> {
        require_possible_milestone_index(self.index)?;
        let (escrow, _) = pda::escrow_address_for_program(program_id, &self.buyer, self.escrow_id);

        Ok(Instruction {
            program_id: *program_id,
            accounts: Accounts::new()
                .signer(self.seller)
                .writable(escrow)
                .finish(program_id),
            data: encode(
                Self::NAME,
                Self::DISCRIMINATOR,
                &Args {
                    index: self.index,
                    evidence_hash: self.evidence_hash,
                },
            )?,
        })
    }
}
