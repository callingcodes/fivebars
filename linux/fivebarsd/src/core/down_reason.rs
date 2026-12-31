use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PingError {
    Resolution(String),
    Socket(String),
}

impl fmt::Display for PingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PingError::Resolution(detail) => write!(f, "Could not resolve host: {detail}"),
            PingError::Socket(detail) => write!(f, "Could not open ICMP socket: {detail}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownReason {
    HostNotFound,
    NoNetwork,
    NoReplies,
    SocketError(String),
}

impl DownReason {
    pub fn new(start_error: Option<&PingError>, path_satisfied: bool) -> Self {
        if !path_satisfied {
            return DownReason::NoNetwork;
        }
        match start_error {
            Some(PingError::Resolution(_)) => DownReason::HostNotFound,
            Some(PingError::Socket(detail)) => DownReason::SocketError(detail.clone()),
            None => DownReason::NoReplies,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            DownReason::HostNotFound => "host_not_found",
            DownReason::NoNetwork => "no_network",
            DownReason::NoReplies => "no_replies",
            DownReason::SocketError(_) => "socket_error",
        }
    }
}
