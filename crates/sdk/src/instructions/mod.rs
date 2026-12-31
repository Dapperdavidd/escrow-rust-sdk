//! One builder per program instruction.
//!
//! Each instruction is a struct of named parameters with a [`build`] method.
//! Named fields rather than a long positional signature is a deliberate
//! choice: `create_escrow` takes four pubkeys in a row, and two pubkeys of the
//! same type swapped at a call site is a bug no compiler catches and no amount
//! of care prevents forever.
//!
//! Three things every builder does:
//!
//! - **Derives the PDAs.** You give it the buyer and the escrow id; it works
//!   out the escrow, the vault and the event authority. The commonest serious
//!   client bug is a correct instruction sent to the wrong escrow, and this
//!   removes it.
//! - **Defaults the token accounts** to the associated token account of
//!   whichever party they belong to, which is what wallets show people. Set
//!   the field to override it; the program accepts any account that party
//!   owns with the right mint.
//! - **Validates first.** Anything the program would certainly refuse is an
//!   `Err` here, before a fee is paid.
//!
//! ```
//! use milestone_escrow::instructions::{InstructionBuilder, Release};
//! # use solana_pubkey::Pubkey;
//! # fn main() -> milestone_escrow::Result<()> {
//! # let (buyer, seller, mint) = (Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique());
//! let ix = Release {
//!     buyer,
//!     seller,
//!     mint,
//!     escrow_id: 42,
//!     index: 1,
//!     amount: 6_000_000_000,
//!     ..Default::default()
//! }
//! .build()?;
//!
//! assert_eq!(ix.data[..8], Release::DISCRIMINATOR);
//! # Ok(())
//! # }
//! ```
//!
//! [`build`]: InstructionBuilder::build

use borsh::BorshSerialize;
use solana_instruction::{AccountMeta, Instruction};
use solana_pubkey::Pubkey;

use crate::error::{Error, Result};
use crate::pda;
use crate::program::{MAX_MILESTONES, PROGRAM_ID};

mod cancel_unfunded;
mod claim_after_review;
mod close_escrow;
mod create_escrow;
mod fund;
mod mark_delivered;
mod open_dispute;
mod refund_expired;
mod release;
mod resolve_dispute;

pub use cancel_unfunded::CancelUnfunded;
pub use claim_after_review::ClaimAfterReview;
pub use close_escrow::CloseEscrow;
pub use create_escrow::CreateEscrow;
pub use fund::Fund;
pub use mark_delivered::MarkDelivered;
pub use open_dispute::OpenDispute;
pub use refund_expired::RefundExpired;
pub use release::Release;
pub use resolve_dispute::ResolveDispute;

/// Turns a struct of parameters into an [`Instruction`].
///
/// [`Self::build`] targets the deployment at [`PROGRAM_ID`];
/// [`Self::build_for`] takes any program id, which is what a fork, a staging
/// deployment or a test validator needs.
pub trait InstructionBuilder {
    /// The eight bytes Anchor puts at the front of this instruction's data.
    ///
    /// It is the first eight bytes of `sha256("global:<snake_case_name>")`.
    /// The values here are copied from the program's published IDL and checked
    /// against it in the test suite, rather than recomputed, because the IDL is
    /// what the program actually ships.
    const DISCRIMINATOR: [u8; 8];

    /// The instruction's name in the IDL, in snake case.
    const NAME: &'static str;

    /// Builds the instruction against [`PROGRAM_ID`].
    fn build(&self) -> Result<Instruction> {
        self.build_for(&PROGRAM_ID)
    }

    /// Builds the instruction against a particular deployment.
    fn build_for(&self, program_id: &Pubkey) -> Result<Instruction>;
}

/// An account list under construction.
///
/// Anchor matches accounts by position, so an instruction with the right
/// accounts in the wrong order fails in a way that is painful to debug. Each
/// builder lists its accounts through this, in the order the IDL gives, and
/// [`Self::finish`] appends the two accounts Anchor's `emit_cpi!` adds to every
/// instruction in this program.
pub(crate) struct Accounts(Vec<AccountMeta>);

impl Accounts {
    /// An empty list, sized for the longest instruction in the program.
    pub(crate) fn new() -> Self {
        Self(Vec::with_capacity(11))
    }

    /// A signer the program does not write to.
    pub(crate) fn signer(mut self, key: Pubkey) -> Self {
        self.0.push(AccountMeta::new_readonly(key, true));
        self
    }

    /// A signer whose lamports change, which means a rent payer or a rent
    /// recipient.
    pub(crate) fn signer_mut(mut self, key: Pubkey) -> Self {
        self.0.push(AccountMeta::new(key, true));
        self
    }

    /// An account the program reads.
    pub(crate) fn readonly(mut self, key: Pubkey) -> Self {
        self.0.push(AccountMeta::new_readonly(key, false));
        self
    }

    /// An account the program writes.
    pub(crate) fn writable(mut self, key: Pubkey) -> Self {
        self.0.push(AccountMeta::new(key, false));
        self
    }

    /// Appends the event authority and the program itself, which every
    /// instruction here carries because every one of them emits an event.
    pub(crate) fn finish(mut self, program_id: &Pubkey) -> Vec<AccountMeta> {
        let (event_authority, _) = pda::event_authority_address_for_program(program_id);
        self.0
            .push(AccountMeta::new_readonly(event_authority, false));
        self.0.push(AccountMeta::new_readonly(*program_id, false));
        self.0
    }
}

/// An instruction's data: the discriminator, then the arguments in borsh.
pub(crate) fn encode<A: BorshSerialize>(
    name: &'static str,
    discriminator: [u8; 8],
    args: &A,
) -> Result<Vec<u8>> {
    let mut data = Vec::with_capacity(64);
    data.extend_from_slice(&discriminator);
    args.serialize(&mut data).map_err(|reason| Error::Encode {
        what: name,
        reason: reason.to_string(),
    })?;
    Ok(data)
}

/// A party's token account: the one that was given, or their associated token
/// account for this mint.
///
/// The program accepts any account the party owns with the right mint, so the
/// field stays overridable; the ATA is only the default because it is the one
/// a wallet shows and the one a client is most likely to mean.
pub(crate) fn token_account_or_ata(
    given: Option<Pubkey>,
    owner: &Pubkey,
    mint: &Pubkey,
    token_program: &Pubkey,
) -> Pubkey {
    given.unwrap_or_else(|| pda::associated_token_address(owner, mint, token_program))
}

/// Checks a milestone index could exist at all.
///
/// A builder does not know how many milestones a particular escrow has, so
/// this is the strongest check that can be made without fetching the account:
/// an index of 8 or more is wrong for every escrow there will ever be.
pub(crate) fn require_possible_milestone_index(index: u8) -> Result<()> {
    if usize::from(index) < MAX_MILESTONES {
        Ok(())
    } else {
        Err(Error::MilestoneIndexOutOfRange {
            index,
            // The most any escrow can have. The real count is on the account.
            count: MAX_MILESTONES as u8,
        })
    }
}

/// Checks the three parties are three different wallets.
///
/// The program refuses otherwise, and for a reason worth repeating here: a
/// buyer who is also the arbiter can rule on their own dispute, which makes
/// the whole arrangement decorative.
pub(crate) fn require_distinct_parties(
    buyer: &Pubkey,
    seller: &Pubkey,
    arbiter: &Pubkey,
) -> Result<()> {
    let collision = if buyer == seller {
        Some(("buyer", "seller"))
    } else if seller == arbiter {
        Some(("seller", "arbiter"))
    } else if buyer == arbiter {
        Some(("buyer", "arbiter"))
    } else {
        None
    };

    match collision {
        Some((role, other)) => Err(Error::DuplicateParty { role, other }),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinct_parties_names_the_collision() {
        let (buyer, seller, arbiter) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        assert!(require_distinct_parties(&buyer, &seller, &arbiter).is_ok());
        assert_eq!(
            require_distinct_parties(&buyer, &buyer, &arbiter),
            Err(Error::DuplicateParty {
                role: "buyer",
                other: "seller"
            })
        );
        assert_eq!(
            require_distinct_parties(&buyer, &seller, &buyer),
            Err(Error::DuplicateParty {
                role: "buyer",
                other: "arbiter"
            })
        );
        assert_eq!(
            require_distinct_parties(&buyer, &seller, &seller),
            Err(Error::DuplicateParty {
                role: "seller",
                other: "arbiter"
            })
        );
    }

    #[test]
    fn the_event_accounts_come_last() {
        let program_id = Pubkey::new_unique();
        let signer = Pubkey::new_unique();
        let metas = Accounts::new().signer(signer).finish(&program_id);

        assert_eq!(metas.len(), 3);
        assert_eq!(metas[0].pubkey, signer);
        assert!(metas[0].is_signer && !metas[0].is_writable);
        assert_eq!(
            metas[1].pubkey,
            pda::event_authority_address_for_program(&program_id).0
        );
        assert_eq!(metas[2].pubkey, program_id);
        assert!(metas[1..]
            .iter()
            .all(|meta| !meta.is_signer && !meta.is_writable));
    }
}
