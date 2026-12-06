use std::io;

use pragma_client::ClientError;
use pragma_constants::ProtocolErrorCode;
use serde::Serialize;
use thiserror::Error;

/// Gateway result type.
pub type GatewayResult<T> = Result<T, GatewayError>;

/// Errors surfaced by the HTTP gateway.
#[derive(Debug, Error)]
pub enum GatewayError {
    /// Request body or route payload was invalid.
    #[error("invalid payload: {0}")]
    InvalidPayload(String),
    /// Bearer token was missing or invalid.
    #[error("unauthorized")]
    Unauthorized,
    /// Route or RPC method was not found.
    #[error("not found")]
    NotFound,
    /// No desktop controller is registered; the remote caller can render
    /// "Open Pragma on your computer to launch sessions."
    #[error("pragma is not running: {0}")]
    Conflict(String),
    /// Server and gateway protocol versions differ.
    #[error("protocol version mismatch: expected {expected}, actual {actual}")]
    ProtocolMismatch { expected: String, actual: String },
    /// The server socket could not be reached, or the connection broke
    /// mid-request: the server is down or being replaced. Answered `503` with
    /// code `serverUnavailable` so a client retries rather than giving up.
    #[error("transport failure: {0}")]
    Transport(String),
    /// I/O failed.
    #[error("io error: {0}")]
    Io(#[from] io::Error),
    /// JSON serialization or parsing failed.
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    /// HTTP server failed.
    #[error("http error: {0}")]
    Http(String),
    /// Server returned a protocol-level RPC error.
    #[error("rpc error {code:?}: {message}")]
    Rpc {
        code: ProtocolErrorCode,
        message: String,
        /// Domain error detail from the host, echoed to the caller verbatim.
        details: Option<serde_json::Value>,
    },
    /// Server rejected a non-RPC request.
    #[error("server error: {0}")]
    Server(String),
}

impl GatewayError {
    /// HTTP status code for this error.
    #[must_use]
    pub fn status(&self) -> u16 {
        match self {
            Self::InvalidPayload(_) | Self::Json(_) => 400,
            Self::Unauthorized => 401,
            Self::NotFound => 404,
            Self::Conflict(_) => 409,
            Self::ProtocolMismatch { .. } | Self::Transport(_) => 503,
            Self::Rpc { code, .. } => rpc_status(*code),
            Self::Server(_) | Self::Io(_) | Self::Http(_) => 500,
        }
    }

    /// Stable gateway error code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidPayload(_) | Self::Json(_) => "invalidPayload",
            Self::Unauthorized => "unauthorized",
            Self::NotFound => "notFound",
            Self::Conflict(_) => "conflict",
            Self::ProtocolMismatch { .. } => "protocolVersionMismatch",
            Self::Transport(_) => "serverUnavailable",
            Self::Rpc { code, .. } => protocol_code_name(*code),
            Self::Server(_) | Self::Io(_) | Self::Http(_) => "internal",
        }
    }
}

impl GatewayError {
    /// True when the failure means the server itself is unavailable (down,
    /// restarting, or speaking another protocol) rather than that it refused
    /// this request. These are reported once per outage by the client's
    /// reachability log, never once per request.
    #[must_use]
    pub fn is_server_outage(&self) -> bool {
        matches!(self, Self::Transport(_) | Self::ProtocolMismatch { .. })
    }

    /// Whether a failed request is worth a log line of its own: not a
    /// server outage (logged on state change), and not an expected answer
    /// (`404` for an ended session, `409` for "Pragma is not running").
    #[must_use]
    pub fn is_worth_logging(&self) -> bool {
        !self.is_server_outage() && !matches!(self, Self::NotFound | Self::Conflict(_))
    }
}

impl From<ClientError> for GatewayError {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::Io(err) => Self::Transport(err.to_string()),
            ClientError::Protocol(err) => Self::Transport(err.to_string()),
            ClientError::Server(message) => {
                // The canonical "app not running" reply from a brokered
                // control request becomes 409 so a phone can render "Open Pragma
                // on your computer to launch sessions." rather than a 500.
                if message.starts_with("Pragma is not running") {
                    Self::Conflict(message)
                } else if message.starts_with(pragma_protocol::NOT_FOUND_MESSAGE_PREFIX) {
                    // A plain error frame has no code, so the wording is the
                    // only signal. Without this an attach to an ended session
                    // is a 500, which clients rightly retry forever.
                    Self::NotFound
                } else {
                    Self::Server(message)
                }
            }
            ClientError::Rpc {
                code,
                message,
                details,
            } => Self::Rpc {
                code,
                message,
                details,
            },
            ClientError::LockPoisoned => Self::Server("client lock poisoned".to_string()),
            ClientError::NoBootstrap => {
                Self::Transport("server socket is not reachable".to_string())
            }
        }
    }
}

/// JSON error envelope returned by failed routes.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorBody {
    /// Stable error code.
    pub code: &'static str,
    /// Human-readable message.
    pub message: String,
    /// Domain error detail from the host, when the failure carries one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

impl From<&GatewayError> for ErrorBody {
    fn from(error: &GatewayError) -> Self {
        Self {
            code: error.code(),
            message: error.to_string(),
            details: match error {
                GatewayError::Rpc { details, .. } => details.clone(),
                _ => None,
            },
        }
    }
}

fn rpc_status(code: ProtocolErrorCode) -> u16 {
    match code {
        ProtocolErrorCode::InvalidPayload => 400,
        ProtocolErrorCode::UnsupportedMethod => 501,
        ProtocolErrorCode::NotFound => 404,
        ProtocolErrorCode::StaleWrite => 409,
        ProtocolErrorCode::PermissionDenied => 403,
        ProtocolErrorCode::Internal => 500,
    }
}

fn protocol_code_name(code: ProtocolErrorCode) -> &'static str {
    match code {
        ProtocolErrorCode::InvalidPayload => "invalidPayload",
        ProtocolErrorCode::UnsupportedMethod => "unsupportedMethod",
        ProtocolErrorCode::NotFound => "notFound",
        ProtocolErrorCode::StaleWrite => "staleWrite",
        ProtocolErrorCode::PermissionDenied => "permissionDenied",
        ProtocolErrorCode::Internal => "internal",
    }
}

#[cfg(test)]
mod tests {
    use pragma_constants::ProtocolErrorCode;

    use pragma_client::ClientError;

    use super::GatewayError;

    #[test]
    fn a_missing_session_is_not_found_rather_than_a_server_fault() {
        let missing = GatewayError::from(ClientError::Server(format!(
            "{}: 7fe4672f",
            pragma_protocol::NOT_FOUND_MESSAGE_PREFIX
        )));
        assert_eq!(missing.status(), 404);
        assert_eq!(missing.code(), "notFound");

        let other = GatewayError::from(ClientError::Server("pty failed".to_string()));
        assert_eq!(other.status(), 500);
    }

    #[test]
    fn an_unreachable_server_is_a_retryable_503() {
        let down = GatewayError::from(ClientError::NoBootstrap);
        assert_eq!(down.status(), 503);
        assert_eq!(down.code(), "serverUnavailable");
        assert!(down.is_server_outage());
        assert!(!down.is_worth_logging());

        let refused = GatewayError::from(ClientError::Io(std::io::Error::from(
            std::io::ErrorKind::ConnectionRefused,
        )));
        assert_eq!(refused.status(), 503);
        assert!(refused.is_server_outage());

        let answered = GatewayError::Rpc {
            code: ProtocolErrorCode::Internal,
            message: "boom".to_string(),
            details: None,
        };
        assert!(!answered.is_server_outage());
        assert!(answered.is_worth_logging());
    }

    #[test]
    fn maps_rpc_errors_to_http_statuses() {
        let cases = [
            (ProtocolErrorCode::InvalidPayload, 400),
            (ProtocolErrorCode::UnsupportedMethod, 501),
            (ProtocolErrorCode::NotFound, 404),
            (ProtocolErrorCode::StaleWrite, 409),
            (ProtocolErrorCode::PermissionDenied, 403),
            (ProtocolErrorCode::Internal, 500),
        ];
        for (code, status) in cases {
            let error = GatewayError::Rpc {
                code,
                message: "failed".to_string(),
                details: None,
            };
            assert_eq!(error.status(), status);
        }
    }
}
