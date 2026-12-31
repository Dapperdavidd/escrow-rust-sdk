# Changelog

All notable changes to this SDK are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## What counts as a breaking change

This crate's public surface is its Rust API: the instruction builders and their
fields, the account and event types, `EscrowErrorCode`, `Error`, and the
addresses in `pda`. Anything a dependant would have to edit their code for is a
breaking change.

Two kinds of change look harmless and are not:

- **Adding a field to a builder struct.** The fields are public and a caller may
  construct one with a struct literal, so a new field breaks that literal unless
  the caller wrote `..Default::default()`. Minor-version at best, and it is
  called out here when it happens.
- **Dropping a program version** from `SUPPORTED_PROGRAM_VERSIONS`. Nothing
  stops compiling, but an application that was talking to that program is no
  longer covered by anything this repo tests.

Not breaking: documentation, internal helpers, test changes, a new program
version added to the supported list, and a new variant on an enum marked
`#[non_exhaustive]`.

## [Unreleased]

### Fixed

- docs.rs now documents the whole crate. It builds default features only, so
  the 0.1.0 documentation was missing `client` and `webhook` entirely — two of
  the three reasons to take this crate, invisible to anyone reading the docs
  rather than the source. `all-features` is set, and each gated item carries a
  badge naming the feature it needs. This cannot be backfilled into 0.1.0: the
  metadata is read from the published manifest, so it takes a release.

## [0.1.0] - 2026-12-31

First release, published as [`milestone-escrow`][crate] with the CLI as
[`milestone-escrow-cli`][cli]. Tested against program
[v0.1.0](https://github.com/Dapperdavidd/escrow-program/releases/tag/v0.1.0),
which is deployed to devnet at
`HRzHDTzf8JGePsqPWykkMzRSP1W7HxC9sqQaLM8Y4Rcb`.

[crate]: https://crates.io/crates/milestone-escrow
[cli]: https://crates.io/crates/milestone-escrow-cli

### Added

- Apache-2.0 licence text, which the manifests had been declaring without
  shipping. The crate names are `milestone-escrow` for the library and
  `milestone-escrow-cli` for the binary, which is still installed as `escrow`.
- The library: `pda`, `instructions`, `accounts`, `events`, `error`, `program`,
  `token` and `amount`. One builder per program instruction, typed account and
  event decoding with discriminator checks, the program's eighteen errors as a
  Rust enum, and integer-only conversion between base units and decimal text.
- The `client` feature: an async `EscrowClient` over the builders. Reads
  escrows by address, by buyer and escrow id, or by party with the filtering
  done on the node; simulates before sending by default; takes a priority fee
  and a compute limit as configuration; confirms with retries, and only retries
  when the blockhash expired, which means the transaction was never committed;
  and turns a program refusal back into an `EscrowErrorCode` rather than
  handing over a nest of RPC error types.
- The CLI (`escrow`): every instruction the program has, plus `show` and
  `watch`. Every command but `create` resolves which escrow you mean, fetches
  it, and fills in the parties, the mint and its precision from the account, so
  a release is three flags rather than a line of addresses. `create` also takes
  a TOML deal file; `deliver` hashes a local document with SHA-256; `release`
  defaults to whatever is still owed on the milestone; `--json` on anything
  prints a shape this crate pins with a snapshot test.
- The `webhook` feature: verification of the signed webhooks the [payments
  indexer](https://github.com/Dapperdavidd/solana-payments-indexer) sends —
  HMAC-SHA256 over `"<t>.<raw body>"`, compared in constant time, with a replay
  window and errors that distinguish a forgery from a stale delivery from a
  drifted clock. Several `v1` values verify so a secret can be rotated without
  dropping deliveries, and an unknown scheme alongside `v1` is ignored so an
  additive change at the sender is not an outage here. It takes a hash and
  nothing else: no runtime, no RPC stack, no JSON parser, and the same 1.89
  floor as the library. `crates/sdk/examples/webhook.rs` is a runnable handler
  showing the three things verification does not cover — capturing the raw body,
  deduping on the event id, and answering so the sender knows whether to retry.
- The test suites: IDL conformance against every vendored IDL, and a LiteSVM
  lifecycle suite that runs each builder against the real compiled program.
- `scripts/fetch-program.sh`, which downloads a program release's binary,
  verifies its published checksum, and checks the released IDL against the copy
  vendored in `idl/`.
- `scripts/vendor-idl.py`, which vendors a new program release's IDL and keeps
  `SUPPORTED_PROGRAM_VERSIONS` in step with it.
- CI: format, clippy and docs with warnings denied, the suite against the
  fetched program binaries, each optional feature built on its own, and an MSRV
  build of the library.
- A workflow that listens for the program repo's release notification, vendors
  it, runs the suite against the new binary and opens a pull request.

### Notes

- One deal has been taken through the deployed devnet program with the CLI —
  create, fund, three deliveries, two releases, a dispute, an arbiter's split
  and the close — with every event decoded out of the transaction the CLI had
  just sent and the final balances reconciled against `show`. The signatures
  are in the README. The three time-gated instructions (`claim_after_review`,
  `cancel_unfunded`, `refund_expired`) are exercised in LiteSVM only; devnet
  has no clock to warp.
- The LiteSVM suite runs against SBPF v3 bytecode, which is what is deployed:
  agave 4.x refuses a v0 binary on a new deployment. That sets the floor for
  `litesvm` at 0.18, since 0.10 cannot load v3, and the floor for this repo's
  development toolchain at 1.97.1. Neither reaches a dependant: the library's
  MSRV is 1.89 and CI builds it alone on that. The `client` feature does raise
  the floor to 1.97.1, because the RPC stack tracks the validator's toolchain;
  COMPATIBILITY.md has the table.

### Known gaps

- The release-notification workflow has not run. It needs the
  `SDK_DISPATCH_TOKEN` secret on the program repo's side; without it a program
  release still publishes and this repo has to be pointed at it by hand. CI
  itself has run green, including fetching and testing against the published
  program release.
- `EscrowClient` is covered by unit tests of its pure parts — the compute budget
  instructions it prepends, and the error mapping, which is most of its value.
  Its network paths are not covered by anything automated yet; that wants a
  local validator in CI.
- `watch` polls rather than subscribing. A websocket subscription drops
  silently and the gap is invisible; polling signatures `until` the last one
  seen cannot miss anything. It is still a poll.
