//! The chain the LiteSVM suite runs on.
//!
//! One `World` is one deal's worth of setup: the escrow program, a mint, four
//! funded wallets and a token account each. Tests drive it through the SDK's
//! builders, which is the point of the suite — not that the program works, its
//! own repo proves that, but that the instructions this SDK produces are ones
//! the program accepts and acts on.

use litesvm::types::{FailedTransactionMetadata, TransactionMetadata, TransactionResult};
use litesvm::LiteSVM;
use milestone_escrow::instructions::InstructionBuilder;
use milestone_escrow::{pda, token, Escrow};
use solana_account::Account;
use solana_clock::Clock;
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_message::{Message, VersionedMessage};
use solana_pubkey::Pubkey;
use solana_signer::Signer;
use solana_transaction::versioned::VersionedTransaction;
use solana_transaction_error::TransactionError;

use crate::program_binary;
use crate::spl;

/// Decimals on the test mint, matching USDC.
pub const DECIMALS: u8 = 6;

/// What each wallet starts with, in base units. Large enough that no test has
/// to think about running out.
pub const STARTING_BALANCE: u64 = 1_000_000 * 10u64.pow(DECIMALS as u32);

const ONE_SOL: u64 = 1_000_000_000;

/// Converts whole tokens to base units, so test figures read like prices.
pub fn usdc(whole: u64) -> u64 {
    whole * 10u64.pow(DECIMALS as u32)
}

/// A chain with the escrow program, a mint, and four wallets on it.
pub struct World {
    /// The machine underneath. Reach for it when a test needs something the
    /// methods here do not cover.
    pub svm: LiteSVM,
    /// Pays every transaction fee, so a wallet's lamport balance only moves
    /// when rent does.
    pub payer: Keypair,
    /// Locks the funds and releases them.
    pub buyer: Keypair,
    /// Gets paid.
    pub seller: Keypair,
    /// Rules on disputes.
    pub arbiter: Keypair,
    /// A wallet with no role in the deal, for the negative tests.
    pub outsider: Keypair,
    /// The mint the deal settles in.
    pub mint: Pubkey,
    /// The program that owns the mint.
    pub token_program: Pubkey,
    /// Which release of the program is loaded.
    pub program_version: String,
}

impl World {
    /// A world running the newest supported program release.
    pub fn new() -> Self {
        Self::with_program_version(program_binary::default_version())
    }

    /// A world running one particular program release.
    pub fn with_program_version(version: &str) -> Self {
        let mut svm = LiteSVM::new();
        svm.add_program(milestone_escrow::PROGRAM_ID, &program_binary::load(version))
            .unwrap_or_else(|error| {
                panic!("LiteSVM would not load the {version} program binary: {error:?}")
            });

        let mut world = Self {
            svm,
            payer: Keypair::new(),
            buyer: Keypair::new(),
            seller: Keypair::new(),
            arbiter: Keypair::new(),
            outsider: Keypair::new(),
            mint: Pubkey::new_unique(),
            token_program: token::TOKEN_PROGRAM_ID,
            program_version: version.to_owned(),
        };

        for wallet in world.wallets() {
            world
                .svm
                .airdrop(&wallet, 100 * ONE_SOL)
                .expect("airdrop on a fresh chain");
        }

        world.put_account(world.mint, world.token_program, spl::mint(DECIMALS));

        // Everyone gets a token account, including the arbiter, who should
        // never receive anything into it: the program is supposed to refuse an
        // arbiter who names their own account as a destination, and that can
        // only be tested if the account exists.
        for owner in [
            world.buyer.pubkey(),
            world.seller.pubkey(),
            world.arbiter.pubkey(),
            world.outsider.pubkey(),
        ] {
            let balance = if owner == world.buyer.pubkey() {
                STARTING_BALANCE
            } else {
                0
            };
            world.put_account(
                world.token_account_of(&owner),
                world.token_program,
                spl::token_account(&world.mint, &owner, balance),
            );
        }

        world
    }

    fn wallets(&self) -> [Pubkey; 5] {
        [
            self.payer.pubkey(),
            self.buyer.pubkey(),
            self.seller.pubkey(),
            self.arbiter.pubkey(),
            self.outsider.pubkey(),
        ]
    }

    fn put_account(&mut self, address: Pubkey, owner: Pubkey, data: Vec<u8>) {
        let lamports = self.svm.minimum_balance_for_rent_exemption(data.len());
        self.svm
            .set_account(
                address,
                Account {
                    lamports,
                    data,
                    owner,
                    executable: false,
                    rent_epoch: 0,
                },
            )
            .expect("setting an account on a local chain");
    }

    /// A party's token account, which is their ATA for this world's mint.
    pub fn token_account_of(&self, owner: &Pubkey) -> Pubkey {
        pda::associated_token_address(owner, &self.mint, &self.token_program)
    }

    /// What a party holds, in base units.
    pub fn balance_of(&self, owner: &Pubkey) -> u64 {
        self.balance_at(&self.token_account_of(owner))
    }

    /// What one token account holds, in base units. Zero if it is gone, which
    /// is what a closed vault looks like.
    pub fn balance_at(&self, token_account: &Pubkey) -> u64 {
        self.svm
            .get_account(token_account)
            .and_then(|account| spl::balance_of(&account.data))
            .unwrap_or(0)
    }

    /// Sends one instruction, signed by `signers` on top of the fee payer.
    pub fn send(&mut self, instruction: Instruction, signers: &[&Keypair]) -> TransactionResult {
        self.send_all(&[instruction], signers)
    }

    /// Sends several instructions in one transaction.
    pub fn send_all(
        &mut self,
        instructions: &[Instruction],
        signers: &[&Keypair],
    ) -> TransactionResult {
        let payer = self.payer.insecure_clone();
        self.send_all_paid_by(instructions, &payer, signers)
    }

    /// Sends several instructions with a particular wallet paying the fee.
    ///
    /// Worth having for `refund_expired`, whose whole point is that it has no
    /// signer: a keeper bot with no role in the deal pays the fee and the money
    /// still goes to the buyer.
    pub fn send_all_paid_by(
        &mut self,
        instructions: &[Instruction],
        payer: &Keypair,
        signers: &[&Keypair],
    ) -> TransactionResult {
        // Two transactions in the same slot with the same instructions and the
        // same blockhash would be byte for byte identical, and the second
        // would be rejected as a duplicate — which has nothing to do with what
        // a test is checking. Moving the blockhash on first keeps each send
        // distinct.
        self.svm.expire_blockhash();

        let message = Message::new_with_blockhash(
            instructions,
            Some(&payer.pubkey()),
            &self.svm.latest_blockhash(),
        );

        // The fee payer signs first; anything it is also a required signer for
        // would otherwise be asked to sign twice.
        let mut all: Vec<&Keypair> = Vec::with_capacity(signers.len() + 1);
        all.push(payer);
        all.extend(
            signers
                .iter()
                .copied()
                .filter(|signer| signer.pubkey() != payer.pubkey()),
        );

        let transaction = VersionedTransaction::try_new(VersionedMessage::Legacy(message), &all)
            .expect("the signer list covers the message's required signatures");

        self.svm.send_transaction(transaction)
    }

    /// Builds an instruction and sends it, which is what most tests want.
    pub fn run<B: InstructionBuilder>(
        &mut self,
        builder: &B,
        signers: &[&Keypair],
    ) -> TransactionResult {
        let payer = self.payer.insecure_clone();
        self.run_paid_by(builder, &payer, signers)
    }

    /// [`Self::run`], with a particular wallet paying the fee.
    pub fn run_paid_by<B: InstructionBuilder>(
        &mut self,
        builder: &B,
        payer: &Keypair,
        signers: &[&Keypair],
    ) -> TransactionResult {
        let instruction = builder
            .build()
            .unwrap_or_else(|error| panic!("{} did not build: {error}", B::NAME));
        self.send_all_paid_by(&[instruction], payer, signers)
    }

    /// Builds and sends an instruction, and insists it worked, handing back
    /// what the chain recorded.
    pub fn must_run<B: InstructionBuilder>(
        &mut self,
        builder: &B,
        signers: &[&Keypair],
    ) -> TransactionMetadata {
        match self.run(builder, signers) {
            Ok(meta) => meta,
            Err(failure) => panic!("{} failed: {}", B::NAME, describe(&failure)),
        }
    }

    /// The escrow account, decoded by the SDK.
    pub fn escrow(&self, address: &Pubkey) -> Escrow {
        let account = self
            .svm
            .get_account(address)
            .unwrap_or_else(|| panic!("no account at {address}"));
        Escrow::decode(&account.data).expect("the SDK decodes an escrow the program wrote")
    }

    /// Whether an account exists on the chain. A closed escrow does not.
    pub fn exists(&self, address: &Pubkey) -> bool {
        self.svm
            .get_account(address)
            .is_some_and(|account| account.lamports > 0)
    }

    /// Moves the cluster clock forward.
    ///
    /// The program reads `Clock::unix_timestamp` for deadlines and review
    /// windows, so every time-dependent path is reached this way rather than by
    /// waiting.
    pub fn warp_seconds(&mut self, seconds: i64) {
        let mut clock = self.svm.get_sysvar::<Clock>();
        clock.unix_timestamp += seconds;
        self.svm.set_sysvar(&clock);
    }

    /// The current cluster time, in Unix seconds.
    pub fn now(&self) -> i64 {
        self.svm.get_sysvar::<Clock>().unix_timestamp
    }

    /// A deadline `days` from now, which is what a deal file would carry.
    pub fn deadline_in_days(&self, days: i64) -> i64 {
        self.now() + days * 86_400
    }
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

/// Every escrow event in a transaction, in the order they were emitted.
///
/// A transaction's inner instructions include the token transfers as well as
/// the events, and telling them apart by program id would mean mapping the
/// compiled account indices back through the message. Trying the decoder on
/// each one is equivalent and shorter: an event has to carry Anchor's CPI tag
/// and then one of eight known discriminators, which no token instruction
/// does.
pub fn events(meta: &TransactionMetadata) -> Vec<milestone_escrow::EscrowEvent> {
    meta.inner_instructions
        .iter()
        .flatten()
        .filter_map(|inner| milestone_escrow::EscrowEvent::try_decode(&inner.instruction.data))
        .collect()
}

/// The escrow error a failed transaction carries, if it carries one.
pub fn error_code(
    failure: &FailedTransactionMetadata,
) -> Option<milestone_escrow::EscrowErrorCode> {
    match failure.err {
        TransactionError::InstructionError(_, ref error) => {
            let InstructionError::Custom(code) = error else {
                return None;
            };
            milestone_escrow::EscrowErrorCode::from_code(*code)
        }
        _ => None,
    }
}

/// A failed transaction as something readable, logs included.
pub fn describe(failure: &FailedTransactionMetadata) -> String {
    let named = error_code(failure)
        .map(|code| format!("{} ({})", code.name(), code.code()))
        .unwrap_or_else(|| format!("{:?}", failure.err));
    format!("{named}\nlogs:\n  {}", failure.meta.logs.join("\n  "))
}

/// Asserts a transaction failed with a particular escrow error.
///
/// Checking the code rather than just the failure matters: most of these
/// instructions have several ways to be refused, and a test that only asserts
/// "this did not work" passes when the program refuses it for the wrong reason.
#[track_caller]
pub fn assert_error(result: TransactionResult, expected: milestone_escrow::EscrowErrorCode) {
    match result {
        Ok(_) => panic!("expected {} but the transaction succeeded", expected.name()),
        Err(failure) => {
            let actual = error_code(&failure);
            assert_eq!(
                actual,
                Some(expected),
                "expected {}, got {}",
                expected.name(),
                describe(&failure)
            );
        }
    }
}
