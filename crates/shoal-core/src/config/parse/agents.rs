use crate::config::agents::AgentConfig;

use super::{DeTable, DeValue, Error, SAME_AS, Spanned, refuse};

const MOVE_AGENT: &str = "move [agent] settings to [agents]. To keep model or effort specific to \
    the default agent, move them to [agents.profiles.<name>]. Values under [agents] now apply \
    to all compatible agents";

fn move_profile(name: &str) -> String {
    format!("move [agents.{name}] to [agents.profiles.{name}]")
}

pub(super) fn refuse_old_paths(root: &Spanned<DeTable<'_>>) -> Result<(), Error> {
    refuse(root, &["agent"], MOVE_AGENT)?;
    let Some(DeValue::Table(agents)) = root.get_ref().get("agents").map(Spanned::get_ref) else {
        return Ok(());
    };
    for (name, value) in agents {
        let DeValue::Table(profile) = value.get_ref() else {
            continue;
        };
        let name = name.get_ref().as_ref();
        let reference = profile.len() == 1 && profile.contains_key(SAME_AS);
        if reference && AgentConfig::contains_option(name) {
            continue;
        }
        if !matches!(name, "profiles" | "env") {
            refuse(root, &["agents", name], &move_profile(name))?;
        }
    }
    Ok(())
}

pub(crate) fn check_edit(keys: &[toml_edit::Key]) -> anyhow::Result<()> {
    let path = keys.iter().map(toml_edit::Key::get).collect::<Vec<_>>();
    match path.as_slice() {
        ["agent", ..] => anyhow::bail!(MOVE_AGENT),
        ["agents", name, ..] if !AgentConfig::contains_option(name) => {
            anyhow::bail!(move_profile(name))
        }
        ["agents", name, key, ..] if *key != SAME_AS && !matches!(*name, "profiles" | "env") => {
            anyhow::bail!(move_profile(name));
        }
        _ => {}
    }
    Ok(())
}
