# Compatibility

Which releases of the [escrow program][program] each release of this SDK is
tested against, and what "tested against" means here.

## The claim

An SDK release names the program versions it supports, and CI proves it. For
every version in the table below, the whole suite — IDL conformance and the
LiteSVM lifecycle tests — ran against the binary from that program release, not
against a build of the program's source and not against a mock.

`milestone_escrow::program::SUPPORTED_PROGRAM_VERSIONS` holds the same list at
runtime, and a test fails if the two disagree.

| SDK version | Program versions | Notes |
| --- | --- | --- |
| _unreleased_ | 0.1.0 | The program's first tagged release, deployed to devnet at `HRzHDTzf8JGePsqPWykkMzRSP1W7HxC9sqQaLM8Y4Rcb`. Its `escrow.so` has sha256 `7a07c9b7deb3d7668a6105ef9be48371f860300e8c60133118e1c9be0aa088a8` and the IDL published with it is byte-identical to `idl/escrow-0.1.0.json`. Read [On reproducibility](#on-reproducibility) before treating that binary as the deployed bytecode. |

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

The test crate is a different matter: it links LiteSVM and through it the
validator runtime, which needs a far newer compiler than the library does.
`rust-toolchain.toml` pins that, and none of it reaches a dependant.

`solana-instruction` 3.5 re-exports 4.0's types, so a caller on either sees the
same `Instruction`. A caller on `solana-pubkey` 3.x does not: that is a
different type to the compiler, and its bytes have to be converted at the
boundary.

## Minimum supported Rust version

| What you take | MSRV |
| --- | --- |
| `milestone-escrow` with default features | 1.89 |
| `milestone-escrow` with `webhook` | 1.89 |
| `milestone-escrow` with `client` | 1.97.1 |
| Developing in this repo | 1.97.1 |

The default-feature floor is the one this crate promises, and raising it is a
minor version bump. `webhook` does not move it: it adds `hmac` and `sha2`,
which are pure Rust and older than the floor. The `client` feature is higher
because an RPC client pulls the account-decoder and agave crates, which track
the validator's toolchain; the
same is true of the test crate, which links LiteSVM. Neither floor is imposed on
a dependant who takes only the builders, which is the main reason the client is
behind a feature at all.

CI builds all three: the library alone on 1.89, the library with its optional
features on 1.97.1, and everything on stable.

## Testing before the first release

Until the program tags a version there is nothing for
`scripts/fetch-program.sh` to download. Build the program yourself and point the
suite at it:

```sh
# in the program repo
anchor build --ignore-keys --arch v3 --tools-version v1.57

# in this repo
ESCROW_PROGRAM_SO=../escrow-program/target/deploy/escrow.so cargo test --workspace
```

### On SBPF versions

Which bytecode the program is built as is not a detail this repo can ignore,
because it decides whether the suite is testing the program that is deployed or
a different build of the same source.

- **The deployed program is SBPF v3.** Agave 4.x validates a new deployment
  against the newest enabled SBPF version and refuses a v0 binary outright, with
  `Detected sbpf_version required by the executable which are not enabled`, even
  though those clusters still execute v0 programs deployed earlier. So v3 is not
  a preference, it is the only thing that can be deployed today.
- **LiteSVM 0.18 is the floor here.** 0.10 cannot load v3 and fails with
  `Instruction(InvalidAccountData)`, which looks like a broken binary rather
  than a version mismatch and costs an hour to diagnose. This repo pins 0.18.
- **`--arch` has to be pinned either way.** Anchor 1.2.2 defaults to v3 and
  1.0.2 defaulted to v0, so an unpinned build produces whichever bytecode the
  installed Anchor happens to favour.

### On reproducibility

The suite runs against a v3 binary built from the released source, which is not
the same statement as "the bytecode on devnet", and the difference is worth
being precise about.

The program's build is pinned about as hard as a build can be — Anchor 1.2.2,
Solana 4.4.2, `--arch v3`, `--tools-version v1.57`, a committed `Cargo.lock`,
and `codegen-units = 1` with `lto = "fat"` in the release profile. It still is
not bit-reproducible across host platforms:

| | bytes | sha256 |
| --- | --- | --- |
| deployed on devnet | 311,376 | `75084685…` |
| built locally (arm64 macOS) | 311,376 | `75084685…` |
| `escrow.so` in release v0.1.0 (x86-64 Linux) | 310,760 | `7a07c9b7…` |

`.rodata` is identical in both builds, so this is not embedded build paths —
`.text` itself differs by 616 bytes. The platform-tools toolchain is pinned by
version but shipped as a per-host build, and the two hosts' compilers lay out
code slightly differently. Nothing in Anchor's build makes that deterministic.

What follows from it, in order of what matters:

- **The release binary behaves the same.** The whole suite passes against it,
  and against the local build, and the IDL both produce is byte-identical. For
  what this SDK tests — discriminators, account order, layouts, error codes,
  the lifecycle — the two are interchangeable, which is why the table above
  claims 0.1.0 support on the strength of a run against the release asset.
- **It is not proof about the deployed bytecode.** Running the suite against a
  release asset proves this SDK agrees with that build of the program. The
  bytecode actually serving requests on devnet is verified separately, by
  dumping it with `solana program dump` and comparing it against the local
  build it was deployed from — which matches exactly, as above.
- **Anyone who needs the deployed bytecode should dump it.** The release asset
  is the right thing to test against and the wrong thing to diff against chain.

A verifiable-build service would close this properly, by making the source the
thing that is attested rather than any one machine's output of it. The program
repo lists that as an open gap.

[program]: https://github.com/Dapperdavidd/escrow-program
