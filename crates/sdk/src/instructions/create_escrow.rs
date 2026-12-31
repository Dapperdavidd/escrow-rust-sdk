use borsh::BorshSerialize;
use solana_instruction::Instruction;
use solana_pubkey::Pubkey;

use super::{encode, require_distinct_parties, Accounts, InstructionBuilder};
use crate::error::{Error, Result};
use crate::pda;
use crate::program::{MAX_MILESTONES, SYSTEM_PROGRAM_ID};
use crate::token::TOKEN_PROGRAM_ID;

/// Opens a deal and its empty vault.
///
/// Signed by the buyer, who picks `escrow_id` and so can run several deals at
/// once. No money moves until [`Fund`]; this instruction only pays the rent for
/// the two accounts, which comes back on [`CancelUnfunded`] or [`CloseEscrow`].
///
/// ```
/// use milestone_escrow::instructions::{CreateEscrow, InstructionBuilder};
/// # use solana_pubkey::Pubkey;
/// # fn main() -> milestone_escrow::Result<()> {
/// let create = CreateEscrow {
///     buyer: Pubkey::new_unique(),
///     seller: Pubkey::new_unique(),
///     arbiter: Pubkey::new_unique(),
///     mint: Pubkey::new_unique(),
///     escrow_id: 42,
///     milestones: vec![7_500_000_000, 10_000_000_000, 7_500_000_000],
///     deadline: 1_900_000_000,
///     review_window: 7 * 86_400,
///     ..Default::default()
/// };
///
/// assert_eq!(create.total()?, 25_000_000_000);
/// let ix = create.build()?;
/// # Ok(())
/// # }
/// ```
///
/// [`Fund`]: crate::instructions::Fund
/// [`CancelUnfunded`]: crate::instructions::CancelUnfunded
/// [`CloseEscrow`]: crate::instructions::CloseEscrow
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CreateEscrow {
    /// Locks the funds and releases them. Signs this instruction and pays the
    /// rent for both accounts.
    pub buyer: Pubkey,
    /// Gets paid. Only its address is used, so it does not have to exist yet.
    pub seller: Pubkey,
    /// Splits a disputed milestone, and can do nothing else. Must be a third
    /// wallet, or the dispute path means nothing.
    pub arbiter: Pubkey,
    /// The one mint this deal settles in. Vetted by the program at creation
    /// and pinned on the escrow, so no later instruction can be handed a
    /// different one.
    pub mint: Pubkey,
    /// The buyer's name for this deal. Reusing an id whose escrow is still
    /// open fails on chain, because the account already exists.
    pub escrow_id: u64,
    /// What the buyer commits to each milestone, in base units, in order.
    /// Between 1 and [`MAX_MILESTONES`] of them, each greater than zero.
    pub milestones: Vec<u64>,
    /// Unix seconds after which undelivered milestones can be refunded. The
    /// program refuses a deadline that is already past.
    pub deadline: i64,
    /// Seconds the buyer gets to answer a delivery before the seller may claim
    /// it. Zero means the seller can claim the moment they mark delivery,
    /// which is a choice rather than a mistake, so it is allowed.
    pub review_window: u32,
    /// The program that owns `mint`. Defaults to SPL Token; set it to
    /// [`TOKEN_2022_PROGRAM_ID`] for a Token-2022 mint.
    ///
    /// [`TOKEN_2022_PROGRAM_ID`]: crate::token::TOKEN_2022_PROGRAM_ID
    pub token_program: Pubkey,
}

impl Default for CreateEscrow {
    fn default() -> Self {
        Self {
            buyer: Pubkey::default(),
            seller: Pubkey::default(),
            arbiter: Pubkey::default(),
            mint: Pubkey::default(),
            escrow_id: 0,
            milestones: Vec::new(),
            deadline: 0,
            review_window: 0,
            token_program: TOKEN_PROGRAM_ID,
        }
    }
}

/// The arguments as the program takes them.
///
/// `total` is passed alongside the milestones and the program checks that the
/// two agree, which catches a client that miscounted before any money is
/// locked. This builder computes it from the milestones, so the check can only
/// fail if this SDK is wrong.
#[derive(BorshSerialize)]
struct Args {
    escrow_id: u64,
    total: u64,
    milestone_amounts: Vec<u64>,
    deadline: i64,
    review_window: u32,
}

impl CreateEscrow {
    /// What the buyer will lock, which is the milestone amounts added up.
    pub fn total(&self) -> Result<u64> {
        self.validate_milestones()?;
        self.milestones
            .iter()
            .try_fold(0u64, |sum, amount| sum.checked_add(*amount))
            .ok_or(Error::TotalOverflow)
    }

    /// Checks the deadline against a clock reading.
    ///
    /// Not part of [`InstructionBuilder::build`], because a builder has no
    /// clock and the one that matters is the cluster's, not the caller's. A
    /// client that has just read a block time, or that is willing to trust the
    /// local clock, can call this to turn a certain on-chain failure into a
    /// local one.
    pub fn check_deadline(&self, now: i64) -> Result<()> {
        if self.deadline > now {
            Ok(())
        } else {
            Err(Error::DeadlineInPast {
                deadline: self.deadline,
                now,
            })
        }
    }

    fn validate_milestones(&self) -> Result<()> {
        if self.milestones.is_empty() || self.milestones.len() > MAX_MILESTONES {
            return Err(Error::MilestoneCount {
                count: self.milestones.len(),
            });
        }
        match self.milestones.iter().position(|amount| *amount == 0) {
            Some(index) => Err(Error::ZeroMilestoneAmount { index }),
            None => Ok(()),
        }
    }
}

impl InstructionBuilder for CreateEscrow {
    const DISCRIMINATOR: [u8; 8] = [253, 215, 165, 116, 36, 108, 68, 80];
    const NAME: &'static str = "create_escrow";

    fn build_for(&self, program_id: &Pubkey) -> Result<Instruction> {
        require_distinct_parties(&self.buyer, &self.seller, &self.arbiter)?;
        let total = self.total()?;

        let addresses =
            pda::EscrowAddresses::derive_for_program(program_id, &self.buyer, self.escrow_id);

        Ok(Instruction {
            program_id: *program_id,
            accounts: Accounts::new()
                .signer_mut(self.buyer)
                .readonly(self.seller)
                .readonly(self.arbiter)
                .readonly(self.mint)
                .writable(addresses.escrow)
                .writable(addresses.vault)
                .readonly(self.token_program)
                .readonly(SYSTEM_PROGRAM_ID)
                .finish(program_id),
            data: encode(
                Self::NAME,
                Self::DISCRIMINATOR,
                &Args {
                    escrow_id: self.escrow_id,
                    total,
                    milestone_amounts: self.milestones.clone(),
                    deadline: self.deadline,
                    review_window: self.review_window,
                },
            )?,
        })
    }
}
