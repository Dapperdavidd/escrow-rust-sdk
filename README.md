# Escrow Rust SDK

A Rust SDK and CLI for the [escrow program](https://github.com/Dapperdavidd/escrow-program). Create, fund, release and read escrows on Solana without touching raw account layouts.

> **Status:** in development. The library is written and tested — instruction builders, account and event decoding, typed errors — and runs against the real compiled program in CI. The async client and the CLI are next. See the [roadmap](#roadmap).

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
| `webhook` | `webhook` | Verifies signed webhooks from the [payments indexer](https://github.com/Dapperdavidd/solana-payments-indexer) (HMAC-SHA256 with timestamp tolerance) |

## Example

```rust
use escrow_sdk::instructions::{CreateEscrow, InstructionBuilder, Release};
use escrow_sdk::{amount, pda};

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

Every SDK release names the program versions it supports, and CI proves it: the whole suite runs against the binary from each of those releases.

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

Before the program's first tagged release there is nothing to fetch; build it yourself and point the suite at it with `ESCROW_PROGRAM_SO`. See [`COMPATIBILITY.md`](COMPATIBILITY.md#testing-before-the-first-release) — the program is deployed as SBPF v3, and testing against anything else is testing a different build.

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
- [ ] **M2. Events and client:** event decoding done; async client with simulation, priority fees and confirmation
- [ ] **M3. CLI:** every command working on devnet, snapshot tests
- [ ] **M4. Publish:** docs, runnable examples, compatibility table, crates published to crates.io
- [ ] **M5. Indexer link:** `webhook` module with an example backend handler

## Built with

Rust, borsh, Solana SDK crates, LiteSVM, tokio, clap.
