//! The program's on-chain state, and how to read it.
//!
//! These structs mirror the program's accounts byte for byte. They are plain
//! [`borsh`] types rather than Anchor ones, and the test suite checks their
//! layout, their discriminator and their size against the program's IDL, so a
//! change on either side shows up as a failing test.

use borsh::{BorshDeserialize, BorshSerialize};
use solana_pubkey::Pubkey;

use crate::error::{Error, Result};
use crate::program::{ESCROW_VERSION, MAX_MILESTONES};

/// Where the deal as a whole stands.
///
/// The lifecycle is `Created -> Funded -> Completed`, and it only runs that
/// way: nothing moves an escrow backwards.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, BorshSerialize, BorshDeserialize)]
pub enum EscrowStatus {
    /// The accounts exist but the vault is empty. The buyer can fund it or
    /// cancel it, and nothing else can happen yet.
    Created,
    /// The vault holds the total and milestones can move.
    Funded,
    /// Every milestone reached a terminal state, so the escrow can be closed
    /// and its rent reclaimed.
    Completed,
}

impl EscrowStatus {
    /// The name the IDL and the program's source use.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Created => "Created",
            Self::Funded => "Funded",
            Self::Completed => "Completed",
        }
    }
}

impl core::fmt::Display for EscrowStatus {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.name())
    }
}

/// Where one milestone stands.
///
/// `Pending -> Delivered -> Released` is the normal path, `Disputed ->
/// Resolved` is the arbiter's, and `Refunded` is the way out after the
/// deadline. [`Self::is_terminal`] marks the three states a milestone never
/// leaves.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, BorshSerialize, BorshDeserialize)]
pub enum MilestoneState {
    /// Nothing has happened to it yet. The buyer may still release it early,
    /// which is how a deposit is paid.
    Pending,
    /// The seller marked it delivered, which started the buyer's review
    /// window.
    Delivered,
    /// Paid to the seller in full.
    Released,
    /// Frozen for the arbiter by the buyer or the seller.
    Disputed,
    /// The arbiter split it. Terminal whichever way the split went.
    Resolved,
    /// Returned to the buyer after the deadline.
    Refunded,
}

impl MilestoneState {
    /// Whether this milestone can still change.
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Released | Self::Resolved | Self::Refunded)
    }

    /// The name the IDL and the program's source use.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Pending => "Pending",
            Self::Delivered => "Delivered",
            Self::Released => "Released",
            Self::Disputed => "Disputed",
            Self::Resolved => "Resolved",
            Self::Refunded => "Refunded",
        }
    }
}

impl core::fmt::Display for MilestoneState {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.name())
    }
}

/// One tranche of a deal.
#[derive(Clone, Copy, PartialEq, Eq, Debug, BorshSerialize, BorshDeserialize)]
pub struct Milestone {
    /// What the buyer committed to this milestone, in base units.
    pub amount: u64,
    /// Paid to the seller so far, possibly over several partial releases.
    pub released: u64,
    /// Returned to the buyer so far.
    pub refunded: u64,
    /// Where it stands.
    pub state: MilestoneState,
    /// Hash of the seller's delivery evidence; all zeroes until delivery is
    /// marked. The program never looks at the document behind it.
    pub evidence_hash: [u8; 32],
    /// When delivery was marked, in Unix seconds. Zero until then.
    pub delivered_at: i64,
}

impl Milestone {
    /// The serialised size of one milestone.
    pub const LEN: usize = 8 + 8 + 8 + 1 + 32 + 8;

    /// What is still sitting in the vault for this milestone.
    ///
    /// `None` only if `released + refunded` exceeds `amount`, which the
    /// program keeps as an invariant; it means the account was not written by
    /// the program, or this SDK read a layout it should have refused. Use
    /// [`Escrow::remaining`] to get that as an error naming the milestone.
    pub const fn remaining(&self) -> Option<u64> {
        match self.released.checked_add(self.refunded) {
            Some(paid) => self.amount.checked_sub(paid),
            None => None,
        }
    }

    /// Whether this milestone can still change.
    pub const fn is_terminal(&self) -> bool {
        self.state.is_terminal()
    }

    /// Whether any delivery evidence has been recorded.
    pub fn has_evidence(&self) -> bool {
        self.evidence_hash != [0u8; 32]
    }
}

/// A deal.
///
/// One of these is created per buyer per `escrow_id`, at the address
/// [`pda::escrow_address`] gives. The milestone array is fixed-length so the
/// account never needs a realloc; only the first `milestone_count` entries
/// belong to the deal, which is what [`Self::milestones`] returns.
///
/// [`pda::escrow_address`]: crate::pda::escrow_address
#[derive(Clone, Copy, PartialEq, Eq, Debug, BorshSerialize, BorshDeserialize)]
pub struct Escrow {
    /// Layout version. This SDK reads [`ESCROW_VERSION`] and refuses the rest.
    pub version: u8,
    /// Bump for the escrow's own address.
    pub bump: u8,
    /// Bump for the vault's address.
    pub vault_bump: u8,
    /// Locks the funds and releases them. Also the rent payer, and the only
    /// account that gets the rent back.
    pub buyer: Pubkey,
    /// Gets paid.
    pub seller: Pubkey,
    /// Splits a disputed milestone, and can do nothing else. In particular an
    /// arbiter cannot send funds anywhere but to the buyer or the seller.
    pub arbiter: Pubkey,
    /// The one mint this escrow deals in.
    pub mint: Pubkey,
    /// Chosen by the buyer, so one buyer can run many deals at once.
    pub escrow_id: u64,
    /// The sum of the milestone amounts, in base units.
    pub total: u64,
    /// Paid to the seller across every milestone.
    pub released: u64,
    /// Returned to the buyer across every milestone.
    pub refunded: u64,
    /// Unix seconds after which undelivered milestones can be refunded.
    pub deadline: i64,
    /// Seconds the buyer has to answer a delivery before the seller may claim
    /// it. Widened from the `u32` the instruction takes.
    pub review_window: i64,
    /// When the escrow was created, in Unix seconds.
    pub created_at: i64,
    /// Where the deal as a whole stands.
    pub status: EscrowStatus,
    /// How many of the eight milestone slots belong to this deal.
    pub milestone_count: u8,
    /// The milestone slots, of which the first `milestone_count` are live.
    /// Prefer [`Self::milestones`], which hands back only those.
    pub milestones: [Milestone; MAX_MILESTONES],
}

impl Escrow {
    /// The discriminator Anchor writes at the front of every escrow account.
    ///
    /// It is the first eight bytes of `sha256("account:Escrow")`, and the test
    /// suite checks it against the IDL rather than recomputing it, because the
    /// IDL is what the program actually ships.
    pub const DISCRIMINATOR: [u8; 8] = [31, 213, 123, 187, 186, 22, 218, 155];

    /// The size of an escrow account, discriminator included.
    ///
    /// Laid out term by term so it can be read against the struct above, which
    /// is why rustfmt is told to leave it alone.
    #[rustfmt::skip]
    pub const LEN: usize = 8     // Anchor discriminator
        + 1 + 1 + 1              // version, bump, vault_bump
        + 32 * 4                 // buyer, seller, arbiter, mint
        + 8                      // escrow_id
        + 8 * 3                  // total, released, refunded
        + 8 * 3                  // deadline, review_window, created_at
        + 1                      // status
        + 1                      // milestone_count
        + Milestone::LEN * MAX_MILESTONES;

    /// Where `buyer` starts in the raw account data.
    ///
    /// These offsets exist so a client can ask an RPC node to filter escrows by
    /// a party without downloading all of them: a `getProgramAccounts` memcmp
    /// filter takes a byte offset and nothing else. They count from the start
    /// of the account, discriminator included, which is what the RPC call
    /// expects. [`Self::offsets_match_the_layout`] checks them against the
    /// layout rather than leaving them as four numbers nobody can verify.
    pub const BUYER_OFFSET: usize = 8 + 3;

    /// Where `seller` starts in the raw account data.
    pub const SELLER_OFFSET: usize = Self::BUYER_OFFSET + 32;

    /// Where `arbiter` starts in the raw account data.
    pub const ARBITER_OFFSET: usize = Self::SELLER_OFFSET + 32;

    /// Where `mint` starts in the raw account data.
    pub const MINT_OFFSET: usize = Self::ARBITER_OFFSET + 32;

    /// Checks the offsets above against the layout, by writing an escrow out
    /// and reading each address back from the offset this crate advertises.
    ///
    /// Public and not a test, because the offsets are only useful if they are
    /// right and an application that pins its own filters may want to assert
    /// the same thing.
    pub fn offsets_match_the_layout() -> bool {
        let escrow = Self {
            version: ESCROW_VERSION,
            bump: 0,
            vault_bump: 0,
            buyer: Pubkey::new_from_array([1; 32]),
            seller: Pubkey::new_from_array([2; 32]),
            arbiter: Pubkey::new_from_array([3; 32]),
            mint: Pubkey::new_from_array([4; 32]),
            escrow_id: 0,
            total: 0,
            released: 0,
            refunded: 0,
            deadline: 0,
            review_window: 0,
            created_at: 0,
            status: EscrowStatus::Created,
            milestone_count: 0,
            milestones: [Milestone {
                amount: 0,
                released: 0,
                refunded: 0,
                state: MilestoneState::Pending,
                evidence_hash: [0; 32],
                delivered_at: 0,
            }; MAX_MILESTONES],
        };

        let mut data = Self::DISCRIMINATOR.to_vec();
        if borsh::to_writer(&mut data, &escrow).is_err() {
            return false;
        }

        data.len() == Self::LEN
            && data[Self::BUYER_OFFSET..][..32] == [1; 32]
            && data[Self::SELLER_OFFSET..][..32] == [2; 32]
            && data[Self::ARBITER_OFFSET..][..32] == [3; 32]
            && data[Self::MINT_OFFSET..][..32] == [4; 32]
    }

    /// Reads an escrow out of raw account data.
    ///
    /// Checks the discriminator before decoding, so a token account or a
    /// different program's account fails with
    /// [`Error::AccountDiscriminator`] rather than as a stream of nonsense
    /// numbers, and checks [`Escrow::version`] afterwards, so a future layout
    /// is refused instead of misread.
    ///
    /// Trailing bytes past the known layout are ignored rather than rejected.
    /// The version byte is what guards against misreading a changed layout;
    /// rejecting on length as well would mean a release that only appended a
    /// field broke every old client twice over.
    pub fn decode(data: &[u8]) -> Result<Self> {
        let body = data.get(8..).ok_or(Error::AccountTooShort {
            what: "Escrow",
            expected: Self::LEN,
            got: data.len(),
        })?;

        // `get(..8)` cannot fail here, since the slice above succeeded.
        let found: [u8; 8] = data[..8].try_into().expect("eight bytes");
        if found != Self::DISCRIMINATOR {
            return Err(Error::AccountDiscriminator {
                expected: "Escrow",
                found,
            });
        }

        let escrow: Self =
            BorshDeserialize::deserialize(&mut &body[..]).map_err(|reason| Error::Decode {
                what: "Escrow",
                reason: reason.to_string(),
            })?;

        if escrow.version != ESCROW_VERSION {
            return Err(Error::UnsupportedEscrowVersion {
                found: escrow.version,
                supported: ESCROW_VERSION,
            });
        }

        Ok(escrow)
    }

    /// The milestones that belong to this deal, without the unused tail.
    pub fn milestones(&self) -> &[Milestone] {
        let count = usize::from(self.milestone_count).min(MAX_MILESTONES);
        &self.milestones[..count]
    }

    /// One milestone, by index.
    pub fn milestone(&self, index: u8) -> Result<&Milestone> {
        self.milestones()
            .get(usize::from(index))
            .ok_or(Error::MilestoneIndexOutOfRange {
                index,
                count: self.milestone_count,
            })
    }

    /// What is still sitting in the vault for one milestone.
    pub fn remaining(&self, index: u8) -> Result<u64> {
        let milestone = self.milestone(index)?;
        milestone.remaining().ok_or(Error::InconsistentMilestone {
            index,
            amount: milestone.amount,
            released: milestone.released,
            refunded: milestone.refunded,
        })
    }

    /// What the vault still owes across every milestone.
    ///
    /// This is escrowed money only. A vault can also hold tokens somebody sent
    /// it by mistake, which the program sweeps to the buyer on close and never
    /// counts here.
    pub fn locked(&self) -> Result<u64> {
        let mut total: u64 = 0;
        for index in 0..self.milestone_count {
            total = total
                .checked_add(self.remaining(index)?)
                .ok_or(Error::TotalOverflow)?;
        }
        Ok(total)
    }

    /// Whether every milestone has reached a terminal state.
    ///
    /// Equivalent to `status == Completed`, which the program writes in one
    /// place and only when this holds. Checking the milestones rather than the
    /// status means a client's view and the program's cannot disagree.
    pub fn is_complete(&self) -> bool {
        self.milestones().iter().all(Milestone::is_terminal)
    }

    /// When the seller may claim a delivered milestone the buyer never
    /// answered, in Unix seconds.
    ///
    /// `None` when the milestone is not `Delivered`, which is the only state
    /// the claim path applies to.
    pub fn claimable_at(&self, index: u8) -> Result<Option<i64>> {
        let milestone = self.milestone(index)?;
        if milestone.state != MilestoneState::Delivered {
            return Ok(None);
        }
        milestone
            .delivered_at
            .checked_add(self.review_window)
            .map(Some)
            .ok_or(Error::TotalOverflow)
    }

    /// Whether `party` holds a role on this escrow, and which.
    pub fn role_of(&self, party: &Pubkey) -> Option<Role> {
        if *party == self.buyer {
            Some(Role::Buyer)
        } else if *party == self.seller {
            Some(Role::Seller)
        } else if *party == self.arbiter {
            Some(Role::Arbiter)
        } else {
            None
        }
    }
}

/// A role on one escrow.
///
/// The program pins all three wallets at creation and checks every later
/// instruction against the pinned values, so a role is a property of the
/// escrow rather than of the wallet.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Role {
    /// Locks the funds, releases them, and gets the rent back.
    Buyer,
    /// Gets paid.
    Seller,
    /// Splits a disputed milestone, and nothing else.
    Arbiter,
}

impl Role {
    /// The name used in messages and on the command line.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Buyer => "buyer",
            Self::Seller => "seller",
            Self::Arbiter => "arbiter",
        }
    }
}

impl core::fmt::Display for Role {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_memcmp_offsets_are_where_the_addresses_are() {
        assert!(Escrow::offsets_match_the_layout());
        assert_eq!(Escrow::BUYER_OFFSET, 11);
        assert_eq!(Escrow::SELLER_OFFSET, 43);
        assert_eq!(Escrow::ARBITER_OFFSET, 75);
        assert_eq!(Escrow::MINT_OFFSET, 107);
    }

    #[test]
    fn decoding_refuses_someone_elses_account() {
        let mut data = vec![0u8; Escrow::LEN];
        data[..8].copy_from_slice(&[9; 8]);
        assert!(matches!(
            Escrow::decode(&data),
            Err(Error::AccountDiscriminator {
                expected: "Escrow",
                ..
            })
        ));
    }

    #[test]
    fn decoding_refuses_a_layout_version_it_was_not_written_for() {
        let mut data = Escrow::DISCRIMINATOR.to_vec();
        data.resize(Escrow::LEN, 0);
        // A zeroed body is version 0, which this SDK does not read.
        assert!(matches!(
            Escrow::decode(&data),
            Err(Error::UnsupportedEscrowVersion {
                found: 0,
                supported: 1
            })
        ));
    }

    #[test]
    fn decoding_refuses_something_too_short_to_be_an_escrow() {
        assert!(matches!(
            Escrow::decode(&[1, 2, 3]),
            Err(Error::AccountTooShort { got: 3, .. })
        ));
    }
}
