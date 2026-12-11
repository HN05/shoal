mod conversation;

use crate::cli::{context::CommandContext, leaf::Prints};
use shoal_protocol::reach::Question;

use crate::cli::ui::Acting;
use anyhow::{Result, ensure};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::attaching::Viewer;
use shoal_workers::attach::{Attaching, Shown, Target};

use super::viewer;
use crate::{
    cli::{
        args::sessions::{View, ViewedAgain},
        context::Context,
        output::Palette,
        recent,
        ui::{self, Fallback, NoCurrentWorkspace},
    },
    client::connection::CommandPaths,
    model::{HiddenSpaces, QueueEntry, Space, Spaces},
    sessions::Origin,
    state::QueueKind,
    terminal::Session,
};
use shoal_protocol::{
    hub::directory::{HubView, Offered},
    model::Located,
    space_names::{SpaceName, SpaceSelector},
};

impl crate::cli::leaf::LeafCommand for crate::cli::args::sessions::AttachArgs {
    const PATH: &'static [&'static str] = &["attach"];
    const EFFECT: crate::cli::leaf::Effect = crate::cli::leaf::Effect::Read;
    type Output = QueueEntry;
}

pub(super) async fn attach<C: Prints<QueueEntry>>(
    ctx: &CommandContext<C>,
    target: Option<SpaceSelector>,
    session: Option<String>,
) -> Result<i32> {
    require_attachable(ctx)?;
    let target = match resolve(ctx, target).await? {
        Chosen::Here(target) => target,
        Chosen::Elsewhere { space, machine } => {
            return view_elsewhere(ctx, space, &machine, session).await;
        }
    };
    let id = SpaceSelector::id(target.id());
    if shoal_workers::attach::here(ctx.caller(), target, session, &Callbacks(ctx)).await? {
        // Remember the space once its session was shown and still runs, so
        // `attach -` returns to the session last detached from rather than
        // the one last attached, which another terminal may still show.
        shoal_workers::history::record_attach(&ctx.paths, &id).await;
    }
    Ok(0)
}

fn require_attachable(ctx: &Context) -> Result<()> {
    ensure!(
        !ctx.inherits_scope(),
        "attach to sessions outside scoped executions"
    );
    ensure!(ctx.on_terminal(), "attach requires a terminal");
    Ok(())
}

/// Attach to the session of the agent the start of `entry`, in the space
/// `space` that `machine` runs, starts, once it runs there; that machine
/// waits for it as `queue start --attach` waits here.
pub(in crate::cli::commands) async fn attach_started_entry(
    ctx: &Context,
    space: SpaceId,
    machine: &str,
    entry: QueueEntry,
) -> Result<i32> {
    require_attachable(ctx)?;
    let followed = viewer::started(&ctx.env, space.clone(), entry).await;
    let ended = viewer::view(ctx, followed, machine).await?;
    if ended.open {
        shoal_workers::history::record_attach_elsewhere(&ctx.paths, &space);
    }
    Ok(ended.code)
}

/// Take up a view of another machine that an earlier release left for an
/// update. An attach's session is remembered for `attach -` as
/// [`view_elsewhere`] remembers it.
pub(in crate::cli::commands) async fn attach_again(
    ctx: &Context,
    again: ViewedAgain,
) -> Result<i32> {
    require_attachable(ctx)?;
    let ViewedAgain {
        space,
        machine,
        view,
    } = again;
    let session = !matches!(view, View::Demo { .. });
    let followed = viewer::resumed(&ctx.env, space.clone(), view).await;
    let ended = viewer::view_again(ctx, followed, &machine).await?;
    if ended.open && session {
        shoal_workers::history::record_attach_elsewhere(&ctx.paths, &space);
    }
    Ok(ended.code)
}

/// Remembered for `attach -` once its session was shown and still runs there.
async fn view_elsewhere(
    ctx: &Context,
    space: SpaceId,
    machine: &str,
    session: Option<String>,
) -> Result<i32> {
    let followed = viewer::session(&ctx.env, space.clone(), session).await;
    let ended = viewer::view(ctx, followed, machine).await?;
    if ended.open {
        shoal_workers::history::record_attach_elsewhere(&ctx.paths, &space);
    }
    Ok(ended.code)
}

pub(in crate::cli::commands) async fn attach_started<C: Prints<QueueEntry>>(
    ctx: &CommandContext<C>,
    space: SpaceId,
    machine: Option<&str>,
) -> Result<i32> {
    match machine {
        Some(machine) => view_elsewhere(ctx, space, machine, None).await,
        None => attach(ctx, Some(SpaceSelector::id(&space)), None).await,
    }
}

pub(in crate::cli::commands) async fn attach_for_viewer<C: Prints<QueueEntry>>(
    ctx: &CommandContext<C>,
    space: SpaceId,
    viewer: Viewer,
    machine: String,
    report: i32,
) -> Result<i32> {
    let callbacks = Callbacks(ctx);
    shoal_workers::attach::for_viewer(ctx.caller(), space, viewer, machine, report, &callbacks)
        .await
}

struct Callbacks<'a, C>(&'a CommandContext<C>);

impl<C: Prints<QueueEntry>> Attaching for Callbacks<'_, C> {
    fn pick_session<'s>(&self, sessions: &[&'s Session]) -> Result<&'s Session> {
        let labels: Vec<_> = sessions.iter().map(|session| session.label()).collect();
        let choices: Vec<_> = (sessions.iter().copied())
            .zip(&labels)
            .map(|(session, label)| (session, label.as_str()))
            .collect();
        ui::require_argument(self.0, "session", "session")?;
        ui::pick_choice(self.0, "Attach session> ", &choices)
    }

    fn stopped_commands(
        &self,
        (number, name): (SpaceNumber, &SpaceName),
        commands: &[Vec<String>],
    ) {
        super::resume::reports::stopped_commands(self.0, (number, name, None), commands);
    }

    fn resuming(&self, entry: &QueueEntry) -> Result<()> {
        let starts = match entry.kind {
            QueueKind::Launch | QueueKind::Command | QueueKind::SeedBuild => "Starting",
            QueueKind::Restore | QueueKind::Job => "Resuming",
        };
        self.0
            .emit(&format!("{starts} {}", entry.name), entry.clone())
    }

    fn show_conversation(&self, shown: Shown<'_>) {
        for line in conversation::render(&shown, Palette::stdout(false)) {
            outln!("{line}");
        }
    }

    fn typed_messages(&self) -> tokio::sync::mpsc::UnboundedReceiver<String> {
        ui::typed_lines()
    }
}

/// A chat whose agent exited has no session left.
fn attachable(spaces: Spaces) -> Spaces {
    (spaces.0.into_iter())
        .filter(|space| space.worktree().is_some() || space.space_state.live())
        .collect()
}

enum Chosen {
    Here(Target),
    Elsewhere { space: SpaceId, machine: String },
}

/// `-` is the space whose session this terminal last left running.
async fn resolve(ctx: &Context, name: Option<SpaceSelector>) -> Result<Chosen> {
    if name.as_ref().is_some_and(recent::is_previous) {
        return previous(ctx).await;
    }
    let name = match name {
        Some(SpaceSelector::Current(current)) => {
            Some(SpaceSelector::Id(ui::current_space(ctx, current).await?))
        }
        name => name,
    };
    if let Some(selector) = &name
        && let Located::Elsewhere { space, machine, .. } =
            crate::client::spaces::locate(&ctx.paths, selector.clone()).await?
    {
        return Ok(chosen_elsewhere(space.space.id, machine.name));
    }
    resolve_here(ctx, name).await
}

fn chosen_elsewhere(space: SpaceId, machine: String) -> Chosen {
    Chosen::Elsewhere { space, machine }
}

async fn previous(ctx: &Context) -> Result<Chosen> {
    let everywhere =
        crate::cli::everywhere::spaces(ctx, HiddenSpaces::Left, Question::Control).await?;
    let (spaces, view) = (everywhere.here, everywhere.elsewhere);
    let elsewhere = view.as_ref().map(HubView::attachable).unwrap_or_default();
    let id = recent::previous_among(ctx, &attachable(spaces.clone()), &elsewhere)?;
    let listed = (view.as_ref()).and_then(|view| {
        let listed = view.listed(&id)?;
        Some(chosen_elsewhere(
            id.clone(),
            view.machine_name(listed).to_owned(),
        ))
    });
    match listed {
        Some(chosen) => Ok(chosen),
        None => Ok(Chosen::Here(
            Target::among(&ctx.paths, spaces.into_chats(), id).await?,
        )),
    }
}

async fn resolve_here(ctx: &Context, name: Option<SpaceSelector>) -> Result<Chosen> {
    let spaces = crate::client::spaces::list(&ctx.paths, Question::Control).await?;
    let chats = spaces.into_chats();
    let running: Vec<Space> = (chats.iter())
        .filter(|chat| chat.space_state.live())
        .cloned()
        .collect();
    if let Some(name) = name {
        let target = match (chats.into_iter()).find(|chat| name.selects(&chat.id, chat.number)) {
            Some(chat) => Target::Chat(Box::new(chat)),
            // A named workspace needs no picker.
            None => workspace(ctx, Some(name), Fallback::CurrentDirectoryOnly).await?,
        };
        return Ok(Chosen::Here(target));
    }
    match workspace(ctx, None, Fallback::CurrentDirectoryOnly).await {
        Err(error) if error.is::<NoCurrentWorkspace>() => {}
        current => return current.map(Chosen::Here),
    }
    if let Some(chat) = checkout_chat(ctx, &running).await? {
        return Ok(Chosen::Here(Target::Chat(Box::new(chat))));
    }
    picked(ctx, chats).await
}

async fn workspace(
    ctx: &Context,
    name: Option<SpaceSelector>,
    fallback: Fallback<'_>,
) -> Result<Target> {
    let workspace = ui::choose_workspace(ctx, name, fallback).await?;
    Target::inspected(&ctx.paths, workspace).await
}

async fn picked(ctx: &Context, chats: Vec<Space>) -> Result<Chosen> {
    let places = chat_places(&ctx.paths, &chats).await;
    let places: Vec<_> = places.iter().map(|(id, place)| (id, place)).collect();
    let mut attachable = crate::terminal::session_owners(&places);
    attachable.extend(conversation_chats(&ctx.paths, &chats).await);
    let chats: Vec<_> = chats
        .into_iter()
        .filter(|chat| {
            attachable.contains(&chat.id)
                || !chat.space_state.runs()
                || chat.space_state.agent.asleep()
        })
        .collect();
    let workspaces = crate::client::spaces::list(&ctx.paths, Question::Control)
        .await?
        .into_workspaces();
    let id = ui::pick_space(
        ctx,
        workspaces,
        &chats,
        Offered::Spaces,
        "workspace",
        &attaching(),
    )
    .await?;
    match crate::client::spaces::locate(&ctx.paths, SpaceSelector::id(&id)).await? {
        Located::Elsewhere { space, machine, .. } => {
            Ok(chosen_elsewhere(space.space.id, machine.name))
        }
        Located::Here(_) => Ok(Chosen::Here(Target::among(&ctx.paths, chats, id).await?)),
    }
}

/// The running ones of `chats` whose agent runs over ACP, which an attach
/// shows the conversation of. A chat whose settings cannot be read is left
/// out.
async fn conversation_chats(paths: &CommandPaths, chats: &[Space]) -> Vec<SpaceId> {
    let mut found = Vec::new();
    for chat in chats.iter().filter(|chat| chat.space_state.runs()) {
        let target = Target::Chat(Box::new(chat.clone()));
        if target.served_over_acp(paths).await.unwrap_or(false) {
            found.push(chat.id.clone());
        }
    }
    found
}

/// A list the daemon cannot give counts as no place.
pub(in crate::cli) async fn chat_places(
    paths: &CommandPaths,
    chats: &[Space],
) -> Vec<(SpaceId, Origin)> {
    let agents = crate::client::agents::all(paths).await.unwrap_or_default();
    let owned = crate::client::places::owned_places(paths)
        .await
        .unwrap_or_default();
    let running = (agents.into_iter()).filter_map(|agent| Some((agent.space_id, agent.origin?)));
    let created = (owned.into_iter()).map(|place| (place.space_id, place.origin));
    running
        .chain(created)
        .filter(|(id, _)| chats.iter().any(|chat| chat.id == *id))
        .collect()
}

pub(in crate::cli::commands) async fn checkout_chat(
    ctx: &Context,
    chats: &[Space],
) -> Result<Option<Space>> {
    let repos = crate::client::repositories::list(&ctx.paths).await?;
    let Some(repo) = super::issues::current_checkout(&repos).await? else {
        return Ok(None);
    };
    let mut running = (chats.iter()).filter(|chat| chat.repository_id() == Some(&repo.id));
    Ok(match (running.next(), running.next()) {
        (Some(only), None) => Some(only.clone()),
        _ => None,
    })
}

pub(super) fn attaching() -> Acting {
    Acting::request(|space| crate::client::attaching::attach_request(space, Default::default()))
}

#[cfg(test)]
mod tests;
