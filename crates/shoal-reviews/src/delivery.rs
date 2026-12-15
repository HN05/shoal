//! Telling a review's workspace, and whoever coordinates it, that the
//! review ended.
use std::fmt::Write as _;

use crate::{
    Reviews,
    daemon::Daemon,
    log,
    reviews::{AUTOMATED_NOTE, Author, Review, ReviewId, ReviewState, Verdict, severity_counts},
    store,
    validate::MAX_AGENT_MESSAGE_LEN,
};
use shoal_daemon_base::notifications::About;
use shoal_protocol::{alerts::AlertKind, threads::Thread};
use shoal_refs::CommitId;

impl Reviews {
    /// Deliver review `id`, which has ended: to whoever holds its findings,
    /// the workspace's agents or, for a PR a reviewer reviewed without a
    /// workspace, the user, unless a process of the workspace cancelled it
    /// before any review of its series finished;
    /// and as a notice to the workspace's coordinator, unless a space wrote
    /// it, which coordinates the workspace or is above the one that does.
    pub(crate) async fn deliver(&self, daemon: &dyn Daemon, id: ReviewId) {
        let records = self.records.clone();
        let loaded = (self.store)
            .read(move |db| {
                let review = store::load(db, &*records, id)?;
                let series = match review.as_ref().and_then(|review| review.part.as_ref()) {
                    Some(part) => store::series_of(db, &*records, part.lead)?,
                    None => Vec::new(),
                };
                Ok((review, series, store::cancelled_by(db.state(), id)))
            })
            .await;
        let (review, series, cancelled_by) = match loaded {
            Ok((Some(review), series, cancelled_by)) => (review, series, cancelled_by),
            Ok((None, ..)) => return,
            Err(error) => {
                log!("delivering review {id}: {error:#}");
                return;
            }
        };
        let Some(ended) = Ended::of(&review, &series) else {
            return;
        };
        let kind = AlertKind::ReviewFinished;
        if review.held_by_user() {
            let about = About::space(&review.workspace, &review.workspace_id);
            daemon
                .notices()
                .notify(about, kind, ended.agent_message())
                .await;
            return;
        }
        let cancelled_here = cancelled_by.as_ref() == Some(&review.workspace_id);
        if ended.tells(cancelled_here)
            && let Err(error) = daemon
                .messages()
                .message(&review.workspace_id, kind, ended.agent_message())
                .await
        {
            log!("delivering review {id}: {error:#}");
        }
        if matches!(review.author, Author::Space { .. }) {
            return;
        }
        (daemon.alerts().tell_coordinator(
            &review.workspace,
            &review.workspace_id,
            kind,
            ended.notice(),
        ))
        .await;
    }
}

/// What ended: a review, or a series whose commits were reviewed one by
/// one, once the last of them ended.
enum Ended<'a> {
    Review(&'a Review),
    Series(&'a [Review]),
}

impl<'a> Ended<'a> {
    /// What ended with `review`, given the `series` it is one commit of:
    /// none while another commit of it is still reviewed.
    fn of(review: &'a Review, series: &'a [Review]) -> Option<Self> {
        if review.part.is_none() || series.is_empty() {
            return Some(Self::Review(review));
        }
        let done = series.iter().all(|part| !part.state.is_active());
        done.then_some(Self::Series(series))
    }

    fn agent_message(&self) -> String {
        match self {
            Self::Review(review) => agent_message(review),
            Self::Series(series) => series_message(series),
        }
    }

    fn notice(&self) -> String {
        match self {
            Self::Review(review) => notice(review),
            Self::Series(series) => series_notice(series),
        }
    }

    /// Whether the workspace's agents hear of it, given whether a process
    /// of the workspace `cancelled_here` what ended it: they do unless
    /// they cancelled it before any of its reviews finished, since what a
    /// finished review found reaches them only through this alert.
    fn tells(&self, cancelled_here: bool) -> bool {
        let finished = |review: &Review| review.state == ReviewState::Finished;
        let found = match self {
            Self::Review(review) => finished(review),
            Self::Series(series) => series.iter().any(finished),
        };
        !cancelled_here || found
    }
}

/// What the workspace's agents receive: a finished review's summary and
/// findings, with the commands that answer them, or why it ended without.
fn agent_message(review: &Review) -> String {
    let id = review.selector();
    match review.state {
        ReviewState::Finished if review.reviewer().is_none() => comments_message(review),
        ReviewState::Finished => findings_message(review),
        ReviewState::Pending | ReviewState::Cancelled => {
            format!("{id} was cancelled. Request another with shoal review request.")
        }
    }
}

fn findings_message(review: &Review) -> String {
    let id = review.selector();
    let summary = review.summary.as_deref().unwrap_or_default();
    if review.threads.is_empty() && review.reopened.is_empty() {
        return format!("{id} finished with no findings: {summary}");
    }
    let counts = match severity_counts(&review.threads) {
        counts if counts.is_empty() => "no new findings".to_owned(),
        counts => counts,
    };
    let message = format!("{id} finished: {counts}. {summary}");
    let ending = format!(
        "\n\nEach finding is a thread you hold. Before fixing one, run shoal thread switch \
         <thread> so the edits you make are its; then resolve it with shoal thread resolve \
         <thread> fixed, false-positive or wont-fix with --reason, or deferred with --issue. \
         Discuss one with the reviewer with shoal send <thread>; leave one that needs the \
         user's decision unresolved and ask in a thread with shoal thread open.\n\n\
         {AUTOMATED_NOTE}"
    );
    listed(message, &raised(review), "findings", &ending)
}

/// The threads `review` opened, then those it reopened, as an alert lists
/// them, each with its commit for a review of one commit of a series.
fn raised(review: &Review) -> Vec<Listed<'_>> {
    let commit = review.part.as_ref().and(review.head.as_ref());
    let listed = |reopened| {
        move |thread| Listed {
            thread,
            reopened,
            commit,
            review,
        }
    };
    (review.threads.iter().map(listed(false)))
        .chain(review.reopened.iter().map(listed(true)))
        .collect()
}

/// What the workspace's agents receive of a series reviewed commit by
/// commit: each commit's summary, then the findings of all of them, or
/// that it was cancelled before any commit's review finished.
fn series_message(series: &[Review]) -> String {
    let (Some(first), Some(last)) = (series.first(), series.last()) else {
        return String::new();
    };
    let (first_id, last_id) = (first.selector(), last.selector());
    if series
        .iter()
        .all(|part| part.state != ReviewState::Finished)
    {
        return format!(
            "Reviews {first_id} to {last_id} were cancelled. Request another with shoal review \
             request."
        );
    }
    let threads: Vec<Thread> = (series.iter())
        .flat_map(|part| part.threads.iter().cloned())
        .collect();
    let counts = match severity_counts(&threads) {
        counts if counts.is_empty() => "no new findings".to_owned(),
        counts => counts,
    };
    let mut message = format!(
        "Reviews {first_id} to {last_id}, of your work commit by commit, finished: {counts}."
    );
    message.push_str(&commit_lines(series, message.len()));
    let entries: Vec<Listed<'_>> = series.iter().flat_map(raised).collect();
    if entries.is_empty() {
        return message;
    }
    let ending = format!(
        "\n\nEach finding is a thread you hold, on the commit it names. Before fixing one, run \
         shoal thread switch <thread> so the edits you make are its; fix it in that commit, with \
         git commit --fixup <commit> and then git rebase --autosquash, so the next review checks \
         that commit's new version. Resolve it with shoal thread resolve <thread> fixed, \
         false-positive or wont-fix with --reason, or deferred with --issue. Discuss one with the \
         reviewer with shoal send <thread>; leave one that needs the user's decision unresolved \
         and ask in a thread with shoal thread open.\n\n{AUTOMATED_NOTE}"
    );
    listed(message, &entries, "findings", &ending)
}

/// What the workspace's agents receive of a review the user or a space
/// wrote: its verdict, summary and comments, which its writer resolves.
fn comments_message(review: &Review) -> String {
    let (id, by) = (review.selector(), review.author.label());
    let head = review.head.as_ref().map_or("", CommitId::short);
    let summary =
        (review.summary.as_deref()).map_or(String::new(), |summary| format!(" {summary}"));
    if review.threads.is_empty() {
        let verdict = match review.verdict {
            Some(Verdict::Approve) => "approved",
            _ => "reviewed",
        };
        return format!("{id}: {by} {verdict} your work at {head}.{summary}");
    }
    let approved = match review.verdict {
        Some(Verdict::Approve) => ", approving it once they are settled",
        _ => "",
    };
    let counts = severity_counts(&review.threads);
    let message = format!("{id}: {by} reviewed your work at {head}{approved}: {counts}.{summary}");
    let ending = format!(
        "\n\nEach comment is a thread you hold, which {by} resolves. Before working on one, run \
         shoal thread switch <thread> so the edits you make are its; then say what you did \
         with shoal send <thread> \"<text>\", or there why you would not change it."
    );
    listed(message, &raised(review), "comments", &ending)
}

/// A thread an alert lists: one a review opened, or `reopened`, the review
/// that holds it, and the commit it is on for a review of one commit of a
/// series.
struct Listed<'a> {
    thread: &'a Thread,
    reopened: bool,
    commit: Option<&'a CommitId>,
    review: &'a Review,
}

/// `message` followed by as many of the threads `entries` as fit, then
/// `ending`, saying how many `things` are left out and which reviews show
/// them.
fn listed(mut message: String, entries: &[Listed<'_>], things: &str, ending: &str) -> String {
    for (shown, listed) in entries.iter().enumerate() {
        let entry = entry(listed);
        // What is left once the ending and the pointer to the rest fit.
        let room = MAX_AGENT_MESSAGE_LEN - ending.len() - OMITTED_ROOM;
        if message.len() + entry.len() > room {
            let rest = &entries[shown..];
            let _ = write!(
                message,
                "\n\n{} more {things} are not shown; {}",
                rest.len(),
                where_shown(rest)
            );
            break;
        }
        message.push_str(&entry);
    }
    message.push_str(ending);
    message
}

/// The room an alert keeps for the count of the threads it leaves out and
/// [`where_shown`].
const OMITTED_ROOM: usize = 192;

/// Which reviews show the threads `rest`, which an alert leaves out.
fn where_shown(rest: &[Listed<'_>]) -> String {
    let reviews = rest.iter().map(|listed| listed.review);
    let first = reviews.clone().min_by_key(|review| review.id);
    match (first, reviews.max_by_key(|review| review.id)) {
        (Some(first), Some(last)) if first.id != last.id => format!(
            "reviews {} to {} hold them, and shoal view <review> shows each.",
            first.selector(),
            last.selector()
        ),
        (Some(review), _) => format!("shoal view {} shows them.", review.selector()),
        (None, _) => String::new(),
    }
}

/// A finding's thread as the alert lists it: its number, severity, place
/// and title, and its commit when it names one, then its opening post, or
/// for one reopened the post that reopened it.
fn entry(listed: &Listed<'_>) -> String {
    let thread = listed.thread;
    let (label, post) = match listed.reopened {
        false => ("", thread.posts.first()),
        true => (" (reopened: still present)", thread.last_post()),
    };
    let commit = (listed.commit).map_or(String::new(), |commit| {
        format!(" (commit {})", commit.short())
    });
    let text = post.map_or("", |post| post.post.text.as_str());
    format!("\n\n{}{commit}{label}\n{text}", thread.finding_line())
}

/// One line per review of `series`, with its commit and its summary cut to
/// one short line, which end where a message of `written` bytes would pass
/// half an agent message, leaving the rest to the findings.
fn commit_lines(series: &[Review], written: usize) -> String {
    let mut lines = String::new();
    for (shown, part) in series.iter().enumerate() {
        let commit = part.head.as_ref().map_or("", CommitId::short);
        let subject = part.part.as_ref().map_or("", |part| part.subject.as_str());
        let said = match part.state {
            ReviewState::Finished => part.summary.as_deref().unwrap_or_default(),
            ReviewState::Pending | ReviewState::Cancelled => "cancelled",
        };
        let line = format!("\n- {}, {commit} {subject}: {said}", part.selector());
        let line: String = (line.replace(['\n', '\t'], " ").chars())
            .take(COMMIT_LINE_CHARS)
            .collect();
        if written + lines.len() + line.len() > MAX_AGENT_MESSAGE_LEN / 2 {
            let left = series.len() - shown;
            let last = series.last().unwrap_or(part);
            let _ = write!(
                lines,
                "\n- {left} more are not shown: reviews {} to {}, which shoal view shows.",
                part.selector(),
                last.selector()
            );
            break;
        }
        lines.push('\n');
        lines.push_str(line.trim_start());
    }
    lines
}

/// The longest line a commit of a series takes in its alert, so the lines
/// of a long series leave room for the findings.
const COMMIT_LINE_CHARS: usize = 240;

/// The coordinator's one line, such as "s3/review2 finished: 1 blocker".
fn notice(review: &Review) -> String {
    format!("{} {}", review.selector(), review.status())
}

/// The coordinator's one line of a series reviewed commit by commit, such
/// as "reviews s3/review2 to s3/review6 finished commit by commit: 1
/// blocker".
fn series_notice(series: &[Review]) -> String {
    let (Some(first), Some(last)) = (series.first(), series.last()) else {
        return String::new();
    };
    let threads: Vec<Thread> = (series.iter())
        .flat_map(|part| part.raised().cloned())
        .collect();
    let found = match severity_counts(&threads) {
        counts if counts.is_empty() => "no findings".to_owned(),
        counts => counts,
    };
    format!(
        "reviews {} to {} finished commit by commit: {found}",
        first.selector(),
        last.selector()
    )
}

#[cfg(test)]
mod tests;
