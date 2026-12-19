use crate::protocol;

#[derive(Debug)]
pub struct ProtocolMismatch {
    pub daemon: u32,
    pub updating: bool,
    /// The daemon's reason for refusing the request, written for its sender.
    pub refusal: Option<String>,
}

impl std::fmt::Display for ProtocolMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(refusal) = &self.refusal {
            return write!(f, "daemon protocol mismatch: {refusal}");
        }
        write!(
            f,
            "daemon protocol mismatch: the daemon speaks protocol {}, this Shoal {}; run `shoal daemon install` to update the managed daemon, or restart a foreground daemon with the installed version",
            self.daemon,
            protocol::VERSION
        )
    }
}

impl std::error::Error for ProtocolMismatch {}
