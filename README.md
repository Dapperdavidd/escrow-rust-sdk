# Escrow Rust SDK

A Rust SDK and CLI for the [escrow program](https://github.com/Dapperdavidd/escrow-program). Create, fund, release and read escrows on Solana without touching raw account layouts.

> **Status:** in development. Work starts once the program has its first tagged release. See the [roadmap](#roadmap).

## What's in here

Two crates in one workspace:

- **`sdk`** (library): instruction builders, PDA helpers, typed account and event decoding, typed errors, and an optional async client.
- **`cli`** (binary): runs the whole escrow lifecycle on devnet from the terminal.

The SDK does not depend on the program's source. It works from the program's published IDL and its own small `borsh` types, checked against that IDL in tests. That keeps the program's Anchor and Solana versions out of your build.

## Modules

| Module | Feature | Provides |
| --- | --- | --- |
| `pda` | default | Escrow and vault addresses with bumps |
| `instructions` | default | One builder per program instruction, with accounts in the right order |
| `accounts` | default | `Escrow` and `Milestone` decoding with discriminator checks, plus helpers like `remaining(i)` and `is_complete()` |
| `events` | default | Decodes the program's `emit_cpi!` events into a typed `EscrowEvent` enum |
| `error` | default | Program error codes mapped to a typed error with readable messages |
| `program` | default | Program IDs per cluster and supported program versions |
| `client` | `client` | Async client: fetch escrows, send instructions with simulation, priority fees, retries and confirmation |
| `webhook` | `webhook` | Verifies signed webhooks from the [payments indexer](https://github.com/Dapperdavidd/solana-payments-indexer) (HMAC-SHA256 with timestamp tolerance) |

## Example

Planned API, subject to change while in development:

```rust
use escrow_sdk::{instructions, pda, MilestoneSpec};

let escrow = pda::escrow_address(&buyer, 42).0;
let ix = instructions::create_escrow(
    &buyer, &seller, &arbiter, &usdc_mint, 42,
    &[
        MilestoneSpec::new(7_500_000_000),
        MilestoneSpec::new(10_000_000_000),
        MilestoneSpec::new(7_500_000_000),
    ],
    deadline_ts,
    7 * 86_400, // review window in seconds
)?;

// with the `client` feature
let client = EscrowClient::new(rpc, payer);
let sig = client.release(&escrow, 1, 6_000_000_000).await?;
let state = client.fetch_escrow(&escrow).await?;
println!("milestone 1 remaining: {}", state.remaining(1));
```

### API rules

- Builders validate inputs first (milestone count, amounts summing to the total, distinct parties), so mistakes fail locally instead of costing a transaction.
- Amounts are `u64` base units everywhere. A helper converts USDC decimal strings for the CLI and examples.
- No `unwrap` or `panic` in library code. Every fallible function returns a `Result`.

## CLI

| Command | Does |
| --- | --- |
| `create` | Create an escrow from flags or a TOML deal file |
| `fund` | Fund it from the buyer's token account |
| `deliver` | Mark a milestone delivered; hashes a local evidence file and submits the hash |
| `release` | Release a milestone in full, or `--amount` for a partial release |
| `claim` | Seller claims a delivered milestone after the review window |
| `dispute`, `resolve` | Open a dispute; arbiter splits with `--seller-amount` |
| `refund` | Refund undelivered milestones after the deadline |
| `close` | Close a finished escrow and reclaim rent |
| `show` | Print the escrow and each milestone as a table |
| `watch` | Stream the escrow's events as they happen |

Global flags: `--cluster`, `--keypair`, `--program-id`, `--json`.

## Compatibility with the program

Every SDK release names the program versions it supports, and CI proves it.

- The program repo publishes the IDL, the `.so` and program IDs on every release, then notifies this repo.
- This repo opens a pull request that vendors the new IDL, downloads the new binary and runs the full test suite against it. Nothing merges unless it passes.

| SDK version | Program versions |
| --- | --- |
| _TBD_ | _TBD_ |

Full table in [`COMPATIBILITY.md`](COMPATIBILITY.md).

## Testing

- **Unit tests:** PDA derivation, input validation, amount helpers, webhook signature checks.
- **IDL conformance:** every builder's discriminator, account order and argument encoding checked against each vendored IDL.
- **LiteSVM against the real program:** every builder run end to end against each supported program binary.
- **Client tests:** against a local validator, including error mapping on simulated failures.
- **CLI snapshot tests** on `--json` output.
- `#![deny(missing_docs)]`, `#![forbid(unsafe_code)]`, `cargo semver-checks` and an MSRV build in CI.

## Repo layout

```text
crates/sdk/             library
crates/cli/             binary
idl/                    vendored program IDLs, one per supported version
programs/               fetched program .so files (gitignored)
scripts/fetch-program.sh
tests/                  IDL conformance and LiteSVM suites
examples/
COMPATIBILITY.md
CHANGELOG.md
```

## Roadmap

- [ ] **M1. Builders and decoding:** `pda`, `instructions`, `accounts`, `error`, `program`; IDL conformance and LiteSVM suite passing
- [ ] **M2. Events and client:** event decoding; async client with simulation, priority fees and confirmation
- [ ] **M3. CLI:** every command working on devnet, snapshot tests
- [ ] **M4. Publish:** docs, runnable examples, compatibility table, crates published to crates.io
- [ ] **M5. Indexer link:** `webhook` module with an example backend handler

## Built with

Rust, borsh, Solana SDK crates, LiteSVM, tokio, clap.
