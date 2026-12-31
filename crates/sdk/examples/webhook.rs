//! A backend handler for the payments indexer's webhooks.
//!
//! `milestone_escrow::webhook` answers one question — did this request really come
//! from the indexer — and a real handler has to do three more things around it.
//! This is the whole shape, with a scripted sequence of deliveries run through
//! it so you can see what each decision looks like:
//!
//! ```sh
//! cargo run -p milestone-escrow --features webhook --example webhook
//! ```
//!
//! The four things, in the order they matter:
//!
//! 1. **Capture the raw body before parsing it.** The signature covers the
//!    exact bytes that arrived. Frameworks make this easy to get wrong, because
//!    the ergonomic extractor is usually the one that has already deserialized
//!    the body and thrown the bytes away.
//! 2. **Verify before doing anything else.** Not after parsing, not after
//!    looking the invoice up. An unverified body is an attacker's input.
//! 3. **Dedupe on the event id.** Delivery is at least once: the indexer
//!    retries at 30 s, 5 min, 30 min and 2 h, and a delivery that timed out
//!    *after* your handler committed will arrive again. Without dedupe an
//!    invoice gets paid twice.
//! 4. **Answer so the sender knows what to do.** 2xx stops the retries, 4xx on
//!    a bad signature stops them too — the request will never become valid.
//!    Reserve 5xx for your own failures, where a retry is what you want.
//!
//! Wiring it to axum is about six lines, and the shape is the same in any
//! framework:
//!
//! ```ignore
//! async fn webhooks(
//!     State(state): State<AppState>,
//!     headers: HeaderMap,
//!     body: Bytes,              // Bytes, not Json<T>: the raw bytes are the point
//! ) -> StatusCode {
//!     let signature = headers
//!         .get(milestone_escrow::webhook::SIGNATURE_HEADER)
//!         .and_then(|value| value.to_str().ok())
//!         .unwrap_or_default();
//!     state.handle(signature, &body)
//! }
//! ```

use std::collections::HashSet;

use milestone_escrow::webhook::{Verified, Verifier, WebhookError};

/// What the handler tells the indexer.
#[derive(Debug, PartialEq, Eq)]
enum Status {
    /// Processed, or a duplicate we have already processed. Stop retrying.
    Ok,
    /// We will never accept this request. Stop retrying.
    BadRequest,
    /// Our fault. Please retry.
    ServerError,
}

/// The state a handler needs.
struct Handler {
    verifier: Verifier,
    /// Event ids already processed.
    ///
    /// In a real service this is a unique index in the database, written in the
    /// *same transaction* as the effect of the event. A set in memory dedupes
    /// nothing across a restart, and two instances behind a load balancer each
    /// have their own. The database is what makes this exactly once.
    processed: HashSet<String>,
}

impl Handler {
    fn new(secret: &[u8]) -> Self {
        Self {
            verifier: Verifier::new(secret.to_vec()),
            processed: HashSet::new(),
        }
    }

    fn handle(&mut self, signature_header: &str, body: &[u8]) -> Status {
        // 1. Verify. Nothing below this line may run on an unverified body.
        let verified = match self.verifier.verify_now(signature_header, body) {
            Ok(verified) => verified,
            Err(why) => return self.refuse(why),
        };

        // 2. Only now is it safe to parse.
        let event: serde_json::Value = match serde_json::from_slice(body) {
            Ok(event) => event,
            Err(_) => {
                // Correctly signed and still unparseable means the indexer sent
                // something this handler does not understand. Retrying will not
                // change that, so do not ask for one.
                eprintln!("  signed by the indexer but not valid JSON — dropping");
                return Status::BadRequest;
            }
        };

        let Some(id) = event.get("id").and_then(|id| id.as_str()) else {
            eprintln!("  no event id — cannot dedupe, so refusing rather than risking a double");
            return Status::BadRequest;
        };
        let kind = event
            .get("type")
            .and_then(|kind| kind.as_str())
            .unwrap_or("unknown");

        // 3. Dedupe before acting.
        if !self.processed.insert(id.to_string()) {
            println!("  {id} already processed — acknowledging without acting");
            return Status::Ok;
        }

        // 4. Act.
        self.act(kind, id, &event, verified)
    }

    fn act(&self, kind: &str, id: &str, event: &serde_json::Value, verified: Verified) -> Status {
        println!("  accepted {kind} ({id}), signed at {}", verified.timestamp);

        match kind {
            // Confirmed is not final. The indexer records payments at
            // `confirmed` and fires immediately, then follows up with
            // `payment.finalized` once the slot finalizes — or
            // `payment.reverted` if the fork was dropped. Releasing goods on
            // `confirmed` is a deliberate risk decision, not a default.
            "payment.confirmed" => println!("    → credit provisionally, wait for finalized"),
            "payment.finalized" => println!("    → settle"),
            "payment.reverted" => println!("    → reverse the provisional credit"),
            "invoice.paid" => println!("    → mark the invoice paid"),
            "invoice.partially_paid" => println!("    → record a part payment"),
            "payment.unmatched" => println!("    → queue for manual matching"),
            // An escrow event forwarded from the program this SDK targets. The
            // payload is the same event `milestone_escrow::events` decodes on chain.
            "escrow.event" => {
                let name = event
                    .pointer("/data/name")
                    .and_then(|name| name.as_str())
                    .unwrap_or("unknown");
                println!("    → escrow {name}");
            }
            // An unknown type is not an error. The indexer may add types, and a
            // handler that 4xx'd on them would make an additive change at the
            // sender look like an outage here.
            other => println!("    → no handler for {other}, acknowledged"),
        }

        Status::Ok
    }

    fn refuse(&self, why: WebhookError) -> Status {
        match why {
            // A retry cannot fix any of these: the bytes will not change.
            WebhookError::Mismatch
            | WebhookError::MalformedHeader
            | WebhookError::MalformedSignature
            | WebhookError::NoV1Signature => {
                eprintln!("  refused: {why}");
                Status::BadRequest
            }
            // Correctly signed and outside the window, which is two very
            // different situations: somebody replaying a request they captured,
            // or this host's clock having drifted far enough to refuse good
            // deliveries. Both are worth an alert and neither is distinguishable
            // from here, so say so rather than guessing. 5xx asks for a retry,
            // which is right for the clock case and harmless for the replay —
            // there is nobody on the other end of it to retry.
            WebhookError::Expired { .. } | WebhookError::FromTheFuture { .. } => {
                eprintln!("  refused: {why} — a replay, or this host's clock has drifted");
                Status::ServerError
            }
            other => {
                eprintln!("  refused: {other}");
                Status::BadRequest
            }
        }
    }
}

/// Signs a body the way the indexer would, so the example has real deliveries
/// to run. A receiver never does this.
fn sign(secret: &[u8], timestamp: i64, body: &[u8]) -> String {
    use hmac::{Hmac, Mac};
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(secret).unwrap();
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("t={timestamp},v1={hex}")
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn main() {
    const SECRET: &[u8] = b"whsec_the_merchant_secret";
    let mut handler = Handler::new(SECRET);

    let payment = br#"{"id":"evt_01HX","type":"payment.confirmed","data":{"amount":"25000"}}"#;
    let escrow = br#"{"id":"evt_01HY","type":"escrow.event","data":{"name":"MilestoneReleased"}}"#;

    let deliveries: Vec<(&str, String, &[u8], Status)> = vec![
        (
            "a payment the indexer signed",
            sign(SECRET, now(), payment),
            payment,
            Status::Ok,
        ),
        (
            "the same delivery again, after its first attempt timed out",
            sign(SECRET, now(), payment),
            payment,
            Status::Ok,
        ),
        (
            "an escrow event forwarded from the program",
            sign(SECRET, now(), escrow),
            escrow,
            Status::Ok,
        ),
        (
            "the amount edited in transit, signature left alone",
            sign(SECRET, now(), payment),
            br#"{"id":"evt_01HZ","type":"payment.confirmed","data":{"amount":"99999"}}"#,
            Status::BadRequest,
        ),
        (
            "signed with a secret that is not ours",
            sign(b"whsec_not_our_secret", now(), payment),
            payment,
            Status::BadRequest,
        ),
        (
            "captured an hour ago and replayed",
            sign(SECRET, now() - 3600, payment),
            payment,
            Status::ServerError,
        ),
        (
            "no signature header at all",
            String::new(),
            payment,
            Status::BadRequest,
        ),
    ];

    let mut failures = 0;
    for (description, header, body, expected) in deliveries {
        println!("\nPOST /webhooks — {description}");
        let status = handler.handle(&header, body);
        println!("  {status:?}");
        if status != expected {
            println!("  UNEXPECTED: wanted {expected:?}");
            failures += 1;
        }
    }

    println!("\n{} event(s) processed.", handler.processed.len());
    assert_eq!(failures, 0, "a delivery did not behave as documented");
}
