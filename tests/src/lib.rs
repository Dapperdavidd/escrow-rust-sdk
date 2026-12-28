//! Test support for the escrow SDK.
//!
//! Two suites live in `tests/`:
//!
//! - **IDL conformance** checks every discriminator, account order and
//!   argument encoding the SDK produces against the program's published IDL,
//!   for each vendored version. It needs nothing but the JSON, so it runs
//!   anywhere and takes milliseconds.
//! - **LiteSVM** runs the SDK's instructions against the real compiled program
//!   and checks what happened on chain afterwards. It needs the program binary;
//!   see [`program_binary`].
//!
//! The first proves the SDK agrees with what the program publishes. The second
//! proves the program agrees with its own IDL. Either alone would leave a gap.

pub mod encoded;
pub mod idl;
pub mod program_binary;
pub mod spl;
pub mod world;

pub use encoded::Encoded;
pub use world::{assert_error, describe, error_code, usdc, World};
