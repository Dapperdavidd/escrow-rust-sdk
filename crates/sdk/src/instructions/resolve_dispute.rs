use borsh::BorshSerialize;
use solana_instruction::Instruction;
use solana_pubkey::Pubkey;

use super::{
    encode, require_distinct_parties, require_possible_milestone_index, token_account_or_ata,
    Accounts, InstructionBuilder,
};
use crate::error::Result;
use crate::pda;
use crate::token::TOKEN_PROGRAM_ID;

/// The arbiter splits a disputed milestone between the two parties.
///
/// The arbiter chooses the split and nothing else. Both destinations are
/// checked against the buyer and the seller pinned at creation, so an arbiter
/// who passes their own token account gets `InvalidDestination` rather than the
/// money.
///
/// `seller_amount` may be zero, which awards the whole milestone to the buyer,
/// or the entire remaining balance, which awards it to the seller. Whatever is
/// not given to the seller goes back to the buyer: nothing stays behind, and
/// the milestone is terminal either way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ResolveDispute {
    /// Signs. Must be the arbiter pinned at creation.
    pub arbiter: Pubkey,
    /// The buyer, who takes whatever is not awarded to the seller.
    pub buyer: Pubkey,
    /// The seller.
    pub seller: Pubkey,
    /// The buyer's name for this deal.
    pub escrow_id: u64,
    /// The mint the escrow deals in.
    pub mint: Pubkey,
    /// Which milestone is being ruled on.
    pub index: u8,
    /// How much of what is left goes to the seller, in base units. The rest
    /// goes to the buyer.
    pub seller_amount: u64,
    /// Defaults to the buyer's associated token account for `mint`.
    pub buyer_token_account: Option<Pubkey>,
    /// Defaults to the seller's associated token account for `mint`.
    pub seller_token_account: Option<Pubkey>,
    /// The program that owns `mint`.
    pub token_program: Pubkey,
}

impl Default for ResolveDispute {
    fn default() -> Self {
        Self {
            arbiter: Pubkey::default(),
            buyer: Pubkey::default(),
            seller: Pubkey::default(),
            escrow_id: 0,
            mint: Pubkey::default(),
            index: 0,
            seller_amount: 0,
            buyer_token_account: None,
            seller_token_account: None,
            token_program: TOKEN_PROGRAM_ID,
        }
    }
}

#[derive(BorshSerialize)]
struct Args {
    index: u8,
    seller_amount: u64,
}

impl InstructionBuilder for ResolveDispute {
    const DISCRIMINATOR: [u8; 8] = [231, 6, 202, 6, 96, 103, 12, 230];
    const NAME: &'static str = "resolve_dispute";

    fn build_for(&self, program_id: &Pubkey) -> Result<Instruction> {
        require_possible_milestone_index(self.index)?;
        require_distinct_parties(&self.buyer, &self.seller, &self.arbiter)?;

        let addresses =
            pda::EscrowAddresses::derive_for_program(program_id, &self.buyer, self.escrow_id);

        Ok(Instruction {
            program_id: *program_id,
            accounts: Accounts::new()
                .signer(self.arbiter)
                .writable(addresses.escrow)
                .writable(addresses.vault)
                .readonly(self.buyer)
                .readonly(self.seller)
                .writable(token_account_or_ata(
                    self.buyer_token_account,
                    &self.buyer,
                    &self.mint,
                    &self.token_program,
                ))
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
                    seller_amount: self.seller_amount,
                },
            )?,
        })
    }
}
