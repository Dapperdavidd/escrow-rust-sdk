# Compatibility

Which releases of the [escrow program][program] each release of this SDK is
tested against, and what "tested against" means here.

## The claim

An SDK release names the program versions it supports, and CI proves it. For
every version in the table below, the whole suite — IDL conformance and the
LiteSVM lifecycle tests — ran against the binary from that program release, not
against a build of the program's source and not against a mock.

`escrow_sdk::program::SUPPORTED_PROGRAM_VERSIONS` holds the same list at
runtime, and a test fails if the two disagree.

| SDK version | Program versions | Notes |
| --- | --- | --- |
| _unreleased_ | _none yet_ | The program has no tagged release. The suite runs against a local `--arch v0` build in the meantime; see [Testing before the first release](#testing-before-the-first-release). |

## How a new program release gets here

1. The program repo tags a version. Its release workflow publishes `escrow.so`,
   `escrow.json` and their checksums, then sends a `repository_dispatch` to this
   repo.
2. [`program-release.yml`](.github/workflows/program-release.yml) downloads the
   release, checks the binary against every hash that was published, vendors the
   IDL into `idl/` and updates `SUPPORTED_PROGRAM_VERSIONS`, then runs the whole
   suite against the new binary.
3. If it passes, it opens a pull request. The row above is filled in by hand
   before that merges, because what the table says about compatibility is a
   judgement and not an artefact of a green run.

Nothing claims support until that pull request is merged.

## What a program change breaks

The program's public surface is its IDL. The conformance suite in
[`tests/`](tests) checks this SDK against every vendored IDL, so a program
change that moves any of the following turns into a failing test here rather
than a runtime surprise in somebody's application:

- an instruction's discriminator, arguments, or their order
- an instruction's accounts, their order, or their signer and writable flags
- the `Escrow` or `Milestone` layout
- the order of `EscrowStatus` or `MilestoneState` variants, which borsh encodes
  as an index
- an event's discriminator or layout
- an error code, its name, or its message

Doc comments move into the IDL too and are deliberately not checked: no client
behaves differently because a sentence was reworded.

## Solana and Anchor versions

This SDK does not depend on the program's crate, so the program's Anchor and
Solana versions are not in your dependency tree. What is:

| Crate | Version | Why |
| --- | --- | --- |
| `solana-pubkey` | 4.x | Addresses and PDA derivation |
| `solana-instruction` | 4.x | The `Instruction` an SDK builder returns |
| `borsh` | 1.x | Account, event and argument encoding |

`solana-instruction` 3.5 re-exports 4.0's types, so a caller on either sees the
same `Instruction`. A caller on `solana-pubkey` 3.x does not: that is a
different type to the compiler, and its bytes have to be converted at the
boundary.

## Minimum supported Rust version

1.89, which is the toolchain the program is built with. Raising it is a minor
version bump for this crate, and CI builds the library on it every run.

## Testing before the first release

Until the program tags a version there is nothing for
`scripts/fetch-program.sh` to download. Build the program yourself and point the
suite at it:

```sh
# in the program repo
anchor build --ignore-keys --arch v0 --tools-version v1.57

# in this repo
ESCROW_PROGRAM_SO=../escrow-program/target/deploy/escrow.so cargo test --workspace
```

`--arch v0` is not optional. Anchor 1.2.2 defaults to SBPF v3 bytecode, which
neither LiteSVM nor mainnet loads today; a v3 binary fails here as
`Instruction(InvalidAccountData)` when LiteSVM tries to load it.

[program]: https://github.com/Dapperdavidd/escrow-program
