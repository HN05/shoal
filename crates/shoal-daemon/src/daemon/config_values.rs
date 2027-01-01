use anyhow::{Context, Result, bail};

use crate::daemon::{Manager, scope::Caller};
use shoal_protocol::{
    config::value::{Resolved, Value, ValueKey},
    space_names::SpaceSelector,
};

impl Manager {
    /// The command run is always the daemon's own config's.
    pub(crate) async fn config_value(
        &self,
        space: &SpaceSelector,
        key: ValueKey,
        caller: &Caller,
    ) -> Result<Resolved> {
        let (setting, value) = match key {
            ValueKey::Secret { name, source } => {
                let leases = &self.leases;
                let secret = leases.readable_secret(self, space, name.clone(), source, caller);
                (format!("secrets.{name}.value"), secret.await?.value)
            }
            ValueKey::ProxyKey { key } => self.configured_proxy_key(key)?,
        };
        match value {
            Value::Written(value) => Ok(Resolved(value)),
            value @ Value::Cmd { on: Some(_), .. } => {
                let values = self.config_state.values();
                Ok(Resolved(values.resolve(&setting, &value).await?))
            }
            _ => bail!("{setting} is read by the process that uses it"),
        }
    }

    fn configured_proxy_key(&self, key: Value) -> Result<(String, Value)> {
        let config = self.config();
        let (name, _) = (config.machine.proxies.iter())
            .find(|(_, proxy)| proxy.key.as_ref() == Some(&key))
            .context(
                "no [machine.proxies] entry has this key; the config changed since the agent started, so restart it",
            )?;
        Ok((format!("machine.proxies.{name}.key"), key))
    }
}

#[cfg(test)]
mod tests;
