use std::{collections::BTreeMap, fmt::Write as _};

use crate::forge::{
    activity::{
        status::{CheckResult, ReviewState},
        view::{AutoMerge, DependentItem, Details, ItemView, PrCommit, PrDetails, Review},
    },
    backends::Routes,
    capability::Capability,
    ci::{
        check_state::CheckState,
        checks::CheckLog,
        job_failure::{FailedTests, JobEnding},
    },
    items::{reaction::Reaction, reference::ItemRef},
    numbers::CommentId,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Heading,
    Warning,
    Error,
    Review(ReviewState),
    Check(CheckState),
}

pub trait Paint {
    fn paint(&self, mark: Mark, text: &str) -> String;
}

pub struct Plain;

impl Paint for Plain {
    fn paint(&self, _mark: Mark, text: &str) -> String {
        text.to_owned()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reactions {
    Hidden,
    Shown { emoji: bool },
}

pub struct Shown<'a> {
    pub notes: &'a [String],
    pub reactions: Reactions,
}

pub fn item(view: &ItemView, shown: &Shown<'_>, paint: &impl Paint) -> String {
    let mut text = Text {
        out: String::new(),
        paint,
        reactions: shown.reactions,
    };
    let heading = match &view.details {
        Some(details) => {
            let number = crate::forge::items::reference::ItemInput::Number(details.number);
            let selector = shoal_protocol::entities::item_text(view.kind.into(), &number);
            format!("{selector}: {}", details.title)
        }
        None => view.kind.title().to_owned(),
    };
    text.line(&paint.paint(Mark::Heading, &heading));
    text.line(&format!("URL:      {}", view.url));
    for note in shown.notes {
        text.line(note);
    }
    if let Some(details) = &view.details {
        text.details(&view.url, details);
    }
    for error in &view.errors {
        text.line(&paint.paint(Mark::Warning, error));
    }
    for log in &view.check_logs {
        text.blank();
        text.out.push_str(&check_log(log));
    }
    text.out
}

pub fn check_log(log: &CheckLog) -> String {
    let mut text = format!("{}: {}\n", log.url, log.name);
    if let Some(job) = &log.job_url {
        let _ = writeln!(text, "Job: {job}");
    }
    if let Some(step) = &log.failure.step {
        let _ = writeln!(text, "Failed step: {step}");
    }
    failed_tests(&mut text, &log.failure.failed_tests);
    if log.truncated {
        text.push_str("[showing the end of the log]\n");
    }
    text.push_str(&log.text);
    if !log.text.ends_with('\n') {
        text.push('\n');
    }
    if let Some(ending) = log.failure.ending.and_then(JobEnding::explanation) {
        let _ = writeln!(text, "[{ending}]");
    }
    text
}

fn failed_tests(text: &mut String, tests: &FailedTests) {
    if tests.is_empty() {
        return;
    }
    text.push_str("Failed tests:\n");
    for name in &tests.names {
        let _ = writeln!(text, "  {name}");
    }
    if tests.unlisted > 0 {
        let _ = writeln!(text, "  and {} more", tests.unlisted);
    }
}

/// What the check's description says, such as the finding a review status
/// waits for; a passed check needs no reason.
fn why_not_passed(check: &CheckResult) -> String {
    match &check.description {
        Some(description) if !check.result.passed() => format!(" ({description})"),
        Some(_) | None => String::new(),
    }
}

pub fn waiting_runs_line(pull: &ItemRef, waiting: usize) -> String {
    let (runs, them) = match waiting {
        1 => ("1 CI run waits".to_owned(), "it"),
        _ => (format!("{waiting} CI runs wait"), "them"),
    };
    let approvable = (pull.repository().supports(Capability::ApproveRuns))
        .then(|| pull.pull().ok())
        .flatten();
    match approvable {
        Some(number) => {
            format!("{runs} for approval; approve {them} with shoal ci approve --pr {number}")
        }
        None => format!("{runs} for approval; approve {them} in the forge's web UI"),
    }
}

struct Text<'a, P> {
    out: String,
    paint: &'a P,
    reactions: Reactions,
}

impl<P: Paint> Text<'_, P> {
    fn line(&mut self, line: &str) {
        self.out.push_str(line);
        self.out.push('\n');
    }

    fn blank(&mut self) {
        self.out.push('\n');
    }

    fn details(&mut self, url: &ItemRef, details: &Details) {
        match &details.pr {
            Some(pr) => self.pr(url, details, pr),
            None => self.line(&format!("State:    {}", details.state)),
        }
        self.line(&format!("Author:   {}", details.author));
        self.line(&format!("Created:  {}", details.created_at));
        if !details.labels.is_empty() {
            self.line(&format!("Labels:   {}", details.labels.join(", ")));
        }
        if !details.assignees.is_empty() {
            self.line(&format!("Assignees: {}", details.assignees.join(", ")));
        }
        if let Some(milestone) = &details.milestone {
            self.line(&format!("Milestone: {milestone}"));
        }
        self.reactions(&details.reactions, 0);
        if !details.body.trim().is_empty() {
            self.blank();
            self.indented(&details.body, 2);
        }
        if let Some(dependencies) = &details.dependencies {
            self.dependents("Blocked by", &dependencies.blocked_by);
            self.dependents("Blocks", &dependencies.blocks);
        }
        if let Some(comments) = &details.comments {
            self.blank();
            self.line(&format!("Comments: {}", comments.len()));
            for comment in comments {
                self.line(&format!(
                    "  {} · {} · {}",
                    comment.author,
                    comment.created_at,
                    comment_label(comment.post, comment.id)
                ));
                self.indented(&comment.body, 4);
                self.reactions(&comment.reactions, 4);
            }
        }
        if let Some(reviews) = &details.reviews {
            self.blank();
            self.line(&format!("Reviews:  {}", reviews.len()));
            let thread_posts: BTreeMap<CommentId, u32> = (reviews.iter())
                .flat_map(|review| &review.comments)
                .filter_map(|comment| Some((comment.id, comment.post?)))
                .collect();
            for review in reviews {
                self.review(review, &thread_posts);
            }
        }
    }

    fn dependents(&mut self, heading: &str, items: &[DependentItem]) {
        if items.is_empty() {
            return;
        }
        self.blank();
        self.line(&format!("{heading}: {}", items.len()));
        for item in items {
            let state = if item.open { "open" } else { "closed" };
            self.line(&format!("  {} · {state} · {}", item.url, item.title));
        }
    }

    fn pr(&mut self, url: &ItemRef, details: &Details, pr: &PrDetails) {
        let paint = self.paint;
        let conflicts = match pr.merge_conflicts {
            Some(true) => format!(", {}", paint.paint(Mark::Error, "merge conflicts")),
            Some(false) => ", no merge conflicts".into(),
            None => String::new(),
        };
        let draft = if pr.draft { ", draft" } else { "" };
        let auto_merge = match pr.auto_merge {
            Some(AutoMerge {
                method: Some(method),
            }) => format!(", auto-merge ({method})"),
            Some(AutoMerge { method: None }) => ", auto-merge".into(),
            None => String::new(),
        };
        let state = details.state;
        self.line(&format!("State:    {state}{draft}{conflicts}{auto_merge}"));
        let behind = match pr.behind {
            Some(0) => ", up to date".into(),
            Some(1) => ", 1 commit behind".into(),
            Some(behind) => format!(", {behind} commits behind"),
            None => String::new(),
        };
        self.line(&format!("Branch:   {} → {}{behind}", pr.head, pr.base));
        if let Some(review) = pr.review {
            let review = paint.paint(Mark::Review(review), &review.to_string());
            self.line(&format!("Review:   {review}"));
        }
        if !pr.reviewers.is_empty() {
            self.line(&format!("Reviewers: {}", pr.reviewers.join(", ")));
        }
        self.checks(url, pr);
        if let Some(commits) = &pr.commits {
            self.commits(url, commits, pr.commit_limit);
        }
    }

    fn checks(&mut self, url: &ItemRef, pr: &PrDetails) {
        let paint = self.paint;
        self.line(&format!("Checks:   {}", pr.checks.len()));
        for check in &pr.checks {
            let result = paint.paint(Mark::Check(check.result), &check.result.to_string());
            let reason = why_not_passed(check);
            self.line(&format!("  {}: {result}{reason}", check.name));
        }
        if !pr.waiting_runs.is_empty() {
            let line = waiting_runs_line(url, pr.waiting_runs.len());
            self.line(&paint.paint(Mark::Warning, &line));
        }
    }

    fn commits(&mut self, url: &ItemRef, commits: &[PrCommit], limit: Option<usize>) {
        let note = match limit {
            Some(limit) => {
                let forge = url.repository().kind().name();
                format!(" ({forge} lists at most {limit})")
            }
            None => String::new(),
        };
        self.line(&format!("Commits:  {}{note}", commits.len()));
        for commit in commits {
            let id = commit.id.abbreviated(7);
            self.line(&format!("  {id} {} · {}", commit.subject, commit.author));
        }
    }

    /// `posts` holds the post number of each review comment that has one,
    /// so that a reply names its thread by the thread's first post.
    fn review(&mut self, review: &Review, posts: &BTreeMap<CommentId, u32>) {
        let commit = (review.commit.as_ref()).map_or_else(String::new, |commit| {
            format!(" · commit {}", commit.short())
        });
        self.line(&format!(
            "  {} · {} · {}{commit}",
            review.author, review.state, review.submitted_at
        ));
        self.indented(&review.body, 4);
        for comment in &review.comments {
            let line = (comment.line).map_or_else(String::new, |line| format!(":{line}"));
            let thread = match (comment.thread == comment.id, posts.get(&comment.thread)) {
                (true, _) => String::new(),
                (false, Some(first)) => format!(" in the thread of post{first}"),
                (false, None) => format!(" in thread {}", comment.thread),
            };
            let resolved = match comment.resolved {
                Some(true) => " · resolved",
                Some(false) => " · unresolved",
                None => "",
            };
            self.line(&format!(
                "    {}{line} · {} · {} · {}{thread}{resolved}",
                comment.path,
                comment.author,
                comment.created_at,
                comment_label(comment.post, comment.id)
            ));
            self.indented(&comment.body, 6);
            self.reactions(&comment.reactions, 6);
        }
    }

    fn reactions(&mut self, reactions: &[Reaction], indent: usize) {
        let Reactions::Shown { emoji } = self.reactions else {
            return;
        };
        if !reactions.is_empty() {
            let reactions = reactions_text(reactions, emoji);
            self.line(&format!("{:indent$}Reactions: {reactions}", ""));
        }
    }

    fn indented(&mut self, text: &str, indent: usize) {
        for line in text.trim_end().lines() {
            match line.trim().is_empty() {
                true => self.blank(),
                false => {
                    let _ = writeln!(self.out, "{:indent$}{line}", "");
                }
            }
        }
    }
}

/// A comment by its post, which commands take, or by the forge's ID where
/// a partial read left the posts unnumbered.
fn comment_label(post: Option<u32>, id: CommentId) -> String {
    match post {
        Some(post) => format!("post{post}"),
        None => format!("comment {id}"),
    }
}

fn reactions_text(reactions: &[Reaction], emoji: bool) -> String {
    let reactions: Vec<String> = (reactions.iter())
        .map(|reaction| {
            let shown = (emoji.then(|| reaction_emoji(&reaction.content)).flatten())
                .unwrap_or(&reaction.content);
            let own = if reaction.reacted { " (you)" } else { "" };
            format!("{shown} {}{own}", reaction.count)
        })
        .collect();
    reactions.join(", ")
}

fn reaction_emoji(content: &str) -> Option<&'static str> {
    Some(match content {
        "+1" => "👍",
        "-1" => "👎",
        "laugh" => "😄",
        "hooray" => "🎉",
        "confused" => "😕",
        "heart" => "❤️",
        "rocket" => "🚀",
        "eyes" => "👀",
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
