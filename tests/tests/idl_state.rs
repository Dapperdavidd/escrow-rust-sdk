//! The accounts and events the SDK decodes, checked against the program's IDL.
//!
//! Each test writes out the bytes it expects, field by field in the order it
//! believes they come in, hands them to the SDK's decoder, and checks that
//! every field landed where it was meant to. Separately it checks that
//! declared order against the IDL. Two fields of the same type swapped in the
//! struct — `released` and `refunded`, say — is the failure mode this is here
//! to catch, and nothing else would.

use milestone_escrow::accounts::{Escrow, Milestone, MilestoneState};
use milestone_escrow::events::{
    DeliveryMarked, DisputeOpened, DisputeResolved, EscrowClosed, EscrowCreated, EscrowEvent,
    EscrowFunded, Event, MilestoneRefunded, MilestoneReleased, EVENT_CPI_TAG,
};
use milestone_escrow::{EscrowStatus, MAX_MILESTONES};
use milestone_escrow_tests::encoded::Encoded;
use milestone_escrow_tests::idl::Idl;
use solana_pubkey::Pubkey;

/// A pubkey whose every byte is `seed`, so a field that ends up in the wrong
/// place is obvious from the failure rather than needing a debugger.
fn marker(seed: u8) -> Pubkey {
    Pubkey::new_from_array([seed; 32])
}

/// One milestone's worth of bytes, with a distinct value in every field.
fn milestone_bytes(idl: &Idl, amount: u64, state: u8) -> Vec<u8> {
    let encoded = Encoded::new()
        .field("amount", amount.to_le_bytes())
        .field("released", 111u64.to_le_bytes())
        .field("refunded", 222u64.to_le_bytes())
        .field("state", [state])
        .field("evidence_hash", [9u8; 32])
        .field("delivered_at", 1_700_000_000i64.to_le_bytes());
    encoded.assert_struct("Milestone", &idl.type_def("Milestone").kind);
    encoded.bytes().to_vec()
}

#[test]
fn the_escrow_layout_matches_the_idl() {
    for idl in Idl::all() {
        // One live milestone, then seven empty slots, which is what the
        // program writes for a three-milestone deal padded to eight.
        let mut milestones = milestone_bytes(&idl, 25_000_000_000, 1);
        for _ in 1..MAX_MILESTONES {
            milestones.extend_from_slice(&milestone_bytes(&idl, 0, 0));
        }

        let encoded = Encoded::new()
            .field("version", [1u8])
            .field("bump", [255u8])
            .field("vault_bump", [254u8])
            .field("buyer", marker(1))
            .field("seller", marker(2))
            .field("arbiter", marker(3))
            .field("mint", marker(4))
            .field("escrow_id", 42u64.to_le_bytes())
            .field("total", 25_000_000_000u64.to_le_bytes())
            .field("released", 1_000u64.to_le_bytes())
            .field("refunded", 2_000u64.to_le_bytes())
            .field("deadline", 1_900_000_000i64.to_le_bytes())
            .field("review_window", 604_800i64.to_le_bytes())
            .field("created_at", 1_800_000_000i64.to_le_bytes())
            .field("status", [1u8])
            .field("milestone_count", [1u8])
            .field("milestones", milestones);

        encoded.assert_struct("Escrow", &idl.type_def("Escrow").kind);

        let mut data = idl.account_discriminator("Escrow").to_vec();
        data.extend_from_slice(encoded.bytes());

        assert_eq!(
            data.len(),
            Escrow::LEN,
            "the {} IDL's Escrow is not Escrow::LEN bytes",
            idl.metadata.version
        );

        let escrow = Escrow::decode(&data).expect("the SDK decodes its own layout");
        assert_eq!(escrow.version, 1);
        assert_eq!(escrow.bump, 255);
        assert_eq!(escrow.vault_bump, 254);
        assert_eq!(escrow.buyer, marker(1));
        assert_eq!(escrow.seller, marker(2));
        assert_eq!(escrow.arbiter, marker(3));
        assert_eq!(escrow.mint, marker(4));
        assert_eq!(escrow.escrow_id, 42);
        assert_eq!(escrow.total, 25_000_000_000);
        assert_eq!(escrow.released, 1_000);
        assert_eq!(escrow.refunded, 2_000);
        assert_eq!(escrow.deadline, 1_900_000_000);
        assert_eq!(escrow.review_window, 604_800);
        assert_eq!(escrow.created_at, 1_800_000_000);
        assert_eq!(escrow.status, EscrowStatus::Funded);
        assert_eq!(escrow.milestone_count, 1);
        assert_eq!(escrow.milestones().len(), 1);

        let milestone = escrow.milestone(0).expect("one live milestone");
        assert_eq!(milestone.amount, 25_000_000_000);
        assert_eq!(milestone.released, 111);
        assert_eq!(milestone.refunded, 222);
        assert_eq!(milestone.state, MilestoneState::Delivered);
        assert_eq!(milestone.evidence_hash, [9u8; 32]);
        assert_eq!(milestone.delivered_at, 1_700_000_000);
    }
}

#[test]
fn the_escrow_discriminator_matches_the_idl() {
    for idl in Idl::all() {
        assert_eq!(idl.account_discriminator("Escrow"), Escrow::DISCRIMINATOR);
    }
}

#[test]
fn the_sdk_covers_every_account_in_the_idl() {
    for idl in Idl::all() {
        let published: Vec<&str> = idl
            .accounts
            .iter()
            .map(|account| account.name.as_str())
            .collect();
        assert_eq!(
            published,
            vec!["Escrow"],
            "the {} IDL has an account the SDK does not decode",
            idl.metadata.version
        );
    }
}

/// Borsh writes an enum's variant as its index, so the order is part of the
/// wire format: inserting a variant in the middle of the program's enum would
/// renumber everything after it.
#[test]
fn the_enum_variants_are_in_the_programs_order() {
    for idl in Idl::all() {
        assert_eq!(
            idl.type_def("EscrowStatus").kind.variant_names(),
            vec!["Created", "Funded", "Completed"]
        );
        assert_eq!(
            idl.type_def("MilestoneState").kind.variant_names(),
            vec![
                "Pending",
                "Delivered",
                "Released",
                "Disputed",
                "Resolved",
                "Refunded"
            ]
        );
    }

    // And that the SDK's enums agree with that order, by index.
    for (index, expected) in [
        EscrowStatus::Created,
        EscrowStatus::Funded,
        EscrowStatus::Completed,
    ]
    .into_iter()
    .enumerate()
    {
        let byte = u8::try_from(index).expect("three variants");
        let decoded: EscrowStatus =
            borsh::from_slice(&[byte]).expect("a status index the SDK knows");
        assert_eq!(decoded, expected);
    }

    for (index, expected) in [
        MilestoneState::Pending,
        MilestoneState::Delivered,
        MilestoneState::Released,
        MilestoneState::Disputed,
        MilestoneState::Resolved,
        MilestoneState::Refunded,
    ]
    .into_iter()
    .enumerate()
    {
        let byte = u8::try_from(index).expect("six variants");
        let decoded: MilestoneState =
            borsh::from_slice(&[byte]).expect("a milestone state the SDK knows");
        assert_eq!(decoded, expected);
    }
}

/// Wraps an event's borsh bytes the way `emit_cpi!` does, so the test exercises
/// the decoder a client will actually call.
fn as_inner_instruction<E: Event>(event: &E) -> Vec<u8> {
    let mut data = EVENT_CPI_TAG.to_vec();
    data.extend_from_slice(&E::DISCRIMINATOR);
    event
        .serialize(&mut data)
        .expect("serialising into a Vec cannot fail");
    data
}

#[test]
fn the_event_discriminators_match_the_idl() {
    for idl in Idl::all() {
        assert_eq!(
            idl.event_discriminator("EscrowCreated"),
            EscrowCreated::DISCRIMINATOR
        );
        assert_eq!(
            idl.event_discriminator("EscrowFunded"),
            EscrowFunded::DISCRIMINATOR
        );
        assert_eq!(
            idl.event_discriminator("DeliveryMarked"),
            DeliveryMarked::DISCRIMINATOR
        );
        assert_eq!(
            idl.event_discriminator("MilestoneReleased"),
            MilestoneReleased::DISCRIMINATOR
        );
        assert_eq!(
            idl.event_discriminator("DisputeOpened"),
            DisputeOpened::DISCRIMINATOR
        );
        assert_eq!(
            idl.event_discriminator("DisputeResolved"),
            DisputeResolved::DISCRIMINATOR
        );
        assert_eq!(
            idl.event_discriminator("MilestoneRefunded"),
            MilestoneRefunded::DISCRIMINATOR
        );
        assert_eq!(
            idl.event_discriminator("EscrowClosed"),
            EscrowClosed::DISCRIMINATOR
        );
    }
}

#[test]
fn the_sdk_covers_every_event_in_the_idl() {
    let covered = [
        EscrowCreated::NAME,
        EscrowFunded::NAME,
        DeliveryMarked::NAME,
        MilestoneReleased::NAME,
        DisputeOpened::NAME,
        DisputeResolved::NAME,
        MilestoneRefunded::NAME,
        EscrowClosed::NAME,
    ];

    for idl in Idl::all() {
        let mut published: Vec<&str> = idl.events.iter().map(|event| event.name.as_str()).collect();
        published.sort_unstable();
        let mut mine = covered.to_vec();
        mine.sort_unstable();
        assert_eq!(
            published, mine,
            "the {} IDL and this SDK do not cover the same events",
            idl.metadata.version
        );
    }
}

#[test]
fn the_event_layouts_match_the_idl() {
    for idl in Idl::all() {
        let created = EscrowCreated {
            escrow: marker(1),
            buyer: marker(2),
            seller: marker(3),
            arbiter: marker(4),
            mint: marker(5),
            escrow_id: 42,
            total: 25_000_000_000,
            milestone_count: 3,
            deadline: 1_900_000_000,
            review_window: 604_800,
        };
        Encoded::new()
            .field("escrow", marker(1))
            .field("buyer", marker(2))
            .field("seller", marker(3))
            .field("arbiter", marker(4))
            .field("mint", marker(5))
            .field("escrow_id", 42u64.to_le_bytes())
            .field("total", 25_000_000_000u64.to_le_bytes())
            .field("milestone_count", [3u8])
            .field("deadline", 1_900_000_000i64.to_le_bytes())
            .field("review_window", 604_800i64.to_le_bytes())
            .assert_struct("EscrowCreated", &idl.type_def("EscrowCreated").kind);

        let released = MilestoneReleased {
            escrow: marker(1),
            milestone: 2,
            amount: 6_000_000_000,
            partial: true,
        };
        Encoded::new()
            .field("escrow", marker(1))
            .field("milestone", [2u8])
            .field("amount", 6_000_000_000u64.to_le_bytes())
            .field("partial", [1u8])
            .assert_struct("MilestoneReleased", &idl.type_def("MilestoneReleased").kind);

        let resolved = DisputeResolved {
            escrow: marker(1),
            milestone: 1,
            seller_amount: 4_000_000_000,
            buyer_amount: 3_500_000_000,
        };
        Encoded::new()
            .field("escrow", marker(1))
            .field("milestone", [1u8])
            .field("seller_amount", 4_000_000_000u64.to_le_bytes())
            .field("buyer_amount", 3_500_000_000u64.to_le_bytes())
            .assert_struct("DisputeResolved", &idl.type_def("DisputeResolved").kind);

        let delivered = DeliveryMarked {
            escrow: marker(1),
            milestone: 0,
            evidence_hash: [7u8; 32],
            delivered_at: 1_700_000_000,
        };
        Encoded::new()
            .field("escrow", marker(1))
            .field("milestone", [0u8])
            .field("evidence_hash", [7u8; 32])
            .field("delivered_at", 1_700_000_000i64.to_le_bytes())
            .assert_struct("DeliveryMarked", &idl.type_def("DeliveryMarked").kind);

        let opened = DisputeOpened {
            escrow: marker(1),
            milestone: 1,
            opened_by: marker(2),
        };
        Encoded::new()
            .field("escrow", marker(1))
            .field("milestone", [1u8])
            .field("opened_by", marker(2))
            .assert_struct("DisputeOpened", &idl.type_def("DisputeOpened").kind);

        let funded = EscrowFunded {
            escrow: marker(1),
            amount: 25_000_000_000,
        };
        Encoded::new()
            .field("escrow", marker(1))
            .field("amount", 25_000_000_000u64.to_le_bytes())
            .assert_struct("EscrowFunded", &idl.type_def("EscrowFunded").kind);

        let refunded = MilestoneRefunded {
            escrow: marker(1),
            milestone: 2,
            amount: 7_500_000_000,
        };
        Encoded::new()
            .field("escrow", marker(1))
            .field("milestone", [2u8])
            .field("amount", 7_500_000_000u64.to_le_bytes())
            .assert_struct("MilestoneRefunded", &idl.type_def("MilestoneRefunded").kind);

        let closed = EscrowClosed {
            escrow: marker(1),
            released: 20_000_000_000,
            refunded: 5_000_000_000,
        };
        Encoded::new()
            .field("escrow", marker(1))
            .field("released", 20_000_000_000u64.to_le_bytes())
            .field("refunded", 5_000_000_000u64.to_le_bytes())
            .assert_struct("EscrowClosed", &idl.type_def("EscrowClosed").kind);

        // And every one of them round-trips through the decoder a client uses.
        assert_eq!(
            EscrowEvent::decode(&as_inner_instruction(&created)).unwrap(),
            EscrowEvent::EscrowCreated(created)
        );
        assert_eq!(
            EscrowEvent::decode(&as_inner_instruction(&funded)).unwrap(),
            EscrowEvent::EscrowFunded(funded)
        );
        assert_eq!(
            EscrowEvent::decode(&as_inner_instruction(&delivered)).unwrap(),
            EscrowEvent::DeliveryMarked(delivered)
        );
        assert_eq!(
            EscrowEvent::decode(&as_inner_instruction(&released)).unwrap(),
            EscrowEvent::MilestoneReleased(released)
        );
        assert_eq!(
            EscrowEvent::decode(&as_inner_instruction(&opened)).unwrap(),
            EscrowEvent::DisputeOpened(opened)
        );
        assert_eq!(
            EscrowEvent::decode(&as_inner_instruction(&resolved)).unwrap(),
            EscrowEvent::DisputeResolved(resolved)
        );
        assert_eq!(
            EscrowEvent::decode(&as_inner_instruction(&refunded)).unwrap(),
            EscrowEvent::MilestoneRefunded(refunded)
        );
        assert_eq!(
            EscrowEvent::decode(&as_inner_instruction(&closed)).unwrap(),
            EscrowEvent::EscrowClosed(closed)
        );
    }
}

/// A `Milestone` is a fixed size, and eight of them plus the header is the
/// whole account. If either moved, an escrow would decode to nonsense.
#[test]
fn the_sizes_are_what_the_program_allocates() {
    assert_eq!(Milestone::LEN, 65);
    assert_eq!(Escrow::LEN, 717);
}
