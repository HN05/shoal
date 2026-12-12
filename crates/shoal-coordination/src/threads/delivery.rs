//! How a thread's posts, forwards and resolutions reach the parties. Every
//! alert about a thread names it as its subject, so withdrawing the thread
//! takes back those still unread.
use crate::{Coordination, daemon::Daemon};
use shoal_store::{State, Write};

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    edits::EditSize,
    space_names::SpaceName,
    threads::{Holder, Post, Sender, Side, Thread, ThreadKind, ThreadSpace},
};

use crate::{
    alerts::{About, AlertKind, NewAlert},
    daemon::{PassedUp, Records},
    follow_ups::{FollowUp, FollowUps},
    notifications,
};
use shoal_daemon_base::signals::Wake;

/// Whom an alert about a thread goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Party {
    User,
    Space(SpaceId),
}

impl Party {
    /// The party the space `id` stands for: the user for space 0.
    pub(super) fn of_space(id: SpaceId) -> Self {
        match id.unless_root() {
            Some(id) => Self::Space(id),
            None => Self::User,
        }
    }

    /// The party `holder` is.
    pub(super) fn of_holder(holder: &Holder) -> Self {
        match holder {
            Holder::User => Self::User,
            Holder::Space(space) => Self::Space(space.id.clone()),
        }
    }

    /// The space it is, none for the user.
    fn space(&self) -> Option<&SpaceId> {
        match self {
            Self::Space(id) => Some(id),
            Self::User => None,
        }
    }

    /// The party on `side` of `thread`; none for Shoal.
    pub(super) fn of(thread: &Thread, side: Side) -> Option<Self> {
        match (side, thread.opener, &thread.holder) {
            (Side::Holder, _, Holder::User) => Some(Self::User),
            (Side::Holder, _, Holder::Space(holder)) => Some(Self::Space(holder.id.clone())),
            (Side::Opener, Sender::User, _) => Some(Self::User),
            (Side::Opener, Sender::Space, _) => thread.opener_id().cloned().map(Self::Space),
            (Side::Opener, Sender::Shoal, _) => None,
        }
    }

    /// Who sent `post`: its space, or the user; none for Shoal.
    pub(super) fn sender(post: &Post) -> Option<Self> {
        match (&post.space, post.sender) {
            (Some(space), _) => Some(Self::Space(space.id.clone())),
            (None, Sender::User) => Some(Self::User),
            (None, Sender::Space | Sender::Shoal) => None,
        }
    }
}

/// An alert for a space on another machine, which goes up there from the
/// space a thread is numbered in.
#[derive(Debug, PartialEq)]
pub struct Elsewhere {
    pub(super) to: SpaceId,
    from: SpaceId,
    name: SpaceName,
    kind: AlertKind,
    /// The line the user reads should no agent there take it.
    message: String,
    /// The text the agent that takes it reads, as an agent here would.
    agent: String,
    files: Vec<shoal_protocol::files::SentFile>,
}

/// `thread` as `reader` numbers it, canonically for none.
pub(super) fn read_by(thread: &Thread, reader: Option<&Party>) -> Thread {
    thread.clone().read_by(reader.and_then(Party::space))
}

/// The subject that names `thread` on its alerts.
pub(super) fn subject(thread: &Thread) -> String {
    format!("thread/{}", thread.id)
}

/// An alert of `kind` about `thread` with `message`, sent by `post`'s
/// sender, or by Shoal without a post.
fn alert(thread: &Thread, post: Option<&Post>, kind: AlertKind, message: String) -> NewAlert {
    let (sender, about) = match post.map(|post| (post.sender, &post.space)) {
        Some((sender, Some(space))) => (
            sender,
            About::space(space.name.as_ref().unwrap_or(&thread.space), &space.id),
        ),
        Some((sender, None)) => (sender, About::default()),
        None => (Sender::Shoal, About::default()),
    };
    let alert = NewAlert {
        sender,
        about: About {
            subject: Some(subject(thread)),
            ..about
        },
        ..NewAlert::shoal(kind, About::default(), message)
    };
    alert.with_files(post.map_or(&[], |post| &post.files))
}

/// Deliver `message` of `kind` about `thread` from `post` to `party`, the
/// user in one line, in the caller's transaction; the alert's ID, none for
/// a space on another machine or a thread that holds its posts. A space
/// that takes no alert, as while it is being removed, is skipped and
/// logged. Adds what follows the alert to `follow_ups`.
pub(super) fn deliver(
    tx: &Write<'_>,
    outside: &dyn Records,
    thread: &Thread,
    post: Option<&Post>,
    to: &Party,
    texts: Texts,
    follow_ups: &mut FollowUps,
) -> Result<Option<i64>> {
    if thread.held {
        return Ok(None);
    }
    match to {
        Party::User => {
            let alert = alert(thread, post, texts.kind, texts.user);
            let recorded = notifications::insert(tx, &alert)?;
            if recorded.new {
                follow_ups.alert_user();
            }
            Ok(Some(recorded.id))
        }
        Party::Space(id) if !here(&tx.state(), id) => {
            let alert = alert(thread, post, texts.kind, texts.user);
            follow_ups.add(FollowUp::PassUp(Elsewhere {
                to: id.clone(),
                from: thread.space_id.clone(),
                name: thread.space.clone(),
                kind: alert.kind,
                message: alert.message,
                agent: texts.agent,
                files: post.map(|post| post.files.clone()).unwrap_or_default(),
            }));
            Ok(None)
        }
        Party::Space(id) => {
            let alert = alert(thread, post, texts.kind, texts.agent);
            match outside.alerts().queue_alert_in(tx, id, &alert) {
                Ok(queued) => {
                    if queued.new {
                        follow_ups.add_wake(Wake::Messages);
                    }
                    Ok(Some(queued.id))
                }
                Err(error) => {
                    crate::log!(
                        "thread {} not delivered to {id}: {error:#}",
                        thread.number.thread()
                    );
                    Ok(None)
                }
            }
        }
    }
}

/// Whether the space `id` is this machine's.
fn here(state: &State, id: &SpaceId) -> bool {
    shoal_store::spaces::exists(state, id)
}

/// Take back the unread alerts about `thread` that `party` has; whether
/// there were any.
pub(super) fn retract(tx: &Write<'_>, thread: &Thread, party: &Party) -> Result<bool> {
    let recipient = match party {
        Party::User => None,
        Party::Space(id) => Some(id),
    };
    Ok(shoal_daemon_base::alerts::retract_unread_about(
        tx,
        &subject(thread),
        recipient,
    ))
}

/// What an alert of `kind` says to an agent and, in one line, to the user.
pub(super) struct Texts {
    pub(super) kind: AlertKind,
    pub(super) agent: String,
    pub(super) user: String,
}

impl Texts {
    /// `post`, the latest in `thread`, for the party on `to`, who answers
    /// it.
    pub(super) fn post(thread: &Thread, post: &Post, to: Side) -> Self {
        let reader = Party::of(thread, to);
        let thread = &read_by(thread, reader.as_ref());
        let number = thread.number;
        let mut agent = format!(
            "Thread {number} ({}), {}:",
            thread.one_line(),
            post.author(),
            number = number.thread()
        );
        if post.post.text.contains('\n') {
            agent.push('\n');
        } else {
            agent.push(' ');
        }
        agent.push_str(&post.post.text);
        agent.push_str(&indented(thread.shown_lines(post)));
        agent.push_str(&code_lines(post, reader.as_ref()));
        let actions = thread.action_lines(post);
        let mut tail = String::new();
        let edited = edits_since(thread, post);
        if let Some((size, command)) = &edited {
            tail.push_str(&format!("\nEdits for it since then: {size} (`{command}`)"));
        }
        tail.push_str(&format!("\n{}", hint(thread, to)));
        tail.push_str(&switch_reminder(thread, reader.as_ref()));
        Self {
            kind: AlertKind::ThreadPosted,
            agent: fitted(thread, agent, actions, &tail),
            user: match edited {
                Some((size, _)) => shoal_text::cut_bytes(
                    format!("{} [{size}]", thread.notice()),
                    crate::validate::MAX_MESSAGE_LEN,
                ),
                None => thread.notice(),
            },
        }
    }

    /// `post` in `thread`, for the space `linker` that linked it.
    pub(super) fn linked(thread: &Thread, post: &Post, linker: &Party) -> Self {
        let thread = &read_by(thread, Some(linker));
        let text = format!(
            "Thread {} ({}), which you linked, {}: {}",
            thread.number.thread(),
            thread.one_line(),
            post.author(),
            post.post.text
        );
        let agent = format!("{text}{}", code_lines(post, Some(linker)));
        Self {
            kind: AlertKind::ThreadPosted,
            user: shoal_text::cut_bytes(
                text.replace(['\n', '\t'], " "),
                crate::validate::MAX_MESSAGE_LEN,
            ),
            agent: shoal_text::cut_bytes(agent, crate::validate::MAX_AGENT_MESSAGE_LEN),
        }
    }

    /// `thread`, which `forward` gave the new party on `side`, with what it
    /// says.
    pub(super) fn forwarded(thread: &Thread, forward: &Post, side: Side) -> Self {
        let reader = Party::of(thread, side);
        let thread = &read_by(thread, reader.as_ref());
        let number = thread.number;
        let note = match forward.post.text.as_str() {
            "" => String::new(),
            note => format!(": {note}"),
        };
        let heading = format!(
            "Thread {number} ({}) came to you from {}{note}",
            thread.one_line(),
            forward.author(),
            number = number.thread()
        );
        let mut agent = format!("{heading}\nIt reads:");
        for post in thread.posts.iter().filter(|post| post.speaks()) {
            agent.push_str(&format!("\n{}: {}", post.author(), post.post.text));
            agent.push_str(&indented(thread.shown_lines(post)));
            agent.push_str(&code_lines(post, reader.as_ref()));
        }
        let answered = thread.offer_to(side);
        let actions = answered.map_or_else(Vec::new, |post| thread.action_lines(post));
        let tail = format!("\n{}", hint(thread, side));
        Self {
            kind: AlertKind::ThreadForwarded,
            user: shoal_text::cut_bytes(
                format!(
                    "{} (shoal view {number})",
                    heading.replace('\n', " "),
                    number = number.thread()
                ),
                crate::validate::MAX_MESSAGE_LEN,
            ),
            agent: fitted(thread, agent, actions, &tail),
        }
    }

    /// `thread`, into which `invite` brought `reader`, with what it says.
    pub(super) fn invited(
        thread: &Thread,
        invite: &Post,
        note: Option<&str>,
        reader: &Party,
    ) -> Self {
        let thread = &read_by(thread, Some(reader));
        let number = thread.number.thread();
        let note = note.map_or_else(String::new, |note| format!(": {note}"));
        let heading = format!(
            "{} invited you into thread {number} ({}){note}",
            invite.author(),
            thread.one_line(),
        );
        let mut agent = format!("{heading}\nIt reads:");
        let spoken = thread
            .posts
            .iter()
            .filter(|post| post.speaks() && post.id != invite.id);
        for post in spoken {
            agent.push_str(&format!("\n{}: {}", post.author(), post.post.text));
            agent.push_str(&indented(thread.shown_lines(post)));
            agent.push_str(&code_lines(post, Some(reader)));
        }
        let tail = format!(
            "\nYou take part in it as a participant: post with `shoal send {number} \"<text>\"`, \
             or leave it with `shoal unlink {number}`."
        );
        Self {
            kind: AlertKind::ThreadInvited,
            user: shoal_text::cut_bytes(
                format!("{} (shoal view {number})", heading.replace('\n', " ")),
                crate::validate::MAX_MESSAGE_LEN,
            ),
            agent: fitted(thread, agent, Vec::new(), &tail),
        }
    }

    /// `thread`, resolved as it is now, or reopened, by `by`, for `reader`.
    pub(super) fn resolved(thread: &Thread, by: &str, reader: &Party) -> Self {
        let thread = &read_by(thread, Some(reader));
        let text = match &thread.resolution {
            Some(resolution) => format!(
                "Thread {} ({}) was {} by {by}.",
                thread.number.thread(),
                thread.one_line(),
                resolution.outcome.describe()
            ),
            None => format!(
                "Thread {} ({}) is open again; {by} reopened it.",
                thread.number.thread(),
                thread.one_line()
            ),
        };
        Self::notice(text)
    }

    /// A notice about a thread, the same for an agent and the user.
    pub(super) fn notice(text: String) -> Self {
        Self {
            kind: AlertKind::ThreadResolved,
            agent: shoal_text::cut_bytes(text.clone(), crate::validate::MAX_AGENT_MESSAGE_LEN),
            user: shoal_text::cut_bytes(text, crate::validate::MAX_MESSAGE_LEN),
        }
    }
}

/// The places in code and the edits `post` points at, each on lines of
/// its own with its snippet or diff, naming the space whose worktree it is
/// in unless that is `reader`'s.
fn code_lines(post: &Post, reader: Option<&Party>) -> String {
    let mut lines = String::new();
    let elsewhere = |space: &ThreadSpace| reader != Some(&Party::Space(space.id.clone()));
    for code in &post.code {
        lines.push_str(&format!("\nCode: {}", code.place()));
        if elsewhere(&code.space) {
            lines.push_str(&format!(" in {}", code.space.label()));
        }
        lines.push_str(&code.snippet_lines("    "));
    }
    for diff in &post.edits {
        let edit = &diff.edit;
        lines.push_str(&format!("\nEdit {}: {}", edit.number, edit.place()));
        if elsewhere(&edit.space) {
            lines.push_str(&format!(" in {}", edit.space.label()));
        }
        for line in diff.patch().iter().flat_map(|patch| patch.lines()) {
            lines.push_str(&format!("\n    {line}"));
        }
    }
    lines
}

/// The size of the edits made for `thread` since the last post before
/// `post` from its side, with the command that shows them; none without
/// any.
fn edits_since(thread: &Thread, post: &Post) -> Option<(EditSize, String)> {
    let speaking: Vec<&Post> = thread.posts.iter().filter(|post| post.speaks()).collect();
    let last = (speaking.iter().enumerate())
        .rfind(|(_, earlier)| earlier.id < post.id && earlier.side == post.side);
    let since = last.map(|(_, earlier)| earlier.created_at);
    let entries = (thread.edits.iter()).filter(|entry| since.is_none_or(|since| entry.at >= since));
    let size = EditSize::of_entries(entries);
    if size.is_empty() {
        return None;
    }
    let number = thread.number;
    let command = match last {
        Some((index, _)) => format!(
            "shoal diff --thread {number} --since {}",
            index + 1,
            number = number.thread()
        ),
        None => format!("shoal diff --thread {number}", number = number.thread()),
    };
    Some((size, command))
}

/// `lines` each on a line of its own, indented under a post.
fn indented(lines: Vec<String>) -> String {
    lines
        .into_iter()
        .map(|line| format!("\n  {line}"))
        .collect()
}

/// An agent's message of `body`, then the lines `actions` that answer it,
/// then `tail`, which says how to reply and so always fits whole. Where
/// they would pass the length of an agent's message, `body` is cut short,
/// then whole lines of `actions`, each naming where to read the rest.
fn fitted(thread: &Thread, body: String, actions: Vec<String>, tail: &str) -> String {
    let max = crate::validate::MAX_AGENT_MESSAGE_LEN;
    let mut answering = indented(actions.clone());
    if body.len() + answering.len() + tail.len() <= max {
        return body + &answering + tail;
    }
    let rest = format!("\n(`shoal view {}` shows the rest)", thread.number.thread());
    let room = max.saturating_sub(tail.len() + 2 * rest.len() + MIN_BODY);
    if answering.len() > room {
        answering = indented(whole_lines(actions, room)) + &rest;
    }
    let room = max
        .saturating_sub(answering.len() + tail.len() + rest.len())
        .max(MIN_BODY);
    let body = shoal_text::cut_bytes(body, room);
    shoal_text::cut_bytes(format!("{body}{rest}{answering}{tail}"), max)
}

/// The first of `lines` that fit `room` bytes once indented under a post.
fn whole_lines(lines: Vec<String>, room: usize) -> Vec<String> {
    let mut used = 0;
    let fits = |line: &String| {
        used += line.len() + 3;
        used <= room
    };
    lines.into_iter().take_while(fits).collect()
}

/// The least of a post's body an agent's message keeps, however long what
/// follows it.
const MIN_BODY: usize = 256;

/// The reminder a space's agent reads with a post in `thread` to switch to
/// it before working on it, which sends a workspace's edits to it and
/// shows it `working`; nothing for the user.
fn switch_reminder(thread: &Thread, reader: Option<&Party>) -> String {
    match reader {
        Some(Party::Space(_)) => format!(
            " Run `shoal thread switch {}` before working on it.",
            thread.number.thread()
        ),
        _ => String::new(),
    }
}

/// What the party on `side` of `thread` does next.
fn hint(thread: &Thread, side: Side) -> String {
    let number = thread.number;
    match (side, thread.kind) {
        (Side::Holder, ThreadKind::Question) => format!(
            "Reply with `shoal send {number} \"<answer>\"`, or with `--action` answering its surface; pass it on with `shoal thread forward {number}`.",
            number = number.thread()
        ),
        (Side::Holder, ThreadKind::Request) => format!(
            "Once it is done, say what you did with `shoal send {number} \"<text>\"`, or there why you cannot; pass it on with `shoal thread forward {number}`.",
            number = number.thread()
        ),
        (Side::Holder, ThreadKind::Review) if thread.opener != Sender::Shoal => format!(
            "Fix it, then say what you did with `shoal send {number} \"<text>\"`, or there why you would not; {} resolves it.",
            thread.party(Side::Opener),
            number = number.thread()
        ),
        (Side::Holder, ThreadKind::Review) => format!(
            "Settle it with `shoal thread resolve {number} fixed`, or `false-positive` or `wont-fix` with `--reason`, or `deferred` with `--issue`; discuss it with the reviewer with `shoal send {number} \"<text>\"`.",
            number = number.thread()
        ),
        (Side::Opener, kind) => format!(
            "Reply with `shoal send {number} \"<text>\"`, or settle it with `shoal thread resolve {number} {}`.",
            kind.settled(),
            number = number.thread()
        ),
    }
}

/// Deliver the newest post of `thread` to the current party of the side
/// across from it, then of its own side when someone else posted for that
/// party, or of both sides for a participant's post, and to the spaces
/// that linked it, each once and none to its sender, recording on the post
/// the alert that carried it to the side across.
pub(super) fn deliver_post(
    tx: &Write<'_>,
    outside: &dyn Records,
    thread: &Thread,
    follow_ups: &mut FollowUps,
) -> Result<()> {
    deliver_post_beyond(tx, outside, thread, Vec::new(), follow_ups)
}

/// [`deliver_post`] to all but the parties `told`, which heard of the post
/// otherwise.
pub(super) fn deliver_post_beyond(
    tx: &Write<'_>,
    outside: &dyn Records,
    thread: &Thread,
    told: Vec<Party>,
    follow_ups: &mut FollowUps,
) -> Result<()> {
    let Some(post) = thread.posts.last() else {
        return Ok(());
    };
    let mut reached = told;
    reached.extend(Party::sender(post));
    let sides = match post.side {
        Some(side) => [side.other(), side],
        None => [Side::Holder, Side::Opener],
    };
    for side in sides {
        let Some(party) = Party::of(thread, side) else {
            continue;
        };
        if reached.contains(&party) {
            continue;
        }
        let texts = Texts::post(thread, post, side);
        let alert = deliver(tx, outside, thread, Some(post), &party, texts, follow_ups)?;
        if let Some(alert) = alert
            && post.side.map(Side::other) == Some(side)
        {
            let alert = shoal_daemon_base::alerts::marked(&tx.state(), alert)?;
            super::records::set_alert(tx, post.id, alert)?;
        }
        reached.push(party);
    }
    for linker in super::records::linkers(&tx.state(), thread.id) {
        let linker = Party::of_space(linker);
        if !reached.contains(&linker) {
            let texts = Texts::linked(thread, post, &linker);
            deliver(tx, outside, thread, Some(post), &linker, texts, follow_ups)?;
        }
    }
    Ok(())
}

/// The follow-ups of a change of threads, before what its alerts add: the
/// waits for a post wake.
pub(super) fn changed() -> FollowUps {
    FollowUps::wake(Wake::Threads)
}

impl Coordination {
    /// Pass the thread's alert `elsewhere` up to its space's machine.
    pub(crate) async fn pass_up_thread_alert(&self, daemon: &dyn Daemon, elsewhere: Elsewhere) {
        let event = PassedUp {
            name: &elsewhere.name,
            space: &elsewhere.from,
            kind: elsewhere.kind,
            for_user: true,
            message: elsewhere.message,
            agent: Some(elsewhere.agent),
            files: &elsewhere.files,
        };
        let passed = Box::pin(daemon.relay().pass_up(elsewhere.to, event)).await;
        if let Err(error) = passed {
            crate::log!("thread alert for another machine not sent: {error:#}");
        }
    }
}
