//! `escrow` — the command line interface to the milestone escrow program.
//!
//! Every command but `create` works the same way: it resolves which escrow you
//! mean, fetches it, and fills in the rest from the account. The parties, the
//! mint and its precision are all on chain already, so a release is
//! `escrow release --escrow-id 42 --index 1` rather than a line of addresses
//! copied between terminals, and an address copied wrongly is a class of
//! mistake this removes rather than validates.

#![forbid(unsafe_code)]

mod deal;
mod evidence;
mod output;
mod wallet;

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};
use milestone_escrow::client::{EscrowClient, SendConfig};
use milestone_escrow::instructions::{
    CancelUnfunded, ClaimAfterReview, CloseEscrow, CreateEscrow, Fund, InstructionBuilder,
    MarkDelivered, OpenDispute, RefundExpired, Release, ResolveDispute,
};
use milestone_escrow::{amount, pda, Cluster, Escrow, EscrowEvent};
use output::{EscrowView, Format, SentView};
use solana_pubkey::Pubkey;
use solana_signature::Signature;
use solana_signer::Signer;

#[derive(Parser, Debug)]
#[command(
    name = "escrow",
    about = "Create, fund and settle milestone escrows on Solana",
    version,
    propagate_version = true
)]
struct Cli {
    /// Which cluster to talk to.
    #[arg(long, global = true, default_value = "devnet", env = "ESCROW_CLUSTER")]
    cluster: Cluster,

    /// An RPC endpoint, overriding the cluster's public one.
    ///
    /// The public endpoints are rate limited and meant for development.
    #[arg(long, global = true, value_name = "URL", env = "ESCROW_RPC_URL")]
    rpc_url: Option<String>,

    /// The keypair that signs. Defaults to ~/.config/solana/id.json.
    #[arg(long, global = true, value_name = "PATH", env = "ESCROW_KEYPAIR")]
    keypair: Option<PathBuf>,

    /// A deployment other than the one this build targets.
    #[arg(long, global = true, value_name = "PUBKEY", env = "ESCROW_PROGRAM_ID")]
    program_id: Option<Pubkey>,

    /// A priority fee, in micro-lamports per compute unit.
    #[arg(long, global = true, value_name = "MICRO_LAMPORTS")]
    priority_fee: Option<u64>,

    /// Print JSON instead of tables.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Open a deal and its empty vault.
    Create(CreateArgs),
    /// Move the whole total into the vault.
    Fund(EscrowRef),
    /// Back out of a deal that was never funded, reclaiming the rent.
    Cancel(EscrowRef),
    /// Record that a milestone shipped, with the hash of the paperwork.
    Deliver(DeliverArgs),
    /// Pay out all or part of a milestone.
    Release(ReleaseArgs),
    /// Take a delivered milestone the buyer never answered.
    Claim(MilestoneArgs),
    /// Freeze a milestone until the arbiter rules on it.
    Dispute(MilestoneArgs),
    /// Split a disputed milestone between the two parties.
    Resolve(ResolveArgs),
    /// Return every undelivered milestone to the buyer after the deadline.
    Refund(EscrowRef),
    /// Close a settled deal and return the rent.
    Close(EscrowRef),
    /// Print an escrow and its milestones.
    Show(EscrowRef),
    /// Follow an escrow's events as they happen.
    Watch(WatchArgs),
}

/// Which escrow a command means.
///
/// Either its address, or the buyer and the id it was created with. The buyer
/// defaults to the signer, which is what the buyer's own commands want; the
/// seller and the arbiter pass `--buyer`.
#[derive(Args, Debug, Clone)]
struct EscrowRef {
    /// The escrow account's address.
    #[arg(long, value_name = "PUBKEY", conflicts_with_all = ["buyer", "escrow_id"])]
    escrow: Option<Pubkey>,

    /// The buyer who opened the deal. Defaults to the signer.
    #[arg(long, value_name = "PUBKEY")]
    buyer: Option<Pubkey>,

    /// The id the buyer gave the deal.
    #[arg(long, value_name = "N")]
    escrow_id: Option<u64>,
}

impl EscrowRef {
    /// The escrow's address, derived if it was not given outright.
    fn resolve(&self, program_id: &Pubkey, signer: &Pubkey) -> Result<Pubkey> {
        if let Some(address) = self.escrow {
            return Ok(address);
        }
        let escrow_id = self
            .escrow_id
            .context("pass --escrow-id, or --escrow with the account's address")?;
        let buyer = self.buyer.unwrap_or(*signer);
        Ok(pda::escrow_address_for_program(program_id, &buyer, escrow_id).0)
    }
}

#[derive(Args, Debug)]
struct CreateArgs {
    /// A deal written as TOML. See `deal.rs` for the shape.
    #[arg(long, value_name = "PATH", conflicts_with_all = ["seller", "arbiter", "mint", "milestone"])]
    file: Option<PathBuf>,

    /// Who gets paid.
    #[arg(long, value_name = "PUBKEY", required_unless_present = "file")]
    seller: Option<Pubkey>,

    /// Who rules on a dispute.
    #[arg(long, value_name = "PUBKEY", required_unless_present = "file")]
    arbiter: Option<Pubkey>,

    /// The mint the deal settles in.
    #[arg(long, value_name = "PUBKEY", required_unless_present = "file")]
    mint: Option<Pubkey>,

    /// The id to give this deal.
    #[arg(long, value_name = "N", required_unless_present = "file")]
    escrow_id: Option<u64>,

    /// A milestone amount, as a decimal. Repeat for each milestone, in order.
    #[arg(
        long = "milestone",
        value_name = "AMOUNT",
        required_unless_present = "file"
    )]
    milestone: Vec<String>,

    /// Days until undelivered milestones can be refunded.
    #[arg(long, value_name = "DAYS", conflicts_with = "deadline_unix")]
    deadline_days: Option<i64>,

    /// An absolute deadline, in Unix seconds.
    #[arg(long, value_name = "SECONDS")]
    deadline_unix: Option<i64>,

    /// Days the buyer has to answer a delivery.
    #[arg(long, value_name = "DAYS", default_value_t = 7)]
    review_window_days: u32,
}

#[derive(Args, Debug)]
struct MilestoneArgs {
    #[command(flatten)]
    escrow: EscrowRef,

    /// Which milestone.
    #[arg(long, value_name = "N")]
    index: u8,
}

#[derive(Args, Debug)]
struct DeliverArgs {
    #[command(flatten)]
    milestone: MilestoneArgs,

    /// A file to hash as the delivery evidence.
    #[arg(long, value_name = "PATH", conflicts_with = "evidence_hash")]
    evidence_file: Option<PathBuf>,

    /// A 32-byte hash, as hex, for evidence hashed elsewhere.
    #[arg(long, value_name = "HEX")]
    evidence_hash: Option<String>,
}

#[derive(Args, Debug)]
struct ReleaseArgs {
    #[command(flatten)]
    milestone: MilestoneArgs,

    /// How much to pay, as a decimal. Defaults to everything still owed on the
    /// milestone.
    #[arg(long, value_name = "AMOUNT")]
    amount: Option<String>,
}

#[derive(Args, Debug)]
struct ResolveArgs {
    #[command(flatten)]
    milestone: MilestoneArgs,

    /// How much of what is left goes to the seller, as a decimal. The rest goes
    /// back to the buyer.
    #[arg(long, value_name = "AMOUNT")]
    seller_amount: String,
}

#[derive(Args, Debug)]
struct WatchArgs {
    #[command(flatten)]
    escrow: EscrowRef,

    /// Seconds between polls.
    #[arg(long, value_name = "SECONDS", default_value_t = 5)]
    interval: u64,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let format = if cli.json {
        Format::Json
    } else {
        Format::Human
    };

    let signer = wallet::load(cli.keypair.as_deref())?;
    let client = build_client(&cli)?;
    let program_id = client.program_id();

    match &cli.command {
        Command::Create(args) => create(&client, &signer, args, format).await,
        Command::Fund(reference) => {
            let address = reference.resolve(&program_id, &signer.pubkey())?;
            let escrow = client.fetch_escrow(&address).await?;
            let builder = Fund {
                buyer: escrow.buyer,
                escrow_id: escrow.escrow_id,
                mint: escrow.mint,
                buyer_token_account: None,
                token_program: token_program_of(&client, &escrow).await?,
            };
            send(&client, &builder, &signer, &address, format).await
        }
        Command::Cancel(reference) => {
            let address = reference.resolve(&program_id, &signer.pubkey())?;
            let escrow = client.fetch_escrow(&address).await?;
            let builder = CancelUnfunded {
                buyer: escrow.buyer,
                escrow_id: escrow.escrow_id,
                mint: escrow.mint,
                buyer_token_account: None,
                token_program: token_program_of(&client, &escrow).await?,
            };
            send(&client, &builder, &signer, &address, format).await
        }
        Command::Deliver(args) => {
            let address = args
                .milestone
                .escrow
                .resolve(&program_id, &signer.pubkey())?;
            let escrow = client.fetch_escrow(&address).await?;
            let evidence_hash = match (&args.evidence_file, &args.evidence_hash) {
                (Some(path), None) => evidence::hash_file(path)?,
                (None, Some(hex)) => evidence::parse_hex(hex)?,
                (None, None) => anyhow::bail!(
                    "pass --evidence-file to hash a document, or --evidence-hash if you \
                     hashed it yourself"
                ),
                // clap refuses both, so this is unreachable.
                (Some(_), Some(_)) => {
                    anyhow::bail!("pass one of --evidence-file or --evidence-hash")
                }
            };
            let builder = MarkDelivered {
                seller: escrow.seller,
                buyer: escrow.buyer,
                escrow_id: escrow.escrow_id,
                index: args.milestone.index,
                evidence_hash,
            };
            send(&client, &builder, &signer, &address, format).await
        }
        Command::Release(args) => {
            let address = args
                .milestone
                .escrow
                .resolve(&program_id, &signer.pubkey())?;
            let escrow = client.fetch_escrow(&address).await?;
            let decimals = client.mint_decimals(&escrow.mint).await?;
            let index = args.milestone.index;

            // Defaulting to the remainder is the common case and removes the
            // chance of paying a milestone to the base unit by hand.
            let amount = match &args.amount {
                Some(text) => amount::parse(text, decimals)?,
                None => escrow.remaining(index)?,
            };

            let builder = Release {
                buyer: escrow.buyer,
                seller: escrow.seller,
                escrow_id: escrow.escrow_id,
                mint: escrow.mint,
                index,
                amount,
                seller_token_account: None,
                token_program: token_program_of(&client, &escrow).await?,
            };
            send(&client, &builder, &signer, &address, format).await
        }
        Command::Claim(args) => {
            let address = args.escrow.resolve(&program_id, &signer.pubkey())?;
            let escrow = client.fetch_escrow(&address).await?;
            let builder = ClaimAfterReview {
                seller: escrow.seller,
                buyer: escrow.buyer,
                escrow_id: escrow.escrow_id,
                mint: escrow.mint,
                index: args.index,
                seller_token_account: None,
                token_program: token_program_of(&client, &escrow).await?,
            };
            send(&client, &builder, &signer, &address, format).await
        }
        Command::Dispute(args) => {
            let address = args.escrow.resolve(&program_id, &signer.pubkey())?;
            let escrow = client.fetch_escrow(&address).await?;
            let builder = OpenDispute {
                party: signer.pubkey(),
                buyer: escrow.buyer,
                escrow_id: escrow.escrow_id,
                index: args.index,
            };
            send(&client, &builder, &signer, &address, format).await
        }
        Command::Resolve(args) => {
            let address = args
                .milestone
                .escrow
                .resolve(&program_id, &signer.pubkey())?;
            let escrow = client.fetch_escrow(&address).await?;
            let decimals = client.mint_decimals(&escrow.mint).await?;
            let builder = ResolveDispute {
                arbiter: escrow.arbiter,
                buyer: escrow.buyer,
                seller: escrow.seller,
                escrow_id: escrow.escrow_id,
                mint: escrow.mint,
                index: args.milestone.index,
                seller_amount: amount::parse(&args.seller_amount, decimals)?,
                buyer_token_account: None,
                seller_token_account: None,
                token_program: token_program_of(&client, &escrow).await?,
            };
            send(&client, &builder, &signer, &address, format).await
        }
        Command::Refund(reference) => {
            let address = reference.resolve(&program_id, &signer.pubkey())?;
            let escrow = client.fetch_escrow(&address).await?;
            let builder = RefundExpired {
                buyer: escrow.buyer,
                escrow_id: escrow.escrow_id,
                mint: escrow.mint,
                buyer_token_account: None,
                token_program: token_program_of(&client, &escrow).await?,
            };
            send(&client, &builder, &signer, &address, format).await
        }
        Command::Close(reference) => {
            let address = reference.resolve(&program_id, &signer.pubkey())?;
            let escrow = client.fetch_escrow(&address).await?;
            let builder = CloseEscrow {
                buyer: escrow.buyer,
                escrow_id: escrow.escrow_id,
                mint: escrow.mint,
                buyer_token_account: None,
                token_program: token_program_of(&client, &escrow).await?,
            };
            send(&client, &builder, &signer, &address, format).await
        }
        Command::Show(reference) => {
            let address = reference.resolve(&program_id, &signer.pubkey())?;
            let escrow = client.fetch_escrow(&address).await?;
            let decimals = client.mint_decimals(&escrow.mint).await?;
            let view = EscrowView::new(&address, &escrow, decimals)?;
            output::emit(format, &view, || view.print_human())
        }
        Command::Watch(args) => {
            let address = args.escrow.resolve(&program_id, &signer.pubkey())?;
            watch(&client, &address, args.interval, format).await
        }
    }
}

/// Builds the client the whole run shares.
fn build_client(cli: &Cli) -> Result<EscrowClient> {
    let mut client = match &cli.rpc_url {
        Some(url) => {
            let rpc = solana_rpc_client::nonblocking::rpc_client::RpcClient::new_with_commitment(
                url.clone(),
                SendConfig::default().commitment,
            );
            EscrowClient::new(std::sync::Arc::new(rpc))
        }
        None => EscrowClient::for_cluster(cli.cluster)?,
    };

    if let Some(program_id) = cli.program_id {
        client = client.with_program_id(program_id);
    }
    if let Some(fee) = cli.priority_fee {
        client = client.with_priority_fee(fee);
    }
    Ok(client)
}

/// Which token program owns an escrow's mint.
///
/// The escrow pins the mint but not the program that owns it, and a Token-2022
/// mint needs that program in the instruction. Asking the node which program
/// owns the account is cheaper than making every command take a flag nobody
/// would know the answer to.
async fn token_program_of(client: &EscrowClient, escrow: &Escrow) -> Result<Pubkey> {
    let account = client
        .rpc()
        .get_account(&escrow.mint)
        .await
        .with_context(|| format!("fetching the mint {}", escrow.mint))?;

    anyhow::ensure!(
        milestone_escrow::token::is_token_program(&account.owner),
        "the mint {} is owned by {}, which is not a token program this SDK builds for",
        escrow.mint,
        account.owner
    );
    Ok(account.owner)
}

/// Opens a deal, from a file or from flags.
async fn create(
    client: &EscrowClient,
    signer: &dyn Signer,
    args: &CreateArgs,
    format: Format,
) -> Result<()> {
    let now = client
        .rpc()
        .get_block_time(client.rpc().get_slot().await?)
        .await
        .context("reading the cluster's current time")?;

    let (seller, arbiter, mint, escrow_id, milestone_text, deadline, review_window) =
        match &args.file {
            Some(path) => {
                let deal = deal::DealFile::read(path)?;
                (
                    deal.seller,
                    deal.arbiter,
                    deal.mint,
                    deal.escrow_id,
                    deal.milestones.clone(),
                    deal.deadline(now)?,
                    deal.review_window_seconds()?,
                )
            }
            None => {
                let deadline = match (args.deadline_days, args.deadline_unix) {
                    (Some(days), None) => now + days * 86_400,
                    (None, Some(absolute)) => absolute,
                    _ => anyhow::bail!("pass --deadline-days or --deadline-unix"),
                };
                (
                    args.seller.context("--seller is required")?,
                    args.arbiter.context("--arbiter is required")?,
                    args.mint.context("--mint is required")?,
                    args.escrow_id.context("--escrow-id is required")?,
                    args.milestone.clone(),
                    deadline,
                    args.review_window_days
                        .checked_mul(86_400)
                        .context("--review-window-days is too large")?,
                )
            }
        };

    let decimals = client.mint_decimals(&mint).await?;
    let milestones = milestone_text
        .iter()
        .map(|text| amount::parse(text, decimals))
        .collect::<milestone_escrow::Result<Vec<u64>>>()?;

    let builder = CreateEscrow {
        buyer: signer.pubkey(),
        seller,
        arbiter,
        mint,
        escrow_id,
        milestones,
        deadline,
        review_window,
        token_program: {
            let account = client.rpc().get_account(&mint).await?;
            anyhow::ensure!(
                milestone_escrow::token::is_token_program(&account.owner),
                "the mint {mint} is owned by {}, which is not a token program this SDK \
                 builds for",
                account.owner
            );
            account.owner
        },
    };

    // The program checks this too, and would refuse the transaction. Checking
    // here against the cluster's own clock says so before the fee is paid.
    builder.check_deadline(now)?;

    let address =
        pda::escrow_address_for_program(&client.program_id(), &signer.pubkey(), escrow_id).0;
    send(client, &builder, signer, &address, format).await
}

/// Sends an instruction and reports what happened.
async fn send<B: InstructionBuilder>(
    client: &EscrowClient,
    builder: &B,
    signer: &dyn Signer,
    escrow: &Pubkey,
    format: Format,
) -> Result<()> {
    let signature = client.send(builder, signer, &[]).await?;
    let events = client.events_in(&signature).await.unwrap_or_default();
    let view = SentView::new(B::NAME, &signature, escrow, &events);
    output::emit(format, &view, || view.print_human())
}

/// Follows an escrow's events.
///
/// Polls rather than subscribing. A websocket subscription would be tidier,
/// but it drops silently when a connection goes and the gap is invisible;
/// polling signatures `until` the last one seen cannot miss anything, because
/// the node is asked for everything that happened in between.
async fn watch(
    client: &EscrowClient,
    escrow: &Pubkey,
    interval_seconds: u64,
    format: Format,
) -> Result<()> {
    use solana_rpc_client::rpc_client::GetConfirmedSignaturesForAddress2Config;

    if format == Format::Human {
        println!("watching {escrow}, polling every {interval_seconds}s; ctrl-c to stop");
    }

    let mut last_seen: Option<Signature> = None;
    loop {
        let signatures = client
            .rpc()
            .get_signatures_for_address_with_config(
                escrow,
                GetConfirmedSignaturesForAddress2Config {
                    until: last_seen,
                    commitment: Some(client.config().commitment),
                    ..GetConfirmedSignaturesForAddress2Config::default()
                },
            )
            .await
            .context("asking the node what has happened to this escrow")?;

        // The node answers newest first, and events read better oldest first.
        for entry in signatures.iter().rev() {
            let signature: Signature = entry
                .signature
                .parse()
                .with_context(|| format!("{:?} is not a signature", entry.signature))?;

            for event in client.events_in(&signature).await.unwrap_or_default() {
                report_event(&event, &signature, format)?;
            }
        }

        if let Some(newest) = signatures.first() {
            last_seen = Some(
                newest
                    .signature
                    .parse()
                    .with_context(|| format!("{:?} is not a signature", newest.signature))?,
            );
        }

        tokio::time::sleep(Duration::from_secs(interval_seconds.max(1))).await;
    }
}

/// Prints one event as it arrives.
fn report_event(event: &EscrowEvent, signature: &Signature, format: Format) -> Result<()> {
    #[derive(serde::Serialize)]
    struct Line<'a> {
        signature: String,
        #[serde(flatten)]
        event: &'a output::EventView,
    }

    let view = output::EventView::new(event);
    match format {
        Format::Json => {
            let line = Line {
                signature: signature.to_string(),
                event: &view,
            };
            println!("{}", serde_json::to_string(&line)?);
        }
        Format::Human => match view.milestone {
            Some(index) => println!("{}  {} (milestone {index})", short(signature), view.name),
            None => println!("{}  {}", short(signature), view.name),
        },
    }
    Ok(())
}

/// A signature short enough to sit in a log line.
fn short(signature: &Signature) -> String {
    let text = signature.to_string();
    text.chars().take(8).collect()
}
