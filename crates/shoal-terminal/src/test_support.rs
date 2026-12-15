use std::path::Path;

pub mod agent_host;

/// Zellij 0.46 names its sockets by an ID.
pub fn zellij_sessions(socket_dir: &Path) -> std::io::Result<Vec<String>> {
    crate::sessions::zellij::served_in(socket_dir).map_err(std::io::Error::other)
}
