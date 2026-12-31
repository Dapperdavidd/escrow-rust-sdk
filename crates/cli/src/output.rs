//! What the CLI prints.
//!
//! Every command prints one of two ways: a table for a person, or JSON for a
//! script. The JSON shape is defined by the view types here rather than by
//! serialising the SDK's own types, for two reasons. The SDK's types serialise
//! a `Pubkey` as 32 numbers, which is not what anybody wants to read; and the
//! output of a command is an interface, so it should be something this crate
//! decides and tests rather than something that changes when a library does.
//!
//! Amounts appear twice: as a decimal string for a person, and as base units
//! for anything doing arithmetic. `jq` on a decimal string is how a rounding
//! bug gets into a script.

use comfy_table::{presets, Attribute, Cell, ContentArrangement, Table};
use milestone_escrow::accounts::Escrow;
use milestone_escrow::{amount, EscrowEvent};
use serde::Serialize;
use solana_pubkey::Pubkey;
use solana_signature::Signature;

/// How a command was asked to report.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    /// Tables, for a person.
    Human,
    /// JSON, for a script.
    Json,
}

/// An amount, both ways.
#[derive(Clone, Debug, Serialize)]
pub struct Amount {
    /// The amount as a person would write it.
    pub decimal: String,
    /// The amount as the chain stores it.
    pub base_units: u64,
}

impl Amount {
    /// Renders base units at a mint's precision.
    pub fn new(base_units: u64, decimals: u8) -> Self {
        Self {
            decimal: amount::format(base_units, decimals),
            base_units,
        }
    }
}

/// One milestone, as printed.
#[derive(Clone, Debug, Serialize)]
pub struct MilestoneView {
    /// Its position in the deal.
    pub index: u8,
    /// What the buyer committed to it.
    pub amount: Amount,
    /// Paid to the seller so far.
    pub released: Amount,
    /// Returned to the buyer so far.
    pub refunded: Amount,
    /// Still in the vault for it.
    pub remaining: Amount,
    /// Where it stands.
    pub state: String,
    /// Whether it can still change.
    pub terminal: bool,
    /// The delivery evidence hash, as hex, or `null` if nothing was recorded.
    pub evidence_hash: Option<String>,
    /// When delivery was marked, in Unix seconds.
    pub delivered_at: Option<i64>,
    /// When the seller may claim it, in Unix seconds.
    pub claimable_at: Option<i64>,
}

/// An escrow, as printed.
#[derive(Clone, Debug, Serialize)]
pub struct EscrowView {
    /// The escrow account's address.
    pub address: String,
    /// The vault's address.
    pub vault: String,
    /// The account layout version.
    pub version: u8,
    /// Where the deal as a whole stands.
    pub status: String,
    /// Who locks and releases the funds.
    pub buyer: String,
    /// Who gets paid.
    pub seller: String,
    /// Who rules on a dispute.
    pub arbiter: String,
    /// The mint the deal settles in.
    pub mint: String,
    /// The mint's precision, which is what the decimal amounts are rendered at.
    pub decimals: u8,
    /// The buyer's name for this deal.
    pub escrow_id: u64,
    /// The sum of the milestone amounts.
    pub total: Amount,
    /// Paid to the seller across every milestone.
    pub released: Amount,
    /// Returned to the buyer across every milestone.
    pub refunded: Amount,
    /// What the vault still owes across every milestone.
    pub locked: Amount,
    /// Unix seconds after which undelivered milestones can be refunded.
    pub deadline: i64,
    /// Seconds the buyer has to answer a delivery.
    pub review_window_seconds: i64,
    /// When the escrow was created, in Unix seconds.
    pub created_at: i64,
    /// Whether every milestone has reached a terminal state.
    pub complete: bool,
    /// The milestones that belong to this deal.
    pub milestones: Vec<MilestoneView>,
}

impl EscrowView {
    /// Builds a view of an escrow.
    pub fn new(address: &Pubkey, escrow: &Escrow, decimals: u8) -> anyhow::Result<Self> {
        let money = |base_units: u64| Amount::new(base_units, decimals);

        let milestones = escrow
            .milestones()
            .iter()
            .enumerate()
            .map(|(index, milestone)| {
                let index = u8::try_from(index).expect("at most eight milestones");
                Ok(MilestoneView {
                    index,
                    amount: money(milestone.amount),
                    released: money(milestone.released),
                    refunded: money(milestone.refunded),
                    remaining: money(escrow.remaining(index)?),
                    state: milestone.state.to_string(),
                    terminal: milestone.is_terminal(),
                    evidence_hash: milestone
                        .has_evidence()
                        .then(|| crate::evidence::to_hex(&milestone.evidence_hash)),
                    delivered_at: (milestone.delivered_at != 0).then_some(milestone.delivered_at),
                    claimable_at: escrow.claimable_at(index)?,
                })
            })
            .collect::<anyhow::Result<Vec<_>>>()?;

        Ok(Self {
            address: address.to_string(),
            vault: milestone_escrow::pda::vault_address(address).0.to_string(),
            version: escrow.version,
            status: escrow.status.to_string(),
            buyer: escrow.buyer.to_string(),
            seller: escrow.seller.to_string(),
            arbiter: escrow.arbiter.to_string(),
            mint: escrow.mint.to_string(),
            decimals,
            escrow_id: escrow.escrow_id,
            total: money(escrow.total),
            released: money(escrow.released),
            refunded: money(escrow.refunded),
            locked: money(escrow.locked()?),
            deadline: escrow.deadline,
            review_window_seconds: escrow.review_window,
            created_at: escrow.created_at,
            complete: escrow.is_complete(),
            milestones,
        })
    }

    /// Prints it as two tables: the deal, then its milestones.
    pub fn print_human(&self) {
        let mut summary = new_table();
        summary.set_header(vec![header("Field"), header("Value")]);
        for (field, value) in [
            ("escrow", self.address.as_str()),
            ("vault", self.vault.as_str()),
            ("status", self.status.as_str()),
            ("buyer", self.buyer.as_str()),
            ("seller", self.seller.as_str()),
            ("arbiter", self.arbiter.as_str()),
            ("mint", self.mint.as_str()),
        ] {
            summary.add_row(vec![Cell::new(field), Cell::new(value)]);
        }
        summary.add_row(vec![
            Cell::new("escrow id"),
            Cell::new(self.escrow_id.to_string()),
        ]);
        summary.add_row(vec![Cell::new("total"), Cell::new(&self.total.decimal)]);
        summary.add_row(vec![
            Cell::new("released"),
            Cell::new(&self.released.decimal),
        ]);
        summary.add_row(vec![
            Cell::new("refunded"),
            Cell::new(&self.refunded.decimal),
        ]);
        summary.add_row(vec![Cell::new("locked"), Cell::new(&self.locked.decimal)]);
        summary.add_row(vec![
            Cell::new("deadline"),
            Cell::new(format!("{} (unix)", self.deadline)),
        ]);
        summary.add_row(vec![
            Cell::new("review window"),
            Cell::new(format!("{} s", self.review_window_seconds)),
        ]);
        println!("{summary}");

        let mut milestones = new_table();
        milestones.set_header(vec![
            header("#"),
            header("Amount"),
            header("Released"),
            header("Refunded"),
            header("Remaining"),
            header("State"),
            header("Claimable at"),
        ]);
        for milestone in &self.milestones {
            milestones.add_row(vec![
                Cell::new(milestone.index),
                Cell::new(&milestone.amount.decimal),
                Cell::new(&milestone.released.decimal),
                Cell::new(&milestone.refunded.decimal),
                Cell::new(&milestone.remaining.decimal),
                Cell::new(&milestone.state),
                Cell::new(
                    milestone
                        .claimable_at
                        .map(|at| at.to_string())
                        .unwrap_or_else(|| "-".to_owned()),
                ),
            ]);
        }
        println!("{milestones}");
    }
}

/// What a command that sent a transaction reports.
#[derive(Clone, Debug, Serialize)]
pub struct SentView {
    /// Which instruction was sent.
    pub instruction: &'static str,
    /// Its signature.
    pub signature: String,
    /// The escrow it acted on.
    pub escrow: String,
    /// The events it emitted.
    pub events: Vec<EventView>,
}

impl SentView {
    /// Builds a view of a sent transaction.
    pub fn new(
        instruction: &'static str,
        signature: &Signature,
        escrow: &Pubkey,
        events: &[EscrowEvent],
    ) -> Self {
        Self {
            instruction,
            signature: signature.to_string(),
            escrow: escrow.to_string(),
            events: events.iter().map(EventView::new).collect(),
        }
    }

    /// Prints a line a person can read, and the events underneath it.
    pub fn print_human(&self) {
        println!("{} confirmed", self.instruction);
        println!("  signature {}", self.signature);
        println!("  escrow    {}", self.escrow);
        for event in &self.events {
            match event.milestone {
                Some(index) => println!("  event     {} (milestone {index})", event.name),
                None => println!("  event     {}", event.name),
            }
        }
    }
}

/// One event, as printed.
#[derive(Clone, Debug, Serialize)]
pub struct EventView {
    /// The event's name in the program's IDL.
    pub name: &'static str,
    /// The escrow it is about.
    pub escrow: String,
    /// The milestone it is about, when it is about one.
    pub milestone: Option<u8>,
}

impl EventView {
    /// Builds a view of an event.
    pub fn new(event: &EscrowEvent) -> Self {
        Self {
            name: event.name(),
            escrow: event.escrow().to_string(),
            milestone: event.milestone(),
        }
    }
}

/// Prints a value as JSON or as whatever `print_human` does.
pub fn emit<T: Serialize>(format: Format, value: &T, human: impl FnOnce()) -> anyhow::Result<()> {
    match format {
        Format::Json => {
            println!("{}", serde_json::to_string_pretty(value)?);
            Ok(())
        }
        Format::Human => {
            human();
            Ok(())
        }
    }
}

/// A table that looks the same whatever is in it.
fn new_table() -> Table {
    let mut table = Table::new();
    table
        .load_preset(presets::UTF8_FULL)
        .set_content_arrangement(ContentArrangement::Dynamic);
    table
}

fn header(text: &str) -> Cell {
    Cell::new(text).add_attribute(Attribute::Bold)
}

#[cfg(test)]
mod tests {
    use super::*;
    use milestone_escrow::accounts::{Milestone, MilestoneState};
    use milestone_escrow::{EscrowStatus, MAX_MILESTONES};

    /// A pubkey whose bytes are all `seed`, so the JSON below is stable and the
    /// fields are told apart by eye.
    fn marker(seed: u8) -> Pubkey {
        Pubkey::new_from_array([seed; 32])
    }

    fn milestone(amount: u64, released: u64, state: MilestoneState) -> Milestone {
        Milestone {
            amount,
            released,
            refunded: 0,
            state,
            evidence_hash: if state == MilestoneState::Pending {
                [0; 32]
            } else {
                [0xab; 32]
            },
            delivered_at: if state == MilestoneState::Pending {
                0
            } else {
                1_700_000_000
            },
        }
    }

    fn escrow() -> Escrow {
        let mut milestones = [milestone(0, 0, MilestoneState::Pending); MAX_MILESTONES];
        milestones[0] = milestone(7_500_000_000, 7_500_000_000, MilestoneState::Released);
        milestones[1] = milestone(10_000_000_000, 4_000_000_000, MilestoneState::Delivered);
        milestones[2] = milestone(7_500_000_000, 0, MilestoneState::Pending);

        Escrow {
            version: 1,
            bump: 255,
            vault_bump: 254,
            buyer: marker(1),
            seller: marker(2),
            arbiter: marker(3),
            mint: marker(4),
            escrow_id: 42,
            total: 25_000_000_000,
            released: 11_500_000_000,
            refunded: 0,
            deadline: 1_900_000_000,
            review_window: 604_800,
            created_at: 1_800_000_000,
            status: EscrowStatus::Funded,
            milestone_count: 3,
            milestones,
        }
    }

    /// The `--json` shape is an interface. This pins it whole, rather than
    /// checking a field at a time, because the thing a script breaks on is a
    /// renamed or vanished key and only a whole-document comparison catches
    /// that.
    #[test]
    fn the_json_shape_of_show_is_what_it_was() {
        let address = marker(9);
        let view = EscrowView::new(&address, &escrow(), 6).unwrap();
        let json = serde_json::to_string_pretty(&view).unwrap();

        let expected = include_str!("../tests/snapshots/show.json");
        assert_eq!(
            json.trim(),
            expected.trim(),
            "the --json output changed; if that was on purpose, update \
             crates/cli/tests/snapshots/show.json and say so in the changelog"
        );
    }

    #[test]
    fn amounts_appear_both_as_text_and_as_base_units() {
        let view = EscrowView::new(&marker(9), &escrow(), 6).unwrap();
        assert_eq!(view.total.decimal, "25000");
        assert_eq!(view.total.base_units, 25_000_000_000);
        // Partly paid, so the remainder is not a round number of tokens.
        assert_eq!(view.milestones[1].remaining.decimal, "6000");
        assert_eq!(view.milestones[1].remaining.base_units, 6_000_000_000);
    }

    #[test]
    fn the_decimal_rendering_follows_the_mint_not_a_guess() {
        // The same base units at two precisions. A client that assumed six
        // would print a thousand-fold error on a nine-decimal mint.
        let six = EscrowView::new(&marker(9), &escrow(), 6).unwrap();
        let nine = EscrowView::new(&marker(9), &escrow(), 9).unwrap();
        assert_eq!(six.total.decimal, "25000");
        assert_eq!(nine.total.decimal, "25");
        assert_eq!(six.total.base_units, nine.total.base_units);
    }

    #[test]
    fn evidence_is_null_until_a_delivery_is_marked() {
        let view = EscrowView::new(&marker(9), &escrow(), 6).unwrap();
        assert!(view.milestones[1].evidence_hash.is_some());
        assert_eq!(view.milestones[1].delivered_at, Some(1_700_000_000));
        assert_eq!(
            view.milestones[2].evidence_hash, None,
            "a pending milestone has no evidence, and zeroes are not a hash"
        );
        assert_eq!(view.milestones[2].delivered_at, None);
    }

    #[test]
    fn only_a_delivered_milestone_has_a_claim_time() {
        let view = EscrowView::new(&marker(9), &escrow(), 6).unwrap();
        assert_eq!(view.milestones[0].claimable_at, None, "already released");
        assert_eq!(
            view.milestones[1].claimable_at,
            Some(1_700_000_000 + 604_800)
        );
        assert_eq!(view.milestones[2].claimable_at, None, "not delivered");
    }
}
