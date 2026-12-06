//! Delivery to Expo's push service.

use std::time::Duration;

use pragma_constants::CONSTANTS;
use serde::Serialize;
use serde_json::Value;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// One notification, addressed to a single Expo push token.
#[derive(Clone, Debug, Serialize)]
pub struct PushMessage {
    pub to: String,
    pub title: String,
    pub body: String,
    /// Routing payload the phone reads on tap: `projectId`, `worktreeId`, `tabId`.
    pub data: Value,
    pub sound: &'static str,
}

/// Whether a push token could ever have come from Expo. Rejecting a malformed
/// token at registration keeps a typo from looking like a delivery failure much
/// later, when there is nothing left to correlate it with.
#[must_use]
pub fn is_expo_token(token: &str) -> bool {
    CONSTANTS
        .gateway
        .push
        .token_prefixes
        .iter()
        .any(|prefix| token.starts_with(prefix.as_str()))
        && token.ends_with(']')
        && token.len() <= 256
}

/// What Expo made of one batch of messages.
///
/// A per-message rejection is not a transport failure — the rest of the batch
/// still went out — but it is the only place the reason a platform refuses
/// delivery ever appears. An APNs key that was never uploaded for the project,
/// for instance, shows up here as `InvalidCredentials` on every iOS ticket and
/// nowhere else, so the rejections are carried back to the caller rather than
/// dropped.
#[derive(Debug, Default)]
pub struct SendOutcome {
    /// Tokens whose device is permanently gone, for the caller to forget.
    pub dead: Vec<String>,
    /// One human-readable line per rejected message.
    pub errors: Vec<String>,
}

/// Sends messages to Expo in batches, reporting the dead tokens and the
/// per-message rejections. Transport failures and server errors are reported
/// as errors.
pub fn send(
    client: &reqwest::blocking::Client,
    messages: &[PushMessage],
) -> Result<SendOutcome, String> {
    let push = &CONSTANTS.gateway.push;
    let batch_size = usize::try_from(push.batch_size.get()).unwrap_or(usize::MAX);
    send_to(client, push.send_url.as_str(), messages, batch_size)
}

/// [`send`] against an explicit endpoint.
///
/// Expo validates a batch as a whole: one message it refuses outright — a
/// token from a different Expo project than the others
/// (`PUSH_TOO_MANY_EXPERIENCE_IDS`, which is what a phone running a
/// development build beside a store build produces), or a malformed token —
/// answers the whole request `400` and delivers nothing. So a rejected batch
/// of several messages is retried one message at a time, and only the
/// message Expo still refuses is reported, with the reason from the body.
fn send_to(
    client: &reqwest::blocking::Client,
    url: &str,
    messages: &[PushMessage],
    batch_size: usize,
) -> Result<SendOutcome, String> {
    let mut outcome = SendOutcome::default();
    for batch in messages.chunks(batch_size.max(1)) {
        match post(client, url, batch)? {
            Posted::Tickets(body) => outcome.absorb(read_tickets(&body, batch)),
            Posted::Rejected(reason) if batch.len() > 1 => {
                for message in batch {
                    match post(client, url, std::slice::from_ref(message))? {
                        Posted::Tickets(body) => {
                            outcome.absorb(read_tickets(&body, std::slice::from_ref(message)));
                        }
                        Posted::Rejected(reason) => outcome.errors.push(reason),
                    }
                }
                // Keep the batch-level reason too: it names why they were split.
                outcome
                    .errors
                    .push(format!("batch rejected, sent singly: {reason}"));
            }
            Posted::Rejected(reason) => outcome.errors.push(reason),
        }
    }
    Ok(outcome)
}

/// Expo's answer to one request.
enum Posted {
    /// `2xx`: per-message tickets, in request order.
    Tickets(Value),
    /// `4xx`: Expo refused the request as a whole; the reason from its body.
    Rejected(String),
}

fn post(
    client: &reqwest::blocking::Client,
    url: &str,
    batch: &[PushMessage],
) -> Result<Posted, String> {
    let response = client
        .post(url)
        .timeout(REQUEST_TIMEOUT)
        .json(&batch)
        .send()
        .map_err(|error| error.to_string())?;
    let status = response.status();
    if status.is_success() {
        return response
            .json()
            .map(Posted::Tickets)
            .map_err(|error| error.to_string());
    }
    let body = response.text().unwrap_or_default();
    let reason = format!("expo push responded {status}: {}", rejection_reason(&body));
    // A 4xx other than rate limiting is about this request's content and
    // will not change on retry; anything else is Expo having trouble.
    if status.is_client_error() && status != reqwest::StatusCode::TOO_MANY_REQUESTS {
        Ok(Posted::Rejected(reason))
    } else {
        Err(reason)
    }
}

/// Reads Expo's request-level error body (`{ "errors": [{ code, message }] }`)
/// into one line, falling back to the raw body, truncated.
fn rejection_reason(body: &str) -> String {
    const MAX_RAW: usize = 300;
    let parsed = serde_json::from_str::<Value>(body).ok();
    let errors = parsed
        .as_ref()
        .and_then(|value| value.get("errors"))
        .and_then(Value::as_array);
    if let Some(errors) = errors {
        let lines: Vec<String> = errors
            .iter()
            .map(|error| {
                let code = error.get("code").and_then(Value::as_str);
                let message = error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("no message");
                code.map_or_else(|| message.to_string(), |code| format!("{code}: {message}"))
            })
            .collect();
        if !lines.is_empty() {
            return lines.join("; ");
        }
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return "empty body".to_string();
    }
    trimmed.chars().take(MAX_RAW).collect()
}

impl SendOutcome {
    fn absorb(&mut self, other: Self) {
        self.dead.extend(other.dead);
        self.errors.extend(other.errors);
    }
}

/// Reads Expo's per-message tickets, which are returned in request order.
fn read_tickets(body: &Value, batch: &[PushMessage]) -> SendOutcome {
    let Some(tickets) = body.get("data").and_then(Value::as_array) else {
        return SendOutcome::default();
    };
    let mut outcome = SendOutcome::default();
    for (ticket, message) in tickets.iter().zip(batch) {
        if ticket.get("status").and_then(Value::as_str) != Some("error") {
            continue;
        }
        let code = ticket
            .get("details")
            .and_then(|details| details.get("error"))
            .and_then(Value::as_str);
        if code == Some("DeviceNotRegistered") {
            outcome.dead.push(message.to.clone());
        }
        outcome.errors.push(ticket_error(ticket, code));
    }
    outcome
}

/// One rejection, as a line worth showing a person: the error code Expo names
/// (`InvalidCredentials`, `MessageRateExceeded`, …) plus its explanation.
fn ticket_error(ticket: &Value, code: Option<&str>) -> String {
    let message = ticket
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("expo rejected the message");
    match code {
        Some(code) => format!("{code}: {message}"),
        None => message.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use super::{is_expo_token, read_tickets, rejection_reason, send_to, PushMessage};
    use serde_json::{json, Value};

    /// A stand-in for Expo that refuses any batch of more than one message the
    /// way it refuses mixed-project batches, and accepts single messages.
    fn fake_expo(requests: usize) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind fake expo");
        let url = format!("http://{}/send", listener.local_addr().expect("addr"));
        let handle = thread::spawn(move || {
            for _ in 0..requests {
                let (stream, _) = listener.accept().expect("accept");
                let mut reader = BufReader::new(stream);
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).expect("read header");
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().expect("content length");
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).expect("read body");
                let batch: Value = serde_json::from_slice(&body).expect("json batch");
                let count = batch.as_array().map_or(0, Vec::len);
                let (status, reply) = if count > 1 {
                    (
                        "400 Bad Request",
                        json!({ "errors": [{
                            "code": "PUSH_TOO_MANY_EXPERIENCE_IDS",
                            "message": "All push notification messages in the same request must be for the same project",
                        }] }),
                    )
                } else {
                    (
                        "200 OK",
                        json!({ "data": [{ "status": "ok", "id": "ticket" }] }),
                    )
                };
                let reply = reply.to_string();
                let mut stream = reader.into_inner();
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                )
                .expect("write reply");
            }
        });
        (url, handle)
    }

    #[test]
    fn a_rejected_batch_is_delivered_one_message_at_a_time() {
        let (url, server) = fake_expo(3);
        let client = reqwest::blocking::Client::new();
        let outcome = send_to(
            &client,
            &url,
            &[message("dev-build"), message("store-build")],
            100,
        )
        .expect("send");
        server.join().expect("fake expo");

        assert_eq!(outcome.dead, [] as [String; 0]);
        assert_eq!(outcome.errors.len(), 1);
        assert!(
            outcome.errors[0].contains("PUSH_TOO_MANY_EXPERIENCE_IDS"),
            "{:?}",
            outcome.errors
        );
    }

    #[test]
    fn rejection_reasons_come_from_the_body() {
        assert_eq!(
            rejection_reason(r#"{"errors":[{"code":"VALIDATION_ERROR","message":"bad token"}]}"#),
            "VALIDATION_ERROR: bad token"
        );
        assert_eq!(rejection_reason("  "), "empty body");
        assert_eq!(rejection_reason("nope"), "nope");
    }

    fn message(to: &str) -> PushMessage {
        PushMessage {
            to: to.to_string(),
            title: "title".to_string(),
            body: "body".to_string(),
            data: json!({}),
            sound: "default",
        }
    }

    #[test]
    fn accepts_only_expo_shaped_tokens() {
        assert!(is_expo_token("ExponentPushToken[abc123]"));
        assert!(is_expo_token("ExpoPushToken[abc123]"));
        assert!(!is_expo_token("abc123"));
        assert!(!is_expo_token("ExponentPushToken[abc123"));
    }

    #[test]
    fn collects_only_permanently_dead_tokens() {
        let batch = [message("token-a"), message("token-b"), message("token-c")];
        let body = json!({
            "data": [
                { "status": "ok" },
                { "status": "error", "details": { "error": "DeviceNotRegistered" } },
                { "status": "error", "details": { "error": "MessageRateExceeded" } },
            ]
        });

        assert_eq!(
            read_tickets(&body, &batch).dead,
            vec!["token-b".to_string()]
        );
    }

    #[test]
    fn reports_every_rejection_with_its_reason() {
        let batch = [message("token-a"), message("token-b")];
        let body = json!({
            "data": [
                { "status": "ok" },
                {
                    "status": "error",
                    "message": "the recipient is not a valid Expo push token",
                    "details": { "error": "InvalidCredentials" },
                },
            ]
        });

        assert_eq!(
            read_tickets(&body, &batch).errors,
            vec!["InvalidCredentials: the recipient is not a valid Expo push token".to_string()]
        );
    }

    #[test]
    fn tolerates_a_response_without_tickets() {
        let outcome = read_tickets(&json!({}), &[message("token-a")]);
        assert_eq!(outcome.dead, [] as [std::string::String; 0]);
        assert_eq!(outcome.errors, [] as [std::string::String; 0]);
    }
}
