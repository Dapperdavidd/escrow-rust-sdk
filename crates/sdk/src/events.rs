//! The program's events, and how to read them out of a transaction.
//!
//! The program emits with Anchor's `emit_cpi!` rather than `emit!`, which puts
//! each event in the transaction's inner instructions instead of in its logs.
//! That matters for anything keeping a balance: RPC truncates long program
//! logs, and an indexer that misses a release reports the wrong number
//! afterwards. Inner instructions are never truncated.
//!
//! So decoding starts from an inner instruction's data, not from a log line:
//!
//! ```
//! use milestone_escrow::events::{Event, EscrowEvent};
//! # fn main() -> milestone_escrow::Result<()> {
//! # let inner_instruction_data: &[u8] = &{
//! #     let mut data = milestone_escrow::events::EVENT_CPI_TAG.to_vec();
//! #     data.extend_from_slice(&milestone_escrow::events::EscrowFunded::DISCRIMINATOR);
//! #     data.extend_from_slice(&[7u8; 32]);
//! #     data.extend_from_slice(&25_000_000_000u64.to_le_bytes());
//! #     data
//! # };
//! match EscrowEvent::decode(inner_instruction_data)? {
//!     EscrowEvent::EscrowFunded(funded) => assert_eq!(funded.amount, 25_000_000_000),
//!     other => panic!("unexpected event: {}", other.name()),
//! }
//! # Ok(())
//! # }
//! ```
//!
//! Only inner instructions whose program id is the escrow program are worth
//! passing in. Filtering by program id is the caller's job, because it is the
//! transaction's shape that says which instruction belongs to whom, and this
//! module is given bytes rather than transactions.

use borsh::{BorshDeserialize, BorshSerialize};
use solana_pubkey::Pubkey;

use crate::error::{Error, Result};

/// The eight bytes Anchor puts in front of every `emit_cpi!` instruction.
///
/// A self-CPI carrying an event is otherwise indistinguishable from a real
/// instruction, so Anchor tags it. The tag is the same for every Anchor
/// program; the eight bytes after it say which event this is.
pub const EVENT_CPI_TAG: [u8; 8] = 0x1d9a_cb51_2ea5_45e4u64.to_le_bytes();

/// Implemented by each of the program's events.
pub trait Event: BorshDeserialize + BorshSerialize {
    /// The first eight bytes of `sha256("event:<Name>")`, taken from the
    /// program's IDL and checked against it in the test suite.
    const DISCRIMINATOR: [u8; 8];

    /// The event's name in the IDL.
    const NAME: &'static str;

    /// The escrow this event is about.
    fn escrow(&self) -> Pubkey;
}

/// A deal was opened.
#[derive(Clone, Copy, PartialEq, Eq, Debug, BorshSerialize, BorshDeserialize)]
pub struct EscrowCreated {
    /// The escrow account.
    pub escrow: Pubkey,
    /// Who locks and releases the funds.
    pub buyer: Pubkey,
    /// Who gets paid.
    pub seller: Pubkey,
    /// Who rules on a dispute.
    pub arbiter: Pubkey,
    /// The mint the deal settles in.
    pub mint: Pubkey,
    /// The buyer's name for this deal.
    pub escrow_id: u64,
    /// The sum of the milestone amounts, in base units.
    pub total: u64,
    /// How many milestones the deal has.
    pub milestone_count: u8,
    /// Unix seconds after which undelivered milestones can be refunded.
    pub deadline: i64,
    /// Seconds the buyer has to answer a delivery.
    pub review_window: i64,
}

/// The vault was filled with the total.
#[derive(Clone, Copy, PartialEq, Eq, Debug, BorshSerialize, BorshDeserialize)]
pub struct EscrowFunded {
    /// The escrow account.
    pub escrow: Pubkey,
    /// How much went in, in base units. Always the escrow's whole total.
    pub amount: u64,
}

/// The seller recorded a shipment.
#[derive(Clone, Copy, PartialEq, Eq, Debug, BorshSerialize, BorshDeserialize)]
pub struct DeliveryMarked {
    /// The escrow account.
    pub escrow: Pubkey,
    /// Which milestone shipped.
    pub milestone: u8,
    /// Hash of the paperwork behind it.
    pub evidence_hash: [u8; 32],
    /// When it was marked, in Unix seconds. The review window runs from here.
    pub delivered_at: i64,
}

/// Money went to the seller, whether released by the buyer or claimed after
/// the review window.
#[derive(Clone, Copy, PartialEq, Eq, Debug, BorshSerialize, BorshDeserialize)]
pub struct MilestoneReleased {
    /// The escrow account.
    pub escrow: Pubkey,
    /// Which milestone.
    pub milestone: u8,
    /// How much, in base units.
    pub amount: u64,
    /// True when the milestone still has a balance after this payment.
    pub partial: bool,
}

/// A milestone was frozen for the arbiter.
#[derive(Clone, Copy, PartialEq, Eq, Debug, BorshSerialize, BorshDeserialize)]
pub struct DisputeOpened {
    /// The escrow account.
    pub escrow: Pubkey,
    /// Which milestone.
    pub milestone: u8,
    /// The buyer or the seller, whichever objected.
    pub opened_by: Pubkey,
}

/// The arbiter split a disputed milestone.
#[derive(Clone, Copy, PartialEq, Eq, Debug, BorshSerialize, BorshDeserialize)]
pub struct DisputeResolved {
    /// The escrow account.
    pub escrow: Pubkey,
    /// Which milestone.
    pub milestone: u8,
    /// What went to the seller, in base units.
    pub seller_amount: u64,
    /// What went back to the buyer, in base units.
    pub buyer_amount: u64,
}

/// An undelivered milestone was returned to the buyer after the deadline.
///
/// One of these per refunded milestone, so a single `refund_expired` can emit
/// several.
#[derive(Clone, Copy, PartialEq, Eq, Debug, BorshSerialize, BorshDeserialize)]
pub struct MilestoneRefunded {
    /// The escrow account.
    pub escrow: Pubkey,
    /// Which milestone.
    pub milestone: u8,
    /// How much went back, in base units.
    pub amount: u64,
}

/// The escrow and its vault were closed and the rent returned.
///
/// Emitted by both endings: a deal that settled and a deal that was never
/// funded, which reports zeroes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, BorshSerialize, BorshDeserialize)]
pub struct EscrowClosed {
    /// The escrow account.
    pub escrow: Pubkey,
    /// What was paid to the seller over the escrow's life, in base units.
    pub released: u64,
    /// What was returned to the buyer, in base units.
    pub refunded: u64,
}

macro_rules! impl_event {
    ($type:ty, $name:literal, $discriminator:expr) => {
        impl Event for $type {
            const DISCRIMINATOR: [u8; 8] = $discriminator;
            const NAME: &'static str = $name;

            fn escrow(&self) -> Pubkey {
                self.escrow
            }
        }
    };
}

impl_event!(
    EscrowCreated,
    "EscrowCreated",
    [70, 127, 105, 102, 92, 97, 7, 173]
);
impl_event!(
    EscrowFunded,
    "EscrowFunded",
    [228, 243, 166, 74, 22, 167, 157, 244]
);
impl_event!(
    DeliveryMarked,
    "DeliveryMarked",
    [145, 173, 239, 65, 168, 249, 240, 210]
);
impl_event!(
    MilestoneReleased,
    "MilestoneReleased",
    [49, 225, 91, 223, 34, 165, 109, 181]
);
impl_event!(
    DisputeOpened,
    "DisputeOpened",
    [239, 222, 102, 235, 193, 85, 1, 214]
);
impl_event!(
    DisputeResolved,
    "DisputeResolved",
    [121, 64, 249, 153, 139, 128, 236, 187]
);
impl_event!(
    MilestoneRefunded,
    "MilestoneRefunded",
    [44, 160, 228, 6, 82, 43, 123, 85]
);
impl_event!(
    EscrowClosed,
    "EscrowClosed",
    [109, 20, 57, 51, 217, 118, 3, 173]
);

/// Any event the program emits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum EscrowEvent {
    /// A deal was opened.
    EscrowCreated(EscrowCreated),
    /// The vault was filled.
    EscrowFunded(EscrowFunded),
    /// A shipment was recorded.
    DeliveryMarked(DeliveryMarked),
    /// Money went to the seller.
    MilestoneReleased(MilestoneReleased),
    /// A milestone was frozen for the arbiter.
    DisputeOpened(DisputeOpened),
    /// The arbiter ruled.
    DisputeResolved(DisputeResolved),
    /// A milestone went back to the buyer.
    MilestoneRefunded(MilestoneRefunded),
    /// The escrow was closed.
    EscrowClosed(EscrowClosed),
}

impl EscrowEvent {
    /// Reads an event out of one inner instruction's data.
    ///
    /// Expects the `emit_cpi!` tag, then an event discriminator, then the
    /// event in borsh. Anything else is an error naming what was wrong, which
    /// is what you want when decoding a transaction you expected to carry an
    /// event. Use [`Self::try_decode`] when walking instructions that may not
    /// be events at all.
    pub fn decode(data: &[u8]) -> Result<Self> {
        let tagged = data.get(..8).ok_or(Error::AccountTooShort {
            what: "an event CPI instruction",
            expected: 16,
            got: data.len(),
        })?;
        if tagged != EVENT_CPI_TAG {
            return Err(Error::AccountDiscriminator {
                expected: "an event CPI instruction",
                // The slice is eight bytes, so this cannot fail.
                found: tagged.try_into().unwrap_or([0; 8]),
            });
        }

        let body = data.get(8..).unwrap_or_default();
        let found: [u8; 8] = body
            .get(..8)
            .ok_or(Error::AccountTooShort {
                what: "an event",
                expected: 16,
                got: data.len(),
            })?
            .try_into()
            .unwrap_or([0; 8]);
        let payload = body.get(8..).unwrap_or_default();

        fn read<E: Event>(payload: &[u8]) -> Result<E> {
            BorshDeserialize::deserialize(&mut &payload[..]).map_err(|reason| Error::Decode {
                what: E::NAME,
                reason: reason.to_string(),
            })
        }

        match found {
            EscrowCreated::DISCRIMINATOR => read(payload).map(Self::EscrowCreated),
            EscrowFunded::DISCRIMINATOR => read(payload).map(Self::EscrowFunded),
            DeliveryMarked::DISCRIMINATOR => read(payload).map(Self::DeliveryMarked),
            MilestoneReleased::DISCRIMINATOR => read(payload).map(Self::MilestoneReleased),
            DisputeOpened::DISCRIMINATOR => read(payload).map(Self::DisputeOpened),
            DisputeResolved::DISCRIMINATOR => read(payload).map(Self::DisputeResolved),
            MilestoneRefunded::DISCRIMINATOR => read(payload).map(Self::MilestoneRefunded),
            EscrowClosed::DISCRIMINATOR => read(payload).map(Self::EscrowClosed),
            _ => Err(Error::AccountDiscriminator {
                expected: "an escrow event",
                found,
            }),
        }
    }

    /// [`Self::decode`], but `None` instead of an error when the data is not
    /// an event of this program's at all.
    ///
    /// This is the one to use when walking every inner instruction of a
    /// transaction: most of them are token transfers, and those are not
    /// failures to report.
    pub fn try_decode(data: &[u8]) -> Option<Self> {
        Self::decode(data).ok()
    }

    /// The escrow this event is about.
    pub fn escrow(&self) -> Pubkey {
        match self {
            Self::EscrowCreated(event) => event.escrow,
            Self::EscrowFunded(event) => event.escrow,
            Self::DeliveryMarked(event) => event.escrow,
            Self::MilestoneReleased(event) => event.escrow,
            Self::DisputeOpened(event) => event.escrow,
            Self::DisputeResolved(event) => event.escrow,
            Self::MilestoneRefunded(event) => event.escrow,
            Self::EscrowClosed(event) => event.escrow,
        }
    }

    /// The milestone this event is about, if it is about one.
    pub fn milestone(&self) -> Option<u8> {
        match self {
            Self::DeliveryMarked(event) => Some(event.milestone),
            Self::MilestoneReleased(event) => Some(event.milestone),
            Self::DisputeOpened(event) => Some(event.milestone),
            Self::DisputeResolved(event) => Some(event.milestone),
            Self::MilestoneRefunded(event) => Some(event.milestone),
            Self::EscrowCreated(_) | Self::EscrowFunded(_) | Self::EscrowClosed(_) => None,
        }
    }

    /// The event's name in the IDL.
    pub fn name(&self) -> &'static str {
        match self {
            Self::EscrowCreated(_) => EscrowCreated::NAME,
            Self::EscrowFunded(_) => EscrowFunded::NAME,
            Self::DeliveryMarked(_) => DeliveryMarked::NAME,
            Self::MilestoneReleased(_) => MilestoneReleased::NAME,
            Self::DisputeOpened(_) => DisputeOpened::NAME,
            Self::DisputeResolved(_) => DisputeResolved::NAME,
            Self::MilestoneRefunded(_) => MilestoneRefunded::NAME,
            Self::EscrowClosed(_) => EscrowClosed::NAME,
        }
    }
}
