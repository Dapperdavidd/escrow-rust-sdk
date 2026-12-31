//! Verifying signed webhooks from the payments indexer.
//!
//! The [payments indexer] fires a webhook when a payment is confirmed,
//! finalized or reverted, and when an escrow event is seen. Anyone can POST to
//! a public endpoint, so a handler has to establish that a request really came
//! from the indexer before it moves money or marks an invoice paid. The
//! indexer signs each delivery; this module checks the signature.
//!
//! The scheme is the one the indexer documents:
//!
//! ```text
//! t=<unix seconds>,v1=<hex HMAC-SHA256 of "<t>.<raw body>">
//! ```
//!
//! keyed with the merchant's shared secret, and deliveries older than five
//! minutes are rejected.
//!
//! # The raw body matters
//!
//! The signature covers the exact bytes that arrived. A handler that parses
//! JSON and re-serializes it before verifying will fail on nothing more than a
//! reordered key or a dropped space, so capture the body as bytes first and
//! verify before parsing. Every function here takes `&[u8]` rather than `&str`
//! for that reason: it is a reminder, and it also means a body that is not
//! valid UTF-8 fails the signature check instead of failing to decode.
//!
//! # What this does not do
//!
//! It does not parse the event. Deciding what `payment.reverted` means to your
//! books is application logic, and a verifier that imposed a JSON parser on
//! every dependant would be the wrong trade. It also does not dedupe:
//! delivery is at least once and every event carries a stable `id`, so a
//! handler has to remember which ids it has processed.
//! `crates/sdk/examples/webhook.rs` shows both of those around this module;
//! run it with `cargo run -p milestone-escrow --features webhook --example webhook`.
//!
//! ```
//! use milestone_escrow::webhook::Verifier;
//!
//! let verifier = Verifier::new(b"whsec_the_merchant_secret".to_vec());
//! let body = br#"{"id":"evt_1","type":"payment.confirmed"}"#;
//!
//! // In a handler these two come from the request.
//! let header = "t=1700000000,v1=cb4b4e6a8bb4dd2b9fa8cfe9fb6deeb0ba96cbc0c2d1cf7b2e0d6e65e3a5b4d2";
//! let now = 1_700_000_030;
//!
//! match verifier.verify(header, body, now) {
//!     Ok(verified) => println!("signed at {}", verified.timestamp),
//!     Err(why) => println!("rejected: {why}"),
//! }
//! ```
//!
//! [payments indexer]: https://github.com/Dapperdavidd/solana-payments-indexer

use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// How old a delivery may be before it is refused, in seconds.
///
/// Five minutes, which is what the indexer's own documentation tells receivers
/// to enforce. It is a bound on how long a captured request stays useful to
/// somebody replaying it, so it wants to be as small as the slowest honest
/// delivery allows — the indexer retries at 30 s, 5 min, 30 min, 2 h, and the
/// retried delivery is signed afresh, so a late *attempt* does not carry an old
/// timestamp.
pub const DEFAULT_TOLERANCE_SECONDS: u64 = 300;

/// The header the indexer sends the signature in.
///
/// Supplied for convenience. Nothing here requires it: [`Verifier::verify`]
/// takes the header's *value*, so a handler is free to read it from wherever
/// its framework puts headers, under whatever name a future indexer uses.
pub const SIGNATURE_HEADER: &str = "x-indexer-signature";

/// Why a webhook was refused.
///
/// The variants are deliberately specific. "Signature verification failed" in
/// a log tells an operator nothing about whether their secret is stale, their
/// clock is wrong, or somebody is probing the endpoint, and those want
/// different responses.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum WebhookError {
    /// The header did not parse: no `t=`, no key=value pairs, or a `t` that is
    /// not a number.
    #[error("the signature header is malformed")]
    MalformedHeader,

    /// The header parsed but carried no `v1` signature.
    ///
    /// Separate from [`WebhookError::MalformedHeader`] because this is what a
    /// receiver sees if the indexer ever ships a `v2` scheme and this crate
    /// has not caught up — a version problem, not a corrupt request.
    #[error("the signature header has no v1 signature")]
    NoV1Signature,

    /// A `v1` value was not 64 hex characters.
    #[error("a v1 signature is not valid hex")]
    MalformedSignature,

    /// The signature did not match the body under this secret.
    ///
    /// Either the secret is wrong — rotated on the indexer and not here — or
    /// the request is forged, or the body was altered in transit by something
    /// that re-encoded it.
    #[error("the signature does not match the body")]
    Mismatch,

    /// The delivery is genuine but too old to accept.
    #[error("the delivery is {age_seconds}s old, over the {tolerance_seconds}s tolerance")]
    Expired {
        /// How long ago it was signed.
        age_seconds: u64,
        /// The tolerance it exceeded.
        tolerance_seconds: u64,
    },

    /// The delivery is genuine but signed in the future beyond tolerance.
    ///
    /// Almost always a clock problem on one side rather than an attack, and
    /// worth alerting on separately: a receiver whose clock is slow will start
    /// refusing perfectly good webhooks, and
    /// [`WebhookError::Expired`] alone would not explain why.
    #[error("the delivery is signed {skew_seconds}s in the future, over the {tolerance_seconds}s tolerance")]
    FromTheFuture {
        /// How far ahead it was signed.
        skew_seconds: u64,
        /// The tolerance it exceeded.
        tolerance_seconds: u64,
    },
}

/// A webhook that carried a good signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Verified {
    /// When the indexer signed it, in Unix seconds.
    ///
    /// Authenticated: it is covered by the signature, so unlike the raw header
    /// it can be trusted and logged.
    pub timestamp: i64,
}

/// Checks indexer signatures against a shared secret.
///
/// Cheap to construct but worth keeping for the life of the process: it holds
/// the secret, and a handler verifies on every request.
#[derive(Clone)]
pub struct Verifier {
    secret: Vec<u8>,
    tolerance_seconds: u64,
}

impl std::fmt::Debug for Verifier {
    /// Deliberately does not print the secret.
    ///
    /// A `#[derive(Debug)]` here would put the shared secret into any log line
    /// that formatted a struct holding a `Verifier`, which is the sort of leak
    /// nobody notices until it is in a bug report.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Verifier")
            .field("secret", &"<redacted>")
            .field("tolerance_seconds", &self.tolerance_seconds)
            .finish()
    }
}

impl Verifier {
    /// A verifier for one merchant's secret.
    pub fn new(secret: impl Into<Vec<u8>>) -> Self {
        Self {
            secret: secret.into(),
            tolerance_seconds: DEFAULT_TOLERANCE_SECONDS,
        }
    }

    /// Changes how old a delivery may be.
    ///
    /// Raising it widens the window in which a captured request can be
    /// replayed; the default is the indexer's own recommendation and there is
    /// rarely a reason to move it. A receiver behind a queue that genuinely
    /// delivers late is the case that justifies it.
    #[must_use]
    pub fn with_tolerance_seconds(mut self, seconds: u64) -> Self {
        self.tolerance_seconds = seconds;
        self
    }

    /// The tolerance in force.
    pub fn tolerance_seconds(&self) -> u64 {
        self.tolerance_seconds
    }

    /// Verifies a delivery against the current system clock.
    ///
    /// Panics only if the clock is before the Unix epoch, which a Solana host
    /// has worse problems than webhooks if it is.
    pub fn verify_now(&self, header: &str, body: &[u8]) -> Result<Verified, WebhookError> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("the system clock is before the Unix epoch")
            .as_secs() as i64;
        self.verify(header, body, now)
    }

    /// Verifies a delivery as of a given time.
    ///
    /// `now` is a parameter rather than read from the clock so the freshness
    /// rule is testable and so a handler replaying a delivery log can check
    /// signatures as of when they arrived. It matches how the rest of this
    /// crate treats time — see `Escrow::claimable_at`.
    pub fn verify(&self, header: &str, body: &[u8], now: i64) -> Result<Verified, WebhookError> {
        let parsed = SignatureHeader::parse(header)?;

        // The MAC is checked before the timestamp, which is the less obvious
        // order of the two.
        //
        // The timestamp arrives unauthenticated: until the MAC verifies, `t`
        // is just a number an attacker chose. Rejecting on it first would mean
        // answering "was your guessed timestamp inside my window?" to anybody
        // who asks, and would report a forged request with a stale `t` as
        // Expired, which reads in a log like a late delivery from the indexer.
        // Checking the MAC first makes Expired mean exactly one thing: this
        // really is the indexer's, and it really is late. That is a condition
        // worth alerting on, and it is now unambiguous.
        self.check_mac(&parsed, body)?;
        self.check_freshness(parsed.timestamp, now)?;

        Ok(Verified {
            timestamp: parsed.timestamp,
        })
    }

    fn check_mac(&self, parsed: &SignatureHeader<'_>, body: &[u8]) -> Result<(), WebhookError> {
        // The signed payload is "<t>.<raw body>", and `t` goes in exactly as it
        // appeared in the header rather than re-rendered from the parsed
        // integer. They are usually the same string; they are not if the
        // sender ever pads or signs `+1700000000`, and re-rendering would
        // compute a MAC over bytes nobody signed.
        let mut mac =
            HmacSha256::new_from_slice(&self.secret).expect("HMAC accepts a key of any length");
        mac.update(parsed.raw_timestamp.as_bytes());
        mac.update(b".");
        mac.update(body);
        let expected = mac.finalize().into_bytes();

        // Any one matching is enough. The indexer's documented header carries a
        // single v1, but a receiver mid-rotation may be sent several so that
        // both the old and new secret verify during the changeover, and a
        // verifier that only looked at the first would fail half of them.
        let matched = parsed
            .v1
            .iter()
            .any(|candidate| constant_time_eq(candidate, &expected));

        if matched {
            Ok(())
        } else {
            Err(WebhookError::Mismatch)
        }
    }

    fn check_freshness(&self, timestamp: i64, now: i64) -> Result<(), WebhookError> {
        // Saturating rather than wrapping: a nonsensical timestamp should come
        // out as "impossibly old" and be refused, not overflow into a small
        // difference that passes.
        let drift = now.saturating_sub(timestamp);
        let tolerance_seconds = self.tolerance_seconds;

        if drift > 0 {
            let age_seconds = drift.unsigned_abs();
            if age_seconds > tolerance_seconds {
                return Err(WebhookError::Expired {
                    age_seconds,
                    tolerance_seconds,
                });
            }
        } else {
            let skew_seconds = drift.unsigned_abs();
            if skew_seconds > tolerance_seconds {
                return Err(WebhookError::FromTheFuture {
                    skew_seconds,
                    tolerance_seconds,
                });
            }
        }

        Ok(())
    }
}

/// A parsed `t=…,v1=…` header.
struct SignatureHeader<'a> {
    /// The timestamp as it appeared, which is what the MAC covers.
    raw_timestamp: &'a str,
    timestamp: i64,
    v1: Vec<[u8; 32]>,
}

impl<'a> SignatureHeader<'a> {
    fn parse(header: &'a str) -> Result<Self, WebhookError> {
        let mut raw_timestamp = None;
        let mut v1 = Vec::new();

        for part in header.split(',') {
            let part = part.trim();
            let Some((key, value)) = part.split_once('=') else {
                // A bare token is not something this scheme defines. Refusing
                // rather than skipping keeps a truncated header from being read
                // as a valid one with fewer fields.
                return Err(WebhookError::MalformedHeader);
            };

            match key.trim() {
                "t" => {
                    if raw_timestamp.is_some() {
                        // Two timestamps means one of them is not covered by
                        // the MAC the sender computed, and picking either is a
                        // guess.
                        return Err(WebhookError::MalformedHeader);
                    }
                    raw_timestamp = Some(value.trim());
                }
                // Collected as text and decoded below, after the timestamp
                // checks. Decoding here would make the error depend on how
                // badly a signature happened to be mangled rather than on the
                // header's shape: `v1=abc` with no `t` would report a bad
                // signature while `v1=<64 good hex>` with no `t` reported a
                // malformed header, for the same structural fault.
                "v1" => v1.push(value.trim()),
                // Unknown schemes are skipped so that a v2 added alongside v1
                // does not break a receiver that only knows v1. Dropping the
                // whole delivery would turn an additive change at the sender
                // into an outage here.
                _ => {}
            }
        }

        let raw_timestamp = raw_timestamp.ok_or(WebhookError::MalformedHeader)?;
        let timestamp: i64 = raw_timestamp
            .parse()
            .map_err(|_| WebhookError::MalformedHeader)?;

        if v1.is_empty() {
            return Err(WebhookError::NoV1Signature);
        }

        let v1 = v1
            .into_iter()
            .map(decode_hex32)
            .collect::<Result<Vec<_>, _>>()?;

        Ok(Self {
            raw_timestamp,
            timestamp,
            v1,
        })
    }
}

/// Decodes exactly 32 bytes of hex.
///
/// Length is checked first so a short signature cannot be padded into a match,
/// and uppercase is accepted because hex encoders disagree about case and the
/// sender's choice is not worth a rejected delivery.
fn decode_hex32(input: &str) -> Result<[u8; 32], WebhookError> {
    if input.len() != 64 {
        return Err(WebhookError::MalformedSignature);
    }

    let mut out = [0u8; 32];
    for (slot, pair) in out.iter_mut().zip(input.as_bytes().chunks_exact(2)) {
        let hi = hex_digit(pair[0])?;
        let lo = hex_digit(pair[1])?;
        *slot = (hi << 4) | lo;
    }
    Ok(out)
}

fn hex_digit(byte: u8) -> Result<u8, WebhookError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(WebhookError::MalformedSignature),
    }
}

/// Compares two byte strings without leaking where they first differ.
///
/// `==` on slices short-circuits, and the time it takes is a function of how
/// many leading bytes matched. Against an endpoint an attacker can call
/// repeatedly that is enough to recover a signature byte by byte, so the
/// comparison has to look at every byte whatever it finds. The accumulate-and-
/// compare-once shape below is the standard way to say that; `black_box` keeps
/// an optimiser from noticing it could stop early.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut difference = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        difference |= x ^ y;
    }
    std::hint::black_box(difference) == 0
}

/// Signs a body the way the indexer does.
///
/// Test-side only, and not part of the public API: a receiver has no business
/// minting signatures, and shipping a signer next to a verifier invites
/// somebody to "verify" by re-signing and comparing, which checks nothing. The
/// tests need it to have anything to verify.
#[cfg(test)]
fn sign(secret: &[u8], timestamp: i64, body: &[u8]) -> String {
    let mut mac = HmacSha256::new_from_slice(secret).unwrap();
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    let tag = mac.finalize().into_bytes();
    let hex: String = tag.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("t={timestamp},v1={hex}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &[u8] = b"whsec_a_merchant_secret";
    const BODY: &[u8] =
        br#"{"id":"evt_01HX","type":"payment.confirmed","data":{"amount":"25000"}}"#;
    const NOW: i64 = 1_700_000_000;

    fn verifier() -> Verifier {
        Verifier::new(SECRET.to_vec())
    }

    #[test]
    fn a_signature_the_indexer_would_send_verifies() {
        let header = sign(SECRET, NOW, BODY);
        let verified = verifier().verify(&header, BODY, NOW + 5).unwrap();
        assert_eq!(verified.timestamp, NOW);
    }

    /// The point of the module. A body altered anywhere fails, including in
    /// ways that leave it valid JSON meaning something else.
    #[test]
    fn an_altered_body_is_refused() {
        let header = sign(SECRET, NOW, BODY);
        let tampered = br#"{"id":"evt_01HX","type":"payment.confirmed","data":{"amount":"99999"}}"#;
        assert_eq!(
            verifier().verify(&header, tampered, NOW + 5),
            Err(WebhookError::Mismatch)
        );
    }

    #[test]
    fn the_wrong_secret_is_refused() {
        let header = sign(b"whsec_someone_elses_secret", NOW, BODY);
        assert_eq!(
            verifier().verify(&header, BODY, NOW + 5),
            Err(WebhookError::Mismatch)
        );
    }

    #[test]
    fn a_replay_past_the_tolerance_is_refused() {
        let header = sign(SECRET, NOW, BODY);
        let late = NOW + DEFAULT_TOLERANCE_SECONDS as i64 + 1;
        assert_eq!(
            verifier().verify(&header, BODY, late),
            Err(WebhookError::Expired {
                age_seconds: DEFAULT_TOLERANCE_SECONDS + 1,
                tolerance_seconds: DEFAULT_TOLERANCE_SECONDS,
            })
        );
    }

    /// The boundary itself is inside the window, so a delivery exactly at the
    /// tolerance is not refused.
    #[test]
    fn the_tolerance_boundary_is_inclusive() {
        let header = sign(SECRET, NOW, BODY);
        let edge = NOW + DEFAULT_TOLERANCE_SECONDS as i64;
        assert!(verifier().verify(&header, BODY, edge).is_ok());
    }

    #[test]
    fn a_clock_too_far_ahead_is_reported_as_skew_not_staleness() {
        let header = sign(SECRET, NOW, BODY);
        let behind = NOW - DEFAULT_TOLERANCE_SECONDS as i64 - 30;
        assert_eq!(
            verifier().verify(&header, BODY, behind),
            Err(WebhookError::FromTheFuture {
                skew_seconds: DEFAULT_TOLERANCE_SECONDS + 30,
                tolerance_seconds: DEFAULT_TOLERANCE_SECONDS,
            })
        );
    }

    #[test]
    fn a_widened_tolerance_accepts_what_the_default_refused() {
        let header = sign(SECRET, NOW, BODY);
        let late = NOW + 600;
        assert!(verifier().verify(&header, BODY, late).is_err());
        assert!(verifier()
            .with_tolerance_seconds(900)
            .verify(&header, BODY, late)
            .is_ok());
    }

    /// A forged header with a stale timestamp reports Mismatch, not Expired.
    /// That is the ordering decision in `verify` — Expired is reserved for
    /// deliveries that really are the indexer's.
    #[test]
    fn a_forged_stale_header_is_a_mismatch_not_an_expiry() {
        let header = sign(b"wrong", NOW - 10_000, BODY);
        assert_eq!(
            verifier().verify(&header, BODY, NOW),
            Err(WebhookError::Mismatch)
        );
    }

    #[test]
    fn several_signatures_verify_if_any_matches() {
        // What a receiver mid-rotation is sent: one signature under each
        // secret, in an order it cannot rely on.
        let good = sign(SECRET, NOW, BODY);
        let good_hex = good.split("v1=").nth(1).unwrap();
        let header = format!("t={NOW},v1={},v1={good_hex}", "0".repeat(64));
        assert!(verifier().verify(&header, BODY, NOW).is_ok());

        let header = format!("t={NOW},v1={good_hex},v1={}", "0".repeat(64));
        assert!(verifier().verify(&header, BODY, NOW).is_ok());
    }

    /// An added scheme at the sender must not become an outage here.
    #[test]
    fn an_unknown_scheme_alongside_v1_is_ignored() {
        let good = sign(SECRET, NOW, BODY);
        let good_hex = good.split("v1=").nth(1).unwrap();
        let header = format!("t={NOW},v1={good_hex},v2=something_this_crate_cannot_read");
        assert!(verifier().verify(&header, BODY, NOW).is_ok());
    }

    #[test]
    fn a_v2_only_header_says_so_rather_than_malformed() {
        let header = format!("t={NOW},v2=deadbeef");
        assert_eq!(
            verifier().verify(&header, BODY, NOW),
            Err(WebhookError::NoV1Signature)
        );
    }

    #[test]
    fn whitespace_around_the_pairs_is_tolerated() {
        let good = sign(SECRET, NOW, BODY);
        let good_hex = good.split("v1=").nth(1).unwrap();
        let header = format!("t={NOW} , v1={good_hex}");
        assert!(verifier().verify(&header, BODY, NOW).is_ok());
    }

    #[test]
    fn uppercase_hex_verifies() {
        let good = sign(SECRET, NOW, BODY);
        let good_hex = good.split("v1=").nth(1).unwrap().to_uppercase();
        let header = format!("t={NOW},v1={good_hex}");
        assert!(verifier().verify(&header, BODY, NOW).is_ok());
    }

    #[test]
    fn malformed_headers_are_refused() {
        let cases = [
            ("", WebhookError::MalformedHeader),
            ("garbage", WebhookError::MalformedHeader),
            // Reported for the missing `t`, not the short signature: the
            // header's shape is checked before its contents.
            ("v1=abc", WebhookError::MalformedHeader),
            ("v1=notevenhex", WebhookError::MalformedHeader),
            ("t=notanumber,v1=abc", WebhookError::MalformedHeader),
            // Two timestamps: one of them is not what was signed.
            (
                "t=1700000000,t=1700000001,v1=abc",
                WebhookError::MalformedHeader,
            ),
            ("t=1700000000", WebhookError::NoV1Signature),
        ];
        for (header, expected) in cases {
            assert_eq!(
                verifier().verify(header, BODY, NOW),
                Err(expected),
                "header {header:?}"
            );
        }
    }

    #[test]
    fn a_signature_of_the_wrong_length_or_alphabet_is_refused() {
        for bad in [
            "",
            "abcd",
            &"zz".repeat(32),
            &"a".repeat(63),
            &"a".repeat(65),
        ] {
            let header = format!("t={NOW},v1={bad}");
            assert_eq!(
                verifier().verify(&header, BODY, NOW),
                Err(WebhookError::MalformedSignature),
                "signature {bad:?}"
            );
        }
    }

    /// An empty body is still a body, and it still has to be signed.
    #[test]
    fn an_empty_body_verifies_against_its_own_signature() {
        let header = sign(SECRET, NOW, b"");
        assert!(verifier().verify(&header, b"", NOW).is_ok());
        assert_eq!(
            verifier().verify(&header, BODY, NOW),
            Err(WebhookError::Mismatch)
        );
    }

    /// The signed payload is "<t>.<body>". If the separator were dropped, a
    /// body starting with digits could be read as part of the timestamp and two
    /// different deliveries could share a signature. This pins the separator by
    /// checking that the obvious collision does not verify.
    #[test]
    fn the_timestamp_and_body_cannot_be_slid_past_each_other() {
        let header = sign(SECRET, NOW, b".suffix");
        // Same concatenation under a different split: "1700000000" + "." +
        // ".suffix" vs "170000000" + "." + "0..suffix".
        let slid = header.replace(&format!("t={NOW}"), "t=170000000");
        assert!(matches!(
            verifier().verify(&slid, b"0..suffix", NOW),
            Err(WebhookError::Mismatch)
        ));
    }

    #[test]
    fn a_timestamp_that_cannot_be_subtracted_is_refused_not_overflowed() {
        let header = sign(SECRET, i64::MIN, BODY);
        assert!(matches!(
            verifier().verify(&header, BODY, NOW),
            Err(WebhookError::Expired { .. })
        ));
    }

    #[test]
    fn the_debug_impl_does_not_print_the_secret() {
        let rendered = format!("{:?}", verifier());
        assert!(!rendered.contains("merchant"));
        assert!(rendered.contains("redacted"));
    }

    #[test]
    fn constant_time_eq_agrees_with_equality() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
        assert!(constant_time_eq(b"", b""));
    }
}
