//! The entities a post's or an alert's text references with `[[selector]]`.
use anyhow::{Context as _, Result, ensure};
use shoal_protocol::references::{MAX_REFERENCES, Mention, WrittenIn, rendered_mentions};

use crate::{Coordination, daemon::Daemon, scope::Caller};

impl Coordination {
    /// The entities each `[[selector]]` in `text`, written where
    /// `written_in` says, names for `caller`, as they stand now; none for a
    /// text another machine wrote out. A reference to one entity that names
    /// none is refused; a set may be empty.
    pub(crate) async fn mentions(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        written_in: &WrittenIn,
        text: &str,
    ) -> Result<Vec<Mention>> {
        let directory = match written_in {
            WrittenIn::Here(directory) => directory.as_deref(),
            WrittenIn::PlainText => return Ok(Vec::new()),
        };
        let written = shoal_selectors::references(text)
            .context("could not read the [[selector]] references in the text")?;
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
                .with_context(|| format!("could not resolve [[{selector}]] in the text"))?;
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
        written_in: &WrittenIn,
        text: &str,
    ) -> Result<String> {
        let mentions = self.mentions(daemon, caller, written_in, text).await?;
        Ok(rendered_mentions(text, &mentions))
    }
}

#[cfg(test)]
mod tests;
