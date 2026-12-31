//! An async RPC client over the builders.
//!
//! Everything else in this crate is pure: it turns parameters into bytes and
//! bytes into types. This module is the part that talks to a node, and it is
//! behind the `client` feature so that the builders stay usable from a wallet
//! adapter, a keeper bot or another program's test suite without any of it.
//!
//! What it adds over calling an `RpcClient` yourself:
//!
//! - **Errors arrive as [`EscrowErrorCode`]**, not as a JSON blob. A refused
//!   release says `AmountExceedsRemaining`, with the program's own message.
//! - **Simulation before sending**, on by default. A transaction that would
//!   fail is refused with its logs rather than paid for.
//! - **Priority fees and a compute limit** as configuration rather than as two
//!   instructions you have to remember to prepend in the right order.
//! - **Confirmation with retries**, because a transaction whose blockhash
//!   expired was never committed and is safe to send again.
//! - **Escrows by party**, filtered on the node rather than downloaded and
//!   sifted locally.
//!
//! ```no_run
//! use milestone_escrow::client::EscrowClient;
//! use milestone_escrow::instructions::Release;
//! use milestone_escrow::Cluster;
//! # async fn example(buyer: &dyn solana_signer::Signer, seller: solana_pubkey::Pubkey, mint: solana_pubkey::Pubkey) -> milestone_escrow::Result<()> {
//! let client = EscrowClient::for_cluster(Cluster::Devnet)?;
//!
//! let escrow = client.fetch_deal(&buyer.pubkey(), 42).await?;
//! let remaining = escrow.remaining(1)?;
//!
//! let signature = client
//!     .send(
//!         &Release {
//!             buyer: buyer.pubkey(),
//!             seller,
//!             escrow_id: 42,
//!             mint,
//!             index: 1,
//!             amount: remaining,
//!             ..Default::default()
//!         },
//!         buyer,
//!         &[],
//!     )
//!     .await?;
//!
//! for event in client.events_in(&signature).await? {
//!     println!("{}", event.name());
//! }
//! # Ok(())
//! # }
//! ```
//!
//! [`EscrowErrorCode`]: crate::EscrowErrorCode

use std::sync::Arc;
use std::time::Duration;

use solana_account::Account;
use solana_commitment_config::CommitmentConfig;
use solana_compute_budget_interface::ComputeBudgetInstruction;
use solana_instruction::Instruction;
use solana_message::{Message, VersionedMessage};
use solana_pubkey::Pubkey;
use solana_rpc_client::nonblocking::rpc_client::RpcClient;
use solana_rpc_client_api::client_error::{Error as ClientError, ErrorKind as ClientErrorKind};
use solana_rpc_client_api::config::{
    RpcAccountInfoConfig, RpcProgramAccountsConfig, RpcSendTransactionConfig,
    RpcSimulateTransactionConfig, RpcTransactionConfig,
};
use solana_rpc_client_api::filter::{Memcmp, RpcFilterType};
use solana_rpc_client_api::request::{RpcError, RpcResponseErrorData};
use solana_signature::Signature;
use solana_signer::Signer;
use solana_transaction::versioned::VersionedTransaction;
use solana_transaction_error::TransactionError;
use solana_transaction_status_client_types::{
    EncodedConfirmedTransactionWithStatusMeta, UiInstruction, UiTransactionEncoding,
};

use crate::accounts::Role;
use crate::error::{Error, EscrowErrorCode, Result};
use crate::events::EscrowEvent;
use crate::instructions::InstructionBuilder;
use crate::pda;
use crate::program::{Cluster, PROGRAM_ID};
use crate::Escrow;

/// How the client sends a transaction.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SendConfig {
    /// How settled a transaction has to be before [`EscrowClient::send`]
    /// returns. `confirmed` is the sensible default: `processed` can still be
    /// rolled back, and `finalized` means waiting about half a minute.
    pub commitment: CommitmentConfig,

    /// Micro-lamports per compute unit, as a priority fee.
    ///
    /// `None` sends no price instruction at all, which is right on devnet and
    /// on an idle cluster. Under contention a transaction without one may
    /// never be picked up.
    pub priority_fee_micro_lamports: Option<u64>,

    /// A compute unit limit for the transaction.
    ///
    /// `None` leaves the runtime's default of 200,000 per instruction, which
    /// every instruction in this program fits inside several times over. Worth
    /// setting only to pay a smaller priority fee, since the fee is the price
    /// multiplied by the limit rather than by what is used.
    pub compute_unit_limit: Option<u32>,

    /// Simulate before sending, and refuse to send if simulation fails.
    ///
    /// On by default. A transaction that cannot succeed still costs its fee,
    /// and the simulation's logs say why in a way the bare error does not.
    pub simulate_first: bool,

    /// How many times to send before giving up.
    ///
    /// A retry is only ever attempted when the previous attempt's blockhash
    /// expired, which means it was never committed. Nothing here resends a
    /// transaction that might have landed.
    pub max_attempts: u8,
}

impl Default for SendConfig {
    fn default() -> Self {
        Self {
            commitment: CommitmentConfig::confirmed(),
            priority_fee_micro_lamports: None,
            compute_unit_limit: None,
            simulate_first: true,
            max_attempts: 3,
        }
    }
}

/// What a simulation said.
#[derive(Clone, Debug)]
pub struct Simulation {
    /// Compute units the transaction used, when the node reported it.
    pub compute_units: Option<u64>,
    /// The program logs, which is where a failure's reason is written.
    pub logs: Vec<String>,
}

/// An async client for the escrow program.
///
/// Cheap to clone: the RPC client sits behind an `Arc`, so a clone shares the
/// connection pool rather than opening another.
#[derive(Clone)]
pub struct EscrowClient {
    rpc: Arc<RpcClient>,
    program_id: Pubkey,
    config: SendConfig,
}

impl EscrowClient {
    /// A client over an existing RPC connection, against [`PROGRAM_ID`].
    pub fn new(rpc: Arc<RpcClient>) -> Self {
        Self {
            rpc,
            program_id: PROGRAM_ID,
            config: SendConfig::default(),
        }
    }

    /// A client against a cluster's public RPC endpoint.
    ///
    /// Fails on mainnet, where the program is not deployed. The public
    /// endpoints are rate limited and meant for development; anything sending
    /// transactions in anger wants [`Self::new`] with its own provider.
    pub fn for_cluster(cluster: Cluster) -> Result<Self> {
        let program_id = cluster.program_id().ok_or(Error::NotDeployed { cluster })?;
        let config = SendConfig::default();
        let rpc = RpcClient::new_with_commitment(cluster.rpc_url().to_owned(), config.commitment);
        Ok(Self {
            rpc: Arc::new(rpc),
            program_id,
            config,
        })
    }

    /// Points the client at a deployment other than [`PROGRAM_ID`].
    #[must_use]
    pub fn with_program_id(mut self, program_id: Pubkey) -> Self {
        self.program_id = program_id;
        self
    }

    /// Replaces the send configuration.
    #[must_use]
    pub fn with_config(mut self, config: SendConfig) -> Self {
        self.config = config;
        self
    }

    /// Sets a priority fee in micro-lamports per compute unit.
    #[must_use]
    pub fn with_priority_fee(mut self, micro_lamports: u64) -> Self {
        self.config.priority_fee_micro_lamports = Some(micro_lamports);
        self
    }

    /// The RPC client underneath, for anything this one does not cover.
    pub fn rpc(&self) -> &RpcClient {
        &self.rpc
    }

    /// The program this client talks to.
    pub fn program_id(&self) -> Pubkey {
        self.program_id
    }

    /// The send configuration in force.
    pub fn config(&self) -> &SendConfig {
        &self.config
    }

    /// Reads one escrow.
    pub async fn fetch_escrow(&self, address: &Pubkey) -> Result<Escrow> {
        self.try_fetch_escrow(address)
            .await?
            .ok_or(Error::AccountNotFound { address: *address })
    }

    /// Reads one escrow, or `None` if there is no account there.
    ///
    /// An escrow that was closed is gone rather than empty, so `None` is the
    /// normal answer for a finished deal and not an error.
    pub async fn try_fetch_escrow(&self, address: &Pubkey) -> Result<Option<Escrow>> {
        let response = self
            .rpc
            .get_account_with_commitment(address, self.config.commitment)
            .await
            .map_err(client_error)?;

        match response.value {
            Some(account) => Escrow::decode(&account.data).map(Some),
            None => Ok(None),
        }
    }

    /// Reads a buyer's escrow by the id they gave it.
    pub async fn fetch_deal(&self, buyer: &Pubkey, escrow_id: u64) -> Result<Escrow> {
        let (address, _) = pda::escrow_address_for_program(&self.program_id, buyer, escrow_id);
        self.fetch_escrow(&address).await
    }

    /// Every escrow in which `party` holds `role`.
    ///
    /// Filtered on the node: the request carries the account size and a memcmp
    /// against the address at the offset that role sits at, so a wallet with
    /// three deals downloads three accounts rather than every escrow the
    /// program has ever opened.
    pub async fn escrows_for(&self, role: Role, party: &Pubkey) -> Result<Vec<(Pubkey, Escrow)>> {
        let offset = match role {
            Role::Buyer => Escrow::BUYER_OFFSET,
            Role::Seller => Escrow::SELLER_OFFSET,
            Role::Arbiter => Escrow::ARBITER_OFFSET,
        };

        let accounts = self
            .rpc
            .get_program_ui_accounts_with_config(
                &self.program_id,
                RpcProgramAccountsConfig {
                    filters: Some(vec![
                        RpcFilterType::DataSize(Escrow::LEN as u64),
                        RpcFilterType::Memcmp(Memcmp::new_base58_encoded(offset, party.as_ref())),
                    ]),
                    account_config: RpcAccountInfoConfig {
                        commitment: Some(self.config.commitment),
                        ..RpcAccountInfoConfig::default()
                    },
                    ..RpcProgramAccountsConfig::default()
                },
            )
            .await
            .map_err(client_error)?;

        decode_all(
            accounts
                .into_iter()
                .map(|(address, account)| (address, account.to_account())),
        )
    }

    /// Every escrow this program holds for a mint, whatever the caller's role.
    pub async fn escrows_for_mint(&self, mint: &Pubkey) -> Result<Vec<(Pubkey, Escrow)>> {
        let accounts = self
            .rpc
            .get_program_ui_accounts_with_config(
                &self.program_id,
                RpcProgramAccountsConfig {
                    filters: Some(vec![
                        RpcFilterType::DataSize(Escrow::LEN as u64),
                        RpcFilterType::Memcmp(Memcmp::new_base58_encoded(
                            Escrow::MINT_OFFSET,
                            mint.as_ref(),
                        )),
                    ]),
                    account_config: RpcAccountInfoConfig {
                        commitment: Some(self.config.commitment),
                        ..RpcAccountInfoConfig::default()
                    },
                    ..RpcProgramAccountsConfig::default()
                },
            )
            .await
            .map_err(client_error)?;

        decode_all(
            accounts
                .into_iter()
                .map(|(address, account)| (address, account.to_account())),
        )
    }

    /// What the vault actually holds, in base units.
    ///
    /// Worth comparing against [`Escrow::locked`] when something looks wrong:
    /// the two differ when somebody has sent tokens to the vault directly,
    /// which the program sweeps to the buyer on close and never counts as
    /// escrowed.
    pub async fn vault_balance(&self, escrow: &Pubkey) -> Result<u64> {
        let (vault, _) = pda::vault_address_for_program(&self.program_id, escrow);
        let balance = self
            .rpc
            .get_token_account_balance_with_commitment(&vault, self.config.commitment)
            .await
            .map_err(client_error)?;

        balance
            .value
            .amount
            .parse::<u64>()
            .map_err(|_| Error::Decode {
                what: "a token balance",
                reason: format!("{:?} is not a u64", balance.value.amount),
            })
    }

    /// How many decimal places a mint has.
    ///
    /// An escrow records the mint but not its decimals, so anything printing a
    /// human-readable amount has to ask. The byte is at a fixed offset in both
    /// the classic and the Token-2022 mint layout, which share a 82-byte base.
    pub async fn mint_decimals(&self, mint: &Pubkey) -> Result<u8> {
        const DECIMALS_OFFSET: usize = 44;

        let response = self
            .rpc
            .get_account_with_commitment(mint, self.config.commitment)
            .await
            .map_err(client_error)?;
        let account = response
            .value
            .ok_or(Error::AccountNotFound { address: *mint })?;

        account
            .data
            .get(DECIMALS_OFFSET)
            .copied()
            .ok_or(Error::AccountTooShort {
                what: "a mint",
                expected: DECIMALS_OFFSET + 1,
                got: account.data.len(),
            })
    }

    /// Simulates an instruction without sending it.
    pub async fn simulate<B: InstructionBuilder>(
        &self,
        builder: &B,
        payer: &Pubkey,
    ) -> Result<Simulation> {
        let instructions = self.instructions_for(builder)?;

        // No blockhash is fetched here. `replace_recent_blockhash` below has
        // the node substitute its own, which is both a round trip saved and
        // the more accurate simulation: it runs against the node's current
        // state rather than against whatever was current when a blockhash was
        // asked for.
        let message =
            Message::new_with_blockhash(&instructions, Some(payer), &solana_hash::Hash::default());

        // An unsigned transaction is enough for simulation as long as the node
        // is told not to verify signatures, which saves a caller who only
        // wants to know whether something would work from having to hold a key.
        let transaction = VersionedTransaction {
            signatures: vec![Signature::default(); message.header.num_required_signatures.into()],
            message: VersionedMessage::Legacy(message),
        };

        let response = self
            .rpc
            .simulate_transaction_with_config(
                &transaction,
                RpcSimulateTransactionConfig {
                    sig_verify: false,
                    replace_recent_blockhash: true,
                    commitment: Some(self.config.commitment),
                    ..RpcSimulateTransactionConfig::default()
                },
            )
            .await
            .map_err(client_error)?;

        let logs = response.value.logs.unwrap_or_default();
        if let Some(error) = response.value.err {
            // The response carries a wrapper around the real error, which only
            // exists for the sake of the JSON encoding.
            return Err(simulation_error(&TransactionError::from(error), logs));
        }

        Ok(Simulation {
            compute_units: response.value.units_consumed,
            logs,
        })
    }

    /// Builds an instruction, sends it, and waits for it to confirm.
    ///
    /// `payer` pays the fee and signs; `signers` are any further signatures the
    /// instruction needs. For most instructions the payer is the party acting
    /// and `signers` is empty; `refund_expired` needs no signature at all
    /// beyond the fee payer's.
    pub async fn send<B: InstructionBuilder>(
        &self,
        builder: &B,
        payer: &dyn Signer,
        signers: &[&dyn Signer],
    ) -> Result<Signature> {
        if self.config.simulate_first {
            self.simulate(builder, &payer.pubkey()).await?;
        }

        let instructions = self.instructions_for(builder)?;
        let mut all: Vec<&dyn Signer> = Vec::with_capacity(signers.len() + 1);
        all.push(payer);
        all.extend(
            signers
                .iter()
                .copied()
                .filter(|signer| signer.pubkey() != payer.pubkey()),
        );

        let attempts = self.config.max_attempts.max(1);
        let mut last: Option<Error> = None;

        for attempt in 1..=attempts {
            let blockhash = self
                .rpc
                .get_latest_blockhash()
                .await
                .map_err(client_error)?;
            let message =
                Message::new_with_blockhash(&instructions, Some(&payer.pubkey()), &blockhash);
            let transaction =
                VersionedTransaction::try_new(VersionedMessage::Legacy(message), &all[..])
                    .map_err(|reason| Error::Signing {
                        reason: reason.to_string(),
                    })?;

            let signature = self
                .rpc
                .send_transaction_with_config(
                    &transaction,
                    RpcSendTransactionConfig {
                        // Already simulated above when asked for, and
                        // simulating twice doubles the round trips for no more
                        // safety.
                        skip_preflight: self.config.simulate_first,
                        preflight_commitment: Some(self.config.commitment.commitment),
                        max_retries: Some(0),
                        ..RpcSendTransactionConfig::default()
                    },
                )
                .await
                .map_err(client_error)?;

            match self.await_confirmation(&signature, &blockhash).await {
                Ok(()) => return Ok(signature),
                // A blockhash that expired means the transaction was never
                // committed, so sending it again is safe. Any other failure is
                // the program's answer and resending would only repeat it.
                Err(Error::BlockhashExpired { .. }) if attempt < attempts => {
                    last = Some(Error::BlockhashExpired {
                        signature: signature.to_string(),
                    });
                }
                Err(other) => return Err(other),
            }
        }

        Err(last.unwrap_or(Error::NotConfirmed {
            signature: String::new(),
            attempts,
        }))
    }

    /// Every escrow event a confirmed transaction emitted.
    ///
    /// The program emits with `emit_cpi!`, so the events are in the
    /// transaction's inner instructions. This asks for them and decodes the
    /// ones that are this program's.
    pub async fn events_in(&self, signature: &Signature) -> Result<Vec<EscrowEvent>> {
        let transaction = self
            .rpc
            .get_transaction_with_config(
                signature,
                RpcTransactionConfig {
                    encoding: Some(UiTransactionEncoding::Base64),
                    commitment: Some(self.config.commitment),
                    max_supported_transaction_version: Some(0),
                },
            )
            .await
            .map_err(client_error)?;

        Ok(events_of(&transaction))
    }

    /// The instruction, with any compute budget instructions in front of it.
    fn instructions_for<B: InstructionBuilder>(&self, builder: &B) -> Result<Vec<Instruction>> {
        let mut instructions = Vec::with_capacity(3);
        // The runtime reads these wherever they sit, but keeping the limit
        // before the price keeps a transaction's bytes stable between runs,
        // which makes two logs of the same send comparable.
        if let Some(limit) = self.config.compute_unit_limit {
            instructions.push(ComputeBudgetInstruction::set_compute_unit_limit(limit));
        }
        if let Some(price) = self.config.priority_fee_micro_lamports {
            instructions.push(ComputeBudgetInstruction::set_compute_unit_price(price));
        }
        instructions.push(builder.build_for(&self.program_id)?);
        Ok(instructions)
    }

    /// Polls until the transaction confirms or its blockhash expires.
    async fn await_confirmation(
        &self,
        signature: &Signature,
        blockhash: &solana_hash::Hash,
    ) -> Result<()> {
        loop {
            let confirmed = self
                .rpc
                .confirm_transaction_with_commitment(signature, self.config.commitment)
                .await
                .map_err(client_error)?;

            if confirmed.value {
                // Confirmed is not the same as succeeded: a transaction can be
                // committed carrying an error, which is how a program's own
                // refusal arrives.
                return match self
                    .rpc
                    .get_signature_status_with_commitment(signature, self.config.commitment)
                    .await
                    .map_err(client_error)?
                {
                    Some(Err(error)) => Err(transaction_error(&error)),
                    _ => Ok(()),
                };
            }

            let still_valid = self
                .rpc
                .is_blockhash_valid(blockhash, self.config.commitment)
                .await
                .map_err(client_error)?;
            if !still_valid {
                return Err(Error::BlockhashExpired {
                    signature: signature.to_string(),
                });
            }

            tokio::time::sleep(Duration::from_millis(400)).await;
        }
    }
}

/// Decodes a batch of fetched accounts, keeping their addresses.
///
/// `None` for an account means the node sent data this client could not turn
/// back into bytes, which is a node problem rather than a decoding one, so it
/// is reported as an RPC error rather than as a bad escrow.
fn decode_all(
    accounts: impl IntoIterator<Item = (Pubkey, Option<Account>)>,
) -> Result<Vec<(Pubkey, Escrow)>> {
    accounts
        .into_iter()
        .map(|(address, account)| {
            let account = account.ok_or_else(|| Error::Rpc {
                reason: format!(
                    "the account at {address} came back in an encoding this client did not ask for"
                ),
            })?;
            Escrow::decode(&account.data).map(|escrow| (address, escrow))
        })
        .collect()
}

/// Every escrow event in a fetched transaction.
fn events_of(transaction: &EncodedConfirmedTransactionWithStatusMeta) -> Vec<EscrowEvent> {
    let Some(meta) = transaction.transaction.meta.as_ref() else {
        return Vec::new();
    };
    let inner: &Vec<_> = match meta.inner_instructions.as_ref() {
        solana_transaction_status_client_types::option_serializer::OptionSerializer::Some(
            inner,
        ) => inner,
        _ => return Vec::new(),
    };

    inner
        .iter()
        .flat_map(|set| set.instructions.iter())
        .filter_map(|instruction| match instruction {
            // Compiled instructions carry their data base58-encoded. Anything
            // that is not an escrow event fails the tag check and is skipped,
            // which is most of them: the token transfers are in here too.
            UiInstruction::Compiled(compiled) => {
                let data = bs58::decode(&compiled.data).into_vec().ok()?;
                EscrowEvent::try_decode(&data)
            }
            _ => None,
        })
        .collect()
}

/// An RPC failure as this crate's error, with the program's own code dug out
/// of it when there is one.
///
/// This is the main reason the client exists. A refused release comes back from
/// a node as a nest of `RpcError` -> `RpcResponseError` ->
/// `SendTransactionPreflightFailure` -> `TransactionError::InstructionError` ->
/// `Custom(6009)`, and the only useful part is at the bottom.
fn client_error(error: ClientError) -> Error {
    match error.kind.as_ref() {
        ClientErrorKind::TransactionError(transaction_error) => {
            transaction_error_or(transaction_error, || Error::Rpc {
                reason: error.to_string(),
            })
        }
        ClientErrorKind::RpcError(RpcError::RpcResponseError {
            data: RpcResponseErrorData::SendTransactionPreflightFailure(result),
            ..
        }) => {
            let logs = result.logs.clone().unwrap_or_default();
            match result.err.clone() {
                Some(transaction_error) => {
                    simulation_error(&TransactionError::from(transaction_error), logs)
                }
                None => Error::Simulation {
                    reason: error.to_string(),
                    logs,
                },
            }
        }
        _ => Error::Rpc {
            reason: error.to_string(),
        },
    }
}

/// A transaction error as this crate's error.
fn transaction_error(error: &TransactionError) -> Error {
    transaction_error_or(error, || Error::Rpc {
        reason: error.to_string(),
    })
}

/// The escrow error inside a transaction error, or `fallback` if there is none.
fn transaction_error_or(error: &TransactionError, fallback: impl FnOnce() -> Error) -> Error {
    match escrow_code(error) {
        Some(Ok(code)) => Error::Program(code),
        Some(Err(code)) => Error::UnknownProgramError { code },
        None => fallback(),
    }
}

/// A failed simulation, named by the program's error when it has one.
fn simulation_error(error: &TransactionError, logs: Vec<String>) -> Error {
    match escrow_code(error) {
        Some(Ok(code)) => Error::Program(code),
        Some(Err(code)) => Error::UnknownProgramError { code },
        None => Error::Simulation {
            reason: error.to_string(),
            logs,
        },
    }
}

/// The custom error code a transaction failure carries, if it carries one.
///
/// `Ok` is one of the escrow program's, `Err` is a custom code that is not —
/// Anchor's own framework errors live below 6000, and a token program has its
/// own set.
fn escrow_code(error: &TransactionError) -> Option<std::result::Result<EscrowErrorCode, u32>> {
    let TransactionError::InstructionError(_, instruction_error) = error else {
        return None;
    };
    let solana_instruction_error::InstructionError::Custom(code) = instruction_error else {
        return None;
    };
    Some(EscrowErrorCode::from_code(*code).ok_or(*code))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instructions::Release;
    use solana_instruction_error::InstructionError;

    fn client() -> EscrowClient {
        // Never contacted: every test here exercises the pure parts.
        EscrowClient::new(Arc::new(RpcClient::new("http://127.0.0.1:1".to_owned())))
    }

    fn release() -> Release {
        Release {
            buyer: Pubkey::new_unique(),
            seller: Pubkey::new_unique(),
            escrow_id: 1,
            mint: Pubkey::new_unique(),
            index: 0,
            amount: 1,
            ..Default::default()
        }
    }

    #[test]
    fn by_default_no_compute_budget_instructions_are_added() {
        let instructions = client().instructions_for(&release()).unwrap();
        assert_eq!(instructions.len(), 1);
        assert_eq!(instructions[0].program_id, PROGRAM_ID);
    }

    #[test]
    fn a_priority_fee_goes_in_front_of_the_instruction() {
        let client = client().with_priority_fee(5_000);
        let instructions = client.instructions_for(&release()).unwrap();
        assert_eq!(instructions.len(), 2);
        assert_eq!(
            instructions[0].program_id,
            solana_compute_budget_interface::ID
        );
        assert_eq!(instructions[1].program_id, PROGRAM_ID);
    }

    #[test]
    fn the_compute_limit_comes_before_the_price() {
        let mut config = SendConfig {
            compute_unit_limit: Some(40_000),
            ..SendConfig::default()
        };
        config.priority_fee_micro_lamports = Some(5_000);

        let instructions = client()
            .with_config(config)
            .instructions_for(&release())
            .unwrap();
        assert_eq!(instructions.len(), 3);
        // Both are compute budget instructions; the first byte of the data is
        // the discriminant, and SetComputeUnitLimit is 2 while
        // SetComputeUnitPrice is 3.
        assert_eq!(instructions[0].data[0], 2);
        assert_eq!(instructions[1].data[0], 3);
        assert_eq!(instructions[2].program_id, PROGRAM_ID);
    }

    #[test]
    fn a_builder_that_will_not_build_fails_before_any_round_trip() {
        let invalid = Release {
            amount: 0,
            ..release()
        };
        assert_eq!(
            client().instructions_for(&invalid),
            Err(Error::ZeroAmount { what: "amount" })
        );
    }

    #[test]
    fn a_programs_own_error_is_dug_out_of_a_transaction_error() {
        let failure = TransactionError::InstructionError(0, InstructionError::Custom(6009));
        assert_eq!(
            transaction_error(&failure),
            Error::Program(EscrowErrorCode::AmountExceedsRemaining)
        );
    }

    #[test]
    fn a_custom_code_that_is_not_the_programs_is_kept_as_a_number() {
        // 2001 is one of Anchor's own framework errors, not an escrow error,
        // and reporting it as one would be a lie.
        let failure = TransactionError::InstructionError(0, InstructionError::Custom(2001));
        assert_eq!(
            transaction_error(&failure),
            Error::UnknownProgramError { code: 2001 }
        );
    }

    #[test]
    fn a_failure_that_is_not_a_program_error_stays_an_rpc_error() {
        let failure = TransactionError::BlockhashNotFound;
        assert!(matches!(transaction_error(&failure), Error::Rpc { .. }));
    }

    #[test]
    fn a_failed_simulation_keeps_its_logs_when_there_is_no_program_code() {
        let logs = vec!["Program log: something".to_owned()];
        let error = simulation_error(&TransactionError::AccountNotFound, logs.clone());
        match error {
            Error::Simulation { logs: kept, .. } => assert_eq!(kept, logs),
            other => panic!("expected a simulation error, got {other}"),
        }
    }

    #[test]
    fn a_failed_simulation_prefers_the_programs_error_to_its_logs() {
        let error = simulation_error(
            &TransactionError::InstructionError(0, InstructionError::Custom(6010)),
            vec!["Program log: noise".to_owned()],
        );
        assert_eq!(error, Error::Program(EscrowErrorCode::ReviewWindowOpen));
    }

    #[test]
    fn mainnet_has_no_client_because_it_has_no_program() {
        assert_eq!(
            EscrowClient::for_cluster(Cluster::Mainnet).map(|_| ()),
            Err(Error::NotDeployed {
                cluster: Cluster::Mainnet
            })
        );
        assert!(EscrowClient::for_cluster(Cluster::Devnet).is_ok());
    }

    #[test]
    fn the_defaults_are_the_cautious_ones() {
        let config = SendConfig::default();
        assert!(
            config.simulate_first,
            "a doomed transaction still costs a fee"
        );
        assert_eq!(config.commitment, CommitmentConfig::confirmed());
        assert!(config.priority_fee_micro_lamports.is_none());
        assert!(config.max_attempts >= 1);
    }
}
