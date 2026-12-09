pub mod launch;
pub mod memory;
pub mod weights;

use crate::tools::Tool;

/// The user's service manager keeps a slice's properties while nothing runs
/// there, so work started later takes them too.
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
