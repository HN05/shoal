use anyhow::{Result, bail, ensure};
use shoal_daemon_base::events::{self, EventKind};
use shoal_forge_types::items::{
    link::{ItemKind, LinkKind},
    reference::ItemRef,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{model::Relation, time::UnixTime};
use shoal_store::{State, Write};

use crate::Links;
pub use items::{Recorded, retitle};

pub mod items;

fn ensure_unassigned(state: &State, id: &SpaceId, kind: LinkKind, url: &str) -> Result<()> {
    let Some(kind) = kind.item() else {
        return Ok(());
    };
    let assigned = crate::linked::assigned_items(state, id, Some(kind))?;
    ensure!(
        !assigned.iter().any(|item| item.url() == url),
        "{url} is linked as {}",
        Relation::Assigned
    );
    Ok(())
}

fn drop_recorded(db: &Write<'_>, id: &SpaceId, url: &str, kept: Option<Relation>) -> Result<()> {
    let dropped = items::remove(db, id, |relation, _, recorded| {
        recorded == url && Some(relation) != kept
    });
    for (relation, kind, _) in dropped {
        events::record_link(db, id, EventKind::Unlinked, relation, kind, url)?;
    }
    Ok(())
}

pub(crate) fn insert_recorded(
    db: &Write<'_>,
    id: &SpaceId,
    relation: Relation,
    kind: LinkKind,
    url: &str,
    title: Option<&str>,
) -> Result<()> {
    drop_recorded(db, id, url, Some(relation))?;
    if items::record(db, id, (relation, kind, url), title, UnixTime::now())? {
        events::record_link(db, id, EventKind::Linked, relation, kind, url)?;
    }
    Ok(())
}

pub fn forget_activity(tx: &Write<'_>, id: &SpaceId, urls: &[String]) {
    for url in urls {
        crate::wait::cursor::forget_cursor(tx, id, url);
        crate::wait::background::forget_observation(tx, id, url);
    }
}

impl Links {
    pub fn record(
        &self,
        db: &Write<'_>,
        id: &SpaceId,
        relation: Relation,
        kind: impl Into<LinkKind>,
        url: &str,
        title: Option<&str>,
    ) -> Result<()> {
        let kind = kind.into();
        if relation == Relation::Assigned {
            bail!("assigned items are linked through their issue or PR watch");
        }
        self.records.spaces().ensure_accepts_links(&db.read(), id)?;
        ensure_unassigned(&db.state(), id, kind, url)?;
        insert_recorded(db, id, relation, kind, url, title)
    }

    pub fn remove(
        &self,
        db: &Write<'_>,
        id: &SpaceId,
        relation: Relation,
        kind: Option<LinkKind>,
        url: Option<&str>,
    ) -> Result<usize> {
        self.records.spaces().ensure_accepts_links(&db.read(), id)?;
        let removed = items::remove(db, id, |recorded, recorded_kind, recorded_url| {
            recorded == relation
                && kind.is_none_or(|kind| kind == recorded_kind)
                && url.is_none_or(|url| url == recorded_url)
        });
        for (_, kind, url) in &removed {
            events::record_link(db, id, EventKind::Unlinked, relation, *kind, url)?;
        }
        let urls: Vec<String> = removed.into_iter().map(|(_, _, url)| url).collect();
        forget_activity(db, id, &urls);
        Ok(urls.len())
    }

    pub fn drop_recorded_for_assignment(
        &self,
        db: &Write<'_>,
        id: &SpaceId,
        url: &str,
    ) -> Result<()> {
        drop_recorded(db, id, url, None)
    }

    pub fn forget_assigned(
        &self,
        db: &Write<'_>,
        id: &SpaceId,
        kind: ItemKind,
        urls: &[ItemRef],
    ) -> Result<()> {
        let urls: Vec<String> = urls.iter().map(ToString::to_string).collect();
        forget_activity(db, id, &urls);
        self.records
            .ready_marks()
            .forget_ready_marks(db, id, &urls)?;
        for url in &urls {
            crate::assignment::pending::forget(db, id, url);
            events::record_link(db, id, EventKind::Unlinked, Relation::Assigned, kind, url)?;
        }
        Ok(())
    }
}
