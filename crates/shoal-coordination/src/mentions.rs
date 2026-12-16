//! The entities a post's or an alert's text references with `[[selector]]`.
use std::path::Path;

use anyhow::{Context as _, Result, ensure};
use shoal_protocol::references::{MAX_REFERENCES, Mention, rendered_mentions};

use crate::{Coordination, daemon::Daemon, scope::Caller};

impl Coordination {
    /// The entities each `[[selector]]` in `text` names for `caller`,
    /// written in its current space, which the user's working directory
    /// `directory` decides, as they stand now. A reference to one entity
    /// that names none is refused; a set may be empty.
    pub(crate) async fn mentions(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        directory: Option<&Path>,
        text: &str,
    ) -> Result<Vec<Mention>> {
        let written = shoal_selectors::references(text)
            .context("a [[selector]] in the text names no entity")?;
        ensure!(
            written.len() <= MAX_REFERENCES,
            "the text references {} entities with [[selector]]; it may reference at most \
             {MAX_REFERENCES}",
            written.len()
        );
        let mut mentions = Vec::with_capacity(written.len());
        for written in written {
            let selector = written.selector.clone();
            let mention = daemon
                .entities()
                .mention(caller, directory, written)
                .await
                .with_context(|| format!("[[{selector}]] in the text names no entity"))?;
            mentions.push(mention);
        }
        Ok(mentions)
    }

    /// `text` with each `[[selector]]` it writes resolved as
    /// [`Self::mentions`] resolves it and written out by whole selector, for
    /// another machine, which cannot resolve it where it was written.
    pub async fn rendered_whole(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        directory: Option<&Path>,
        text: &str,
    ) -> Result<String> {
        let mentions = self.mentions(daemon, caller, directory, text).await?;
        Ok(rendered_mentions(text, &mentions))
    }
}

#[cfg(test)]
mod tests;
