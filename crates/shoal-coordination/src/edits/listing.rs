//! Reading edits. A caller reads them where it reads the space or the
//! thread.
use crate::{Coordination, daemon::Daemon};
use anyhow::{Context as _, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::edits::{Edit, EditDiff};
use shoal_store::Read;

use super::records;
use crate::{code::Followed, protocol::EditFilter, scope::Caller, time::UnixTime};

/// Whose edits a reading returns.
enum Source {
    Space(SpaceId),
    Thread { id: i64, since: Option<UnixTime> },
}

impl Coordination {
    /// The edits `filter` keeps for `caller`, the root at space 0 too,
    /// followed to where their code is now.
    pub async fn edits(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        filter: EditFilter,
    ) -> Result<Vec<Edit>> {
        let source = self.edit_source(daemon, caller, filter).await?;
        let read = (self.store).read_log(move |read| source.read(read, records::edit));
        let mut edits = read.await?;
        let followed = edits.iter_mut().map(|edit| edit as &mut dyn Followed);
        self.follow(daemon, followed.collect()).await;
        Ok(edits)
    }

    /// The edits `filter` keeps for `caller`, with their lines up to a
    /// page's share, followed to where their code is now.
    pub async fn edit_diffs(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        filter: EditFilter,
    ) -> Result<Vec<EditDiff>> {
        let source = self.edit_source(daemon, caller, filter).await?;
        let read = (self.store).read_log(move |read| source.read(read, records::diff));
        let mut diffs: Vec<EditDiff> = (read.await?.into_iter())
            .map(EditDiff::cut_to_page)
            .collect();
        let followed = diffs
            .iter_mut()
            .map(|diff| &mut diff.edit as &mut dyn Followed);
        self.follow(daemon, followed.collect()).await;
        Ok(diffs)
    }

    /// What `filter` reads for `caller`: the thread it names, which the
    /// caller must read, else the space, the caller's own by default.
    async fn edit_source(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        filter: EditFilter,
    ) -> Result<Source> {
        let Some(number) = filter.thread else {
            let space = match filter.space {
                Some(selector) => daemon.spaces().space(&selector).await?.id,
                // Space 0, the root, records no edits of its own.
                None => (caller.space_id.clone().unless_root())
                    .context("name the space whose edits to read")?,
            };
            return Ok(Source::Space(space));
        };
        let thread = self.readable_thread(daemon, caller, number).await?;
        let since = match filter.since {
            Some(post) => Some(
                (thread.posts.iter().filter(|post| post.speaks()))
                    .nth(post.saturating_sub(1) as usize)
                    .with_context(|| {
                        format!("thread {} has no post {post}", thread.number.thread())
                    })?
                    .created_at,
            ),
            None => None,
        };
        Ok(Source::Thread {
            id: thread.id,
            since,
        })
    }
}

impl Source {
    /// The edits it names, as `map` shows each.
    fn read<T>(
        &self,
        read: &Read<'_>,
        map: fn(&records::Recorded, &mut records::Names<'_>) -> Result<T>,
    ) -> Result<Vec<T>> {
        match self {
            Self::Space(space) => records::latest(read, space, map),
            Self::Thread { id, since } => records::of_thread(read, *id, *since, map),
        }
    }
}
