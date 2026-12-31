# Escrow Rust SDK

A Rust SDK and CLI for the [escrow program](https://github.com/Dapperdavidd/escrow-program). Create, fund, release and read escrows on Solana without touching raw account layouts.

[![crates.io](https://img.shields.io/crates/v/milestone-escrow.svg)](https://crates.io/crates/milestone-escrow)
[![docs.rs](https://docs.rs/milestone-escrow/badge.svg)](https://docs.rs/milestone-escrow)
[![Apache-2.0](https://img.shields.io/crates/l/milestone-escrow.svg)](LICENSE)

> **Status:** released. `0.1.0` is on crates.io, tested in CI against the binary published with [program v0.1.0](https://github.com/Dapperdavidd/escrow-program/releases/tag/v0.1.0), and [run through a full deal on devnet](#on-devnet) — dispute included.

## Install

```toml
[dependencies]
milestone-escrow = "0.1"                                    # builders and decoding
milestone-escrow = { version = "0.1", features = ["client"] } # and an async RPC client
```

The builders, PDAs, decoding and errors are the default and take no runtime. `client` adds the async RPC client, and `webhook` adds signature checking for the payments indexer. The library needs Rust 1.89; `client` needs 1.97.1, because the RPC stack tracks the validator's toolchain.

The CLI is a separate crate so the library does not carry it:

```sh
cargo install milestone-escrow-cli   # installs the `escrow` binary
```

## What's in here

Two crates in one workspace:

- **`sdk`** (library): instruction builders, PDA helpers, typed account and event decoding, typed errors, and an optional async client.
- **`cli`** (binary): runs the whole escrow lifecycle on devnet from the terminal.

The SDK does not depend on the program's source. It works from the program's published IDL and its own small `borsh` types, checked against that IDL in tests. That keeps the program's Anchor and Solana versions out of your build.

## Modules

| Module | Feature | Provides |
| --- | --- | --- |
| `pda` | default | Escrow, vault, event authority and ATA addresses, with bumps |
| `instructions` | default | One builder per program instruction, with accounts in the right order |
| `accounts` | default | `Escrow` and `Milestone` decoding with discriminator and layout-version checks, plus helpers like `remaining(i)`, `locked()`, `claimable_at(i)` and `is_complete()` |
| `events` | default | Decodes the program's `emit_cpi!` events into a typed `EscrowEvent` |
| `error` | default | The program's eighteen error codes as an enum, with the messages its IDL publishes |
| `program` | default | Program IDs per cluster and the program versions this release is tested against |
| `token` | default | The token program addresses an escrow deals with |
| `amount` | default | Base units to and from decimal text, with integer arithmetic throughout |
| `client` | `client` | Async client: fetch escrows, send instructions with simulation, priority fees, retries and confirmation |
| `webhook` | `webhook` | Verifies signed webhooks from the [payments indexer](https://github.com/Dapperdavidd/solana-payments-indexer): HMAC-SHA256 over `"<t>.<body>"`, constant-time, with a replay window. Adds a hash and nothing else — no runtime, no JSON parser, same 1.89 floor as the library |

## Example

```rust
use milestone_escrow::instructions::{CreateEscrow, InstructionBuilder, Release};
use milestone_escrow::{amount, pda};

let escrow_id = 42;
let (escrow, _bump) = pda::escrow_address(&buyer, escrow_id);

let create = CreateEscrow {
    buyer,
    seller,
    arbiter,
    mint: usdc,
    escrow_id,
    // 7.5k on signing, 10k on shipping, 7.5k on arrival.
    milestones: vec![
        amount::parse_usdc("7500")?,
        amount::parse_usdc("10000")?,
        amount::parse_usdc("7500")?,
    ],
    deadline: deadline_ts,
    review_window: 7 * 86_400,
    ..Default::default()
};

assert_eq!(create.total()?, amount::parse_usdc("25000")?);
let ix = create.build()?;

// Later, the buyer pays part of the second milestone.
let ix = Release {
    buyer,
    seller,
    escrow_id,
    mint: usdc,
    index: 1,
    amount: amount::parse_usdc("6000")?,
    ..Default::default()
}
.build()?;
```

### API rules

- **Named fields, not positional arguments.** `create_escrow` takes four pubkeys in a row; two of them swapped at a call site is a bug no compiler catches.
- **Builders derive their own PDAs.** Give one the buyer and the escrow id and it works out the escrow, the vault and the event authority. The commonest serious client bug is a correct instruction sent to the wrong escrow.
- **Token accounts default to the party's ATA**, which is what wallets show people, and stay overridable because the program accepts any account that party owns with the right mint.
- **Validation happens first.** Milestone count, zero amounts, an impossible milestone index, three parties that are not three wallets — all refused locally, so a mistake costs nothing instead of a fee. The milestone total is computed rather than taken.
- **Amounts are `u64` base units everywhere**, never floats. `amount` converts to and from the decimal text a person types, and refuses more decimal places than the mint has rather than rounding.
- **No `unwrap` or `panic` in library code.** Every fallible function returns a `Result`. The one documented exception is `find_program_address`, which panics only if all 256 candidate bumps land on the ed25519 curve at once.

## CLI

| Command | Does |
| --- | --- |
| `create` | Create an escrow from flags or a TOML deal file |
| `fund` | Fund it from the buyer's token account |
| `cancel` | Back out of a deal that was never funded, reclaiming the rent |
| `deliver` | Mark a milestone delivered; hashes a local evidence file and submits the hash |
| `release` | Release a milestone in full, or `--amount` for a partial release |
| `claim` | Seller claims a delivered milestone after the review window |
| `dispute`, `resolve` | Open a dispute; arbiter splits with `--seller-amount` |
| `refund` | Refund undelivered milestones after the deadline |
| `close` | Close a finished escrow and reclaim rent |
| `show` | Print the escrow and each milestone as a table |
| `watch` | Stream the escrow's events as they happen |

Global flags: `--cluster`, `--rpc-url`, `--keypair`, `--program-id`, `--priority-fee`, `--json`. Each also reads an `ESCROW_*` environment variable.

Every command but `create` resolves which escrow you mean, fetches it, and fills in the rest from the account — the parties, the mint and its precision are all on chain already:

```sh
escrow create --file examples/deal.toml
escrow fund --escrow-id 42
escrow deliver --escrow-id 42 --index 0 --evidence-file invoice.pdf   # as the seller
escrow release --escrow-id 42 --index 0                               # the whole milestone
escrow release --escrow-id 42 --index 1 --amount 6000                 # or part of it
escrow show --escrow-id 42 --json | jq '.milestones[].remaining'
```

So a release is three flags rather than a line of addresses copied between terminals. The seller and the arbiter pass `--buyer` as well, since the escrow's address is derived from the buyer and the id; `--escrow <address>` works instead for all of them.

Amounts are decimal and converted at the mint's own precision. `--amount` on `release` defaults to everything still owed on the milestone, so paying one off does not mean counting base units by hand.

## Compatibility with the program

Every SDK release names the program versions it supports, and CI proves it: the whole suite runs against the binary published with each of those releases, not against a mock and not against a build of the source made here.

- The program repo publishes the IDL, the `.so` and program IDs on every release, then notifies this repo.
- This repo opens a pull request that vendors the new IDL, downloads the new binary and runs the full test suite against it. Nothing merges unless it passes.

Full policy and the version table in [`COMPATIBILITY.md`](COMPATIBILITY.md).

## Testing

Two suites, because either on its own leaves a gap. Conformance proves this SDK agrees with what the program publishes; LiteSVM proves the program agrees with its own IDL.

- **IDL conformance:** every instruction's discriminator, accounts by name and order with each one's signer and writable flags, and argument encoding; the `Escrow` and `Milestone` layouts field by field; both enums' variant order; every event's discriminator and layout; every error code and message. Against each vendored IDL.
- **LiteSVM against the real program:** every builder run end to end against the compiled binary, with the result read back through the SDK's own decoder. The happy path, partial releases, claims after the review window, an arbiter's split, refunds after the deadline, both closes, and the negative paths.
- **Unit tests:** PDA derivation against independently derived known answers, input validation, amount conversion, event decoding.
- **Client tests:** the compute budget instructions it prepends and the error mapping it exists for. Its network paths want a local validator in CI and do not have one yet.
- `#![deny(missing_docs)]`, `#![forbid(unsafe_code)]`, clippy and rustdoc with warnings denied, and MSRV builds in CI — 1.89 for the library, 1.97.1 with the `client` feature, which pulls the RPC stack.

```sh
scripts/fetch-program.sh   # downloads the program binaries CI tests against
cargo test --workspace --all-features
```

The program's first release, `v0.1.0`, is what the suite currently fetches; `ESCROW_PROGRAM_SO` points it at a local build instead. The program is deployed as SBPF v3, and testing against v0 bytecode is testing a different build — but a release asset is not bit-identical to the bytecode on devnet either, because the build is not reproducible across host platforms. [`COMPATIBILITY.md`](COMPATIBILITY.md#on-reproducibility) has the hashes and what does and does not follow from them.

## On devnet

The suites run against the compiled program; this is the same code against the
*deployed* one. One deal, taken from `create` to `close` with the CLI, on the
program at
[`HRzHDTzf8JGePsqPWykkMzRSP1W7HxC9sqQaLM8Y4Rcb`](https://explorer.solana.com/address/HRzHDTzf8JGePsqPWykkMzRSP1W7HxC9sqQaLM8Y4Rcb?cluster=devnet).

Three milestones of 7,500 / 10,000 / 7,500 of a six-decimal test mint, a
seven-day review window, and a deliberate detour: the second milestone was
disputed and split rather than released, so the run covers the arbiter's path
and not only the happy one.

| # | Command | Signer | Event |
|---|---|---|---|
| 1 | `create --file deal.toml` | buyer | [`EscrowCreated`](https://explorer.solana.com/tx/28q4WisR6bCnv8ykMNW4PQoatKGp3iutfW7CwBgF8brRDPqBRRQxTYGKsuiavETzwdeRN4pjF5P95cLk2BNHX8Kp?cluster=devnet) |
| 2 | `fund` | buyer | [`EscrowFunded`](https://explorer.solana.com/tx/35rRFDERqjNSDuXzzHwgQBC7WiwV2TRqomhTgnLyVjSDhpsgKRYZKNewyS15GTeNeqb4ys6wpp8DRNm5VdYgMvtJ?cluster=devnet) |
| 3 | `deliver --index 0 --evidence-file …` | seller | [`DeliveryMarked`](https://explorer.solana.com/tx/2DcGRagBNAxC4tGZx4EQr8bAw4kGQYjbYKc73DJAAjVjLVbirqvifn9iAH1jzWvTHnJGa5Ngwm2LPsRCxzSBai1W?cluster=devnet) |
| 4 | `release --index 0` | buyer | [`MilestoneReleased`](https://explorer.solana.com/tx/4sJkfAXvsbyjrhGRFTj81YMcBT4ikbsWmZ8XJaVweDshBTZsi2iwZEnoiQJFRacBk326VJdXD2SQMVcFosKGTjdw?cluster=devnet) |
| 5 | `deliver --index 1 --evidence-file …` | seller | [`DeliveryMarked`](https://explorer.solana.com/tx/5NAtoFvwepo8V92PDo8d5JQM9C8Ew47wnFsgrih2R4vxYseARKiB19bvafSuEmTPxbQ4P7DxEKEQTGTx6rHMmFUE?cluster=devnet) |
| 6 | `dispute --index 1` | buyer | [`DisputeOpened`](https://explorer.solana.com/tx/4q3iyUXAfsbt6tTXVj7qQ8XB6kFwHAfiEXxMxfJEtmqDejyuUEqZTqpcuSiuE1mjL44ZQEMJRTjs19FZ85rWtoHA?cluster=devnet) |
| 7 | `resolve --index 1 --seller-amount 6000` | arbiter | [`DisputeResolved`](https://explorer.solana.com/tx/3zWt4s9qizcE4PfY3qLTzh8qsUcem6VnJ4AxjjhQM7wBjo6PK7xyfXWydgr4GzdqcE9i2nK1LesNpHT9KP9zG7yM?cluster=devnet) |
| 8 | `deliver --index 2 --evidence-file …` | seller | [`DeliveryMarked`](https://explorer.solana.com/tx/5ZV1tbSpeMgnF9quLQsRRtmKKNv38FF9aK4MBkRwbD1HjBjZJQmTwqdnbS1cZ4NJhz61VBUeJ7Cp8CGXWPHRBnxg?cluster=devnet) |
| 9 | `release --index 2` | buyer | [`MilestoneReleased`](https://explorer.solana.com/tx/5jLsiyiTB2AC2ZGdqqWGuYABv2j622qQ7siRK9Lt1yWpBSqggtMrPiEvjQvCXNZ2iwyZJFjtbQFKpbQtFhKoG5zR?cluster=devnet) |
| 10 | `close` | buyer | [`EscrowClosed`](https://explorer.solana.com/tx/41BvKdBwSoAwEcZRsUSDnwSs9bgeGYLMgadxuF6EQB8CNSihToLuiCym9yMQLKbjK3yuCGMJ8qKijWee2dq7m9mu?cluster=devnet) |

Every event in that column was decoded by `events.rs` out of the transaction the
CLI had just sent, from the inner instruction the program's `emit_cpi!` writes —
the names above are what the CLI printed, not what the explorer says.

The escrow was at
[`697TTnsMFsHnRD5A6JGwURUx6WUpjQmEaLN8Kqh8r2bu`](https://explorer.solana.com/address/697TTnsMFsHnRD5A6JGwURUx6WUpjQmEaLN8Kqh8r2bu?cluster=devnet),
derived from the buyer and escrow id 1, and its vault at
[`9Zx8jJbApp2KutaWdgxkYa8n7UbbxyxWxhuPnoHNZdV3`](https://explorer.solana.com/address/9Zx8jJbApp2KutaWdgxkYa8n7UbbxyxWxhuPnoHNZdV3?cluster=devnet).
Both addresses came from `pda::EscrowAddresses::derive` — the CLI never asked the
chain where to look. After step 9 `show` read back 21,000 released, 4,000
refunded, nothing locked; the token accounts agreed, the buyer down 21,000 of the
25,000 committed and the seller up by exactly that. Step 10 closed the escrow and
the vault, which is why `show` on that address now reports no account.

## Repo layout

```text
crates/sdk/             library
crates/cli/             binary
idl/                    vendored program IDLs, one per supported version
programs/               fetched program .so files (gitignored)
scripts/fetch-program.sh
scripts/vendor-idl.py
tests/                  IDL conformance and LiteSVM suites
examples/
COMPATIBILITY.md
CHANGELOG.md
```

## Roadmap

- [x] **M1. Builders and decoding:** `pda`, `instructions`, `accounts`, `error`, `program`; IDL conformance and LiteSVM suite passing
- [x] **M2. Events and client:** event decoding done; async client with simulation, priority fees and confirmation
- [x] **M3. CLI:** every command built and snapshot-tested; a full deal taken
      through devnet, dispute included. The three time-gated commands
      (`claim`, `cancel`, `refund`) are covered in LiteSVM only, since devnet
      has no clock to warp
- [x] **M4. Publish:** docs, runnable examples, compatibility table, and both crates on crates.io
- [x] **M5. Indexer link:** `webhook` module verifying the indexer's HMAC signatures, with a runnable example handler

## Built with

Rust, borsh, Solana SDK crates, LiteSVM, tokio, clap.
