use std::collections::{BTreeSet, HashMap};

use anyhow::{Context as _, Result};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::{
    edits::MAX_ENTRIES_BYTES,
    space_names::SpaceName,
    threads::{
        Finding, Holder, MAX_THREAD_BYTES, NewPost, PartyNumber, Post, PostReaction, Resolution,
        Sender, Side, Thread, ThreadHold, ThreadKeeper, ThreadKind, ThreadSpace,
    },
};
use shoal_store::thread_numbers::{self, ThreadNumber, ThreadNumberWriter};
use shoal_store::{Key, Read, State, Write, kind_ids};

use super::holds::{self, Keeper};
use super::journal::{self, Posted, Subject};
use super::stored::{
    self, StoredParty, StoredPost, StoredReaction, StoredResolution, StoredThread,
};
use super::{lifetime, party_numbers, post_columns, post_files};
use crate::code::NewCode;
use crate::item_numbers::{self, ItemKind, ItemNumber};
use crate::time::UnixTime;
use shoal_protocol::alerts::MarkedAlert;
use shoal_protocol::files::SentFile;
use shoal_protocol::references::{Mention, Reference};

fn numbers(state: &State, ids: &[i64]) -> HashMap<i64, ItemNumber> {
    (ids.iter())
        .filter_map(|id| thread_numbers::get(state, *id))
        .map(|thread| (thread.id, item_number(thread)))
        .collect()
}

/// Space 0 for a thread of a space without a number.
fn item_number(thread: &ThreadNumber) -> ItemNumber {
    ItemNumber {
        space: thread.space_number.unwrap_or(SpaceNumber::new(0)),
        item: thread.number,
    }
}

pub(super) fn is_numbered(thread: &Thread) -> bool {
    thread.number.space != SpaceNumber::new(0)
}

struct Spaces<'a> {
    db: &'a Read<'a>,
    named: HashMap<SpaceId, ThreadSpace>,
}

impl<'a> Spaces<'a> {
    fn new(db: &'a Read<'a>) -> Self {
        Self {
            db,
            named: HashMap::new(),
        }
    }

    fn get(&mut self, id: &SpaceId) -> Result<ThreadSpace> {
        if let Some(named) = self.named.get(id) {
            return Ok(named.clone());
        }
        let named = thread_space(self.db, id)?;
        self.named.insert(id.clone(), named.clone());
        Ok(named)
    }

    fn party(
        &mut self,
        id: &SpaceId,
        name: &Option<SpaceName>,
        number: Option<SpaceNumber>,
    ) -> Result<ThreadSpace> {
        let now = self.get(id)?;
        Ok(ThreadSpace {
            id: id.clone(),
            name: now.name.or_else(|| name.clone()),
            number: now.number.or(number),
        })
    }
}

fn thread(
    state: &State,
    spaces: &mut Spaces<'_>,
    stored: &StoredThread,
    number: ItemNumber,
) -> Result<Thread> {
    let holder = match stored.holder_id.clone().unless_root() {
        None => Holder::User,
        Some(id) => Holder::Space(spaces.party(&id, &stored.holder_name, stored.holder_number)?),
    };
    let opener_space = match stored.opener_id.clone().and_then(SpaceId::unless_root) {
        None => None,
        Some(id) => Some(spaces.party(&id, &stored.opener_name, stored.opener_number)?),
    };
    let resolution = (stored.resolution.as_ref())
        .map(StoredResolution::resolution)
        .transpose()
        .with_context(|| {
            format!(
                "thread {number} has an invalid outcome",
                number = number.thread()
            )
        })?;
    let finding = match (stored.severity, stored.review_id) {
        (None, None) => None,
        (severity, review) => Some(Finding {
            severity,
            review,
            reviewer: stored.reviewer,
        }),
    };
    let space = (spaces.get(&stored.space_id)?.name)
        .unwrap_or_else(|| SpaceName::from(stored.space_id.to_string()));
    let numbers = party_numbers(state, spaces, stored, number)?;
    Ok(Thread {
        id: stored.id,
        number: numbers.first().map_or(number, |party| party.number),
        numbers,
        space_id: stored.space_id.clone(),
        space,
        kind: stored.kind,
        finding,
        name: stored.name.clone(),
        opener: stored.opener,
        opener_space,
        holder,
        created_at: stored.created_at,
        posts: Vec::new(),
        resolution,
        settling: super::settling::shown(state, stored.id)?,
        working: crate::edits::records::works_for(state, &stored.holder_id, stored.id),
        held: stored.held,
        edits: Vec::new(),
        holds: thread_holds(state, spaces, stored.id)?,
    })
}

fn thread_holds(state: &State, spaces: &mut Spaces<'_>, id: i64) -> Result<Vec<ThreadHold>> {
    let mut shown = Vec::new();
    for hold in holds::of_thread(state, id) {
        let keeper = match &hold.keeper {
            Keeper::User => ThreadKeeper::User,
            Keeper::Space { space_id } | Keeper::Elsewhere { space_id } => ThreadKeeper::Space {
                space: spaces.party(space_id, &None, None)?,
            },
            Keeper::Review {
                review_id,
                workspace_id,
            } => ThreadKeeper::Review {
                review: *review_id,
                workspace: spaces.party(workspace_id, &None, None)?,
            },
        };
        shown.push(ThreadHold {
            keeper,
            reason: hold.reason.clone(),
            created_at: hold.created_at,
        });
    }
    Ok(shown)
}

fn party_numbers(
    state: &State,
    spaces: &mut Spaces<'_>,
    stored: &StoredThread,
    number: ItemNumber,
) -> Result<Vec<PartyNumber>> {
    let canonical = (number.space != SpaceNumber::new(0)).then(|| PartyNumber {
        space_id: stored.space_id.clone(),
        number,
    });
    let mut numbers: Vec<PartyNumber> = canonical.into_iter().collect();
    for (space_id, item) in party_numbers::of_thread(state, stored.id) {
        if let Some(space) = spaces.get(&space_id)?.number {
            let number = ItemNumber { space, item };
            numbers.push(PartyNumber { space_id, number });
        }
    }
    Ok(numbers)
}

fn party_id(sender: Sender, space: Option<&SpaceId>) -> Option<SpaceId> {
    match sender {
        Sender::User => Some(SpaceId::root()),
        Sender::Space => space.cloned(),
        Sender::Shoal => None,
    }
}

fn post(spaces: &mut Spaces<'_>, stored: &StoredPost) -> Result<Post> {
    let space = match stored.sender_id.clone().and_then(SpaceId::unless_root) {
        None => None,
        Some(id) => Some(spaces.party(&id, &stored.sender_name, stored.sender_number)?),
    };
    let forwarded = stored.forwarded_to.clone().and_then(SpaceId::unless_root);
    let forwarded_to = match (stored.forwards, forwarded) {
        (false, _) => None,
        (true, None) => Some(Holder::User),
        (true, Some(id)) => Some(Holder::Space(spaces.party(
            &id,
            &stored.forwarded_name,
            stored.forwarded_number,
        )?)),
    };
    let invited = (stored.invited.iter())
        .map(|party| holder(spaces, party))
        .collect::<Result<_>>()?;
    let reactions = (stored.reactions.iter())
        .map(|given| {
            Ok(PostReaction {
                reaction: given.reaction,
                by: holder(spaces, &given.by)?,
            })
        })
        .collect::<Result<_>>()?;
    Ok(Post {
        id: stored.id,
        number: stored.number,
        created_at: stored.created_at,
        amended_at: stored.amended_at,
        side: stored.side,
        sender: stored.sender,
        space,
        post: NewPost {
            text: stored.text.clone(),
            ui: stored.ui.clone().map(post_columns::read_surface),
            answer: stored.answer.clone().map(post_columns::read_answer),
        },
        files: Vec::new(),
        references: (stored.mentions.iter().cloned())
            .map(Reference::Entities)
            .collect(),
        edits: Vec::new(),
        in_chat: stored.in_chat,
        forwarded_to,
        invited,
        reactions,
        alert: match (stored.alert_id, stored.alert_seq) {
            (Some(id), Some(seq)) => Some(MarkedAlert { id, seq }),
            _ => None,
        },
    })
}

fn holder(spaces: &mut Spaces<'_>, party: &StoredParty) -> Result<Holder> {
    Ok(match party.id.clone().unless_root() {
        None => Holder::User,
        Some(id) => Holder::Space(spaces.party(&id, &party.name, party.number)?),
    })
}

pub(super) fn query<'a>(
    read: &Read<'_>,
    selected: impl IntoIterator<Item = &'a StoredThread>,
) -> Result<Vec<Thread>> {
    query_with(read, selected, &mut crate::edits::records::FromLog)
}

fn query_with<'a>(
    read: &Read<'_>,
    selected: impl IntoIterator<Item = &'a StoredThread>,
    bodies: &mut dyn crate::edits::records::Bodies,
) -> Result<Vec<Thread>> {
    let mut threads = turns(read, selected)?;
    let ids: Vec<i64> = threads.iter().map(|thread| thread.id).collect();
    let times = speaking_times(&threads);
    let mut edits = crate::edits::records::entries(read, &ids, &times, bodies)?;
    let post_ids: Vec<i64> = (threads.iter())
        .flat_map(|thread| thread.posts.iter().map(|post| post.id))
        .collect();
    let mut files = post_files::of_posts(read.state(), &post_ids);
    let mut code = crate::code::records::of_posts(read, &post_ids)?;
    let mut pointed = crate::edits::records::of_posts(read, &post_ids, bodies)?;
    for thread in &mut threads {
        for post in &mut thread.posts {
            post.files = files.remove(&post.id).unwrap_or_default();
            let code = code.remove(&post.id).unwrap_or_default();
            post.references
                .extend(code.into_iter().map(Reference::Code));
            post.edits = pointed.remove(&post.id).unwrap_or_default();
        }
        thread.edits = edits.remove(&thread.id).unwrap_or_default();
    }
    Ok(threads)
}

pub(super) fn turns<'a>(
    read: &Read<'_>,
    selected: impl IntoIterator<Item = &'a StoredThread>,
) -> Result<Vec<Thread>> {
    let mut selected: Vec<&StoredThread> = selected.into_iter().collect();
    selected.sort_by_key(|stored| stored.id);
    selected.dedup_by_key(|stored| stored.id);
    let ids: Vec<i64> = selected.iter().map(|stored| stored.id).collect();
    let numbers = numbers(read.state(), &ids);
    let mut spaces = Spaces::new(read);
    let mut threads = Vec::new();
    for stored in selected {
        // A thread whose core row a write deleted has no number left.
        let Some(number) = numbers.get(&stored.id) else {
            continue;
        };
        let mut thread = thread(read.state(), &mut spaces, stored, *number)?;
        for stored in stored::posts(read.state(), stored.id) {
            thread.posts.push(post(&mut spaces, stored)?);
        }
        threads.push(thread);
    }
    Ok(threads)
}

fn speaking_times(threads: &[Thread]) -> HashMap<i64, Vec<UnixTime>> {
    (threads.iter())
        .map(|thread| {
            let speaking = thread.posts.iter().filter(|post| post.speaks());
            (thread.id, speaking.map(|post| post.created_at).collect())
        })
        .collect()
}

pub(super) fn number(state: &State, id: i64) -> Result<ItemNumber> {
    let thread = thread_numbers::get(state, id).context("the thread was deleted meanwhile")?;
    Ok(item_number(thread))
}

pub(super) fn open_with_chat_posts<'a>(state: &'a State, space: &SpaceId) -> Vec<&'a StoredThread> {
    let posted = stored::find_posts(state, &stored::BY_SENDER, &space_key(space));
    let threads = posted
        .filter(|post| post.in_chat)
        .filter_map(|post| stored::get(state, post.thread_id));
    threads.filter(|thread| thread.is_open()).collect()
}

pub(super) fn by_number(read: &Read<'_>, number: ItemNumber) -> Result<Option<Thread>> {
    let opened = thread_numbers::numbered(read.state(), number.space, number.item);
    let id = opened.map(|thread| thread.id).or_else(|| {
        let space = shoal_store::spaces::with_number(read.state(), number.space)?;
        party_numbers::thread_of(read.state(), &space.id, number.item)
    });
    let Some(id) = id else {
        return Ok(None);
    };
    Ok(by_id(read, id)?.map(|thread| Thread { number, ..thread }))
}

pub(super) fn by_id(read: &Read<'_>, id: i64) -> Result<Option<Thread>> {
    Ok(query(read, stored::get(read.state(), id))?.pop())
}

pub(super) fn posting_file(read: &Read<'_>, file: i64) -> Result<Vec<Thread>> {
    let state = read.state();
    let posts = post_files::posts_sending(state, file);
    let threads = (posts.iter())
        .filter_map(|post| stored::post(state, *post).ok())
        .filter_map(|post| stored::get(state, post.thread_id));
    query(read, threads)
}

pub(super) fn by_item(read: &Read<'_>, space_id: &SpaceId, item: u32) -> Result<Option<Thread>> {
    let numbers = numbers(read.state(), &ids_of_space(read.state(), space_id));
    let opened = (numbers.into_iter())
        .find(|(_, number)| number.space != SpaceNumber::new(0) && number.item == item)
        .map(|(id, _)| id);
    let Some(id) = opened.or_else(|| party_numbers::thread_of(read.state(), space_id, item)) else {
        return Ok(None);
    };
    Ok(by_id(read, id)?.map(|thread| thread.read_by(Some(space_id))))
}

pub(super) fn known(read: &Read<'_>, number: ItemNumber) -> Result<Thread> {
    match by_number(read, number)? {
        Some(thread) => Ok(thread),
        None => Err(item_numbers::unknown(read, ItemKind::Thread, number)?),
    }
}

pub(super) fn space_key(id: &SpaceId) -> Key {
    Key::new(id.as_str())
}

fn forwards_opener(post: &StoredPost) -> bool {
    post.forwards && post.side == Some(Side::Opener)
}

pub(super) fn of_space(
    read: &Read<'_>,
    space: Option<&SpaceId>,
    kept: impl Fn(&StoredThread) -> bool,
) -> Result<Vec<Thread>> {
    let state = read.state();
    let selected = stored::all(state).filter(|stored| {
        kept(stored) && space.is_none_or(|space| takes_part(state, stored, space))
    });
    let threads = query(read, selected)?.into_iter();
    let read_by = threads.map(|thread| thread.read_by(space));
    Ok(read_by.filter(is_numbered).collect())
}

fn takes_part(state: &State, stored: &StoredThread, space: &SpaceId) -> bool {
    stored.space_id == *space
        || stored.opener_id.as_ref() == Some(space)
        || stored.holder_id == *space
        || stored::holders(state, stored.id).contains(space)
        || (stored::posts(state, stored.id).iter())
            .any(|post| forwards_opener(post) && post.sender_id.as_ref() == Some(space))
        || stored::linkers(state, stored.id).contains(space)
        || (party_numbers::of_thread(state, stored.id).iter()).any(|(party, _)| party == space)
}

pub(super) fn open_with_posts(read: &Read<'_>) -> Result<Vec<Thread>> {
    let state = read.state();
    let selected = stored::all(state)
        .filter(|stored| stored.is_open() && !stored::posts(state, stored.id).is_empty());
    let threads = query(read, selected)?;
    Ok(threads.into_iter().filter(is_numbered).collect())
}

/// The open threads with posts that the space `id` numbers: those opened
/// in it and those it takes part in under a number of its own, by ID.
pub fn open_numbered_by(read: &Read<'_>, id: &SpaceId) -> Result<Vec<Thread>> {
    let state = read.state();
    let opened = stored::find(state, &stored::THREADS_BY_SPACE, &Key::new(id.as_str()));
    let mut ids: BTreeSet<i64> = opened.map(|stored| stored.id).collect();
    ids.extend(party_numbers::threads_of(state, id));
    let selected = (ids.into_iter())
        .filter_map(|thread| stored::get(state, thread))
        .filter(|stored| stored.is_open() && !stored::posts(state, stored.id).is_empty());
    let threads = query(read, selected)?;
    Ok(threads.into_iter().filter(is_numbered).collect())
}

pub fn shown_ids(state: &State) -> Vec<i64> {
    stored::all(state).map(|stored| stored.id).collect()
}

pub fn shown(
    read: &Read<'_>,
    id: i64,
    bodies: &mut crate::edits::records::EditBodies,
) -> Result<Option<(Thread, Vec<SpaceId>)>> {
    let state = read.state();
    let Some(stored) = stored::get(state, id) else {
        return Ok(None);
    };
    let Some(thread) = query_with(read, [stored], bodies)?
        .pop()
        .filter(is_numbered)
    else {
        return Ok(None);
    };
    Ok(Some((thread, parties(state, stored))))
}

pub(super) fn recipients(state: &State, id: i64) -> Vec<SpaceId> {
    let Some(stored) = stored::get(state, id) else {
        return Vec::new();
    };
    let mut recipients: Vec<SpaceId> = (stored.opener_id.iter().cloned())
        .chain(std::iter::once(stored.holder_id.clone()))
        .chain(stored::linkers(state, id))
        .filter(|space| !space.is_root())
        .collect();
    let mut seen = std::collections::HashSet::new();
    recipients.retain(|space| seen.insert(space.clone()));
    recipients
}

pub fn shown_parties(state: &State, id: i64) -> Vec<SpaceId> {
    stored::get(state, id).map_or_else(Vec::new, |stored| parties(state, stored))
}

fn parties(state: &State, stored: &StoredThread) -> Vec<SpaceId> {
    let mut parties = vec![stored.space_id.clone(), stored.holder_id.clone()];
    parties.extend(stored.opener_id.clone());
    parties.extend(stored::holders(state, stored.id));
    let forwarders = (stored::posts(state, stored.id).into_iter())
        .filter(|post| forwards_opener(post))
        .filter_map(|post| post.sender_id.clone());
    parties.extend(forwarders);
    parties.extend(stored::linkers(state, stored.id));
    parties
        .extend((party_numbers::of_thread(state, stored.id).into_iter()).map(|(party, _)| party));
    let mut seen = std::collections::HashSet::new();
    parties.retain(|party| seen.insert(party.clone()));
    parties
}

pub(super) fn earlier_parties(state: &State, id: i64) -> Vec<SpaceId> {
    let mut parties = stored::holders(state, id);
    let forwarders = (stored::posts(state, id).into_iter())
        .filter(|post| forwards_opener(post))
        .filter_map(|post| post.sender_id.clone())
        .filter(|sender| !sender.is_root());
    for sender in forwarders {
        if !parties.contains(&sender) {
            parties.push(sender);
        }
    }
    parties
}

pub(super) fn earlier_side(state: &State, id: i64, space: Option<&SpaceId>) -> Option<Side> {
    let sender = SpaceId::or_root(space);
    let opened = (stored::posts(state, id).into_iter())
        .any(|post| forwards_opener(post) && post.sender_id.as_ref() == Some(&sender));
    let held = space.is_some_and(|space| stored::holders(state, id).contains(space));
    match (opened, held) {
        (true, _) => Some(Side::Opener),
        (false, true) => Some(Side::Holder),
        (false, false) => None,
    }
}

pub(super) fn link_here(tx: &Write<'_>, space: &SpaceId, id: i64) -> Result<()> {
    if shoal_store::spaces::exists(&tx.state(), space) {
        set_link(tx, space, id, true)?;
    }
    Ok(())
}

pub(super) fn linkers(state: &State, id: i64) -> Vec<SpaceId> {
    stored::linkers(state, id)
}

/// A space it names keeps the number and name it has now, which name it
/// while this machine has no record of it.
pub struct NewThread<'a> {
    pub(super) kind: ThreadKind,
    pub(super) finding: Option<Finding>,
    pub(super) held: bool,
    pub(super) name: &'a str,
    pub(super) opener: Opener<'a>,
    pub(super) space_id: &'a SpaceId,
    pub(super) holder: Option<&'a ThreadSpace>,
}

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

pub(super) fn insert_thread(tx: &Write<'_>, new: &NewThread<'_>) -> Result<i64> {
    let number = item_numbers::next(&tx.read(), new.space_id)?;
    let id = insert_thread_records(tx, new, number)?;
    if let Some(opener) = new.opener.space() {
        party_numbers::join(tx, id, &opener.id)?;
    }
    if let Some(holder) = new.holder {
        stored::add_holder(tx, id, &holder.id);
        party_numbers::join(tx, id, &holder.id)?;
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

fn insert_thread_records(tx: &Write<'_>, new: &NewThread<'_>, number: ItemNumber) -> Result<i64> {
    let opener = new.opener.space();
    let id = put_number(tx, number);
    let thread = StoredThread {
        id,
        space_id: new.space_id.clone(),
        kind: new.kind,
        name: new.name.to_owned(),
        created_at: UnixTime::now(),
        opener: new.opener.sender(),
        opener_id: party_id(new.opener.sender(), opener.map(|opener| &opener.id)),
        opener_name: opener.and_then(|opener| opener.name.clone()),
        opener_number: opener.and_then(|opener| opener.number),
        holder_id: SpaceId::or_root(new.holder.map(|holder| &holder.id)),
        holder_name: new.holder.and_then(|holder| holder.name.clone()),
        holder_number: new.holder.and_then(|holder| holder.number),
        held: new.held,
        severity: new.finding.and_then(|finding| finding.severity),
        review_id: new.finding.and_then(|finding| finding.review),
        resolution: None,
        reviewer: new.finding.is_some_and(|finding| finding.reviewer),
    };
    let keeper = thread.review_keeper();
    stored::put(tx, thread);
    if let Some(keeper) = keeper {
        holds::place(tx, id, keeper, None);
    }
    Ok(id)
}

fn subject(read: &Read<'_>, id: i64) -> Result<Option<(Subject, bool)>> {
    let Some(stored) = stored::get(read.state(), id) else {
        return Ok(None);
    };
    let number = numbers(read.state(), &[id]).remove(&id);
    let subject = Subject {
        space_id: stored.space_id.clone(),
        number: number.filter(|number| number.space != SpaceNumber::new(0)),
        name: stored.name.clone(),
    };
    Ok(Some((subject, stored.held)))
}

pub(super) struct Author<'a> {
    pub(super) side: Option<Side>,
    pub(super) sender: Sender,
    pub(super) space: Option<&'a ThreadSpace>,
}

/// `forwards` is `Some(None)` for a forward to the user.
pub(super) struct NewRecord<'a> {
    pub(super) thread: i64,
    pub(super) author: Author<'a>,
    pub(super) post: &'a NewPost,
    pub(super) files: &'a [SentFile],
    pub(super) code: &'a [NewCode],
    pub(super) mentions: &'a [Mention],
    pub(super) in_chat: bool,
    pub(super) forwards: Option<Option<&'a ThreadSpace>>,
    pub(super) invited: &'a [Holder],
}

pub(super) fn insert_post(tx: &Write<'_>, new: &NewRecord<'_>) -> Result<i64> {
    let post = insert_post_record(tx, new);
    if let Some((subject, false)) = subject(&tx.read(), new.thread)? {
        let posted = Posted {
            text: &new.post.text,
            sender: new.author.sender,
            space: new.author.space,
            forwards: new.forwards,
        };
        journal::record(tx, &subject, journal::posted(&subject, &posted))?;
    }
    let files: Vec<i64> = new.files.iter().map(|file| file.id).collect();
    post_files::set(tx, post, &files);
    for code in new.code {
        crate::code::records::insert(tx, post, code);
    }
    Ok(post)
}

fn insert_post_record(tx: &Write<'_>, new: &NewRecord<'_>) -> i64 {
    let id = stored::next_post_id(tx);
    let number = stored::next_post_number(&tx.state(), new.thread);
    let sender = new.author.space;
    let forwarded_to = new.forwards.flatten();
    stored::put_post(
        tx,
        StoredPost {
            id,
            thread_id: new.thread,
            number,
            created_at: UnixTime::now(),
            amended_at: None,
            side: new.author.side,
            sender: new.author.sender,
            sender_id: party_id(new.author.sender, sender.map(|space| &space.id)),
            sender_name: sender.and_then(|space| space.name.clone()),
            sender_number: sender.and_then(|space| space.number),
            text: new.post.text.clone(),
            mentions: new.mentions.to_vec(),
            ui: (new.post.ui.as_ref()).map(post_columns::stored_surface),
            answer: (new.post.answer.as_ref()).map(post_columns::stored_answer),
            in_chat: new.in_chat,
            forwards: new.forwards.is_some(),
            forwarded_to: (new.forwards.is_some())
                .then(|| SpaceId::or_root(forwarded_to.map(|space| &space.id))),
            forwarded_name: forwarded_to.and_then(|space| space.name.clone()),
            forwarded_number: forwarded_to.and_then(|space| space.number),
            invited: new.invited.iter().map(stored_party).collect(),
            reactions: Vec::new(),
            alert_id: None,
            alert_seq: None,
        },
    );
    id
}

pub(super) fn stored_party(party: &Holder) -> StoredParty {
    let space = party.space();
    StoredParty {
        id: SpaceId::or_root(space.map(|space| &space.id)),
        name: space.and_then(|space| space.name.clone()),
        number: space.and_then(|space| space.number),
    }
}

pub(super) fn replace_text(tx: &Write<'_>, post: i64, text: &str) -> Result<()> {
    let stored = stored::post(&tx.state(), post)?;
    stored::put_post(
        tx,
        StoredPost {
            text: text.to_owned(),
            ..stored
        },
    );
    Ok(())
}

/// Replace the text of the post `post` as its writer amends it at `at`.
pub(super) fn amend_text(
    tx: &Write<'_>,
    post: i64,
    text: &str,
    mentions: &[Mention],
    at: UnixTime,
) -> Result<()> {
    let stored = stored::post(&tx.state(), post)?;
    stored::put_post(
        tx,
        StoredPost {
            text: text.to_owned(),
            mentions: mentions.to_vec(),
            amended_at: Some(at),
            ..stored
        },
    );
    Ok(())
}

pub(super) fn set_reactions(
    tx: &Write<'_>,
    post: i64,
    reactions: Vec<StoredReaction>,
) -> Result<()> {
    let stored = stored::post(&tx.state(), post)?;
    stored::put_post(
        tx,
        StoredPost {
            reactions,
            ..stored
        },
    );
    Ok(())
}

/// Returns how many it deleted.
pub(super) fn drop_shoal_posts_since(
    tx: &Write<'_>,
    id: i64,
    since: Option<UnixTime>,
) -> Result<usize> {
    let Some(since) = since else {
        return Ok(0);
    };
    let state = tx.state();
    let since_then = (stored::posts(&state, id).into_iter())
        .filter(|post| post.sender == Sender::Shoal && post.created_at >= since);
    let mut dropped = 0;
    for post in since_then {
        dropped += usize::from(stored::remove_post(tx, post.id));
    }
    Ok(dropped)
}

pub(super) fn set_alert(tx: &Write<'_>, post: i64, alert: MarkedAlert) -> Result<()> {
    let stored = stored::post(&tx.state(), post)?;
    stored::put_post(
        tx,
        StoredPost {
            alert_id: Some(alert.id),
            alert_seq: Some(alert.seq),
            ..stored
        },
    );
    Ok(())
}

pub fn renumber_alert(tx: &Write<'_>, from: i64, to: i64) -> Result<()> {
    let state = tx.state();
    let carried = stored::find_posts(&state, &stored::BY_ALERT, &Key::new(from.to_string()));
    for post in carried {
        let renumbered = StoredPost {
            alert_id: Some(to),
            ..post.clone()
        };
        stored::put_post(tx, renumbered);
    }
    Ok(())
}

/// A holder of none is the user.
pub(super) fn set_holder(tx: &Write<'_>, id: i64, holder: Option<&ThreadSpace>) -> Result<()> {
    let thread = stored::read(&tx.state(), id)?;
    stored::put(
        tx,
        StoredThread {
            holder_id: SpaceId::or_root(holder.map(|holder| &holder.id)),
            holder_name: holder.and_then(|holder| holder.name.clone()),
            holder_number: holder.and_then(|holder| holder.number),
            ..thread
        },
    );
    if let Some(holder) = holder {
        stored::add_holder(tx, id, &holder.id);
        party_numbers::join(tx, id, &holder.id)?;
    }
    crate::edits::records::drop_stale_switches(tx, id)
}

pub(super) fn set_opener(tx: &Write<'_>, id: i64, opener: Option<&ThreadSpace>) -> Result<()> {
    let sender = match opener {
        Some(_) => Sender::Space,
        None => Sender::User,
    };
    let thread = stored::read(&tx.state(), id)?;
    stored::put(
        tx,
        StoredThread {
            opener: sender,
            opener_id: Some(SpaceId::or_root(opener.map(|opener| &opener.id))),
            opener_name: opener.and_then(|opener| opener.name.clone()),
            opener_number: opener.and_then(|opener| opener.number),
            ..thread
        },
    );
    match opener {
        Some(opener) => party_numbers::join(tx, id, &opener.id),
        None => Ok(()),
    }
}

fn resolver_id(resolution: &Resolution) -> Option<SpaceId> {
    match &resolution.by_space {
        Some(space) => Some(space.clone()),
        None => party_id(resolution.by, None),
    }
}

pub(super) fn set_resolution(
    tx: &Write<'_>,
    id: i64,
    resolution: Option<&Resolution>,
) -> Result<()> {
    let thread = stored::read(&tx.state(), id)?;
    let before = (thread.resolution.as_ref())
        .map(StoredResolution::resolution)
        .transpose()?
        .map(|resolution| resolution.outcome);
    let resolved = StoredThread {
        resolution: resolution
            .map(|resolution| StoredResolution::of(resolution, resolver_id(resolution))),
        ..thread
    };
    stored::put(tx, resolved);
    super::settling::clear(tx, id);
    crate::edits::records::drop_stale_switches(tx, id)?;
    let after = resolution.map(|resolution| &resolution.outcome);
    if before.as_ref() != after
        && let Some((subject, false)) = subject(&tx.read(), id)?
    {
        journal::record(tx, &subject, journal::resolved(&subject, after))?;
    }
    Ok(())
}

pub(super) fn release(tx: &Write<'_>, held: &[Thread]) -> Result<()> {
    for thread in held {
        let stored = stored::read(&tx.state(), thread.id)?;
        stored::put(
            tx,
            StoredThread {
                held: false,
                ..stored
            },
        );
        let subject = Subject::of(thread);
        for event in journal::released(&subject, thread) {
            journal::record(tx, &subject, Some(event))?;
        }
    }
    Ok(())
}

/// Returns whether that changed anything.
pub(super) fn set_link(tx: &Write<'_>, space: &SpaceId, id: i64, linked: bool) -> Result<bool> {
    if linked {
        party_numbers::join(tx, id, space)?;
    }
    Ok(stored::set_link(tx, space, id, linked))
}

/// Refusing rolls back the post that made the thread too large. It is
/// measured with every space it names at its longest name and number, since
/// a rename or a renumbering of a space it names later changes what it
/// takes, and with its edit entries at their budget, since edits keep
/// coming without a post.
pub(super) fn ensure_fits(thread: &Thread) -> Result<()> {
    let posts = serde_json::to_vec(&at_longest(thread))?.len();
    anyhow::ensure!(
        posts + MAX_ENTRIES_BYTES <= MAX_THREAD_BYTES,
        "thread {} would take more than {MAX_THREAD_BYTES} bytes; open a new thread to go on",
        thread.number.thread()
    );
    Ok(())
}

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

pub(super) fn ensure_held_by(thread: &Thread, seen: &Holder) -> Result<()> {
    let id = |holder: &Holder| holder.space().map(|space| space.id.clone());
    anyhow::ensure!(
        id(&thread.holder) == id(seen),
        "thread {} went to {} meanwhile; act on it again if it is still yours",
        thread.number.thread(),
        thread.holder.label()
    );
    Ok(())
}

pub(super) fn reread(tx: &Write<'_>, id: i64) -> Result<Thread> {
    by_id(&tx.read(), id)?.context("the thread was deleted meanwhile")
}

pub(super) fn renumber(tx: &Write<'_>, id: i64, to: &SpaceId) -> Result<ItemNumber> {
    let number = match party_numbers::take(tx, id, to) {
        Some(item) => ItemNumber {
            space: item_numbers::space_number(&tx.read(), to)?,
            item,
        },
        None => item_numbers::next(&tx.read(), to)?,
    };
    tx.put(
        &ThreadNumberWriter::new(),
        ThreadNumber {
            id,
            space_number: Some(number.space),
            number: number.item,
        },
    );
    let thread = stored::read(&tx.state(), id)?;
    let opened_here = thread.opener_id.as_ref() == Some(&thread.space_id);
    stored::put(
        tx,
        StoredThread {
            opener_id: match opened_here {
                true => Some(to.clone()),
                false => thread.opener_id.clone(),
            },
            space_id: to.clone(),
            ..thread
        },
    );
    crate::edits::records::drop_stale_switches(tx, id)?;
    Ok(number)
}

/// 0, a space without a number, leaves them unnumbered.
pub fn number_space(tx: &Write<'_>, id: &SpaceId, number: SpaceNumber) -> Result<()> {
    let state = tx.state();
    for thread in ids_of_space(&state, id) {
        let numbered =
            thread_numbers::get(&state, thread).context("a thread's record outlived its number")?;
        tx.put(
            &ThreadNumberWriter::new(),
            ThreadNumber {
                space_number: (number != SpaceNumber::new(0)).then_some(number),
                ..numbered.clone()
            },
        );
    }
    Ok(())
}

pub(super) fn ids_of_space(state: &State, id: &SpaceId) -> Vec<i64> {
    (stored::find(state, &stored::THREADS_BY_SPACE, &space_key(id)))
        .map(|thread| thread.id)
        .collect()
}

pub fn forget_space(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    let state = tx.state();
    let mut touched = ids_of_space(&state, id);
    touched.extend(party_numbers::threads_of(&state, id));
    party_numbers::forget_space(tx, id);
    holds::forget_space(tx, id);
    let state = tx.state();
    let ended: Vec<i64> = (touched.into_iter())
        .filter(|thread| lifetime::ends(&state, *thread, id))
        .collect();
    delete(tx, &ended)
}

/// A space of another machine is left out, since its machine guards its
/// removal.
pub(super) fn opener_here<'a>(state: &State, thread: &'a Thread) -> Option<&'a SpaceId> {
    (thread.opener_id()).filter(|opener| shoal_store::spaces::exists(state, opener))
}

/// The thread's other records go with it as the transaction commits.
/// Its state goes at once, so the rest of the transaction finds no thread
/// without a number.
pub(crate) fn delete(tx: &Write<'_>, ids: &[i64]) -> Result<()> {
    for id in ids {
        tx.remove(&ThreadNumberWriter::new(), &thread_numbers::key(*id));
        stored::remove(tx, *id);
    }
    Ok(())
}

fn put_number(tx: &Write<'_>, number: ItemNumber) -> i64 {
    let writer = ThreadNumberWriter::new();
    let id = kind_ids::next(tx, &writer);
    let numbered = ThreadNumber {
        id,
        space_number: Some(number.space),
        number: number.item,
    };
    tx.put(&writer, numbered);
    id
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn seed(
    tx: &Write<'_>,
    space: &SpaceId,
    holder: &SpaceId,
    number: ItemNumber,
) -> Result<i64> {
    let id = put_number(tx, number);
    stored::put(
        tx,
        StoredThread {
            id,
            space_id: space.clone(),
            kind: ThreadKind::Question,
            name: "Which?".into(),
            created_at: UnixTime::from_seconds(1),
            opener: Sender::Space,
            opener_id: Some(space.clone()),
            opener_name: None,
            opener_number: None,
            holder_id: holder.clone(),
            holder_name: None,
            holder_number: None,
            held: false,
            severity: None,
            review_id: None,
            resolution: None,
            reviewer: false,
        },
    );
    stored::add_holder(tx, id, holder);
    Ok(id)
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn numbers_of_space(read: &Read<'_>, id: &SpaceId) -> Result<Vec<Option<u32>>> {
    let ids = ids_of_space(read.state(), id);
    let numbers = numbers(read.state(), &ids);
    Ok((ids.iter())
        .map(|id| {
            numbers
                .get(id)
                .map(|number| number.space.get())
                .filter(|space| *space != 0)
        })
        .collect())
}

#[cfg(test)]
pub(crate) fn give_to_user(tx: &Write<'_>, id: i64) -> Result<()> {
    let thread = stored::read(&tx.state(), id)?;
    let root = SpaceId::root();
    stored::put(
        tx,
        StoredThread {
            space_id: root.clone(),
            holder_id: root,
            ..thread
        },
    );
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn give_to(tx: &Write<'_>, number: ItemNumber, space: &SpaceId) -> Result<()> {
    let state = tx.state();
    let id = thread_numbers::numbered(&state, number.space, number.item).map(|thread| thread.id);
    let Some(thread) = id.and_then(|id| stored::get(&state, id).cloned()) else {
        return Ok(());
    };
    stored::put(
        tx,
        StoredThread {
            space_id: space.clone(),
            opener_id: Some(space.clone()),
            ..thread
        },
    );
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn seed_post(tx: &Write<'_>, thread: i64, space: &SpaceId) -> Result<i64> {
    let post = NewPost {
        text: "Here".into(),
        ..NewPost::default()
    };
    let new = NewRecord {
        thread,
        author: Author {
            side: Some(Side::Opener),
            sender: Sender::Space,
            space: Some(&ThreadSpace::here(space.clone())),
        },
        post: &post,
        files: &[],
        code: &[],
        mentions: &[],
        in_chat: false,
        forwards: None,
        invited: &[],
    };
    insert_post(tx, &new)
}

pub fn thread_space(db: &Read<'_>, id: &SpaceId) -> Result<ThreadSpace> {
    Ok(match shoal_store::spaces::named(db.state(), id) {
        Some(named) => ThreadSpace {
            id: id.clone(),
            name: Some(named.name),
            number: named.number,
        },
        None => ThreadSpace::here(id.clone()),
    })
}

pub(super) fn label(db: &Read<'_>, id: &SpaceId) -> Result<String> {
    Ok(named(db, id)?.unwrap_or_else(|| id.to_string()))
}

pub(super) fn named(db: &Read<'_>, id: &SpaceId) -> Result<Option<String>> {
    let named = shoal_store::spaces::named(db.state(), id);
    Ok(named.map(|named| match named.number {
        Some(number) => shoal_protocol::space_names::label(number, &named.name),
        None => named.name.to_string(),
    }))
}

#[cfg(test)]
mod tests;
