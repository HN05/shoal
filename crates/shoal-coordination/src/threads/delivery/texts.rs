use shoal_protocol::{
    edits::EditSize,
    references::{Mention, labelled, quote, rendered_mentions},
    threads::{Post, Sender, Side, Thread, ThreadKind, ThreadSpace},
};

use super::{Party, read_by};
use crate::alerts::AlertKind;

/// What an alert of `kind` says to an agent, and to the user in one line
/// of plain text, and the entities the posts it quotes to the agent
/// reference, written whole. The user's line has its references written
/// out, so its alert carries none to render again.
#[derive(Debug, PartialEq)]
pub(in crate::threads) struct Texts {
    pub(super) kind: AlertKind,
    pub(super) agent: String,
    switch_reminder: String,
    pub(super) user: String,
    pub(super) references: Vec<Mention>,
}

impl Texts {
    pub(super) fn has_switch_reminder(&self) -> bool {
        !self.switch_reminder.is_empty()
    }

    pub(super) fn for_recipient(mut self, workspace: bool) -> Self {
        if workspace {
            self.agent.push_str(&self.switch_reminder);
        }
        self
    }

    /// It with the agent's references written out, for a reader that
    /// cannot read them beside its text.
    pub(super) fn rendered(mut self) -> Self {
        self.agent = rendered_mentions(&self.agent, &self.references);
        self.references = Vec::new();
        self
    }

    /// `post`, the latest in `thread`, for the party on `to`, who answers
    /// it.
    pub(super) fn post(thread: &Thread, post: &Post, to: Side) -> Self {
        let reader = Party::of(thread, to);
        let thread = &read_by(thread, reader.as_ref());
        let number = thread.number;
        let mut references = Vec::new();
        let said = quoted(post, &post.post.text, &mut references);
        let label = format!(
            "Thread {number} ({}), {}:",
            thread.one_line(),
            post.author(),
            number = number.thread()
        );
        let mut agent = labelled(&label, &said);
        agent.push_str(&indented(thread.shown_lines(post)));
        agent.push_str(&code_lines(post, reader.as_ref()));
        let actions = thread.action_lines(post);
        let mut tail = String::new();
        let edited = edits_since(thread, post);
        if let Some((size, command)) = &edited {
            tail.push_str(&format!("\nEdits for it since then: {size} (`{command}`)"));
        }
        tail.push_str(&format!("\n{}", hint(thread, to)));
        let switch_reminder = switch_reminder(thread, reader.as_ref());
        Self {
            kind: AlertKind::ThreadPosted,
            agent: fitted(thread, agent, actions, &tail, switch_reminder.len()),
            switch_reminder,
            user: {
                let said = one_line(&said, &references);
                match edited {
                    Some((size, _)) => shoal_text::cut_bytes(
                        format!("{} [{size}]", thread.notice_saying(&said)),
                        crate::validate::MAX_MESSAGE_LEN,
                    ),
                    None => thread.notice_saying(&said),
                }
            },
            references,
        }
    }

    /// `post` in `thread`, for the space `linker` that linked it.
    pub(super) fn linked(thread: &Thread, post: &Post, linker: &Party) -> Self {
        let thread = &read_by(thread, Some(linker));
        let mut references = Vec::new();
        let label = format!(
            "Thread {} ({}), which you linked, {}:",
            thread.number.thread(),
            thread.one_line(),
            post.author(),
        );
        let text = labelled(&label, &quoted(post, &post.post.text, &mut references));
        let agent = format!("{text}{}", code_lines(post, Some(linker)));
        Self {
            kind: AlertKind::ThreadPosted,
            user: shoal_text::cut_bytes(
                one_line(&text, &references),
                crate::validate::MAX_MESSAGE_LEN,
            ),
            switch_reminder: String::new(),
            agent: shoal_text::cut_bytes(agent, crate::validate::MAX_AGENT_MESSAGE_LEN),
            references,
        }
    }

    /// `thread`, which `forward` gave the new party on `side`, with what it
    /// says.
    pub(in crate::threads) fn forwarded(thread: &Thread, forward: &Post, side: Side) -> Self {
        let reader = Party::of(thread, side);
        let thread = &read_by(thread, reader.as_ref());
        let number = thread.number;
        let mut references = Vec::new();
        let came = format!(
            "Thread {number} ({}) came to you from {}",
            thread.one_line(),
            forward.author(),
            number = number.thread()
        );
        let heading = match forward.post.text.as_str() {
            "" => came,
            note => labelled(&format!("{came}:"), &quoted(forward, note, &mut references)),
        };
        let mut agent = format!("{heading}\nIt reads:");
        for post in thread.posts.iter().filter(|post| post.speaks()) {
            let text = quoted(post, &post.post.text, &mut references);
            let label = format!("{}:", post.author());
            agent.push_str(&format!("\n\n{}", labelled(&label, &text)));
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
                    one_line(&heading, &references),
                    number = number.thread()
                ),
                crate::validate::MAX_MESSAGE_LEN,
            ),
            switch_reminder: String::new(),
            references,
            agent: fitted(thread, agent, actions, &tail, 0),
        }
    }

    /// `thread`, into which `invite` brought `reader`, with what it says.
    pub(in crate::threads) fn invited(
        thread: &Thread,
        invite: &Post,
        note: Option<&str>,
        reader: &Party,
    ) -> Self {
        let thread = &read_by(thread, Some(reader));
        let number = thread.number.thread();
        let mut references = Vec::new();
        let invited = format!(
            "{} invited you into thread {number} ({})",
            invite.author(),
            thread.one_line(),
        );
        let heading = match note {
            Some(note) => labelled(
                &format!("{invited}:"),
                &quoted(invite, note, &mut references),
            ),
            None => invited,
        };
        let mut agent = format!("{heading}\nIt reads:");
        let spoken = thread
            .posts
            .iter()
            .filter(|post| post.speaks() && post.id != invite.id);
        for post in spoken {
            let text = quoted(post, &post.post.text, &mut references);
            let label = format!("{}:", post.author());
            agent.push_str(&format!("\n\n{}", labelled(&label, &text)));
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
                format!("{} (shoal view {number})", one_line(&heading, &references)),
                crate::validate::MAX_MESSAGE_LEN,
            ),
            switch_reminder: String::new(),
            references,
            agent: fitted(thread, agent, Vec::new(), &tail, 0),
        }
    }

    /// `thread`, resolved as it is now, or reopened, by `by`, for `reader`.
    pub(in crate::threads) fn resolved(thread: &Thread, by: &str, reader: &Party) -> Self {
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
    pub(in crate::threads) fn notice(text: String) -> Self {
        Self {
            kind: AlertKind::ThreadResolved,
            switch_reminder: String::new(),
            agent: shoal_text::cut_bytes(text.clone(), crate::validate::MAX_AGENT_MESSAGE_LEN),
            user: shoal_text::cut_bytes(text, crate::validate::MAX_MESSAGE_LEN),
            references: Vec::new(),
        }
    }
}

/// `text` in one line for the user, its references written out while
/// Markdown still reads its code as it does across lines.
fn one_line(text: &str, references: &[Mention]) -> String {
    let rendered = rendered_mentions(text, references).replace('\t', " ");
    let lines = rendered.lines().map(str::trim_end);
    lines
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text`, which `post` wrote, as an alert that quotes it with the
/// `references` of the texts before it does.
fn quoted(post: &Post, text: &str, references: &mut Vec<Mention>) -> String {
    let mentions: Vec<Mention> = post.mentions().cloned().collect();
    quote(text, &mentions, references)
}

/// The places in code and the edits `post` points at, each on lines of
/// its own with its snippet or diff, naming the space whose worktree it is
/// in unless that is `reader`'s.
fn code_lines(post: &Post, reader: Option<&Party>) -> String {
    let mut lines = String::new();
    let elsewhere = |space: &ThreadSpace| reader != Some(&Party::Space(space.id.clone()));
    for code in post.code() {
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
fn fitted(
    thread: &Thread,
    body: String,
    actions: Vec<String>,
    tail: &str,
    reminder_bytes: usize,
) -> String {
    let max = crate::validate::MAX_AGENT_MESSAGE_LEN - reminder_bytes;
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
