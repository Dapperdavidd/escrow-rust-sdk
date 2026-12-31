//! Every builder's instruction, checked against the program's IDL.
//!
//! For each instruction this asserts three things: the discriminator, the
//! account list — names in order, and each one's signer and writable flags —
//! and the argument encoding. Those three are the whole wire format, so a
//! builder that passes here produces something the program will at least
//! recognise. Whether the program then does what the builder's documentation
//! claims is the LiteSVM suite's job.
//!
//! The suite runs against every vendored IDL, because supporting several
//! program versions means agreeing with several program versions.

use milestone_escrow::instructions::{
    CancelUnfunded, ClaimAfterReview, CloseEscrow, CreateEscrow, Fund, InstructionBuilder,
    MarkDelivered, OpenDispute, RefundExpired, Release, ResolveDispute,
};
use milestone_escrow::pda;
use milestone_escrow::program::SYSTEM_PROGRAM_ID;
use milestone_escrow::token::TOKEN_PROGRAM_ID;
use milestone_escrow_tests::encoded::Encoded;
use milestone_escrow_tests::idl::Idl;
use solana_instruction::Instruction;
use solana_pubkey::Pubkey;

/// The parties and the deal every test in this file builds against.
struct Fixture {
    buyer: Pubkey,
    seller: Pubkey,
    arbiter: Pubkey,
    mint: Pubkey,
    escrow_id: u64,
    escrow: Pubkey,
    vault: Pubkey,
    event_authority: Pubkey,
}

impl Fixture {
    fn new() -> Self {
        let buyer = Pubkey::new_unique();
        let escrow_id = 42;
        let addresses = pda::EscrowAddresses::derive(&buyer, escrow_id);
        Self {
            buyer,
            seller: Pubkey::new_unique(),
            arbiter: Pubkey::new_unique(),
            mint: Pubkey::new_unique(),
            escrow_id,
            escrow: addresses.escrow,
            vault: addresses.vault,
            event_authority: pda::event_authority_address().0,
        }
    }

    fn ata(&self, owner: &Pubkey) -> Pubkey {
        pda::associated_token_address(owner, &self.mint, &TOKEN_PROGRAM_ID)
    }
}

/// Checks an instruction's account list against the IDL.
///
/// `expected` is the list the test believes the instruction carries, by IDL
/// name and address, in order. The names are checked against the IDL's order,
/// the addresses against what the builder produced, and the flags against what
/// the IDL says the program requires. The last two accounts — the event
/// authority and the program — are appended here, because every instruction in
/// this program carries them and no test should have to say so.
#[track_caller]
fn assert_accounts(
    idl: &Idl,
    name: &str,
    instruction: &Instruction,
    fixture: &Fixture,
    expected: &[(&str, Pubkey)],
) {
    let idl_instruction = idl.instruction(name);

    let mut expected = expected.to_vec();
    expected.push(("event_authority", fixture.event_authority));
    expected.push(("program", milestone_escrow::PROGRAM_ID));

    let expected_names: Vec<&str> = expected.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        expected_names,
        idl_instruction.account_names(),
        "{name}: the accounts this test expects are not the ones the IDL declares, in order"
    );
    assert_eq!(
        instruction.accounts.len(),
        idl_instruction.accounts.len(),
        "{name}: wrong number of accounts"
    );

    for (position, ((field, address), declared)) in
        expected.iter().zip(&idl_instruction.accounts).enumerate()
    {
        let meta = &instruction.accounts[position];
        assert_eq!(
            meta.pubkey, *address,
            "{name}: account {position} ({field}) is the wrong address"
        );
        assert_eq!(
            meta.is_signer, declared.signer,
            "{name}: account {position} ({field}) has the wrong signer flag"
        );
        assert_eq!(
            meta.is_writable, declared.writable,
            "{name}: account {position} ({field}) has the wrong writable flag"
        );
        if let Some(fixed) = &declared.address {
            assert_eq!(
                meta.pubkey.to_string(),
                *fixed,
                "{name}: account {position} ({field}) must be at a fixed address"
            );
        }
    }
}

/// Runs `check` against every vendored IDL.
fn for_each_idl(check: impl Fn(&Idl, &Fixture)) {
    for idl in Idl::all() {
        let fixture = Fixture::new();
        check(&idl, &fixture);
    }
}

#[test]
fn create_escrow_matches_the_idl() {
    for_each_idl(|idl, fixture| {
        let instruction = CreateEscrow {
            buyer: fixture.buyer,
            seller: fixture.seller,
            arbiter: fixture.arbiter,
            mint: fixture.mint,
            escrow_id: fixture.escrow_id,
            milestones: vec![7_500_000_000, 10_000_000_000, 7_500_000_000],
            deadline: 1_900_000_000,
            review_window: 7 * 86_400,
            ..Default::default()
        }
        .build()
        .expect("a valid create_escrow");

        assert_accounts(
            idl,
            CreateEscrow::NAME,
            &instruction,
            fixture,
            &[
                ("buyer", fixture.buyer),
                ("seller", fixture.seller),
                ("arbiter", fixture.arbiter),
                ("mint", fixture.mint),
                ("escrow", fixture.escrow),
                ("vault", fixture.vault),
                ("token_program", TOKEN_PROGRAM_ID),
                ("system_program", SYSTEM_PROGRAM_ID),
            ],
        );

        Encoded::new()
            .field("escrow_id", 42u64.to_le_bytes())
            // The total the SDK computes from the milestones, which the
            // program checks against their sum.
            .field("total", 25_000_000_000u64.to_le_bytes())
            .field("milestone_amounts", {
                // A borsh `Vec` is a u32 length then the items.
                let mut bytes = 3u32.to_le_bytes().to_vec();
                for amount in [7_500_000_000u64, 10_000_000_000, 7_500_000_000] {
                    bytes.extend_from_slice(&amount.to_le_bytes());
                }
                bytes
            })
            .field("deadline", 1_900_000_000i64.to_le_bytes())
            .field("review_window", (7u32 * 86_400).to_le_bytes())
            .assert_args(
                idl.instruction(CreateEscrow::NAME),
                &CreateEscrow::DISCRIMINATOR,
                &instruction.data,
            );
    });
}

#[test]
fn fund_matches_the_idl() {
    for_each_idl(|idl, fixture| {
        let instruction = Fund {
            buyer: fixture.buyer,
            escrow_id: fixture.escrow_id,
            mint: fixture.mint,
            ..Default::default()
        }
        .build()
        .expect("a valid fund");

        assert_accounts(
            idl,
            Fund::NAME,
            &instruction,
            fixture,
            &[
                ("buyer", fixture.buyer),
                ("escrow", fixture.escrow),
                ("vault", fixture.vault),
                ("buyer_token_account", fixture.ata(&fixture.buyer)),
                ("mint", fixture.mint),
                ("token_program", TOKEN_PROGRAM_ID),
            ],
        );

        Encoded::new().assert_args(
            idl.instruction(Fund::NAME),
            &Fund::DISCRIMINATOR,
            &instruction.data,
        );
    });
}

#[test]
fn cancel_unfunded_matches_the_idl() {
    for_each_idl(|idl, fixture| {
        let instruction = CancelUnfunded {
            buyer: fixture.buyer,
            escrow_id: fixture.escrow_id,
            mint: fixture.mint,
            ..Default::default()
        }
        .build()
        .expect("a valid cancel_unfunded");

        assert_accounts(
            idl,
            CancelUnfunded::NAME,
            &instruction,
            fixture,
            &[
                ("buyer", fixture.buyer),
                ("escrow", fixture.escrow),
                ("vault", fixture.vault),
                ("buyer_token_account", fixture.ata(&fixture.buyer)),
                ("mint", fixture.mint),
                ("token_program", TOKEN_PROGRAM_ID),
            ],
        );

        Encoded::new().assert_args(
            idl.instruction(CancelUnfunded::NAME),
            &CancelUnfunded::DISCRIMINATOR,
            &instruction.data,
        );
    });
}

#[test]
fn mark_delivered_matches_the_idl() {
    for_each_idl(|idl, fixture| {
        let evidence = [7u8; 32];
        let instruction = MarkDelivered {
            seller: fixture.seller,
            buyer: fixture.buyer,
            escrow_id: fixture.escrow_id,
            index: 1,
            evidence_hash: evidence,
        }
        .build()
        .expect("a valid mark_delivered");

        assert_accounts(
            idl,
            MarkDelivered::NAME,
            &instruction,
            fixture,
            &[("seller", fixture.seller), ("escrow", fixture.escrow)],
        );

        Encoded::new()
            .field("index", [1u8])
            .field("evidence_hash", evidence)
            .assert_args(
                idl.instruction(MarkDelivered::NAME),
                &MarkDelivered::DISCRIMINATOR,
                &instruction.data,
            );
    });
}

#[test]
fn release_matches_the_idl() {
    for_each_idl(|idl, fixture| {
        let instruction = Release {
            buyer: fixture.buyer,
            seller: fixture.seller,
            escrow_id: fixture.escrow_id,
            mint: fixture.mint,
            index: 2,
            amount: 6_000_000_000,
            ..Default::default()
        }
        .build()
        .expect("a valid release");

        assert_accounts(
            idl,
            Release::NAME,
            &instruction,
            fixture,
            &[
                ("buyer", fixture.buyer),
                ("escrow", fixture.escrow),
                ("vault", fixture.vault),
                ("seller", fixture.seller),
                ("seller_token_account", fixture.ata(&fixture.seller)),
                ("mint", fixture.mint),
                ("token_program", TOKEN_PROGRAM_ID),
            ],
        );

        Encoded::new()
            .field("index", [2u8])
            .field("amount", 6_000_000_000u64.to_le_bytes())
            .assert_args(
                idl.instruction(Release::NAME),
                &Release::DISCRIMINATOR,
                &instruction.data,
            );
    });
}

#[test]
fn claim_after_review_matches_the_idl() {
    for_each_idl(|idl, fixture| {
        let instruction = ClaimAfterReview {
            seller: fixture.seller,
            buyer: fixture.buyer,
            escrow_id: fixture.escrow_id,
            mint: fixture.mint,
            index: 0,
            ..Default::default()
        }
        .build()
        .expect("a valid claim_after_review");

        assert_accounts(
            idl,
            ClaimAfterReview::NAME,
            &instruction,
            fixture,
            &[
                ("seller", fixture.seller),
                ("escrow", fixture.escrow),
                ("vault", fixture.vault),
                ("seller_token_account", fixture.ata(&fixture.seller)),
                ("mint", fixture.mint),
                ("token_program", TOKEN_PROGRAM_ID),
            ],
        );

        Encoded::new().field("index", [0u8]).assert_args(
            idl.instruction(ClaimAfterReview::NAME),
            &ClaimAfterReview::DISCRIMINATOR,
            &instruction.data,
        );
    });
}

#[test]
fn open_dispute_matches_the_idl() {
    for_each_idl(|idl, fixture| {
        let instruction = OpenDispute {
            party: fixture.seller,
            buyer: fixture.buyer,
            escrow_id: fixture.escrow_id,
            index: 3,
        }
        .build()
        .expect("a valid open_dispute");

        assert_accounts(
            idl,
            OpenDispute::NAME,
            &instruction,
            fixture,
            &[("party", fixture.seller), ("escrow", fixture.escrow)],
        );

        Encoded::new().field("index", [3u8]).assert_args(
            idl.instruction(OpenDispute::NAME),
            &OpenDispute::DISCRIMINATOR,
            &instruction.data,
        );
    });
}

#[test]
fn resolve_dispute_matches_the_idl() {
    for_each_idl(|idl, fixture| {
        let instruction = ResolveDispute {
            arbiter: fixture.arbiter,
            buyer: fixture.buyer,
            seller: fixture.seller,
            escrow_id: fixture.escrow_id,
            mint: fixture.mint,
            index: 1,
            seller_amount: 4_000_000_000,
            ..Default::default()
        }
        .build()
        .expect("a valid resolve_dispute");

        assert_accounts(
            idl,
            ResolveDispute::NAME,
            &instruction,
            fixture,
            &[
                ("arbiter", fixture.arbiter),
                ("escrow", fixture.escrow),
                ("vault", fixture.vault),
                ("buyer", fixture.buyer),
                ("seller", fixture.seller),
                ("buyer_token_account", fixture.ata(&fixture.buyer)),
                ("seller_token_account", fixture.ata(&fixture.seller)),
                ("mint", fixture.mint),
                ("token_program", TOKEN_PROGRAM_ID),
            ],
        );

        Encoded::new()
            .field("index", [1u8])
            .field("seller_amount", 4_000_000_000u64.to_le_bytes())
            .assert_args(
                idl.instruction(ResolveDispute::NAME),
                &ResolveDispute::DISCRIMINATOR,
                &instruction.data,
            );
    });
}

#[test]
fn refund_expired_matches_the_idl() {
    for_each_idl(|idl, fixture| {
        let instruction = RefundExpired {
            buyer: fixture.buyer,
            escrow_id: fixture.escrow_id,
            mint: fixture.mint,
            ..Default::default()
        }
        .build()
        .expect("a valid refund_expired");

        assert_accounts(
            idl,
            RefundExpired::NAME,
            &instruction,
            fixture,
            &[
                ("escrow", fixture.escrow),
                ("vault", fixture.vault),
                ("buyer", fixture.buyer),
                ("buyer_token_account", fixture.ata(&fixture.buyer)),
                ("mint", fixture.mint),
                ("token_program", TOKEN_PROGRAM_ID),
            ],
        );

        Encoded::new().assert_args(
            idl.instruction(RefundExpired::NAME),
            &RefundExpired::DISCRIMINATOR,
            &instruction.data,
        );
    });
}

#[test]
fn close_escrow_matches_the_idl() {
    for_each_idl(|idl, fixture| {
        let instruction = CloseEscrow {
            buyer: fixture.buyer,
            escrow_id: fixture.escrow_id,
            mint: fixture.mint,
            ..Default::default()
        }
        .build()
        .expect("a valid close_escrow");

        assert_accounts(
            idl,
            CloseEscrow::NAME,
            &instruction,
            fixture,
            &[
                ("buyer", fixture.buyer),
                ("escrow", fixture.escrow),
                ("vault", fixture.vault),
                ("buyer_token_account", fixture.ata(&fixture.buyer)),
                ("mint", fixture.mint),
                ("token_program", TOKEN_PROGRAM_ID),
            ],
        );

        Encoded::new().assert_args(
            idl.instruction(CloseEscrow::NAME),
            &CloseEscrow::DISCRIMINATOR,
            &instruction.data,
        );
    });
}

/// Every instruction in the IDL has a builder here.
///
/// Without this, the program could grow an eleventh instruction and the suite
/// above would stay green while the SDK silently stopped covering the program.
#[test]
fn the_sdk_covers_every_instruction_in_the_idl() {
    let covered = [
        CancelUnfunded::NAME,
        ClaimAfterReview::NAME,
        CloseEscrow::NAME,
        CreateEscrow::NAME,
        Fund::NAME,
        MarkDelivered::NAME,
        OpenDispute::NAME,
        RefundExpired::NAME,
        Release::NAME,
        ResolveDispute::NAME,
    ];

    for idl in Idl::all() {
        let mut published: Vec<&str> = idl
            .instructions
            .iter()
            .map(|instruction| instruction.name.as_str())
            .collect();
        published.sort_unstable();

        let mut mine = covered.to_vec();
        mine.sort_unstable();

        assert_eq!(
            published, mine,
            "the {} IDL and this SDK do not cover the same instructions",
            idl.metadata.version
        );
    }
}

/// The program address every builder targets is the one the IDL publishes.
#[test]
fn the_program_id_matches_every_idl() {
    for idl in Idl::all() {
        assert_eq!(idl.address, milestone_escrow::PROGRAM_ID.to_string());
    }
}

/// The versions the SDK claims to support are the ones vendored here.
#[test]
fn the_supported_versions_are_the_vendored_ones() {
    let vendored: Vec<String> = Idl::all()
        .into_iter()
        .map(|idl| idl.metadata.version)
        .collect();
    assert_eq!(
        vendored,
        milestone_escrow::program::SUPPORTED_PROGRAM_VERSIONS,
        "SUPPORTED_PROGRAM_VERSIONS and the files in idl/ disagree"
    );

    for idl in Idl::all() {
        assert_eq!(idl.metadata.name, "escrow");
    }
}
