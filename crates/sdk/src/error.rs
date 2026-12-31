//! What can go wrong, as types.
//!
//! Two separate things live here. [`EscrowErrorCode`] is the program's own
//! error set, the thing that comes back as `Custom(6009)` in a failed
//! transaction; [`Error`] is this crate's, and covers the mistakes a client
//! makes before a transaction is ever sent.

use core::fmt;

use thiserror::Error as ThisError;

use crate::program::MAX_MILESTONES;

/// The result type every fallible function in this crate returns.
pub type Result<T> = core::result::Result<T, Error>;

/// Anchor numbers a program's own errors from 6000 upwards.
///
/// Codes below this belong to Anchor's framework errors and to the Solana
/// runtime, so a `Custom` code under 6000 is not an escrow error at all.
pub const ERROR_CODE_OFFSET: u32 = 6000;

/// An error returned by the escrow program itself.
///
/// A failed transaction carries the raw number; this turns it into something
/// you can match on, and whose `Display` is the same sentence the program's
/// IDL publishes, so a message shown to a user is the message the program
/// authors wrote rather than one invented by the client.
///
/// ```
/// use milestone_escrow::EscrowErrorCode;
///
/// let code = EscrowErrorCode::from_code(6009).unwrap();
/// assert_eq!(code, EscrowErrorCode::AmountExceedsRemaining);
/// assert_eq!(code.to_string(), "Amount is larger than what is left on the milestone");
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u32)]
#[non_exhaustive]
pub enum EscrowErrorCode {
    /// An escrow needs between 1 and 8 milestones.
    InvalidMilestoneCount = 6000,
    /// Milestone amounts must be greater than zero.
    ZeroAmount = 6001,
    /// Milestone amounts do not add up to the escrow total.
    AmountMismatch = 6002,
    /// The deadline is in the past.
    DeadlineInPast = 6003,
    /// Buyer, seller and arbiter must be three different wallets.
    DuplicateParty = 6004,
    /// This mint carries an extension the program will not escrow.
    UnsupportedMint = 6005,
    /// The escrow is not in the right status for this instruction.
    InvalidStatus = 6006,
    /// The milestone is not in the right state for this instruction.
    InvalidMilestoneState = 6007,
    /// No milestone sits at that index.
    InvalidMilestoneIndex = 6008,
    /// Amount is larger than what is left on the milestone.
    AmountExceedsRemaining = 6009,
    /// The buyer's review window has not closed yet.
    ReviewWindowOpen = 6010,
    /// The deadline has not been reached.
    DeadlineNotReached = 6011,
    /// The deadline has passed.
    DeadlinePassed = 6012,
    /// The milestone is already disputed.
    AlreadyDisputed = 6013,
    /// Funds may only be sent to the buyer or the seller named at creation.
    InvalidDestination = 6014,
    /// The vault still holds tokens.
    VaultNotEmpty = 6015,
    /// Arithmetic overflow.
    MathOverflow = 6016,
    /// The signer does not hold a role that may do this.
    Unauthorized = 6017,
}

impl EscrowErrorCode {
    /// Every code, in the order the program declares them.
    pub const ALL: &'static [EscrowErrorCode] = &[
        EscrowErrorCode::InvalidMilestoneCount,
        EscrowErrorCode::ZeroAmount,
        EscrowErrorCode::AmountMismatch,
        EscrowErrorCode::DeadlineInPast,
        EscrowErrorCode::DuplicateParty,
        EscrowErrorCode::UnsupportedMint,
        EscrowErrorCode::InvalidStatus,
        EscrowErrorCode::InvalidMilestoneState,
        EscrowErrorCode::InvalidMilestoneIndex,
        EscrowErrorCode::AmountExceedsRemaining,
        EscrowErrorCode::ReviewWindowOpen,
        EscrowErrorCode::DeadlineNotReached,
        EscrowErrorCode::DeadlinePassed,
        EscrowErrorCode::AlreadyDisputed,
        EscrowErrorCode::InvalidDestination,
        EscrowErrorCode::VaultNotEmpty,
        EscrowErrorCode::MathOverflow,
        EscrowErrorCode::Unauthorized,
    ];

    /// The number the program returns for this error.
    pub const fn code(self) -> u32 {
        self as u32
    }

    /// The error a `Custom(code)` transaction failure stands for, or `None` if
    /// the code is not one of the escrow program's.
    ///
    /// A `None` here is worth distinguishing rather than swallowing: it means
    /// the failure came from Anchor's own checks, from a token program, or
    /// from a newer build of the escrow program than this SDK knows about.
    pub fn from_code(code: u32) -> Option<Self> {
        Self::ALL.iter().copied().find(|error| error.code() == code)
    }

    /// The message the program's IDL publishes for this error.
    pub const fn message(self) -> &'static str {
        match self {
            Self::InvalidMilestoneCount => "An escrow needs between 1 and 8 milestones",
            Self::ZeroAmount => "Milestone amounts must be greater than zero",
            Self::AmountMismatch => "Milestone amounts do not add up to the escrow total",
            Self::DeadlineInPast => "The deadline is in the past",
            Self::DuplicateParty => "Buyer, seller and arbiter must be three different wallets",
            Self::UnsupportedMint => "This mint carries an extension the program will not escrow",
            Self::InvalidStatus => "The escrow is not in the right status for this instruction",
            Self::InvalidMilestoneState => {
                "The milestone is not in the right state for this instruction"
            }
            Self::InvalidMilestoneIndex => "No milestone sits at that index",
            Self::AmountExceedsRemaining => "Amount is larger than what is left on the milestone",
            Self::ReviewWindowOpen => "The buyer's review window has not closed yet",
            Self::DeadlineNotReached => "The deadline has not been reached",
            Self::DeadlinePassed => "The deadline has passed",
            Self::AlreadyDisputed => "The milestone is already disputed",
            Self::InvalidDestination => {
                "Funds may only be sent to the buyer or the seller named at creation"
            }
            Self::VaultNotEmpty => "The vault still holds tokens",
            Self::MathOverflow => "Arithmetic overflow",
            Self::Unauthorized => "The signer does not hold a role that may do this",
        }
    }

    /// The program's name for this error, as it appears in the IDL and in the
    /// program's source.
    ///
    /// Worth having separately from [`Self::message`]: logs and bug reports are
    /// searched by name, and the message is prose that may be reworded.
    pub const fn name(self) -> &'static str {
        match self {
            Self::InvalidMilestoneCount => "InvalidMilestoneCount",
            Self::ZeroAmount => "ZeroAmount",
            Self::AmountMismatch => "AmountMismatch",
            Self::DeadlineInPast => "DeadlineInPast",
            Self::DuplicateParty => "DuplicateParty",
            Self::UnsupportedMint => "UnsupportedMint",
            Self::InvalidStatus => "InvalidStatus",
            Self::InvalidMilestoneState => "InvalidMilestoneState",
            Self::InvalidMilestoneIndex => "InvalidMilestoneIndex",
            Self::AmountExceedsRemaining => "AmountExceedsRemaining",
            Self::ReviewWindowOpen => "ReviewWindowOpen",
            Self::DeadlineNotReached => "DeadlineNotReached",
            Self::DeadlinePassed => "DeadlinePassed",
            Self::AlreadyDisputed => "AlreadyDisputed",
            Self::InvalidDestination => "InvalidDestination",
            Self::VaultNotEmpty => "VaultNotEmpty",
            Self::MathOverflow => "MathOverflow",
            Self::Unauthorized => "Unauthorized",
        }
    }
}

impl fmt::Display for EscrowErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl core::error::Error for EscrowErrorCode {}

/// Anything this SDK can fail at.
///
/// Most variants are refusals to build an instruction that the program would
/// certainly reject. Catching those here is the point: a milestone list that
/// does not add up costs a round trip and a fee on chain, and nothing at all
/// locally.
#[derive(Clone, PartialEq, Eq, Debug, ThisError)]
#[non_exhaustive]
pub enum Error {
    /// The program returned one of its own errors.
    #[error("the escrow program returned {name} ({code}): {message}",
        name = .0.name(), code = .0.code(), message = .0.message())]
    Program(#[from] EscrowErrorCode),

    /// A transaction failed with a `Custom` code that is not an escrow error.
    #[error(
        "the transaction failed with custom error {code}, which the escrow program does not define"
    )]
    UnknownProgramError {
        /// The raw code from the failed instruction.
        code: u32,
    },

    /// An escrow needs between 1 and [`MAX_MILESTONES`] milestones.
    #[error("an escrow needs between 1 and {max} milestones, got {count}", max = MAX_MILESTONES)]
    MilestoneCount {
        /// How many were given.
        count: usize,
    },

    /// Every milestone has to be worth something.
    #[error("milestone {index} has an amount of zero")]
    ZeroMilestoneAmount {
        /// Which milestone.
        index: usize,
    },

    /// An amount that has to be positive was zero.
    #[error("{what} must be greater than zero")]
    ZeroAmount {
        /// The name of the argument.
        what: &'static str,
    },

    /// The milestone amounts add up to more than a `u64` holds.
    #[error("the milestone amounts add up to more than u64::MAX")]
    TotalOverflow,

    /// Buyer, seller and arbiter have to be three different wallets, or the
    /// dispute path means nothing.
    #[error("{role} is the same wallet as {other}; buyer, seller and arbiter must differ")]
    DuplicateParty {
        /// One of the two roles that collided.
        role: &'static str,
        /// The other.
        other: &'static str,
    },

    /// The deadline is at or before the timestamp it was checked against.
    #[error("the deadline {deadline} is not after {now}")]
    DeadlineInPast {
        /// The deadline given, in Unix seconds.
        deadline: i64,
        /// What it was compared against, in Unix seconds.
        now: i64,
    },

    /// No milestone sits at that index.
    #[error("milestone {index} is out of range for an escrow with {count} milestones")]
    MilestoneIndexOutOfRange {
        /// The index asked for.
        index: u8,
        /// How many the escrow has.
        count: u8,
    },

    /// The account data does not start with the discriminator for this type.
    #[error("expected a {expected} account, but its discriminator is {found:?}")]
    AccountDiscriminator {
        /// The type that was being decoded.
        expected: &'static str,
        /// The first eight bytes that were found instead.
        found: [u8; 8],
    },

    /// The account is too short to hold the type being decoded.
    #[error("expected at least {expected} bytes of {what} account data, got {got}")]
    AccountTooShort {
        /// The type that was being decoded.
        what: &'static str,
        /// The smallest size that could have worked.
        expected: usize,
        /// How many bytes there were.
        got: usize,
    },

    /// The escrow was written by a program using a layout this SDK does not
    /// know. Reading it anyway would misreport balances.
    #[error("escrow layout version {found} is not supported; this SDK reads version {supported}")]
    UnsupportedEscrowVersion {
        /// The version on the account.
        found: u8,
        /// The version this SDK was written for.
        supported: u8,
    },

    /// An instruction's arguments could not be serialised. Writing borsh into
    /// a `Vec` has no failure mode in practice, so this is here to keep the
    /// crate free of `unwrap` rather than because it is expected.
    #[error("could not encode {what}: {reason}")]
    Encode {
        /// The instruction that was being built.
        what: &'static str,
        /// What borsh said.
        reason: String,
    },

    /// The bytes are the right length and start with the right discriminator
    /// but do not decode.
    #[error("could not decode {what}: {reason}")]
    Decode {
        /// The type that was being decoded.
        what: &'static str,
        /// What borsh said.
        reason: String,
    },

    /// A milestone's `released + refunded` exceeds its `amount`, which the
    /// program's invariants rule out. Something is wrong with the account.
    #[error(
        "milestone {index} claims {released} released and {refunded} refunded out of {amount}"
    )]
    InconsistentMilestone {
        /// Which milestone.
        index: u8,
        /// The milestone's committed amount.
        amount: u64,
        /// Paid to the seller so far.
        released: u64,
        /// Returned to the buyer so far.
        refunded: u64,
    },

    /// A decimal amount could not be read as a token quantity.
    #[error("{input:?} is not a valid amount with {decimals} decimal places: {reason}")]
    Amount {
        /// What was passed in.
        input: String,
        /// How many decimal places the mint has.
        decimals: u8,
        /// Why it was rejected.
        reason: &'static str,
    },

    /// There is no account at that address.
    ///
    /// For an escrow this is the normal answer once a deal has been closed: the
    /// program reclaims the rent, so a finished escrow is gone rather than
    /// empty.
    #[error("there is no account at {address}")]
    AccountNotFound {
        /// Where it was looked for.
        address: solana_pubkey::Pubkey,
    },

    /// The program is not deployed on that cluster.
    #[error("the escrow program is not deployed on {cluster}")]
    NotDeployed {
        /// The cluster asked for.
        cluster: crate::program::Cluster,
    },

    /// The RPC node could not be reached, or answered with something other than
    /// a program error.
    #[error("the RPC node returned an error: {reason}")]
    Rpc {
        /// What it said.
        reason: String,
    },

    /// Simulation refused the transaction before it was sent, for a reason
    /// that is not one of the program's own errors.
    #[error("the transaction would fail: {reason}")]
    Simulation {
        /// What the node said.
        reason: String,
        /// The program logs, which is where the reason usually is.
        logs: Vec<String>,
    },

    /// The transaction could not be signed, which means the signer list does
    /// not cover what the message requires.
    #[error("could not sign the transaction: {reason}")]
    Signing {
        /// What went wrong.
        reason: String,
    },

    /// The transaction's blockhash expired before it confirmed, which means it
    /// was never committed and can safely be sent again.
    #[error("the blockhash for {signature} expired before the transaction confirmed")]
    BlockhashExpired {
        /// The signature it was sent under.
        signature: String,
    },

    /// The transaction was sent but never confirmed.
    #[error("{signature} was not confirmed after {attempts} attempts")]
    NotConfirmed {
        /// The signature of the last attempt.
        signature: String,
        /// How many times it was sent.
        attempts: u8,
    },

    /// `--cluster` was given something that is not a cluster.
    #[error("{name:?} is not a known cluster; expected mainnet, devnet or localnet")]
    UnknownCluster {
        /// What was passed in.
        name: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_matches_the_idl() {
        let idl = crate::test_support::idl();
        let published = idl["errors"].as_array().expect("the IDL lists errors");

        assert_eq!(
            published.len(),
            EscrowErrorCode::ALL.len(),
            "the program defines {} errors but this SDK mirrors {}",
            published.len(),
            EscrowErrorCode::ALL.len()
        );

        for (entry, code) in published.iter().zip(EscrowErrorCode::ALL) {
            assert_eq!(entry["code"].as_u64().unwrap(), u64::from(code.code()));
            assert_eq!(entry["name"].as_str().unwrap(), code.name());
            assert_eq!(entry["msg"].as_str().unwrap(), code.message());
        }
    }

    #[test]
    fn codes_start_where_anchor_starts_them() {
        assert_eq!(EscrowErrorCode::ALL[0].code(), ERROR_CODE_OFFSET);
    }

    #[test]
    fn unknown_codes_are_not_guessed_at() {
        // 0 is a Solana runtime error, 2000 is one of Anchor's own, and 7000 is
        // past the end of this program's set.
        assert!(EscrowErrorCode::from_code(0).is_none());
        assert!(EscrowErrorCode::from_code(2000).is_none());
        assert!(EscrowErrorCode::from_code(7000).is_none());
    }

    #[test]
    fn a_program_error_displays_its_name_and_number() {
        let error = Error::Program(EscrowErrorCode::Unauthorized);
        assert_eq!(
            error.to_string(),
            "the escrow program returned Unauthorized (6017): \
             The signer does not hold a role that may do this"
        );
    }
}
