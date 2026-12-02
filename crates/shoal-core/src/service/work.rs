//! Shoal's work slice on Linux, which [`crate::process::work_slice`]
//! locates, as the user's service manager runs it: starting work there, and
//! the properties the daemon keeps on it.
pub mod launch;
pub mod memory;
pub mod weights;

use crate::tools::Tool;

/// Give `unit` `properties`, as `systemctl show` prints them and
/// `set-property` takes them, unless it has them already, until the next
/// boot or change: the user's service manager keeps them for a slice while
/// nothing runs there, so work started later takes them too. Whether it
/// had other values, which it changed.
async fn set_properties(unit: &str, properties: &[String]) -> anyhow::Result<bool> {
    use crate::service::control::{command, query};
    let names: Vec<&str> = (properties.iter())
        .filter_map(|property| property.split_once('=').map(|(name, _)| name))
        .collect();
    let shown = format!("--property={}", names.join(","));
    let current = query(Tool::Systemctl, &["--user", "show", &shown, unit]).await?;
    if properties
        .iter()
        .all(|property| current.lines().any(|line| line == property))
    {
        return Ok(false);
    }
    let mut args = vec!["--user", "set-property", "--runtime", unit];
    args.extend(properties.iter().map(String::as_str));
    command(Tool::Systemctl, &args, true).await?;
    Ok(true)
}
