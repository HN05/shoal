//! The rows of threads and their posts.
use shoal_store::Write;
use shoal_store::records::Json;
use std::collections::HashMap;

use anyhow::{Context as _, Result};
use rusqlite::{Connection, OptionalExtension as _, params};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::{
    edits::MAX_ENTRIES_BYTES,
    space_names::SpaceName,
    threads::{
        Finding, Holder, MAX_THREAD_BYTES, NewPost, Outcome, Post, Resolution, Sender, Side,
        Thread, ThreadKind, ThreadSpace,
    },
};

use super::journal::{self, Posted, Subject};
use super::stored::{self, PostRecord, StoredPost, StoredThread, ThreadRecord};
use super::{outcomes, post_columns, post_files};
use crate::code::NewCode;
use crate::item_numbers::{self, ItemKind, ItemNumber};
use crate::time::UnixTime;
use shoal_protocol::alerts::MarkedAlert;
use shoal_protocol::files::SentFile;

/// The filter on a `thread_states` row aliased `t` that keeps open threads.
pub(super) const OPEN: &str = "t.outcome IS NULL";

/// The filter that keeps the threads a number names: those of a space
/// that has a number.
const NUMBERED: &str = "n.space_number IS NOT NULL";

const THREADS: &str = "SELECT t.id,n.space_number,n.number,t.space_id,
        s.record AS space_record,t.opener,t.holder_id,h.record AS holder_record,
        h.number AS holder_number,t.opener_id,o.record AS opener_record,o.number AS opener_number,
        t.outcome,t.outcome_details,t.resolved_by,t.resolved_at,t.severity,t.review_id,t.held,
        t.record,EXISTS (SELECT 1 FROM space_current_thread c
            WHERE c.thread_id=t.id AND c.space_id=t.holder_id) AS working
    FROM thread_states t JOIN threads n ON n.id=t.id LEFT JOIN spaces s ON s.id=t.space_id
        LEFT JOIN spaces h ON h.id=t.holder_id
        LEFT JOIN spaces o ON o.id=t.opener_id";

fn thread(row: &rusqlite::Row<'_>) -> rusqlite::Result<Thread> {
    let stored = row.get::<_, Json<ThreadRecord>>("record")?.into_inner();
    let holder = match row.get::<_, SpaceId>("holder_id")?.unless_root() {
        None => Holder::User,
        Some(id) => Holder::Space(ThreadSpace {
            id,
            name: (shoal_store::space_records::name_if_any(row, "holder_record")?)
                .or(stored.holder_name),
            number: row
                .get::<_, Option<_>>("holder_number")?
                .or(stored.holder_number),
        }),
    };
    let opener_space = match party(row, "opener_id")? {
        None => None,
        Some(id) => Some(ThreadSpace {
            id,
            name: (shoal_store::space_records::name_if_any(row, "opener_record")?)
                .or(stored.opener_name),
            number: row
                .get::<_, Option<_>>("opener_number")?
                .or(stored.opener_number),
        }),
    };
    let resolution = match super::outcomes::read(row)? {
        None => None,
        Some(outcome) => Some(Resolution {
            outcome,
            by: row.get("resolved_by")?,
            by_space: stored.resolver_id.and_then(SpaceId::unless_root),
            resolved_at: row.get("resolved_at")?,
        }),
    };
    let finding = match (row.get("severity")?, row.get("review_id")?) {
        (None, None) => None,
        (severity, review) => Some(Finding {
            severity,
            review,
            reviewer: stored.reviewer,
        }),
    };
    Ok(Thread {
        id: row.get("id")?,
        number: ItemNumber {
            space: row.get("space_number")?,
            item: row.get("number")?,
        },
        space_id: row.get("space_id")?,
        space: match shoal_store::space_records::name_if_any(row, "space_record")? {
            Some(name) => name,
            None => SpaceName::from(row.get::<_, String>("space_id")?),
        },
        kind: stored.kind,
        finding,
        name: stored.name,
        opener: row.get("opener")?,
        opener_space,
        holder,
        created_at: stored.created_at,
        posts: Vec::new(),
        resolution,
        working: row.get("working")?,
        held: row.get("held")?,
        edits: Vec::new(),
    })
}

const POSTS: &str = "SELECT p.id,p.thread_id,p.side,p.sender,p.sender_id,s.record AS sender_record,
        s.number AS sender_number,p.ui,p.answer,p.in_chat,p.forwards,p.alert_id,p.record
    FROM thread_posts p LEFT JOIN spaces s ON s.id=p.sender_id";

/// The space a party column of `row` names; none for the user, whom space 0
/// stands for, and for Shoal.
fn party(row: &rusqlite::Row<'_>, column: &str) -> rusqlite::Result<Option<SpaceId>> {
    Ok(row
        .get::<_, Option<SpaceId>>(column)?
        .and_then(SpaceId::unless_root))
}

/// The ID a party column records for `sender` from `space`: the space's,
/// space 0's for the user, and none for Shoal.
fn party_id(sender: Sender, space: Option<&SpaceId>) -> Option<SpaceId> {
    match sender {
        Sender::User => Some(SpaceId::root()),
        Sender::Space => space.cloned(),
        Sender::Shoal => None,
    }
}

fn post(row: &rusqlite::Row<'_>) -> rusqlite::Result<(i64, Post)> {
    let stored = row.get::<_, Json<PostRecord>>("record")?.into_inner();
    let space = match party(row, "sender_id")? {
        None => None,
        Some(id) => Some(ThreadSpace {
            id,
            name: (shoal_store::space_records::name_if_any(row, "sender_record")?)
                .or(stored.sender_name),
            number: row
                .get::<_, Option<_>>("sender_number")?
                .or(stored.sender_number),
        }),
    };
    let forwarded = stored.forwarded_to.and_then(SpaceId::unless_root);
    let forwarded_to = match (row.get::<_, bool>("forwards")?, forwarded) {
        (false, _) => None,
        (true, None) => Some(Holder::User),
        (true, Some(id)) => Some(Holder::Space(ThreadSpace {
            id,
            name: stored.forwarded_name,
            number: stored.forwarded_number,
        })),
    };
    let post = Post {
        id: row.get("id")?,
        created_at: stored.created_at,
        side: row.get("side")?,
        sender: row.get("sender")?,
        space,
        post: NewPost {
            text: stored.text,
            ui: (row.get::<_, Option<_>>("ui")?).map(post_columns::read_surface),
            answer: (row.get::<_, Option<_>>("answer")?).map(post_columns::read_answer),
        },
        files: Vec::new(),
        code: Vec::new(),
        edits: Vec::new(),
        in_chat: row.get("in_chat")?,
        forwarded_to,
        alert: match (row.get("alert_id")?, stored.alert_seq) {
            (Some(id), Some(seq)) => Some(MarkedAlert { id, seq }),
            _ => None,
        },
    };
    Ok((row.get("thread_id")?, post))
}

/// The threads `filter` keeps, with the parameters `params`, oldest first,
/// each with its posts.
pub(super) fn query(
    db: &Connection,
    filter: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<Thread>> {
    let mut threads = thread_rows(db, filter, params)?;
    let ids: Vec<i64> = threads.iter().map(|thread| thread.id).collect();
    let mut posts = posts_of(db, &ids)?;
    let mut edits = crate::edits::records::entries(db, &ids, &speaking_times(&posts))?;
    for thread in &mut threads {
        thread.posts = posts.remove(&thread.id).unwrap_or_default();
        thread.edits = edits.remove(&thread.id).unwrap_or_default();
    }
    Ok(threads)
}

/// The threads `filter` keeps, with the parameters `params`, oldest first,
/// each with its posts but none of the files, code or edits they point at,
/// nor its own edits: what a decision over whose turn it is reads, which
/// so reads no edit history.
pub(super) fn turns(
    db: &Connection,
    filter: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<Thread>> {
    let mut threads = thread_rows(db, filter, params)?;
    let ids: Vec<i64> = threads.iter().map(|thread| thread.id).collect();
    let mut posts: HashMap<i64, Vec<Post>> = HashMap::new();
    for (thread, post) in post_rows(db, &ids)? {
        posts.entry(thread).or_default().push(post);
    }
    for thread in &mut threads {
        thread.posts = posts.remove(&thread.id).unwrap_or_default();
    }
    Ok(threads)
}

/// The rows of the threads `filter` keeps, with the parameters `params`,
/// oldest first, without their posts and edits.
fn thread_rows(
    db: &Connection,
    filter: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<Thread>> {
    Ok(db
        .prepare(&format!("{THREADS} {filter} ORDER BY t.id"))?
        .query_map(params, thread)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// When each thread's posts that speak were made, by thread, which its
/// edit entries fall between.
fn speaking_times(posts: &HashMap<i64, Vec<Post>>) -> HashMap<i64, Vec<UnixTime>> {
    (posts.iter())
        .map(|(thread, posts)| {
            let speaking = posts.iter().filter(|post| post.speaks());
            (*thread, speaking.map(|post| post.created_at).collect())
        })
        .collect()
}

/// The posts of each of the threads `threads`, oldest first, with the
/// files each sent and the code and edits it points at.
fn posts_of(db: &Connection, threads: &[i64]) -> Result<HashMap<i64, Vec<Post>>> {
    let found = post_rows(db, threads)?;
    let post_ids: Vec<i64> = found.iter().map(|(_, post)| post.id).collect();
    let mut files = post_files::of_posts(db, &post_ids)?;
    let mut code = crate::code::records::of_posts(db, &post_ids)?;
    let mut edits = crate::edits::records::of_posts(db, &post_ids)?;
    let mut posts: HashMap<i64, Vec<Post>> = HashMap::new();
    for (thread, mut post) in found {
        name_forward(db, &mut post)?;
        post.files = files.remove(&post.id).unwrap_or_default();
        post.code = code.remove(&post.id).unwrap_or_default();
        post.edits = edits.remove(&post.id).unwrap_or_default();
        posts.entry(thread).or_default().push(post);
    }
    Ok(posts)
}

/// Name the space a forward `post` passed its thread to as this machine
/// names it now, while it has the space's record.
fn name_forward(db: &Connection, post: &mut Post) -> Result<()> {
    if let Some(Holder::Space(space)) = &mut post.forwarded_to {
        let now = thread_space(db, &space.id)?;
        space.name = now.name.or(space.name.take());
        space.number = now.number.or(space.number);
    }
    Ok(())
}

/// The rows of the posts of the threads `threads`, oldest first, each with
/// its thread's ID, without the files, code and edits they name.
fn post_rows(db: &Connection, threads: &[i64]) -> Result<Vec<(i64, Post)>> {
    Ok(db
        .prepare(&format!(
            "{POSTS} WHERE p.thread_id IN (SELECT value FROM json_each(?1)) ORDER BY p.id"
        ))?
        .query_map([serde_json::to_string(threads)?], post)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The thread `number` names, while its space has that number.
pub(super) fn by_number(db: &Connection, number: ItemNumber) -> Result<Option<Thread>> {
    Ok(query(
        db,
        "WHERE n.space_number=?1 AND n.number=?2",
        params![number.space, number.item],
    )?
    .pop())
}

/// The thread whose record is `id`.
pub(super) fn by_id(db: &Connection, id: i64) -> Result<Option<Thread>> {
    Ok(query(db, "WHERE t.id=?1", [id])?.pop())
}

/// The threads a post of which sent the attached file `file`.
pub(super) fn posting_file(db: &Connection, file: i64) -> Result<Vec<Thread>> {
    let ids = db
        .prepare(
            "SELECT DISTINCT p.thread_id FROM thread_posts p
                JOIN thread_post_files f ON f.post_id=p.id WHERE f.file_id=?1",
        )?
        .query_map([file], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    let threads = ids.into_iter().map(|id| by_id(db, id));
    Ok(threads
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect())
}

/// The thread `item` of the space `space_id`.
pub(super) fn by_item(db: &Connection, space_id: &SpaceId, item: u32) -> Result<Option<Thread>> {
    Ok(query(
        db,
        &format!("WHERE t.space_id=?1 AND n.number=?2 AND {NUMBERED}"),
        params![space_id, item],
    )?
    .pop())
}

/// The thread `number`, refusing a number that names none, or that names
/// an approval request.
pub(super) fn known(db: &Connection, number: ItemNumber) -> Result<Thread> {
    match by_number(db, number)? {
        Some(thread) => Ok(thread),
        None => Err(item_numbers::unknown(db, ItemKind::Thread, number)?),
    }
}

/// The filter on a `thread_posts` row that keeps a forward of the opener's
/// role, whose sender opened the thread before.
const OPENER_FORWARD: &str = "forwards AND side='opener'";

/// The numbered threads `space` takes part in, as the space it is numbered
/// in, its holder, an earlier holder or opener or a space that linked it, or
/// every numbered thread without one, with `state` kept by `kept`.
pub(super) fn of_space(
    db: &Connection,
    space: Option<&SpaceId>,
    kept: &str,
) -> Result<Vec<Thread>> {
    query(
        db,
        &format!(
            "WHERE {NUMBERED} AND {kept} AND (?1 IS NULL OR t.space_id=?1 OR t.holder_id=?1
                OR EXISTS (SELECT 1 FROM thread_holders WHERE thread_id=t.id AND space_id=?1)
                OR EXISTS (SELECT 1 FROM thread_posts
                    WHERE thread_id=t.id AND {OPENER_FORWARD} AND sender_id=?1)
                OR EXISTS (SELECT 1 FROM thread_links WHERE thread_id=t.id AND space_id=?1))"
        ),
        [space],
    )
}

/// Every open thread with a post, oldest first.
pub(super) fn open_with_posts(db: &Connection) -> Result<Vec<Thread>> {
    query(
        db,
        &format!(
            "WHERE {NUMBERED} AND {OPEN}
                AND EXISTS (SELECT 1 FROM thread_posts WHERE thread_id=t.id)"
        ),
        [],
    )
}

/// The spaces that took part in the thread `id` before: every holder it
/// has had, and every space that passed its opener's role on.
pub(super) fn earlier_parties(db: &Connection, id: i64) -> Result<Vec<SpaceId>> {
    Ok(db
        .prepare(&format!(
            "SELECT space_id FROM thread_holders WHERE thread_id=?1
            UNION SELECT sender_id FROM thread_posts
                WHERE thread_id=?1 AND {OPENER_FORWARD} AND sender_id<>?2"
        ))?
        .query_map(params![id, SpaceId::ROOT], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The side of the thread `id` the space `space`, or the user without
/// one, took part on before, which it posts on still: the opener's for one
/// that passed the opener's role on, else the holder's for a space that
/// held it.
pub(super) fn earlier_side(
    db: &Connection,
    id: i64,
    space: Option<&SpaceId>,
) -> Result<Option<Side>> {
    let opened = shoal_store::exists(
        db,
        &format!(
            "SELECT 1 FROM thread_posts WHERE thread_id=?1 AND {OPENER_FORWARD} AND sender_id=?2"
        ),
        params![id, SpaceId::or_root(space)],
    )?;
    let held = shoal_store::exists(
        db,
        "SELECT 1 FROM thread_holders WHERE thread_id=?1 AND space_id=?2",
        params![id, space],
    )?;
    Ok(match (opened, held) {
        (true, _) => Some(Side::Opener),
        (false, true) => Some(Side::Holder),
        (false, false) => None,
    })
}

/// Link the thread `id` for the space `space` while this machine has it,
/// as a participant's post does.
pub(super) fn link_here(tx: &Write<'_>, space: &SpaceId, id: i64) -> Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO thread_links(space_id,thread_id)
            SELECT ?1,?2 WHERE EXISTS (SELECT 1 FROM spaces WHERE id=?1)",
        params![space, id],
    )?;
    Ok(())
}

/// The spaces that linked the thread `id`.
pub(super) fn linkers(db: &Connection, id: i64) -> Result<Vec<SpaceId>> {
    Ok(db
        .prepare("SELECT space_id FROM thread_links WHERE thread_id=?1")?
        .query_map([id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// What a new thread is: its kind and name, who opened it, the space it is
/// numbered in and who holds it, none
/// for the user, a `review` thread's finding, and whether it holds its
/// posts, as a pending review's does. A space it names keeps the number and
/// name it has now, which name it while this machine has no record of it.
pub struct NewThread<'a> {
    pub(super) kind: ThreadKind,
    pub(super) finding: Option<Finding>,
    pub(super) held: bool,
    pub(super) name: &'a str,
    pub(super) opener: Opener<'a>,
    pub(super) space_id: &'a SpaceId,
    pub(super) holder: Option<&'a ThreadSpace>,
}

/// Who opens a new thread: the user, or a space, the one it is numbered in
/// or, for a comment of its review or a reviewer's finding, another one.
#[derive(Clone, Copy)]
pub enum Opener<'a> {
    User,
    Space(&'a ThreadSpace),
}

impl<'a> Opener<'a> {
    fn sender(self) -> Sender {
        match self {
            Self::User => Sender::User,
            Self::Space(_) => Sender::Space,
        }
    }

    fn space(self) -> Option<&'a ThreadSpace> {
        match self {
            Self::Space(space) => Some(space),
            Self::User => None,
        }
    }
}

/// Record `new` under its space's next number; the thread's record ID.
pub(super) fn insert_thread(tx: &Write<'_>, new: &NewThread<'_>) -> Result<i64> {
    let number = item_numbers::next(tx, new.space_id)?;
    let id = insert_thread_rows(tx, new, number)?;
    if let Some(holder) = new.holder {
        add_holder(tx, id, &holder.id)?;
    }
    if !new.held {
        let subject = Subject {
            space_id: new.space_id.clone(),
            number: Some(number),
            name: new.name.to_owned(),
        };
        journal::record(tx, &subject, journal::opened(&subject))?;
    }
    Ok(id)
}

/// Record the rows of `new` as thread `number`: its number in core and its
/// state beside it; the thread's record ID.
fn insert_thread_rows(tx: &Write<'_>, new: &NewThread<'_>, number: ItemNumber) -> Result<i64> {
    let opener = new.opener.space();
    tx.execute(
        "INSERT INTO threads(space_number,number) VALUES (?1,?2)",
        params![number.space, number.item],
    )?;
    let id = tx.last_insert_rowid();
    let stored = StoredThread {
        kind: new.kind,
        name: new.name.to_owned(),
        created_at: UnixTime::now(),
        holder_name: new.holder.and_then(|holder| holder.name.clone()),
        holder_number: new.holder.and_then(|holder| holder.number),
        opener_name: opener.and_then(|opener| opener.name.clone()),
        opener_number: opener.and_then(|opener| opener.number),
        resolver_id: None,
        reviewer: new.finding.is_some_and(|finding| finding.reviewer),
    };
    tx.execute(
        "INSERT INTO thread_states(id,space_id,opener,holder_id,severity,review_id,held,
                opener_id,record)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![
            id,
            new.space_id,
            new.opener.sender(),
            SpaceId::or_root(new.holder.map(|holder| &holder.id)),
            new.finding.and_then(|finding| finding.severity),
            new.finding.and_then(|finding| finding.review),
            new.held,
            party_id(new.opener.sender(), opener.map(|opener| &opener.id)),
            Json::<ThreadRecord>::new(stored)
        ],
    )?;
    Ok(id)
}

/// The thread `id` as its events name it, and whether it holds its posts;
/// none once it is gone.
fn subject(db: &Connection, id: i64) -> Result<Option<(Subject, bool)>> {
    Ok(db
        .query_row(
            "SELECT t.space_id,n.space_number,n.number,t.record,t.held
                FROM thread_states t JOIN threads n ON n.id=t.id WHERE t.id=?1",
            [id],
            |row| {
                let number = (row.get::<_, Option<SpaceNumber>>(1)?)
                    .map(|space| -> rusqlite::Result<_> {
                        Ok(ItemNumber {
                            space,
                            item: row.get(2)?,
                        })
                    })
                    .transpose()?;
                let subject = Subject {
                    space_id: row.get(0)?,
                    number,
                    name: row.get::<_, Json<ThreadRecord>>(3)?.into_inner().name,
                };
                Ok((subject, row.get(4)?))
            },
        )
        .optional()?)
}

/// Who sends a post, from which side, none for a participant, and the
/// space it sends from.
pub(super) struct Author<'a> {
    pub(super) side: Option<Side>,
    pub(super) sender: Sender,
    pub(super) space: Option<&'a ThreadSpace>,
}

/// A post to record in the thread `thread`: `post` with the files `files`
/// and the places in code `code`, in the chat when `in_chat`, or
/// forwarding the thread to `forwards`, `Some(None)` for the user.
pub(super) struct NewRecord<'a> {
    pub(super) thread: i64,
    pub(super) author: Author<'a>,
    pub(super) post: &'a NewPost,
    pub(super) files: &'a [SentFile],
    pub(super) code: &'a [NewCode],
    pub(super) in_chat: bool,
    pub(super) forwards: Option<Option<&'a ThreadSpace>>,
}

/// Record `new` with the files it sent and the code it points at; the
/// post's ID.
pub(super) fn insert_post(tx: &Write<'_>, new: &NewRecord<'_>) -> Result<i64> {
    let post = insert_post_row(tx, new)?;
    if let Some((subject, false)) = subject(tx, new.thread)? {
        let posted = Posted {
            text: &new.post.text,
            sender: new.author.sender,
            space: new.author.space,
            forwards: new.forwards,
        };
        journal::record(tx, &subject, journal::posted(&subject, &posted))?;
    }
    let files: Vec<i64> = new.files.iter().map(|file| file.id).collect();
    post_files::set(tx, post, &files)?;
    for code in new.code {
        crate::code::records::insert(tx, post, code)?;
    }
    Ok(post)
}

/// Record the row of `new`, without the files and code it names; the
/// post's ID.
fn insert_post_row(tx: &Write<'_>, new: &NewRecord<'_>) -> Result<i64> {
    let sender = new.author.space;
    let forwarded_to = new.forwards.flatten();
    let stored = StoredPost {
        created_at: UnixTime::now(),
        text: new.post.text.clone(),
        sender_name: sender.and_then(|space| space.name.clone()),
        sender_number: sender.and_then(|space| space.number),
        forwarded_to: (new.forwards.is_some())
            .then(|| SpaceId::or_root(forwarded_to.map(|space| &space.id))),
        forwarded_name: forwarded_to.and_then(|space| space.name.clone()),
        forwarded_number: forwarded_to.and_then(|space| space.number),
        alert_seq: None,
    };
    tx.execute(
        "INSERT INTO thread_posts(thread_id,side,sender,sender_id,ui,answer,in_chat,forwards,
                record)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![
            new.thread,
            new.author.side,
            new.author.sender,
            party_id(new.author.sender, sender.map(|space| &space.id)),
            (new.post.ui.as_ref()).map(post_columns::surface_column),
            (new.post.answer.as_ref()).map(post_columns::answer_column),
            new.in_chat,
            new.forwards.is_some(),
            Json::<PostRecord>::new(stored)
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

/// Replace the text of the post `post` with `text`.
pub(super) fn replace_text(tx: &Write<'_>, post: i64, text: &str) -> Result<()> {
    let mut stored = stored::post(tx, post)?;
    stored.text = text.to_owned();
    write_post(tx, post, stored)
}

/// Have the post `post` keep `stored` as its record.
fn write_post(tx: &Write<'_>, post: i64, stored: StoredPost) -> Result<()> {
    tx.execute(
        "UPDATE thread_posts SET record=?2 WHERE id=?1",
        params![post, Json::<PostRecord>::new(stored)],
    )?;
    Ok(())
}

/// Delete Shoal's posts in the thread `id` made at `since` or later, as the
/// ones that told its opener a closing did; how many there were.
pub(super) fn drop_shoal_posts_since(
    tx: &Write<'_>,
    id: i64,
    since: Option<UnixTime>,
) -> Result<usize> {
    let Some(since) = since else {
        return Ok(0);
    };
    let shoal_posts: Vec<(i64, UnixTime)> = tx
        .prepare("SELECT id,record FROM thread_posts WHERE thread_id=?1 AND sender='shoal'")?
        .query_map([id], |row| {
            let stored = row.get::<_, Json<PostRecord>>(1)?.into_inner();
            Ok((row.get(0)?, stored.created_at))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let since_then = (shoal_posts.into_iter())
        .filter(|(_, made)| *made >= since)
        .map(|(post, _)| post);
    let mut dropped = 0;
    for post in since_then {
        dropped += tx.execute("DELETE FROM thread_posts WHERE id=?1", [post])?;
    }
    Ok(dropped)
}

/// Record that the alert `alert` carried the post `post`.
pub(super) fn set_alert(tx: &Write<'_>, post: i64, alert: MarkedAlert) -> Result<()> {
    let mut stored = stored::post(tx, post)?;
    stored.alert_seq = Some(alert.seq);
    tx.execute(
        "UPDATE thread_posts SET alert_id=?2,record=?3 WHERE id=?1",
        params![post, alert.id, Json::<PostRecord>::new(stored)],
    )?;
    Ok(())
}

/// Have the posts the alert `from` carried name its new number `to`.
pub fn renumber_alert(tx: &Write<'_>, from: i64, to: i64) -> Result<()> {
    tx.execute(
        "UPDATE thread_posts SET alert_id=?2 WHERE alert_id=?1",
        params![from, to],
    )?;
    Ok(())
}

/// Give the thread `id` to `holder`, none for the user.
pub(super) fn set_holder(tx: &Write<'_>, id: i64, holder: Option<&ThreadSpace>) -> Result<()> {
    let mut stored = stored::read(tx, id)?;
    stored.holder_name = holder.and_then(|holder| holder.name.clone());
    stored.holder_number = holder.and_then(|holder| holder.number);
    tx.execute(
        "UPDATE thread_states SET holder_id=?2,record=?3 WHERE id=?1",
        params![
            id,
            SpaceId::or_root(holder.map(|holder| &holder.id)),
            Json::<ThreadRecord>::new(stored)
        ],
    )?;
    if let Some(holder) = holder {
        add_holder(tx, id, &holder.id)?;
    }
    crate::edits::records::drop_stale_switches(tx, id)
}

/// Give the opener's role in the thread `id` to `opener`, none for the
/// user.
pub(super) fn set_opener(tx: &Write<'_>, id: i64, opener: Option<&ThreadSpace>) -> Result<()> {
    let sender = match opener {
        Some(_) => Sender::Space,
        None => Sender::User,
    };
    let mut stored = stored::read(tx, id)?;
    stored.opener_name = opener.and_then(|opener| opener.name.clone());
    stored.opener_number = opener.and_then(|opener| opener.number);
    tx.execute(
        "UPDATE thread_states SET opener=?2,opener_id=?3,record=?4 WHERE id=?1",
        params![
            id,
            sender,
            SpaceId::or_root(opener.map(|opener| &opener.id)),
            Json::<ThreadRecord>::new(stored)
        ],
    )?;
    Ok(())
}

/// The ID a thread's record keeps as its resolver for `resolution`: the
/// space it names, as for a closing of Shoal's, else space 0's for the
/// user.
fn resolver_id(resolution: &Resolution) -> Option<SpaceId> {
    match &resolution.by_space {
        Some(space) => Some(space.clone()),
        None => party_id(resolution.by, None),
    }
}

fn add_holder(tx: &Write<'_>, id: i64, holder: &SpaceId) -> Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO thread_holders(thread_id,space_id) VALUES (?1,?2)",
        params![id, holder],
    )?;
    Ok(())
}

/// Record `resolution` on the thread `id`, or reopen it without one.
pub(super) fn set_resolution(
    tx: &Write<'_>,
    id: i64,
    resolution: Option<&Resolution>,
) -> Result<()> {
    let before = outcome_of(tx, id)?;
    write_resolution(tx, id, resolution)?;
    let after = resolution.map(|resolution| &resolution.outcome);
    if before.as_ref() != after
        && let Some((subject, false)) = subject(tx, id)?
    {
        journal::record(tx, &subject, journal::resolved(&subject, after))?;
    }
    Ok(())
}

/// Have the row of the thread `id` hold `resolution`, or none.
fn write_resolution(tx: &Write<'_>, id: i64, resolution: Option<&Resolution>) -> Result<()> {
    let (outcome, details) = match resolution {
        Some(resolution) => {
            let (kind, details) = super::outcomes::columns(&resolution.outcome);
            (Some(kind), details)
        }
        None => (None, None),
    };
    let mut stored = stored::read(tx, id)?;
    stored.resolver_id = resolution.and_then(resolver_id);
    tx.execute(
        "UPDATE thread_states SET outcome=?2,outcome_details=?3,resolved_by=?4,resolved_at=?5,
                record=?6
            WHERE id=?1",
        params![
            id,
            outcome,
            details,
            resolution.map(|resolution| resolution.by),
            resolution.map(|resolution| resolution.resolved_at),
            Json::<ThreadRecord>::new(stored)
        ],
    )?;
    crate::edits::records::drop_stale_switches(tx, id)
}

/// The outcome the thread `id` records, none while it is open.
fn outcome_of(db: &Connection, id: i64) -> Result<Option<Outcome>> {
    Ok(db
        .query_row(
            "SELECT outcome,outcome_details FROM thread_states WHERE id=?1",
            [id],
            outcomes::read,
        )
        .optional()?
        .flatten())
}

/// Let the threads `held`, which held their posts, post as any thread
/// does, recording that each opened with the posts it held.
pub(super) fn release(tx: &Write<'_>, held: &[Thread]) -> Result<()> {
    for thread in held {
        tx.execute("UPDATE thread_states SET held=0 WHERE id=?1", [thread.id])?;
        let subject = Subject::of(thread);
        for event in journal::released(&subject, thread) {
            journal::record(tx, &subject, Some(event))?;
        }
    }
    Ok(())
}

/// Link the thread `id` for the space `space`, or unlink it; whether that
/// changed anything.
pub(super) fn set_link(tx: &Write<'_>, space: &SpaceId, id: i64, linked: bool) -> Result<bool> {
    let changed = if linked {
        tx.execute(
            "INSERT OR IGNORE INTO thread_links(space_id,thread_id) VALUES (?1,?2)",
            params![space, id],
        )?
    } else {
        tx.execute(
            "DELETE FROM thread_links WHERE space_id=?1 AND thread_id=?2",
            params![space, id],
        )?
    };
    Ok(changed > 0)
}

/// Refuse `thread` once it takes more than one response carries, which
/// rolls back the post that made it so. It is measured with every space it
/// names at its longest name and number, since a rename or a renumbering
/// of a space it names later changes what it takes, and with its edit
/// entries at their budget, since edits keep coming without a post.
pub(super) fn ensure_fits(thread: &Thread) -> Result<()> {
    let posts = serde_json::to_vec(&at_longest(thread))?.len();
    anyhow::ensure!(
        posts + MAX_ENTRIES_BYTES <= MAX_THREAD_BYTES,
        "thread {} would take more than {MAX_THREAD_BYTES} bytes; open a new thread to go on",
        thread.number
    );
    Ok(())
}

/// `thread` with the names and numbers of the spaces it names, and the
/// alerts of its posts, as long as they get.
fn at_longest(thread: &Thread) -> Thread {
    let name = SpaceName::longest();
    let number = Some(SpaceNumber::new(u32::MAX));
    let longest = |space: &mut ThreadSpace| {
        space.name = Some(name.clone());
        space.number = number;
    };
    let mut thread = thread.clone();
    thread.space = name.clone();
    thread.number.space = SpaceNumber::new(u32::MAX);
    if let Holder::Space(holder) = &mut thread.holder {
        longest(holder);
    }
    thread.edits.clear();
    for post in &mut thread.posts {
        post.space.iter_mut().for_each(longest);
        for diff in &mut post.edits {
            longest(&mut diff.edit.space);
        }
        if let Some(Holder::Space(to)) = &mut post.forwarded_to {
            longest(to);
        }
        post.alert = Some(MarkedAlert {
            id: i64::MAX,
            seq: i64::MAX,
        });
    }
    thread
}

/// Refuse `thread` once it went to another holder than `seen`, the one
/// whose side a caller was checked to post or forward from, which it may
/// have lost meanwhile.
pub(super) fn ensure_held_by(thread: &Thread, seen: &Holder) -> Result<()> {
    let id = |holder: &Holder| holder.space().map(|space| space.id.clone());
    anyhow::ensure!(
        id(&thread.holder) == id(seen),
        "thread {} went to {} meanwhile; act on it again if it is still yours",
        thread.number,
        thread.holder.label()
    );
    Ok(())
}

/// The thread `id` as recorded now, which the caller just changed.
pub(super) fn reread(db: &Connection, id: i64) -> Result<Thread> {
    by_id(db, id)?.context("the thread was deleted meanwhile")
}

/// Renumber the thread `id` as the next item of the space `to`, which it
/// is numbered in from now on, and which opened it if the space it was
/// numbered in did.
pub(super) fn renumber(tx: &Write<'_>, id: i64, to: &SpaceId) -> Result<ItemNumber> {
    let number = item_numbers::next(tx, to)?;
    tx.execute(
        "UPDATE threads SET space_number=?2,number=?3 WHERE id=?1",
        params![id, number.space, number.item],
    )?;
    tx.execute(
        "UPDATE thread_states SET space_id=?2,opener_id=iif(opener_id=space_id,?2,opener_id)
            WHERE id=?1",
        params![id, to],
    )?;
    crate::edits::records::drop_stale_switches(tx, id)?;
    Ok(number)
}

/// Number the threads of the space `id` by `number`, the space's number
/// from now on; 0, a space without one, leaves them unnumbered.
pub fn number_space(tx: &Write<'_>, id: &SpaceId, number: SpaceNumber) -> Result<()> {
    tx.execute(
        "UPDATE threads SET space_number=NULLIF(?2,0)
            WHERE id IN (SELECT id FROM thread_states WHERE space_id=?1)",
        params![id, number],
    )?;
    Ok(())
}

/// Delete the threads of the space `id`, with their posts and the edits
/// made for them, once this machine keeps no record of the space.
pub fn forget_space(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    tx.execute(
        "DELETE FROM threads WHERE id IN (SELECT id FROM thread_states WHERE space_id=?1)",
        [id],
    )?;
    Ok(())
}

/// The space `id` by its number and name while this machine has it.
pub fn thread_space(db: &Connection, id: &SpaceId) -> Result<ThreadSpace> {
    let named: Option<(Option<SpaceNumber>, SpaceName)> = db
        .query_row(
            "SELECT number,record FROM spaces WHERE id=?1",
            [id],
            |row| {
                Ok((
                    row.get(0)?,
                    shoal_store::space_records::name(row, "record")?,
                ))
            },
        )
        .optional()?;
    Ok(match named {
        Some((number, name)) => ThreadSpace {
            id: id.clone(),
            name: Some(name),
            number,
        },
        None => ThreadSpace::here(id.clone()),
    })
}

/// The space `id` as text names it: by its number and name while it has
/// them, else by its ID.
pub(super) fn label(db: &Connection, id: &SpaceId) -> Result<String> {
    Ok(named(db, id)?.unwrap_or_else(|| id.to_string()))
}

/// The space `id` as text names it, by its number and name while it has
/// them, while this machine has its record.
pub(super) fn named(db: &Connection, id: &SpaceId) -> Result<Option<String>> {
    let named: Option<(Option<shoal_ids::space_ids::SpaceNumber>, SpaceName)> = db
        .query_row(
            "SELECT number,record FROM spaces WHERE id=?1",
            [id],
            |row| {
                Ok((
                    row.get(0)?,
                    shoal_store::space_records::name(row, "record")?,
                ))
            },
        )
        .optional()?;
    Ok(named.map(|named| match named {
        (Some(number), name) => shoal_protocol::space_names::label(number, &name),
        (None, name) => name.to_string(),
    }))
}

#[cfg(test)]
mod tests;
