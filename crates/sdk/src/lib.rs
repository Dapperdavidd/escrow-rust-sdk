//! A client-side SDK for the [milestone escrow program][program].
//!
//! A buyer locks one token in a program-owned vault and releases it milestone
//! by milestone as goods arrive. This crate is everything a client needs to
//! drive that: addresses, instructions, account decoding, event decoding and
//! the program's errors as a Rust enum.
//!
//! # What it does not do
//!
//! It does not depend on the program's source. Pulling in an Anchor program as
//! a library drags that program's Anchor and Solana versions into the
//! dependency tree of everything downstream, and those move faster than any
//! application wants to. Instead the types here are plain [`borsh`] structs
//! written by hand, and the test suite checks every discriminator, account
//! order and argument encoding against the program's published IDL, so a
//! mismatch is a failing test rather than a runtime surprise.
//!
//! # Where to start
//!
//! ```no_run
//! use milestone_escrow::instructions::{CreateEscrow, InstructionBuilder};
//! use milestone_escrow::pda;
//! # use solana_pubkey::Pubkey;
//! # fn main() -> milestone_escrow::Result<()> {
//! # let (buyer, seller, arbiter, usdc) = (Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique());
//! # let deadline = 0;
//! let escrow_id = 42;
//! let (escrow, _bump) = pda::escrow_address(&buyer, escrow_id);
//!
//! let ix = CreateEscrow {
//!     buyer,
//!     seller,
//!     arbiter,
//!     mint: usdc,
//!     escrow_id,
//!     // 7.5k on signing, 10k on shipping, 7.5k on arrival.
//!     milestones: vec![7_500_000_000, 10_000_000_000, 7_500_000_000],
//!     deadline,
//!     review_window: 7 * 86_400,
//!     ..Default::default()
//! }
//! .build()?;
//! # let _ = (escrow, ix);
//! # Ok(())
//! # }
//! ```
//!
//! Amounts are `u64` base units everywhere, never floats: see [`amount`] for
//! the conversion to and from the decimal strings a person types.
//!
//! [program]: https://github.com/Dapperdavidd/escrow-program

#![cfg_attr(docsrs, feature(doc_cfg))]
#![deny(missing_docs)]
#![deny(rustdoc::broken_intra_doc_links)]
#![forbid(unsafe_code)]

pub mod accounts;
pub mod amount;
#[cfg(feature = "client")]
#[cfg_attr(docsrs, doc(cfg(feature = "client")))]
pub mod client;
pub mod error;
pub mod events;
pub mod instructions;
pub mod pda;
pub mod program;
pub mod token;
#[cfg(feature = "webhook")]
#[cfg_attr(docsrs, doc(cfg(feature = "webhook")))]
pub mod webhook;

#[cfg(test)]
mod test_support;

pub use accounts::{Escrow, EscrowStatus, Milestone, MilestoneState};
#[cfg(feature = "client")]
#[cfg_attr(docsrs, doc(cfg(feature = "client")))]
pub use client::EscrowClient;
pub use error::{Error, EscrowErrorCode, Result};
pub use events::EscrowEvent;
pub use instructions::InstructionBuilder;
pub use program::{Cluster, MAX_MILESTONES, PROGRAM_ID};
