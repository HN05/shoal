use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct DaemonStatus {
    pub pid: u32,
    pub version: String,
    pub uptime_secs: u64,
    pub managed: bool,
    pub unread_notifications: u64,
    #[serde(default)]
    pub access_stalls: Vec<AccessStall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk: Option<crate::model::DiskStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub: Option<crate::hub::HubRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<crate::time::UnixTime>,
    pub keep_awake: crate::caffeine::KeepAwakeState,
    pub work_memory: WorkMemoryLimit,
}

shoal_states::states! {
    MemoryLimitSource {
        Load => "load",
        Config => "config",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkMemoryLimit {
    /// The limit in bytes; none without a limit, or for a share of RAM that
    /// cannot be read.
    pub bytes: Option<u64>,
    /// The share of RAM the limit is, in percent, where it is one.
    pub percent: Option<u8>,
    pub source: MemoryLimitSource,
    /// The cap the work slice has where it differs from `bytes`, as one
    /// another Shoal left; none while it matches, or without a slice to
    /// read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slice: Option<SliceMemoryCap>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SliceMemoryCap {
    /// The cap in bytes; none for a slice the kernel never throttles.
    pub bytes: Option<u64>,
}

/// The cause besides a slow system that file access timeouts name: a privacy
/// prompt, which only macOS holds file access for.
pub const PRIVACY_PROMPT: Option<&str> = if cfg!(target_os = "macos") {
    Some("a macOS privacy prompt may be waiting for an answer")
} else {
    None
};

/// A directory whose file access timed out, as under heavy memory pressure or
/// while macOS waits for an answer to a privacy prompt, until a later check
/// there finishes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AccessStall {
    /// The directory holding the checked path, whose other paths' checks
    /// skip it meanwhile.
    pub directory: std::path::PathBuf,
    pub path: std::path::PathBuf,
    pub since: crate::time::UnixTime,
    pub reason: String,
}

impl AccessStall {
    pub fn message(&self) -> String {
        let mut message = format!(
            "File access in {} timed out: a check of {} {}. Shoal checks again",
            self.directory.display(),
            self.path.display(),
            self.reason
        );
        if let Some(prompt) = PRIVACY_PROMPT {
            message.push_str(&format!("; if it keeps timing out, {prompt}"));
        }
        message.push('.');
        message
    }
}

#[cfg(test)]
mod tests;
