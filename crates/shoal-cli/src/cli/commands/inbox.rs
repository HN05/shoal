use crate::cli::{
    args::space::InboxArgs,
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::reach::Question;
use shoal_selectors::Selector;
use std::collections::HashSet;

use anyhow::{Result, ensure};

use super::listing::ListFilter;
use crate::client::output::inbox::{Item, Need};
use crate::{
    cli::{
        client,
        context::Context,
        list_status::{self, ListStatus},
        output::{self, Palette, Style},
        ui::{self, Cell, WidthLimit},
    },
    model::{HiddenSpaces, QueueEntry, ReviewMark, Space, SpaceLinks},
    state::QueueState,
};
use shoal_protocol::demos::DemoUse;
use shoal_protocol::space_state::Presence;
use shoal_protocol::{approvals::ApprovalRequest, hub::directory::HubView, threads::Thread};

mod elsewhere;

pub(in crate::cli) struct Inbox {
    pub items: Vec<Item>,
    spaces: Vec<Space>,
    view: Option<HubView>,
    /// The caller's home, which untracked worktrees' paths are shown under.
    home: std::path::PathBuf,
}

impl LeafCommand for InboxArgs {
    const PATH: &'static [&'static str] = &["inbox"];
    const EFFECT: Effect = Effect::Read;
    type Output = Vec<Item>;
}

pub(super) async fn list(ctx: &CommandContext<InboxArgs>, filter: &ListFilter) -> Result<i32> {
    let inbox = Inbox::request(ctx, filter).await?;
    // Only text rows name repositories.
    let repositories = if ctx.json {
        Vec::new()
    } else {
        ui::repository_choices(crate::client::repositories::list(&ctx.paths).await?).await
    };
    let rows = inbox.rows(
        &repositories,
        Palette::stdout(ctx.json),
        output::stdout_width(ctx.json),
    );
    ctx.show(inbox.items, |_| {
        for row in &rows {
            outln!("{row}");
        }
        if rows.is_empty() {
            outln!("Nothing needs you");
        }
    })?;
    Ok(0)
}

impl Inbox {
    pub(in crate::cli) async fn request(ctx: &Context, filter: &ListFilter) -> Result<Self> {
        // Without its token, the daemon would answer a workspace process as the user.
        ensure!(
            ctx.paths.is_scoped() || !ctx.inherits_scope(),
            "a workspace process that cleared its scope token cannot list the inbox"
        );
        let everywhere =
            crate::cli::everywhere::spaces(ctx, HiddenSpaces::Left, Question::Control).await?;
        let spaces = everywhere.here.shown(HiddenSpaces::Left);
        let view = everywhere.elsewhere;
        let existing: HashSet<SpaceId> = spaces.iter().map(|space| space.id.clone()).collect();
        // Scoped processes see the spaces of their own tree. A stopped space
        // keeps its threads.
        let mut spaces = spaces.into_parties();
        spaces.retain(|space| filter.keeps_space(space, &[ListStatus::of(space)]));
        let threads = crate::client::threads::for_user(&ctx.paths).await?.threads;
        let requests = crate::client::approvals::list(&ctx.paths, None).await?;
        let detached = |request: &ApprovalRequest| {
            !existing.contains(&request.space_id)
                && request
                    .repository_id
                    .as_ref()
                    .is_some_and(|repository| filter.keeps_detached(repository))
        };
        let demos = crate::client::demos::running(&ctx.paths, None, DemoUse::Watch).await?;
        let mut items = decision_items(threads, requests, &spaces, detached);
        items.extend(space_items(&spaces));
        let entries = crate::client::queue::entries(&ctx.paths).await?;
        items.extend(failed_starts(entries, &spaces));
        items.extend(
            demos
                .into_iter()
                .filter(|demo| spaces.iter().any(|space| space.id == demo.workspace_id))
                .map(|demo| Item::Demo { demo }),
        );
        // Workspace processes see their own tree, which no untracked worktree
        // or daemon-wide failure is in, unless their `notifications`
        // permission shows them what the user sees.
        let notifications = crate::config::permissions::PermissionKey::Notifications;
        if crate::cli::commands::authorization::permits(ctx, notifications).await? {
            let untracked = crate::client::workspaces::untracked_worktrees(&ctx.paths).await?;
            items.extend(
                untracked
                    .into_iter()
                    .filter(|worktree| filter.keeps_detached(&worktree.repository_id))
                    .map(|worktree| Item::Untracked { worktree }),
            );
            if filter.keeps_daemon() {
                let status = client::status(&ctx.paths).await?;
                if let Some(disk) = status.as_ref().and_then(|s| s.disk.as_ref()) {
                    items.insert(
                        0,
                        Item::Disk {
                            message: disk.summary(),
                        },
                    );
                }
                let error = status.and_then(|status| status.cleanup_error);
                items.extend(error.map(|error| Item::Cleanup { error }));
            }
            let failing = crate::client::repositories::failing_syncs(&ctx.paths).await?;
            items.extend(
                failing
                    .into_iter()
                    .filter(|sync| filter.keeps_detached(&sync.repository_id))
                    .map(|sync| Item::SyncFailed { sync }),
            );
        }
        items.extend(elsewhere::items(view.as_ref(), |remote| {
            filter.keeps_remote(remote)
        }));
        Ok(Self {
            items,
            spaces,
            view,
            home: ctx.paths.home.clone(),
        })
    }

    pub(in crate::cli) fn rows(
        &self,
        repositories: &[(String, String)],
        palette: Palette,
        width: Option<usize>,
    ) -> Vec<String> {
        let machines = self.machines();
        let repository = |item| self.repository_name(item, repositories);
        let names = ui::named_repository_cells(self.items.iter().map(repository));
        let cells: Vec<[Cell; 7]> = (self.items.iter().zip(names))
            .map(|(item, repository)| {
                [
                    item.kind(),
                    (item.name(repositories), None),
                    machine_cell(machines.as_ref(), item),
                    (repository, None),
                    item.mode(),
                    (item.text(&self.home), None),
                    (item.note(), Some(Style::Muted)),
                ]
            })
            .collect();
        let limit = width.map(|width| WidthLimit { column: 5, width });
        ui::aligned_to(cells, palette, limit)
    }

    fn machines(&self) -> Option<ui::Machines<'_>> {
        let elsewhere = |item: &Item| matches!(item, Item::Elsewhere { .. });
        let view = self.view.as_ref()?;
        self.items
            .iter()
            .any(elsewhere)
            .then(|| ui::Machines::new(view))
    }

    fn repository_name<'a>(
        &'a self,
        item: &'a Item,
        repositories: &'a [(String, String)],
    ) -> Option<&'a str> {
        if let Item::Elsewhere { space, .. } = item {
            return (space.space.repository.as_ref()).map(|origin| origin.name.as_str());
        }
        let id = repository_of(&self.spaces, item)?;
        let named = repositories.iter().find(|(repository, _)| id == repository);
        named.map(|(_, name)| name.as_str())
    }
}

fn machine_cell(machines: Option<&ui::Machines<'_>>, item: &Item) -> Cell {
    match (machines, item) {
        (None, _) => (String::new(), None),
        (Some(machines), Item::Elsewhere { space, .. }) => machines.cell_of(space),
        (Some(machines), _) => machines.here(),
    }
}

fn repository_of<'a>(spaces: &'a [Space], item: &'a Item) -> Option<&'a RepositoryId> {
    let id = item.space_id();
    (spaces.iter())
        .find(|space| Some(&space.id) == id)
        .and_then(|space| space.repository_id())
        .or_else(|| item.repository_id())
}

fn decision_items(
    threads: impl IntoIterator<Item = Thread>,
    requests: Vec<ApprovalRequest>,
    spaces: &[Space],
    detached: impl Fn(&ApprovalRequest) -> bool,
) -> Vec<Item> {
    let asked = |id: &SpaceId| spaces.iter().any(|space| space.id == *id);
    let numbered_here = |thread: &Thread| {
        asked(&thread.space_id) || (thread.numbers.iter()).any(|party| asked(&party.space_id))
    };
    let threads = (threads.into_iter())
        .filter(|thread| numbered_here(thread))
        .map(|thread| Item::Thread {
            thread: Box::new(thread),
        });
    let requests = requests
        .into_iter()
        .filter(|request| {
            request.waits_for_user() && (asked(&request.space_id) || detached(request))
        })
        .map(|request| Item::Approval { request });
    threads.chain(requests).collect()
}

fn failed_starts(entries: Vec<QueueEntry>, spaces: &[Space]) -> Vec<Item> {
    let number = |id: &SpaceId| {
        (spaces.iter())
            .find(|space| space.id == *id)
            .map(|space| space.number)
    };
    (entries.into_iter())
        .filter(|entry| entry.state == QueueState::Failed)
        .filter_map(|entry| {
            let space = entry.space()?.clone();
            let number = number(&space)?;
            Some(Item::StartFailed {
                entry,
                space,
                number,
            })
        })
        .collect()
}

fn space_items(spaces: &[Space]) -> Vec<Item> {
    let with_status =
        |status| (spaces.iter()).filter(move |space| ListStatus::of(*space) == status);
    let waiting = (with_status(ListStatus::NeedsInput)).map(|space| Item::NeedsInput {
        space: space.clone(),
    });
    let blocked = (with_status(ListStatus::Blocked)).map(|space| Item::Blocked {
        space: space.clone(),
    });
    let failed = (spaces.iter())
        .filter(|space| space.space_state.presence == Presence::Failed)
        .map(|space| Item::Failed {
            space: space.clone(),
        });
    let asleep = with_status(ListStatus::Asleep)
        .filter(|space| space.space_state.agent.asleep())
        .map(|space| Item::Asleep {
            space: space.clone(),
        });
    let ready = (spaces.iter())
        .filter(|space| !finished(space))
        .filter(|space| list_status::marks_wait(space.space_state.agent.turn()))
        .flat_map(|space| {
            (space.review.iter()).map(|mark| Item::Ready {
                space: space.clone(),
                mark: mark.clone(),
            })
        });
    let done = (spaces.iter())
        .filter(|space| finished(space) && space.space_state.agent.runs())
        .map(|space| Item::Done {
            space: space.clone(),
        });
    (waiting.chain(blocked).chain(failed))
        .chain(asleep)
        .chain(ready)
        .chain(done)
        .collect()
}

/// Whether nothing is left to review once its agent stops: no branch waits.
fn finished(space: &Space) -> bool {
    space.done() && space.worktree().is_none()
}

/// Operations on the client type [`Item`] that only the `shoal` command uses.
pub(crate) trait ItemExt {
    fn space_id(&self) -> Option<&SpaceId>;

    /// The repository that owns a proposed issue, which outlives the
    /// workspace that proposed it, or an untracked worktree.
    fn repository_id(&self) -> Option<&RepositoryId>;

    /// What the row names: its space, marked when a proposal outlived it,
    /// an untracked worktree's directory, or the repository whose sync
    /// failed, which the repository column leaves out when every row shares
    /// it. Repositories are `(id, name)` pairs.
    fn name(&self, repositories: &[(String, String)]) -> String;

    fn kind(&self) -> Cell;

    fn mode(&self) -> Cell;

    fn text(&self, home: &std::path::Path) -> String;

    fn note(&self) -> String;
}

impl ItemExt for Item {
    fn space_id(&self) -> Option<&SpaceId> {
        match self {
            Self::Thread { thread } => Some(&thread.space_id),
            Self::Approval { request } => Some(&request.space_id),
            Self::NeedsInput { space }
            | Self::Blocked { space }
            | Self::Failed { space }
            | Self::Asleep { space }
            | Self::Ready { space, .. }
            | Self::Done { space } => Some(&space.id),
            Self::Demo { demo } => Some(&demo.workspace_id),
            Self::StartFailed { space, .. } => Some(space),
            Self::Elsewhere { space, .. } => Some(&space.space.id),
            Self::Untracked { .. }
            | Self::Disk { .. }
            | Self::Cleanup { .. }
            | Self::SyncFailed { .. } => None,
        }
    }

    fn repository_id(&self) -> Option<&RepositoryId> {
        match self {
            Self::Approval { request } => request.repository_id.as_ref(),
            Self::Untracked { worktree } => Some(&worktree.repository_id),
            Self::SyncFailed { sync } => Some(&sync.repository_id),
            _ => None,
        }
    }

    fn name(&self, repositories: &[(String, String)]) -> String {
        let name: &str = match self {
            Self::Thread { thread } => &thread.space,
            Self::Approval { request } => return super::approvals::space_label(request),
            Self::NeedsInput { space }
            | Self::Blocked { space }
            | Self::Failed { space }
            | Self::Asleep { space }
            | Self::Ready { space, .. }
            | Self::Done { space } => &space.name,
            Self::Demo { demo } => &demo.workspace,
            Self::StartFailed { entry, .. } => &entry.name,
            Self::Elsewhere { space, .. } => &space.space.name,
            // The directory a workspace adopting it would be named after.
            Self::Untracked { worktree } => worktree
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default(),
            Self::Disk { .. } | Self::Cleanup { .. } => "",
            Self::SyncFailed { sync } => repositories
                .iter()
                .find(|(id, _)| id == &sync.repository_id)
                .map_or(sync.repository_id.as_str(), |(_, name)| name.as_str()),
        };
        name.to_owned()
    }

    fn kind(&self) -> Cell {
        let (label, style) = match self {
            Self::Thread { thread } => {
                return (
                    format!("thread {}", thread.number.thread()),
                    Some(Style::Warning),
                );
            }
            Self::Approval { request } => {
                return (
                    format!("approval {}", request.number.approval()),
                    Some(Style::Warning),
                );
            }
            Self::NeedsInput { .. } => ("needs input", Style::Warning),
            Self::Blocked { .. } => ("blocked", Style::Warning),
            Self::Failed { .. } => ("failed", Style::Error),
            Self::StartFailed { .. } => ("start failed", Style::Error),
            Self::Asleep { .. } => ("asleep", Style::Idle),
            Self::Ready { .. } => ("ready", Style::Success),
            Self::Done { .. } => ("finished", Style::Success),
            Self::Demo { .. } => ("demo", Style::Success),
            Self::Untracked { .. } => ("untracked", Style::Warning),
            Self::Disk { .. } => ("disk", Style::Error),
            Self::Cleanup { .. } => ("cleanup", Style::Error),
            Self::SyncFailed { .. } => ("sync failed", Style::Warning),
            Self::Elsewhere { need, .. } => return elsewhere::kind(need),
        };
        (label.into(), Some(style))
    }

    fn text(&self, home: &std::path::Path) -> String {
        let title = |space: &Space| space.links.issue_title().unwrap_or_default().to_owned();
        match self {
            Self::Thread { thread } => thread.one_line(),
            Self::Approval { request } => super::approvals::about(request),
            Self::NeedsInput { space } | Self::Done { space } => title(space),
            Self::Blocked { space } => blocked_by(space.progress.as_ref()),
            Self::Asleep { space } => asleep(space.asleep.as_ref(), space.sleep),
            Self::Failed { space } => (space.worktree())
                .and_then(|worktree| worktree.error.as_deref()?.lines().next())
                .map_or_else(|| title(space), str::to_owned),
            // A mark on the space itself needs no label beside its name.
            Self::Ready { space, mark } if mark.url.is_none() => title(space),
            Self::Ready { space, mark } => marked(mark, &space.links),
            Self::Demo { demo } => demo.launch.name.clone(),
            Self::StartFailed { entry, .. } => entry.error.clone().unwrap_or_default(),
            Self::Elsewhere { space, need } => elsewhere::text(space, need),
            Self::Untracked { worktree } => home_relative(&worktree.path, home),
            Self::Disk { message } => message.clone(),
            Self::Cleanup { error } => error.clone(),
            Self::SyncFailed { sync } => sync
                .error
                .as_deref()
                .and_then(|error| error.lines().next())
                .unwrap_or_default()
                .to_owned(),
        }
    }

    fn mode(&self) -> Cell {
        match self {
            Self::NeedsInput { space }
            | Self::Blocked { space }
            | Self::Failed { space }
            | Self::Asleep { space }
            | Self::Ready { space, .. }
            | Self::Done { space } => {
                ui::space_mode_cell(space.worktree().is_some(), space.mode.as_ref())
            }
            Self::Elsewhere { space, .. } => {
                ui::space_mode_cell(space.space.worktree.is_some(), space.space.mode.as_ref())
            }
            _ => (String::new(), None),
        }
    }

    fn note(&self) -> String {
        match self {
            Self::Thread { thread }
            | Self::Elsewhere {
                need: Need::Thread(thread),
                ..
            } => thread_note(thread),
            Self::Untracked { .. } => "adopt it with shoal worktree add --adopt".to_owned(),
            Self::SyncFailed { .. } => "retry with shoal repo sync".to_owned(),
            Self::Asleep { space } => ui::wake_now(space.number, space.sleep),
            Self::StartFailed { number, .. } => {
                format!(
                    "start it again with shoal resume {number}, or remove it with shoal rm {number}",
                    number = Selector::from(number)
                )
            }
            _ => String::new(),
        }
    }
}

fn thread_note(thread: &Thread) -> String {
    let last = thread.last_turn();
    let recommendation = (last.and_then(|post| post.post.ui.as_ref()?.recommendation()))
        .map(|recommendation| format!("recommends {recommendation}"));
    let names: Vec<&str> = (last.into_iter())
        .flat_map(|post| &post.files)
        .map(|file| file.name.as_str())
        .collect();
    let files = (!names.is_empty()).then(|| format!("files: {}", names.join(", ")));
    recommendation
        .into_iter()
        .chain(files)
        .collect::<Vec<_>>()
        .join("; ")
}

fn asleep(asleep: Option<&crate::model::Asleep>, sleep: Option<crate::state::Sleep>) -> String {
    asleep
        .map(|agent| ui::asleep_label(agent, sleep))
        .unwrap_or_default()
}

fn blocked_by(progress: Option<&shoal_protocol::progress::Progress>) -> String {
    let mut blockers =
        (progress.into_iter()).flat_map(shoal_protocol::progress::Progress::all_blockers);
    let Some((_, first)) = blockers.next() else {
        return String::new();
    };
    let text = format!("{}: {}", first.cause(), first.reason);
    match blockers.count() {
        0 => text,
        more => format!("{text} (and {more} more)"),
    }
}

fn marked(mark: &ReviewMark, links: &SpaceLinks) -> String {
    let label = ui::mark_label(mark);
    match links.issue_title() {
        Some(issue) => format!("{label} {issue}"),
        None => label,
    }
}

/// A path under `home` as `~/…`, which keeps its end in view when a row is
/// cut to fit.
fn home_relative(path: &std::path::Path, home: &std::path::Path) -> String {
    match path.strip_prefix(home).ok() {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests;
