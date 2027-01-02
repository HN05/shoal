use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::executions::{ProxyRetry, TurnRetry};
use shoal_protocol::model::{AgentRestart, Asleep, KeptLease, Located, Space, SpacePlaces};
use shoal_protocol::protocol::ConfigTarget;
use shoal_protocol::sections::Sessions;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::state::Sleep;
use shoal_protocol::time::UnixTime;
use shoal_selectors::Section;

use crate::cli::{
    context::Context,
    output::{Palette, Style},
    ui,
};
use crate::client::{output::items::SessionView, transcripts};

/// The session section of the space `number` names, with the terminal
/// sessions and transcripts this machine finds of its sessions.
pub(in crate::cli::commands) async fn view(
    ctx: &Context,
    number: SpaceNumber,
    sessions: Sessions,
) -> Result<SessionView> {
    let located = crate::client::spaces::locate(&ctx.paths, SpaceSelector::Number(number));
    let Located::Here(space) = located.await? else {
        let space = shoal_selectors::Selector::Space(number);
        bail!("{space} runs on another machine, which keeps its sessions");
    };
    let places = crate::client::places::places(&ctx.paths, SpaceSelector::id(&space.id));
    let places = places.await?;
    let found = terminal_sessions(ctx, &space, &places).await;
    let (terminal_sessions, terminal_sessions_error) = listed(found);
    let found = transcripts::space_transcripts(&ctx.paths, space.id.clone(), &ctx.env);
    let (transcripts, transcripts_error) = listed(found.await);
    Ok(SessionView {
        section: Section::Sessions,
        sessions,
        places: places.places,
        terminal_sessions: (terminal_sessions.into_iter())
            .map(crate::terminal::Session::output)
            .collect(),
        terminal_sessions_error,
        transcripts,
        transcripts_error,
    })
}

pub(in crate::cli::commands) fn listed<T>(found: Result<Vec<T>>) -> (Vec<T>, Option<String>) {
    match found {
        Ok(found) => (found, None),
        Err(error) => (Vec::new(), Some(format!("{error:#}"))),
    }
}

/// The terminal sessions at the `places` in which the agents of `space`
/// run.
pub(in crate::cli::commands) async fn terminal_sessions(
    ctx: &Context,
    space: &Space,
    places: &SpacePlaces,
) -> Result<Vec<crate::terminal::Session>> {
    let settings = shoal_workers::settings::of(&ctx.paths, ConfigTarget::space(space)).await?;
    crate::terminal::sessions(
        &settings,
        &crate::terminal::Recorded::space(&places.executions, &places.places),
    )
    .await
}

/// What the section shows of the agent of the space `number` names, then
/// its terminal sessions and transcripts, or a line saying it holds
/// nothing.
pub(in crate::cli::commands) fn lines(
    view: &SessionView,
    number: SpaceNumber,
    palette: Palette,
    now: UnixTime,
) -> Vec<String> {
    let mut lines = agent_lines(&view.sessions, number, now);
    lines.extend(
        (view.terminal_sessions.iter()).map(|session| format!("terminal {}", session.label())),
    );
    lines.extend(warning(view.terminal_sessions_error.as_ref(), palette));
    for transcript in &view.transcripts {
        let session = &transcript.session;
        let current = if session.current { "  current" } else { "" };
        let path = match (&transcript.path, &transcript.error) {
            (Some(path), _) => path.display().to_string(),
            (None, Some(error)) => palette.paint(Style::Warning, error),
            (None, None) => "no transcript on this machine".to_owned(),
        };
        lines.push(format!(
            "{}  {}{current}  {path}",
            session.agent, session.session
        ));
    }
    lines.extend(warning(view.transcripts_error.as_ref(), palette));
    match lines.is_empty() {
        true => vec![format!("No {}.", Section::Sessions)],
        false => lines,
    }
}

fn warning(error: Option<&String>, palette: Palette) -> Option<String> {
    error.map(|error| palette.paint(Style::Warning, error))
}

fn agent_lines(sessions: &Sessions, number: SpaceNumber, now: UnixTime) -> Vec<String> {
    let mut lines = Vec::new();
    lines.extend(
        sessions
            .agent
            .as_ref()
            .map(|agent| format!("agent: {agent}")),
    );
    lines.extend(sessions.mode.as_ref().map(|mode| format!("mode: {mode}")));
    lines.extend(
        sessions
            .turn
            .map(|turn| format!("state: {}", ui::agent_state_label(turn))),
    );
    lines.extend(
        (sessions.prompt_cache_expires_at)
            .map(|expires_at| format!("prompt cache: {}", prompt_cache_label(expires_at, now))),
    );
    lines.extend(
        sleep_label(number, sessions.sleep, sessions.wake_at)
            .map(|sleep| format!("sleep: {sleep}")),
    );
    if let Some(asleep) = &sessions.asleep {
        lines.extend(asleep_lines(asleep, number, sessions.sleep));
    }
    lines.extend(sessions.restart.as_ref().map(restart_line));
    lines.extend(
        (sessions.queued.as_ref())
            .map(|entry| format!("queued: {}", ui::queue_status_label(entry))),
    );
    lines.extend(
        (sessions.proxy_retry.as_ref())
            .map(|retry| format!("API retry: {}", proxy_retry_label(retry, now))),
    );
    lines.extend(
        (sessions.turn_retry.as_ref())
            .map(|retry| format!("turn retry: {}", turn_retry_label(retry))),
    );
    lines
}

fn prompt_cache_label(expires_at: UnixTime, now: UnixTime) -> String {
    let at = expires_at.local_minutes();
    if expires_at > now {
        format!("expires at {at}")
    } else {
        format!("expired at {at}")
    }
}

fn sleep_label(
    number: SpaceNumber,
    sleep: Option<Sleep>,
    wake_at: Option<UnixTime>,
) -> Option<String> {
    if sleep.is_none() && wake_at.is_none() {
        return None;
    }
    let until = match sleep {
        Some(Sleep::Turn) => "until the next turn".to_owned(),
        Some(Sleep::Manual) => format!(
            "manual (shoal sleep {} --undo)",
            shoal_selectors::Selector::from(number)
        ),
        Some(Sleep::Permanent) => "permanent".to_owned(),
        None => "awake".to_owned(),
    };
    Some(match wake_at {
        Some(at) => format!("{until}; timer at {}", at.local_minutes()),
        None => until,
    })
}

fn asleep_lines(asleep: &Asleep, number: SpaceNumber, sleep: Option<Sleep>) -> Vec<String> {
    let mut lines = vec![format!(
        "asleep: {}; {}",
        ui::asleep_label(asleep, sleep),
        ui::wake_now(number, sleep)
    )];
    if !asleep.keeps.is_empty() {
        let kept: Vec<String> = asleep.keeps.iter().map(kept_label).collect();
        lines.push(format!("keeps: {}", kept.join(", ")));
    }
    lines
}

fn kept_label(kept: &KeptLease) -> String {
    let mut label = kept.kind.to_string();
    if let Some(name) = &kept.name {
        label += &format!(" {name}");
    }
    if let Some(until) = kept.until {
        label += &format!(" (until {})", until.local_minutes());
    }
    label
}

fn restart_line(restart: &AgentRestart) -> String {
    let mut line = format!("restart: {}", ui::restart_label(restart));
    if restart.fresh {
        line += ", in a new session";
    }
    if let Some(prompt) = &restart.prompt {
        line += &format!(", with the prompt {prompt:?}");
    }
    if restart.in_place {
        line += ", in place";
    }
    if let Some(change) = &restart.change {
        line += &format!(", with {}", change.assignments().join(" "));
    }
    line
}

fn proxy_retry_label(retry: &ProxyRetry, now: UnixTime) -> String {
    format!(
        "{} (attempt {} failed), next attempt in {}s",
        retry.failure.describe(),
        retry.attempt,
        retry.next_at.duration_since(now).as_secs()
    )
}

fn turn_retry_label(retry: &TurnRetry) -> String {
    let (failure, attempt) = (retry.failure.describe(), retry.attempt);
    if retry.delivered {
        format!("{failure} (attempt {attempt}), agent asked to continue")
    } else {
        let due = retry.due_at.local_minutes();
        format!("{failure} (attempt {attempt}) at {due}")
    }
}

#[cfg(test)]
mod tests;
