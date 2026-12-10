use anyhow::Result;

use crate::connection::{Daemon, request};
use shoal_protocol::protocol::ChatMethod;

pub async fn root(daemon: &impl Daemon) -> Result<std::path::PathBuf> {
    let root: shoal_protocol::protocol::ChatRoot = request(daemon, ChatMethod::ChatRoot).await?;
    Ok(root.path)
}
