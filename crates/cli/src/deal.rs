//! A deal written down as a file.
//!
//! Three milestones, two counterparties and a deadline is more than fits
//! comfortably on a command line, and a deal is the sort of thing both sides
//! want to read before it is signed. So `escrow create --file deal.toml` takes
//! one of these.
//!
//! ```toml
//! seller = "9xQeWvG816bUx9EPjHmaT23yvVM2ZWbrrpZb9PusVFin"
//! arbiter = "GsbwXfJraMomNxBcjYLcG3mxkBUiyWXAB32fGbSMQRdW"
//! mint = "4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU"
//! escrow_id = 42
//! review_window_days = 7
//! deadline_days = 30
//!
//! # Amounts are decimal, in whole tokens, and are converted with the mint's
//! # own precision rather than through a float.
//! milestones = ["7500", "10000", "7500"]
//! ```

use std::path::Path;
use std::str::FromStr;

use anyhow::{Context, Result};
use serde::{Deserialize, Deserializer};
use solana_pubkey::Pubkey;

/// Reads a pubkey from a base58 string.
///
/// `Pubkey`'s own `Deserialize` expects an array of 32 numbers, which is right
/// for bincode and wrong for anything a person writes. A deal file holds
/// addresses the way a wallet shows them.
fn base58<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Pubkey, D::Error> {
    let text = String::deserialize(deserializer)?;
    Pubkey::from_str(text.trim()).map_err(|error| {
        serde::de::Error::custom(format!("{text:?} is not a base58 address: {error}"))
    })
}

/// A deal as it is written in a file.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DealFile {
    /// Who gets paid.
    #[serde(deserialize_with = "base58")]
    pub seller: Pubkey,
    /// Who rules on a dispute.
    #[serde(deserialize_with = "base58")]
    pub arbiter: Pubkey,
    /// The mint the deal settles in.
    #[serde(deserialize_with = "base58")]
    pub mint: Pubkey,
    /// The buyer's name for this deal.
    pub escrow_id: u64,
    /// What the buyer commits to each milestone, as decimal amounts.
    pub milestones: Vec<String>,
    /// Days the buyer has to answer a delivery.
    #[serde(default = "default_review_window_days")]
    pub review_window_days: u32,
    /// Days from now until undelivered milestones can be refunded.
    ///
    /// Relative on purpose: a deal file is written before it is signed, and
    /// "thirty days" is what the parties agreed rather than a calendar date
    /// that drifts while the file is being reviewed. Use `deadline_unix` when
    /// the date is genuinely fixed.
    #[serde(default)]
    pub deadline_days: Option<i64>,
    /// An absolute deadline, in Unix seconds.
    #[serde(default)]
    pub deadline_unix: Option<i64>,
}

fn default_review_window_days() -> u32 {
    7
}

impl DealFile {
    /// Reads a deal from a TOML file.
    pub fn read(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading the deal file at {}", path.display()))?;
        let deal: Self = toml::from_str(&text)
            .with_context(|| format!("parsing the deal file at {}", path.display()))?;
        deal.validate()?;
        Ok(deal)
    }

    /// The deadline this deal means, in Unix seconds, given the current time.
    pub fn deadline(&self, now: i64) -> Result<i64> {
        match (self.deadline_unix, self.deadline_days) {
            (Some(absolute), None) => Ok(absolute),
            (None, Some(days)) => days
                .checked_mul(86_400)
                .and_then(|seconds| now.checked_add(seconds))
                .context("the deadline is so far away it does not fit in a timestamp"),
            (Some(_), Some(_)) => {
                anyhow::bail!("a deal sets deadline_days or deadline_unix, not both")
            }
            (None, None) => anyhow::bail!("a deal needs deadline_days or deadline_unix"),
        }
    }

    /// Seconds the buyer has to answer a delivery.
    pub fn review_window_seconds(&self) -> Result<u32> {
        self.review_window_days
            .checked_mul(86_400)
            .context("review_window_days is too large to express in seconds")
    }

    fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            !self.milestones.is_empty(),
            "a deal needs at least one milestone"
        );
        anyhow::ensure!(
            self.milestones.len() <= milestone_escrow::MAX_MILESTONES,
            "a deal can have at most {} milestones, this one has {}",
            milestone_escrow::MAX_MILESTONES,
            self.milestones.len()
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example in `examples/deal.toml` is the first thing a reader copies,
    /// so it has to be a deal the CLI would actually accept. It once was not:
    /// the comment block explained `deadline_days` and never set it, which
    /// `read` rejects and no test noticed.
    #[test]
    fn the_shipped_example_is_a_valid_deal() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/deal.toml");
        let deal = DealFile::read(&path).expect("examples/deal.toml should parse and validate");
        assert_eq!(deal.milestones.len(), 3);
        assert_eq!(deal.deadline(1_000).unwrap(), 1_000 + 30 * 86_400);
        assert_eq!(deal.review_window_seconds().unwrap(), 7 * 86_400);
    }

    const EXAMPLE: &str = r#"
        seller = "9xQeWvG816bUx9EPjHmaT23yvVM2ZWbrrpZb9PusVFin"
        arbiter = "GsbwXfJraMomNxBcjYLcG3mxkBUiyWXAB32fGbSMQRdW"
        mint = "4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU"
        escrow_id = 42
        deadline_days = 30
        milestones = ["7500", "10000", "7500"]
    "#;

    #[test]
    fn the_documented_example_parses() {
        let deal: DealFile = toml::from_str(EXAMPLE).unwrap();
        deal.validate().unwrap();
        assert_eq!(deal.escrow_id, 42);
        assert_eq!(deal.milestones.len(), 3);
        assert_eq!(deal.review_window_days, 7, "the default");
        assert_eq!(deal.deadline(1_000).unwrap(), 1_000 + 30 * 86_400);
        assert_eq!(deal.review_window_seconds().unwrap(), 7 * 86_400);
    }

    #[test]
    fn a_typo_in_a_key_is_an_error_rather_than_a_default() {
        // `deny_unknown_fields` is the point: `review_window_day` silently
        // becoming seven days would be a deal with the wrong terms in it.
        let typo = EXAMPLE.replace("escrow_id", "escrowid");
        assert!(toml::from_str::<DealFile>(&typo).is_err());
    }

    #[test]
    fn both_deadlines_or_neither_is_refused() {
        let mut deal: DealFile = toml::from_str(EXAMPLE).unwrap();
        deal.deadline_unix = Some(1_900_000_000);
        assert!(deal.deadline(1_000).is_err());

        deal.deadline_days = None;
        assert_eq!(deal.deadline(1_000).unwrap(), 1_900_000_000);

        deal.deadline_unix = None;
        assert!(deal.deadline(1_000).is_err());
    }

    #[test]
    fn too_many_milestones_is_refused_before_any_network_call() {
        let mut deal: DealFile = toml::from_str(EXAMPLE).unwrap();
        deal.milestones = vec!["1".to_owned(); 9];
        assert!(deal.validate().is_err());
        deal.milestones.clear();
        assert!(deal.validate().is_err());
    }
}
