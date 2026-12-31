//! The SDK's instructions, run against the real compiled program.
//!
//! The conformance suite proves the SDK agrees with what the program
//! publishes. This one proves the program agrees with that too: every builder
//! is sent to the program inside LiteSVM, and what the chain looks like
//! afterwards is read back through the SDK's own decoder. A builder whose
//! documentation promises something the program does not do fails here.

use milestone_escrow::accounts::{MilestoneState, Role};
use milestone_escrow::instructions::{
    CancelUnfunded, ClaimAfterReview, CloseEscrow, CreateEscrow, Fund, MarkDelivered, OpenDispute,
    RefundExpired, Release, ResolveDispute,
};
use milestone_escrow::{pda, Escrow, EscrowErrorCode, EscrowEvent, EscrowStatus};
use milestone_escrow_tests::world::{assert_error, describe, events, usdc, World};
use solana_pubkey::Pubkey;
use solana_signer::Signer;

/// The three milestones every deal in this file runs: a deposit, a shipment
/// and a balancing payment on arrival.
fn milestones() -> Vec<u64> {
    vec![usdc(7_500), usdc(10_000), usdc(7_500)]
}

/// The whole deal, which is what the buyer locks.
fn total() -> u64 {
    milestones().iter().sum()
}

/// A world with a created, unfunded deal on it.
struct Deal {
    world: World,
    escrow: Pubkey,
    escrow_id: u64,
    review_window: u32,
    deadline: i64,
}

impl Deal {
    /// Creates a deal with a 30 day deadline and a 7 day review window.
    fn created() -> Self {
        Self::created_with(7 * 86_400, 30)
    }

    fn created_with(review_window: u32, deadline_days: i64) -> Self {
        let mut world = World::new();
        let escrow_id = 42;
        let deadline = world.deadline_in_days(deadline_days);

        let create = CreateEscrow {
            buyer: world.buyer.pubkey(),
            seller: world.seller.pubkey(),
            arbiter: world.arbiter.pubkey(),
            mint: world.mint,
            escrow_id,
            milestones: milestones(),
            deadline,
            review_window,
            token_program: world.token_program,
        };
        create
            .check_deadline(world.now())
            .expect("a deadline in the future");

        let buyer = world.buyer.insecure_clone();
        world.must_run(&create, &[&buyer]);

        Self {
            escrow: pda::escrow_address(&world.buyer.pubkey(), escrow_id).0,
            world,
            escrow_id,
            review_window,
            deadline,
        }
    }

    /// Creates a deal and funds it.
    fn funded() -> Self {
        let mut deal = Self::created();
        deal.fund();
        deal
    }

    fn fund(&mut self) {
        let buyer = self.world.buyer.insecure_clone();
        let fund = self.fund_builder();
        self.world.must_run(&fund, &[&buyer]);
    }

    fn fund_builder(&self) -> Fund {
        Fund {
            buyer: self.world.buyer.pubkey(),
            escrow_id: self.escrow_id,
            mint: self.world.mint,
            buyer_token_account: None,
            token_program: self.world.token_program,
        }
    }

    fn release(&self, index: u8, amount: u64) -> Release {
        Release {
            buyer: self.world.buyer.pubkey(),
            seller: self.world.seller.pubkey(),
            escrow_id: self.escrow_id,
            mint: self.world.mint,
            index,
            amount,
            seller_token_account: None,
            token_program: self.world.token_program,
        }
    }

    fn deliver(&self, index: u8, evidence: [u8; 32]) -> MarkDelivered {
        MarkDelivered {
            seller: self.world.seller.pubkey(),
            buyer: self.world.buyer.pubkey(),
            escrow_id: self.escrow_id,
            index,
            evidence_hash: evidence,
        }
    }

    fn claim(&self, index: u8) -> ClaimAfterReview {
        ClaimAfterReview {
            seller: self.world.seller.pubkey(),
            buyer: self.world.buyer.pubkey(),
            escrow_id: self.escrow_id,
            mint: self.world.mint,
            index,
            seller_token_account: None,
            token_program: self.world.token_program,
        }
    }

    fn dispute(&self, party: Pubkey, index: u8) -> OpenDispute {
        OpenDispute {
            party,
            buyer: self.world.buyer.pubkey(),
            escrow_id: self.escrow_id,
            index,
        }
    }

    fn resolve(&self, index: u8, seller_amount: u64) -> ResolveDispute {
        ResolveDispute {
            arbiter: self.world.arbiter.pubkey(),
            buyer: self.world.buyer.pubkey(),
            seller: self.world.seller.pubkey(),
            escrow_id: self.escrow_id,
            mint: self.world.mint,
            index,
            seller_amount,
            buyer_token_account: None,
            seller_token_account: None,
            token_program: self.world.token_program,
        }
    }

    fn refund(&self) -> RefundExpired {
        RefundExpired {
            buyer: self.world.buyer.pubkey(),
            escrow_id: self.escrow_id,
            mint: self.world.mint,
            buyer_token_account: None,
            token_program: self.world.token_program,
        }
    }

    fn close(&self) -> CloseEscrow {
        CloseEscrow {
            buyer: self.world.buyer.pubkey(),
            escrow_id: self.escrow_id,
            mint: self.world.mint,
            buyer_token_account: None,
            token_program: self.world.token_program,
        }
    }

    fn cancel(&self) -> CancelUnfunded {
        CancelUnfunded {
            buyer: self.world.buyer.pubkey(),
            escrow_id: self.escrow_id,
            mint: self.world.mint,
            buyer_token_account: None,
            token_program: self.world.token_program,
        }
    }

    fn state(&self) -> Escrow {
        self.world.escrow(&self.escrow)
    }

    fn vault(&self) -> Pubkey {
        pda::vault_address(&self.escrow).0
    }
}

#[test]
fn create_writes_the_escrow_the_sdk_expects() {
    let deal = Deal::created();
    let escrow = deal.state();

    assert_eq!(escrow.version, milestone_escrow::program::ESCROW_VERSION);
    assert_eq!(escrow.status, EscrowStatus::Created);
    assert_eq!(escrow.buyer, deal.world.buyer.pubkey());
    assert_eq!(escrow.seller, deal.world.seller.pubkey());
    assert_eq!(escrow.arbiter, deal.world.arbiter.pubkey());
    assert_eq!(escrow.mint, deal.world.mint);
    assert_eq!(escrow.escrow_id, deal.escrow_id);
    assert_eq!(escrow.total, total());
    assert_eq!(escrow.deadline, deal.deadline);
    assert_eq!(escrow.review_window, i64::from(deal.review_window));
    assert_eq!(escrow.milestone_count, 3);
    assert_eq!(escrow.released, 0);
    assert_eq!(escrow.refunded, 0);

    // The bumps the program stored are the ones the SDK derives.
    let addresses = pda::EscrowAddresses::derive(&deal.world.buyer.pubkey(), deal.escrow_id);
    assert_eq!(escrow.bump, addresses.escrow_bump);
    assert_eq!(escrow.vault_bump, addresses.vault_bump);

    // Every milestone starts pending, with its amount and nothing else.
    for (index, amount) in milestones().into_iter().enumerate() {
        let index = u8::try_from(index).expect("three milestones");
        let milestone = escrow.milestone(index).expect("a live milestone");
        assert_eq!(milestone.amount, amount);
        assert_eq!(milestone.state, MilestoneState::Pending);
        assert_eq!(escrow.remaining(index).unwrap(), amount);
        assert!(!milestone.has_evidence());
        assert_eq!(escrow.claimable_at(index).unwrap(), None);
    }

    assert_eq!(escrow.locked().unwrap(), total());
    assert!(!escrow.is_complete());

    // And the account is exactly the size the SDK allocates for.
    let account = deal
        .world
        .svm
        .get_account(&deal.escrow)
        .expect("the escrow");
    assert_eq!(account.data.len(), Escrow::LEN);
    assert_eq!(account.owner, milestone_escrow::PROGRAM_ID);
}

#[test]
fn create_emits_an_event_the_sdk_decodes() {
    let mut world = World::new();
    let deadline = world.deadline_in_days(30);
    let buyer = world.buyer.insecure_clone();

    let meta = world.must_run(
        &CreateEscrow {
            buyer: world.buyer.pubkey(),
            seller: world.seller.pubkey(),
            arbiter: world.arbiter.pubkey(),
            mint: world.mint,
            escrow_id: 7,
            milestones: milestones(),
            deadline,
            review_window: 86_400,
            token_program: world.token_program,
        },
        &[&buyer],
    );

    let emitted = events(&meta);
    assert_eq!(emitted.len(), 1, "one event per create_escrow");
    match emitted[0] {
        EscrowEvent::EscrowCreated(created) => {
            assert_eq!(created.escrow, pda::escrow_address(&buyer.pubkey(), 7).0);
            assert_eq!(created.buyer, buyer.pubkey());
            assert_eq!(created.total, total());
            assert_eq!(created.milestone_count, 3);
            assert_eq!(created.deadline, deadline);
            assert_eq!(created.review_window, 86_400);
        }
        ref other => panic!("expected EscrowCreated, got {}", other.name()),
    }
}

#[test]
fn funding_moves_the_whole_total_into_the_vault() {
    let mut deal = Deal::created();
    let before = deal.world.balance_of(&deal.world.buyer.pubkey());

    let buyer = deal.world.buyer.insecure_clone();
    let fund = deal.fund_builder();
    let meta = deal.world.must_run(&fund, &[&buyer]);

    assert_eq!(deal.state().status, EscrowStatus::Funded);
    assert_eq!(deal.world.balance_at(&deal.vault()), total());
    assert_eq!(
        deal.world.balance_of(&deal.world.buyer.pubkey()),
        before - total()
    );

    match events(&meta)[..] {
        [EscrowEvent::EscrowFunded(funded)] => assert_eq!(funded.amount, total()),
        ref other => panic!("expected one EscrowFunded, got {} events", other.len()),
    }
}

#[test]
fn funding_twice_is_refused() {
    let mut deal = Deal::funded();
    let buyer = deal.world.buyer.insecure_clone();
    let fund = deal.fund_builder();
    assert_error(
        deal.world.run(&fund, &[&buyer]),
        EscrowErrorCode::InvalidStatus,
    );
}

#[test]
fn the_whole_deal_runs_through_to_a_closed_escrow() {
    let mut deal = Deal::funded();
    let buyer = deal.world.buyer.insecure_clone();
    let seller = deal.world.seller.insecure_clone();
    let seller_before = deal.world.balance_of(&seller.pubkey());

    for (index, amount) in milestones().into_iter().enumerate() {
        let index = u8::try_from(index).expect("three milestones");
        let evidence = [index + 1; 32];

        let deliver = deal.deliver(index, evidence);
        deal.world.must_run(&deliver, &[&seller]);

        let milestone = *deal.state().milestone(index).expect("a live milestone");
        assert_eq!(milestone.state, MilestoneState::Delivered);
        assert_eq!(milestone.evidence_hash, evidence);
        assert!(milestone.has_evidence());

        let release = deal.release(index, amount);
        deal.world.must_run(&release, &[&buyer]);

        let escrow = deal.state();
        assert_eq!(
            escrow.milestone(index).unwrap().state,
            MilestoneState::Released
        );
        assert_eq!(escrow.remaining(index).unwrap(), 0);
    }

    let escrow = deal.state();
    assert_eq!(escrow.status, EscrowStatus::Completed);
    assert!(escrow.is_complete());
    assert_eq!(escrow.released, total());
    assert_eq!(escrow.refunded, 0);
    assert_eq!(escrow.locked().unwrap(), 0);
    assert_eq!(
        deal.world.balance_of(&seller.pubkey()),
        seller_before + total()
    );

    // And the rent comes back when it is closed.
    let close = deal.close();
    let meta = deal.world.must_run(&close, &[&buyer]);
    assert!(!deal.world.exists(&deal.escrow));
    assert!(!deal.world.exists(&deal.vault()));

    match events(&meta)[..] {
        [EscrowEvent::EscrowClosed(closed)] => {
            assert_eq!(closed.released, total());
            assert_eq!(closed.refunded, 0);
        }
        ref other => panic!("expected one EscrowClosed, got {} events", other.len()),
    }
}

#[test]
fn a_partial_release_leaves_the_rest_on_the_milestone() {
    let mut deal = Deal::funded();
    let buyer = deal.world.buyer.insecure_clone();
    let seller = deal.world.seller.insecure_clone();

    let deliver = deal.deliver(0, [1; 32]);
    deal.world.must_run(&deliver, &[&seller]);

    let half = usdc(3_000);
    let release = deal.release(0, half);
    let meta = deal.world.must_run(&release, &[&buyer]);

    let escrow = deal.state();
    let milestone = *escrow.milestone(0).expect("a live milestone");
    assert_eq!(milestone.released, half);
    assert_eq!(
        milestone.state,
        MilestoneState::Delivered,
        "a part-paid milestone is not settled"
    );
    assert_eq!(escrow.remaining(0).unwrap(), milestones()[0] - half);
    assert_eq!(escrow.locked().unwrap(), total() - half);
    assert!(!escrow.is_complete());

    match events(&meta)[..] {
        [EscrowEvent::MilestoneReleased(released)] => {
            assert_eq!(released.amount, half);
            assert!(released.partial, "the event says there is more to come");
        }
        ref other => panic!("expected one MilestoneReleased, got {} events", other.len()),
    }

    // The SDK's own view of what is left is the most the program will accept.
    let remaining = escrow.remaining(0).unwrap();
    let too_much = deal.release(0, remaining + 1);
    assert_error(
        deal.world.run(&too_much, &[&buyer]),
        EscrowErrorCode::AmountExceedsRemaining,
    );

    let rest = deal.release(0, remaining);
    deal.world.must_run(&rest, &[&buyer]);
    assert_eq!(
        deal.state().milestone(0).unwrap().state,
        MilestoneState::Released
    );
}

#[test]
fn the_seller_claims_a_milestone_the_buyer_ignored() {
    let mut deal = Deal::funded();
    let seller = deal.world.seller.insecure_clone();
    let before = deal.world.balance_of(&seller.pubkey());

    let deliver = deal.deliver(1, [2; 32]);
    deal.world.must_run(&deliver, &[&seller]);

    // The SDK says when the claim opens, and the program agrees to the second.
    let claimable_at = deal
        .state()
        .claimable_at(1)
        .expect("milestone 1 exists")
        .expect("a delivered milestone has a claim time");
    assert_eq!(
        claimable_at,
        deal.state().milestone(1).unwrap().delivered_at + i64::from(deal.review_window)
    );

    let claim = deal.claim(1);
    assert_error(
        deal.world.run(&claim, &[&seller]),
        EscrowErrorCode::ReviewWindowOpen,
    );

    deal.world.warp_seconds(i64::from(deal.review_window));
    assert!(deal.world.now() >= claimable_at);
    deal.world.must_run(&claim, &[&seller]);

    assert_eq!(
        deal.state().milestone(1).unwrap().state,
        MilestoneState::Released
    );
    assert_eq!(
        deal.world.balance_of(&seller.pubkey()),
        before + milestones()[1]
    );
}

#[test]
fn an_arbiter_splits_a_disputed_milestone() {
    let mut deal = Deal::funded();
    let seller = deal.world.seller.insecure_clone();
    let arbiter = deal.world.arbiter.insecure_clone();
    let buyer_before = deal.world.balance_of(&deal.world.buyer.pubkey());
    let seller_before = deal.world.balance_of(&seller.pubkey());

    let deliver = deal.deliver(0, [1; 32]);
    deal.world.must_run(&deliver, &[&seller]);

    // The seller is as entitled to open one as the buyer.
    let dispute = deal.dispute(seller.pubkey(), 0);
    let meta = deal.world.must_run(&dispute, &[&seller]);
    match events(&meta)[..] {
        [EscrowEvent::DisputeOpened(opened)] => assert_eq!(opened.opened_by, seller.pubkey()),
        ref other => panic!("expected one DisputeOpened, got {} events", other.len()),
    }
    assert_eq!(
        deal.state().milestone(0).unwrap().state,
        MilestoneState::Disputed
    );

    // A dispute freezes this milestone and nothing else.
    let buyer = deal.world.buyer.insecure_clone();
    let other = deal.release(1, usdc(1_000));
    deal.world.must_run(&other, &[&buyer]);

    let to_seller = usdc(4_500);
    let to_buyer = milestones()[0] - to_seller;
    let resolve = deal.resolve(0, to_seller);
    let meta = deal.world.must_run(&resolve, &[&arbiter]);

    let milestone = *deal.state().milestone(0).expect("a live milestone");
    assert_eq!(milestone.state, MilestoneState::Resolved);
    assert_eq!(milestone.released, to_seller);
    assert_eq!(milestone.refunded, to_buyer);
    assert_eq!(deal.state().remaining(0).unwrap(), 0);

    assert_eq!(
        deal.world.balance_of(&seller.pubkey()),
        seller_before + to_seller + usdc(1_000)
    );
    assert_eq!(
        deal.world.balance_of(&buyer.pubkey()),
        buyer_before + to_buyer
    );

    match events(&meta)[..] {
        [EscrowEvent::DisputeResolved(resolved)] => {
            assert_eq!(resolved.seller_amount, to_seller);
            assert_eq!(resolved.buyer_amount, to_buyer);
        }
        ref other => panic!("expected one DisputeResolved, got {} events", other.len()),
    }
}

#[test]
fn an_arbiter_cannot_pay_themselves() {
    let mut deal = Deal::funded();
    let seller = deal.world.seller.insecure_clone();
    let arbiter = deal.world.arbiter.insecure_clone();

    let dispute = deal.dispute(seller.pubkey(), 0);
    deal.world.must_run(&dispute, &[&seller]);

    // The builder defaults the destinations to the parties' own accounts, so
    // an arbiter has to go out of their way to try this. The program refuses
    // it anyway, which is the promise worth testing.
    let mut resolve = deal.resolve(0, milestones()[0]);
    resolve.seller_token_account = Some(deal.world.token_account_of(&arbiter.pubkey()));

    assert_error(
        deal.world.run(&resolve, &[&arbiter]),
        EscrowErrorCode::InvalidDestination,
    );
}

#[test]
fn an_outsider_cannot_open_a_dispute() {
    let mut deal = Deal::funded();
    let outsider = deal.world.outsider.insecure_clone();
    let dispute = deal.dispute(outsider.pubkey(), 0);
    assert_error(
        deal.world.run(&dispute, &[&outsider]),
        EscrowErrorCode::Unauthorized,
    );
}

#[test]
fn undelivered_milestones_go_back_after_the_deadline() {
    let mut deal = Deal::funded();
    let buyer = deal.world.buyer.insecure_clone();
    let seller = deal.world.seller.insecure_clone();
    let buyer_before = deal.world.balance_of(&buyer.pubkey());

    // One milestone ships, the other two never do.
    let deliver = deal.deliver(0, [1; 32]);
    deal.world.must_run(&deliver, &[&seller]);

    let refund = deal.refund();
    assert_error(
        deal.world.run(&refund, &[]),
        EscrowErrorCode::DeadlineNotReached,
    );

    deal.world.warp_seconds(31 * 86_400);

    // A late delivery cannot start a fresh review window.
    let late = deal.deliver(2, [3; 32]);
    assert_error(
        deal.world.run(&late, &[&seller]),
        EscrowErrorCode::DeadlinePassed,
    );

    // Anyone may trigger the refund, because it can only pay the buyer. Here
    // it is the outsider, standing in for a keeper bot: it pays the fee and
    // signs nothing, because the instruction has no signer to give.
    let outsider = deal.world.outsider.insecure_clone();
    let meta = match deal.world.run_paid_by(&refund, &outsider, &[]) {
        Ok(meta) => meta,
        Err(failure) => panic!("refund_expired failed: {}", describe(&failure)),
    };

    let expected = milestones()[1] + milestones()[2];
    assert_eq!(
        deal.world.balance_of(&buyer.pubkey()),
        buyer_before + expected
    );

    let escrow = deal.state();
    assert_eq!(escrow.refunded, expected);
    assert_eq!(
        escrow.milestone(0).unwrap().state,
        MilestoneState::Delivered,
        "a delivered milestone belongs to the review window, not to a refund"
    );
    assert_eq!(escrow.milestone(1).unwrap().state, MilestoneState::Refunded);
    assert_eq!(escrow.milestone(2).unwrap().state, MilestoneState::Refunded);

    // One event per refunded milestone.
    assert_eq!(events(&meta).len(), 2);

    // Nothing pending is left, so a second attempt has nothing to do.
    assert_error(
        deal.world.run_paid_by(&refund, &outsider, &[]),
        EscrowErrorCode::InvalidMilestoneState,
    );
}

#[test]
fn an_unfunded_deal_can_be_backed_out_of() {
    let mut deal = Deal::created();
    let buyer = deal.world.buyer.insecure_clone();
    let before = deal.world.balance_of(&buyer.pubkey());

    let cancel = deal.cancel();
    let meta = deal.world.must_run(&cancel, &[&buyer]);

    assert!(!deal.world.exists(&deal.escrow));
    assert!(!deal.world.exists(&deal.vault()));
    assert_eq!(
        deal.world.balance_of(&buyer.pubkey()),
        before,
        "no tokens moved, because none were ever locked"
    );

    match events(&meta)[..] {
        [EscrowEvent::EscrowClosed(closed)] => {
            assert_eq!(closed.released, 0);
            assert_eq!(closed.refunded, 0);
        }
        ref other => panic!("expected one EscrowClosed, got {} events", other.len()),
    }
}

#[test]
fn a_funded_deal_cannot_be_cancelled() {
    let mut deal = Deal::funded();
    let buyer = deal.world.buyer.insecure_clone();
    let cancel = deal.cancel();
    assert_error(
        deal.world.run(&cancel, &[&buyer]),
        EscrowErrorCode::InvalidStatus,
    );
}

#[test]
fn an_unfinished_deal_cannot_be_closed() {
    let mut deal = Deal::funded();
    let buyer = deal.world.buyer.insecure_clone();
    let close = deal.close();
    assert_error(
        deal.world.run(&close, &[&buyer]),
        EscrowErrorCode::InvalidStatus,
    );
}

/// A vault can be sent tokens by anyone, and the program sweeps them to the
/// buyer rather than letting a stranger strand the rent.
#[test]
fn dust_sent_to_the_vault_does_not_trap_the_rent() {
    let mut deal = Deal::created();
    let buyer = deal.world.buyer.insecure_clone();
    let before = deal.world.balance_of(&buyer.pubkey());

    // Put a single base unit in the vault without going through the escrow.
    let vault = deal.vault();
    let mut account = deal.world.svm.get_account(&vault).expect("the vault");
    account.data[64..72].copy_from_slice(&1u64.to_le_bytes());
    deal.world
        .svm
        .set_account(vault, account)
        .expect("setting an account on a local chain");
    assert_eq!(deal.world.balance_at(&vault), 1);

    let cancel = deal.cancel();
    deal.world.must_run(&cancel, &[&buyer]);

    assert!(!deal.world.exists(&vault));
    assert_eq!(
        deal.world.balance_of(&buyer.pubkey()),
        before + 1,
        "the surplus went to the buyer"
    );
}

#[test]
fn the_sdk_reports_the_roles_the_program_pinned() {
    let deal = Deal::created();
    let escrow = deal.state();

    assert_eq!(
        escrow.role_of(&deal.world.buyer.pubkey()),
        Some(Role::Buyer)
    );
    assert_eq!(
        escrow.role_of(&deal.world.seller.pubkey()),
        Some(Role::Seller)
    );
    assert_eq!(
        escrow.role_of(&deal.world.arbiter.pubkey()),
        Some(Role::Arbiter)
    );
    assert_eq!(escrow.role_of(&deal.world.outsider.pubkey()), None);
}

#[test]
fn a_deposit_can_be_released_before_anything_ships() {
    let mut deal = Deal::funded();
    let buyer = deal.world.buyer.insecure_clone();

    // Milestone 0 is still Pending; paying it is how a deposit works.
    let release = deal.release(0, milestones()[0]);
    deal.world.must_run(&release, &[&buyer]);

    assert_eq!(
        deal.state().milestone(0).unwrap().state,
        MilestoneState::Released
    );
}

#[test]
fn a_zero_review_window_lets_the_seller_claim_at_once() {
    let mut deal = Deal::created_with(0, 30);
    deal.fund();
    let seller = deal.world.seller.insecure_clone();

    let deliver = deal.deliver(0, [1; 32]);
    deal.world.must_run(&deliver, &[&seller]);

    let claim = deal.claim(0);
    deal.world.must_run(&claim, &[&seller]);
    assert_eq!(
        deal.state().milestone(0).unwrap().state,
        MilestoneState::Released
    );
}

/// The escrow id is the buyer's, so several deals can run at once without
/// colliding.
#[test]
fn one_buyer_can_run_several_deals() {
    let mut world = World::new();
    let buyer = world.buyer.insecure_clone();
    let deadline = world.deadline_in_days(30);

    for escrow_id in [1u64, 2, 3] {
        world.must_run(
            &CreateEscrow {
                buyer: buyer.pubkey(),
                seller: world.seller.pubkey(),
                arbiter: world.arbiter.pubkey(),
                mint: world.mint,
                escrow_id,
                milestones: vec![usdc(100)],
                deadline,
                review_window: 86_400,
                token_program: world.token_program,
            },
            &[&buyer],
        );
    }

    for escrow_id in [1u64, 2, 3] {
        let address = pda::escrow_address(&buyer.pubkey(), escrow_id).0;
        assert_eq!(world.escrow(&address).escrow_id, escrow_id);
    }
}
