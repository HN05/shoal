//! The entities a post's or an alert's text references with `[[selector]]`.
use anyhow::{Result, anyhow, ensure};
use shoal_protocol::references::{MAX_REFERENCES, Mention};

use crate::{Coordination, daemon::Daemon, scope::Caller};

impl Coordination {
    /// The entities each `[[selector]]` in `text` names for `caller`,
    /// written in its space, as they stand now. A reference to one entity
    /// that names none is refused; a set may be empty.
    pub(crate) async fn mentions(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        text: &str,
    ) -> Result<Vec<Mention>> {
        let written = shoal_selectors::references(text)
            .map_err(|refusal| anyhow!("a [[selector]] in the text names no entity: {refusal}"))?;
        ensure!(
            written.len() <= MAX_REFERENCES,
            "the text references {} entities with [[selector]]; it may reference at most \
             {MAX_REFERENCES}",
            written.len()
        );
        let context = caller.space_id.clone().unless_root();
        let mut mentions = Vec::with_capacity(written.len());
        for written in written {
            let selector = written.selector.clone();
            let mention = daemon
                .entities()
                .mention(caller, context.as_ref(), written)
                .await
                .map_err(|error| {
                    anyhow!("[[{selector}]] in the text names no entity: {error:#}")
                })?;
            mentions.push(mention);
        }
        Ok(mentions)
    }
}

#[cfg(test)]
mod tests;
