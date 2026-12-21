use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
};

use agent_sessions::Page;
use anyhow::{Context as _, Result};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::{
    protocol::Body,
    scope_tokens::ScopeToken,
    space_names::SpaceSelector,
    transcripts::events::{EventsRead, EventsStart, SessionEvents},
};
use tokio::{
    net::{UnixStream, unix::OwnedReadHalf},
    sync::broadcast::error::RecvError,
};

use super::{
    Client, POLL, SessionSource, Stopped,
    feeds::{Fed, Feed, FileEnd},
    pages::open_as,
    reading::read_block,
};
use crate::{
    Spaces,
    daemon::Daemon,
    frames::{self, OperationGuard},
};

pub struct EventsFollowing {
    named: bool,
    source: SessionSource,
    read: BTreeMap<PathBuf, EventsRead>,
    /// The feed started each of these files over once its tool wrote it anew,
    /// so the client's events no longer hold until it is told so.
    stale: BTreeSet<PathBuf>,
}

enum Next {
    Fed(Result<Fed, RecvError>),
    Look,
}

impl Spaces {
    pub async fn events_to_follow(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        session: Option<AgentSessionId>,
        start: EventsStart,
    ) -> Result<EventsFollowing> {
        let named = session.is_some();
        let source = self.session_source(daemon, selector, session).await?;
        source
            .session
            .parser()
            .context("Shoal does not parse the files of this session's tool")?;
        Ok(EventsFollowing {
            named,
            source,
            read: start.from,
            stale: BTreeSet::new(),
        })
    }

    pub async fn follow_session_events(
        &self,
        daemon: &dyn Daemon,
        stream: UnixStream,
        id: u64,
        (following, scope): (EventsFollowing, Option<ScopeToken>),
        startup: OperationGuard,
    ) -> Result<()> {
        let (mut reader, writer) = stream.into_split();
        let mut client = Client {
            daemon,
            writer,
            id,
            scope,
        };
        drop(startup);
        let followed = self
            .keep_following_events(daemon, &mut client, &mut reader, following)
            .await;
        client.end(followed).await
    }

    async fn keep_following_events(
        &self,
        daemon: &dyn Daemon,
        client: &mut Client<'_>,
        reader: &mut OwnedReadHalf,
        mut following: EventsFollowing,
    ) -> Result<()> {
        loop {
            client
                .send(Body::FollowedSession(following.source.session.clone()))
                .await?;
            let feed = self.session_feeds.feed(&following.source).await;
            let feed = feed.map_err(Stopped::Unreadable)?;
            let mut fed = feed.subscribe();
            following.catch_up(client, &feed, None).await?;
            loop {
                let next = tokio::select! {
                    fed = fed.recv() => Next::Fed(fed),
                    () = tokio::time::sleep(POLL) => Next::Look,
                    () = frames::hangup(reader) => return Ok(()),
                };
                match next {
                    Next::Fed(fed) => following.take(client, &feed, fed).await?,
                    Next::Look => {
                        client.ensure_scoped().await?;
                        let next = self.next_events_following(daemon, &following).await?;
                        if let Some(next) = next {
                            following = next;
                            break;
                        }
                    }
                }
            }
        }
    }

    async fn next_events_following(
        &self,
        daemon: &dyn Daemon,
        following: &EventsFollowing,
    ) -> Result<Option<EventsFollowing>> {
        if following.named {
            return Ok(None);
        }
        let space = &following.source.session.space;
        let current = self.reported_sessions(space).await?;
        let followed = &following.source.session.session.session;
        if current
            .first()
            .is_none_or(|current| &current.session == followed)
        {
            return Ok(None);
        }
        let space = SpaceSelector::id(space);
        let start = EventsStart::default();
        Ok(Some(
            self.events_to_follow(daemon, &space, None, start).await?,
        ))
    }
}

impl EventsFollowing {
    /// The client reads alone what it has not read, as when it fell behind or
    /// the feed started the file over.
    async fn take(
        &mut self,
        client: &mut Client<'_>,
        feed: &Feed,
        fed: Result<Fed, RecvError>,
    ) -> Result<()> {
        let events = match fed {
            Ok(Fed::Events(events)) => events,
            Ok(Fed::Failed(error)) => {
                return Err(Stopped::Unreadable(anyhow::anyhow!("{error}")).into());
            }
            Err(RecvError::Lagged(_)) => return self.catch_up(client, feed, None).await,
            Err(RecvError::Closed) => {
                let error = anyhow::anyhow!("the session's feed ended");
                return Err(Stopped::Unreadable(error).into());
            }
        };
        if events.reset {
            // Written anew in place, the file may keep its identity, so what
            // the client read of it is gone whatever its cursor says.
            if self.read.remove(&events.file).is_some() {
                self.stale.insert(events.file.clone());
            }
            let only = BTreeSet::from([events.file.clone()]);
            return self.catch_up(client, feed, Some(&only)).await;
        }
        let read = self.read.get(&events.file);
        let same_file = read.is_some_and(|read| read.identity == events.identity);
        match read.map(|read| read.to) {
            Some(to) if same_file && events.to <= to => Ok(()),
            Some(to) if same_file && events.from == to => self.send(client, events).await,
            _ => {
                let only = BTreeSet::from([events.file.clone()]);
                self.catch_up(client, feed, Some(&only)).await
            }
        }
    }

    async fn catch_up(
        &mut self,
        client: &mut Client<'_>,
        feed: &Feed,
        only: Option<&BTreeSet<PathBuf>>,
    ) -> Result<()> {
        let ends = feed.ends().await?;
        let ends = ends
            .into_iter()
            .filter(|end| only.is_none_or(|only| only.contains(&end.file)));
        for end in ends {
            client.ensure_scoped().await?;
            let read = self.read.get(&end.file).cloned();
            let stale = self.stale.contains(&end.file);
            let parser = self.source.session.parser();
            let parser = parser.context("Shoal does not parse this tool's files")?;
            let catching_up =
                tokio::task::spawn_blocking(move || caught_up(&end, (read, stale), parser));
            let caught_up = catching_up.await.context("read a session file")?;
            match caught_up.map_err(Stopped::Unreadable)? {
                Some(events) => self.send(client, Arc::new(events)).await?,
                None => continue,
            }
        }
        Ok(())
    }

    async fn send(&mut self, client: &mut Client<'_>, events: Arc<SessionEvents>) -> Result<()> {
        client.ensure_scoped().await?;
        let read = EventsRead {
            identity: events.identity.clone(),
            to: events.to,
        };
        self.read.insert(events.file.clone(), read);
        self.stale.remove(&events.file);
        let events = Arc::unwrap_or_clone(events);
        client.send_paged(Body::SessionEvents(events)).await
    }
}

/// From the file's last page, so the parser holds what the records before the
/// client's cursor leave. With `stale`, or when the file is now shorter than
/// where the client read it to, as one written again in place, what the client
/// held of the file no longer holds, and the events come as a reset.
fn caught_up(
    end: &FileEnd,
    (read, stale): (Option<EventsRead>, bool),
    mut parser: agent_sessions::Session,
) -> Result<Option<SessionEvents>> {
    let (mut opened, size) = match open_as(&end.path, Some(&end.identity)) {
        Ok(opened) => opened,
        // Written anew since: the feed tells of it, and the client catches
        // up then.
        Err(error) if error.is::<crate::refusal::Refusal>() => return Ok(None),
        Err(error) => return Err(error),
    };
    let same_file = read
        .as_ref()
        .filter(|read| read.identity == end.identity && read.to <= size);
    if same_file.is_some_and(|read| read.to >= end.whole_to) {
        return Ok(None);
    }
    // Read from the first record of the page before, even when the client
    // read past it, so the parser holds what the records before the
    // client's cursor leave, such as the last usage told.
    let last_page = Page::of(end.whole_to);
    let context = last_page.before().unwrap_or(last_page);
    let at = context.read_from();
    let mut bytes = Vec::new();
    read_block(&mut opened, at, end.whole_to - at, &mut bytes)?;
    let first_of = |page| {
        let records = parser.page_records(&end.file, page, (at, &bytes), true);
        records.map_or(end.whole_to, |records| records.at)
    };
    let (start, first) = (first_of(context), first_of(last_page));
    let skip = usize::try_from(start - at)?;
    let mut events = parser.read(&end.file, start, bytes.get(skip..).unwrap_or_default());
    let from = same_file.map_or(first, |read| read.to.max(first));
    events.retain(|event| event.offset >= from);
    Ok(Some(SessionEvents {
        file: end.file.clone(),
        identity: end.identity.clone(),
        from,
        to: end.whole_to,
        reset: stale || (read.is_some() && same_file.is_none()),
        events,
    }))
}

#[cfg(test)]
mod tests;
