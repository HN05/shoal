use shoal_protocol::config::modes::ModeName;
use shoal_protocol::forge::activity::status::ReviewState;
use shoal_protocol::forge::items::item::ItemState;
use shoal_protocol::queue::holds::size_label;
use shoal_protocol::status_lines::{
    AlertLine, ApprovalLine, Blocking, Checks, IssueLine, Line, LinkedPr, MachineLine, Party,
    PrState, QueuePlace, RepositoryLine, RunLine, RunState, SpaceLine, StatusLine, StatusLines,
    TaskLine, ThreadLine,
};
use shoal_selectors::Selector;

use crate::cli::list_status::ListStatusStyle as _;
use crate::cli::output::{Palette, Style};

/// The widest a name or title shows before it is cut.
const NAME_COLUMNS: usize = 40;

const PARTS: &str = " · ";

/// One line per entity, what names it in columns, then how many the page
/// shows of all, with the cursor of the next.
pub fn render(lines: &StatusLines, palette: Palette) -> Vec<String> {
    let cells: Vec<Cells> = lines
        .lines
        .iter()
        .map(|line| cells(line, palette))
        .collect();
    let selectors = cells.iter().map(|cells| shoal_text::width(&cells.selector));
    let names = cells.iter().map(|cells| shoal_text::width(&cells.name));
    let (selectors, names) = (selectors.max().unwrap_or(0), names.max().unwrap_or(0));
    let mut rendered: Vec<String> = (cells.iter())
        .map(|cells| {
            joined([
                shoal_text::pad(&cells.selector, selectors),
                shoal_text::pad(&cells.name, names),
                cells.state.clone(),
            ])
        })
        .collect();
    if let Some(next) = lines.next {
        rendered.push(more(lines.lines.len(), lines.total, next));
    }
    rendered
}

/// How many entities a page shows of all, with where the next one starts.
pub fn more(shown: usize, total: usize, next: Selector) -> String {
    format!("{shown} of {total} shown; more with --after {next}")
}

/// The text of one entity's line, as an overview starts with it.
pub fn line(line: &StatusLine, palette: Palette) -> String {
    let cells = cells(line, palette);
    joined([cells.selector, cells.name, cells.state])
}

/// `columns` in a row, without those that hold nothing on any line.
fn joined(columns: [String; 3]) -> String {
    let shown: Vec<String> = (columns.into_iter())
        .filter(|column| !column.is_empty())
        .collect();
    shown.join("  ").trim_end().to_owned()
}

/// What names an entity in text: a machine or a repository by its name,
/// then its selector, as in `desk (m1)`, and any other by its selector.
pub fn label(selector: Selector, name: Option<&str>) -> String {
    match (selector, name) {
        (Selector::Machine(_) | Selector::ThisMachine | Selector::Repository(_), Some(name)) => {
            let name = shoal_text::cut_width(name.to_owned(), NAME_COLUMNS);
            format!("{name} ({selector})")
        }
        _ => selector.to_string(),
    }
}

struct Cells {
    selector: String,
    name: String,
    state: String,
}

fn cells(line: &StatusLine, palette: Palette) -> Cells {
    let (name, state) = match &line.line {
        Line::Space(space) => (space.name.to_string(), space_state(space, palette)),
        Line::Task(task) => (task.name.to_string(), task_state(task, palette)),
        Line::Machine(machine) => (String::new(), machine_state(machine, palette)),
        Line::Repository(repository) => (String::new(), repository_state(repository)),
        Line::Issue(issue) => (issue.title.clone(), issue_state(issue)),
        Line::Pr(pr) => (pr.title.clone(), pr_state(&pr.state, PARTS, palette)),
        Line::Ci(run) => (
            run.workflow.clone().unwrap_or_default(),
            run_state(run, palette),
        ),
        Line::Thread(thread) => (thread.name.clone(), thread_state(thread, palette)),
        Line::Alert(alert) => (
            format!("from {} to {}", party(&alert.from), parties(&alert.to)),
            alert_state(alert),
        ),
        Line::Approval(approval) => (approval.name.clone(), approval_state(approval)),
        Line::Post(post) => (format!("from {}", party(&post.from)), post.text.clone()),
        Line::Review(review) => (review.workspace.to_string(), review.status.clone()),
        Line::Unread { error } => (
            String::new(),
            palette.paint(Style::Warning, format!("unread: {error}")),
        ),
    };
    Cells {
        selector: label(line.selector, line.line.name().as_deref()),
        name: shoal_text::cut_width(name, NAME_COLUMNS),
        state,
    }
}

fn space_state(space: &SpaceLine, palette: Palette) -> String {
    let mut parts = Vec::new();
    if space.chat {
        parts.push("chat".to_owned());
    }
    let default_mode = if space.chat {
        ModeName::CHAT
    } else {
        ModeName::DEFAULT
    };
    let mode = space.mode.as_ref().filter(|mode| **mode != default_mode);
    parts.extend(mode.map(ToString::to_string));
    parts.extend(space.agent.as_ref().map(ToString::to_string));
    parts.push(palette.paint(space.status.style(), space.status.to_string()));
    parts.extend(space.machine.map(|machine| machine.to_string()));
    parts.extend(space.prs.iter().map(|pr| linked_pr(pr, palette)));
    if !space.blockers.is_empty() {
        let blockers: Vec<String> = space.blockers.iter().map(blocking).collect();
        let blocked = format!("blocked by {}", blockers.join(", "));
        parts.push(palette.paint(Style::Attention, &blocked));
    }
    parts.join(PARTS)
}

fn task_state(task: &TaskLine, palette: Palette) -> String {
    let status = palette.paint(task.status.style(), task.status.to_string());
    format!("task{PARTS}{status}")
}

fn linked_pr(pr: &LinkedPr, palette: Palette) -> String {
    let state = pr_state(&pr.state, ", ", palette);
    format!("{} {state}", pr.selector).trim_end().to_owned()
}

/// What a PR's state, place in the merge queue, checks, review and
/// conflicts say, joined by
/// `separator`.
fn pr_state(pr: &PrState, separator: &str, palette: Palette) -> String {
    let mut parts = Vec::new();
    let open = pr.state == Some(ItemState::Open);
    parts.extend(pr.state.map(|state| match state {
        ItemState::Open if pr.draft => "draft".to_owned(),
        ItemState::Merged => palette.paint(Style::Done, "merged"),
        state => state.to_string(),
    }));
    parts.extend(pr.queue.filter(|_| open).map(|place| match place {
        QueuePlace::Queued => "queued".to_owned(),
        QueuePlace::InBatch => "in batch".to_owned(),
    }));
    parts.extend(
        pr.checks
            .as_ref()
            .filter(|_| open)
            .map(|checks| match checks {
                Checks::Passed => palette.paint(Style::Success, "checks passed"),
                Checks::Pending => "checks pending".to_owned(),
                Checks::Failed { names } => {
                    palette.paint(Style::Error, format!("{} failed", names.join(", ")))
                }
            }),
    );
    parts.extend(pr.review.filter(|_| open).map(|review| match review {
        ReviewState::Unreviewed => "review pending".to_owned(),
        ReviewState::Commented => "commented".to_owned(),
        ReviewState::Approved => palette.paint(Style::Success, "approved"),
        ReviewState::ChangesRequested => palette.paint(Style::Attention, "changes requested"),
    }));
    if pr.conflicts && open {
        parts.push(palette.paint(Style::Error, "conflicts"));
    }
    if let Some(error) = &pr.error {
        parts.push(palette.paint(Style::Warning, error));
    }
    parts.join(separator)
}

fn blocking(blocking: &Blocking) -> String {
    match blocking {
        Blocking::Entity { selector } => selector.to_string(),
        Blocking::Named { name } => name.clone(),
    }
}

fn machine_state(machine: &MachineLine, palette: Palette) -> String {
    let mut parts = vec![match machine.online {
        true => palette.paint(Style::Success, "online"),
        false => palette.paint(Style::Muted, "offline"),
    }];
    if machine.paused {
        parts.push(palette.paint(Style::Warning, "paused"));
    }
    parts.push(count(machine.agents, "agent", "agents"));
    parts.extend(
        machine
            .memory_free
            .map(|bytes| format!("{} free", size_label(bytes))),
    );
    parts.join(PARTS)
}

fn repository_state(repository: &RepositoryLine) -> String {
    let mut parts = vec![count(repository.spaces, "space", "spaces")];
    parts.extend(repository.open_prs.map(|prs| match repository.more_prs {
        true => format!("{prs}+ open PRs"),
        false => count(prs, "open PR", "open PRs"),
    }));
    parts.join(PARTS)
}

fn issue_state(issue: &IssueLine) -> String {
    [
        issue.state.to_string(),
        count(issue.spaces, "space", "spaces"),
    ]
    .join(PARTS)
}

fn run_state(run: &RunLine, palette: Palette) -> String {
    let style = match run.state {
        RunState::Passed => Style::Success,
        RunState::Failed => Style::Error,
        RunState::Running => Style::Active,
        RunState::Queued | RunState::Cancelled => Style::Muted,
    };
    let mut parts = vec![palette.paint(style, run.state.to_string())];
    if !run.failed_jobs.is_empty() {
        parts.push(run.failed_jobs.join(", "));
    }
    parts.join(PARTS)
}

fn thread_state(thread: &ThreadLine, palette: Palette) -> String {
    let mut parts = vec![thread.thread.to_string()];
    parts.extend(thread.resolved.map(|outcome| outcome.to_string()));
    parts.extend(thread.waiting_on.as_ref().map(|waiting| {
        let on = format!("waiting on {}", party(waiting));
        match waiting {
            Party::User => palette.paint(Style::Attention, &on),
            _ => on,
        }
    }));
    parts.join(PARTS)
}

fn alert_state(alert: &AlertLine) -> String {
    let read = match alert.read {
        true => "read",
        false => "unread",
    };
    [read.to_owned(), alert.message.clone()].join(PARTS)
}

fn approval_state(approval: &ApprovalLine) -> String {
    approval.status.to_string()
}

fn parties(parties: &[Party]) -> String {
    let named: Vec<String> = parties.iter().map(party).collect();
    named.join(", ")
}

fn party(party: &Party) -> String {
    match party {
        Party::User => "the user".to_owned(),
        Party::Shoal => "Shoal".to_owned(),
        Party::Space { selector } => selector.to_string(),
        Party::Unnumbered { name } => name.clone(),
    }
}

fn count(count: usize, one: &str, many: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        count => format!("{count} {many}"),
    }
}

#[cfg(test)]
mod tests;
