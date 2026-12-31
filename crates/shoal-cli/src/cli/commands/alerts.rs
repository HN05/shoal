use crate::cli::args::coordination::{AlertClearArgs, AlertWithdrawArgs};
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::alerts::AlertListing;
use std::io::{IsTerminal, Write};

use anyhow::{Result, ensure};

use crate::{
    cli::{
        args::coordination::AlertListArgs,
        client,
        context::Context,
        output::{Palette, Style},
        ui::{self, Fallback},
    },
    client::alerts::{self, Watch},
    installed::{self, arguments::arguments_with},
};
use shoal_protocol::{
    alerts::{Alert, AlertCursor, AlertRecipient, Sender, ShownAlert, Withdrawn},
    hub::SelectedMachine,
    protocol::AlertsFor,
    space_names::SpaceSelector,
};

mod menu;

/// Whose alerts a listing shows, and whether showing them marks them read,
/// as it does those of one recipient.
struct Listing {
    to: AlertsFor,
    marks_read: bool,
}

impl LeafCommand for AlertListArgs {
    const PATH: &'static [&'static str] = &["alert", "list"];
    const EFFECT: Effect = Effect::Read;
    type Output = AlertListing;
}

impl LeafCommand for AlertClearArgs {
    const PATH: &'static [&'static str] = &["alert", "clear"];
    const EFFECT: Effect = Effect::Action;
    type Output = shoal_protocol::alerts::Cleared;
}

impl LeafCommand for AlertWithdrawArgs {
    const PATH: &'static [&'static str] = &["alert", "withdraw"];
    const EFFECT: Effect = Effect::Action;
    type Output = Withdrawn;
}

pub(super) async fn list(ctx: &CommandContext<AlertListArgs>, args: AlertListArgs) -> Result<i32> {
    refuse_workspace_processes(ctx)?;
    let machine = super::listing_machine::select(ctx, args.machine.clone()).await?;
    if args.follow {
        return follow(
            ctx,
            args.keep_unread,
            args.resume.unwrap_or_default(),
            machine.as_ref(),
        )
        .await;
    }
    let listing = listing(ctx, &args).await?;
    let recorded_on = machine.as_ref().map(|machine| machine.location.clone());
    let shown = alerts::list_from(
        &ctx.paths,
        listing.to.clone(),
        args.unread,
        args.limit,
        recorded_on,
    )
    .await?;
    let picked = machine.is_none() && !args.print && ctx.interactive_output();
    let code = match picked {
        true => menu::choose(ctx, &shown).await?,
        false => print(ctx, &shown, args.unread, machine.as_ref()).map(|()| 0)?,
    };
    // Shown once: exactly what this listing showed does not come back as
    // new.
    if listing.marks_read && !args.keep_unread && !shown.is_empty() {
        alerts::mark_listing_read(&ctx.paths, &listing.to, &shown).await?;
    }
    if machine.is_none() && !picked && args.unread && matches!(listing.to, AlertsFor::User) {
        remaining(ctx, &shown, args.keep_unread).await?;
    }
    Ok(code)
}

async fn listing(ctx: &Context, args: &AlertListArgs) -> Result<Listing> {
    if args.all {
        return Ok(Listing {
            to: AlertsFor::Every,
            marks_read: false,
        });
    }
    let named = ui::given_space(ctx, args.space.clone(), args.by_item.clone()).await?;
    if let Some(space) = named {
        let space = ui::select_space(ctx, Some(space), Fallback::OwnSpace).await?;
        return Ok(Listing {
            to: AlertsFor::Space { space },
            marks_read: true,
        });
    }
    let to = match args.machine.is_none() && in_own_space(ctx) {
        true => AlertsFor::Space {
            space: own_space(ctx).await?,
        },
        false => AlertsFor::User,
    };
    Ok(Listing {
        to,
        marks_read: true,
    })
}

/// Whether this process acts in a space of its own, a scoped one or its
/// chat's agent, whose alerts are its own and whose sends go up.
pub(in crate::cli::commands) fn in_own_space(ctx: &Context) -> bool {
    ctx.paths.is_scoped() || crate::env::own_space_without_worktree(&ctx.env).is_some()
}

/// The space of the caller's own agent, whose alerts it reads: its chat's
/// when it runs under one outside any workspace scope, otherwise its
/// workspace's.
pub(in crate::cli::commands) async fn own_space(ctx: &Context) -> Result<SpaceSelector> {
    ui::select_space(ctx, None, Fallback::OwnSpace).await
}

/// The space this process sends and withdraws alerts as, which the daemon
/// takes from a scoped caller's scope; none for the user, whom a process
/// that cleared its scope token may not act as.
pub(super) async fn sending_space(ctx: &Context) -> Result<Option<SpaceSelector>> {
    refuse_workspace_processes(ctx)?;
    match in_own_space(ctx) {
        true => Ok(Some(own_space(ctx).await?)),
        false => Ok(None),
    }
}

fn print(
    ctx: &CommandContext<AlertListArgs>,
    shown: &[Alert],
    unread: bool,
    machine: Option<&SelectedMachine>,
) -> Result<()> {
    ctx.show_listing(machine, shown.to_vec(), |shown| {
        let now = crate::time::UnixTime::now();
        let rows = shown.iter().map(|alert| cells(alert, now)).collect();
        let lines = ui::aligned(rows, Palette::stdout(ctx.json));
        for (line, alert) in lines.iter().zip(shown) {
            outln!("{}", with_files(line, alert));
        }
        if shown.is_empty() {
            outln!("No {}alerts", if unread { "unread " } else { "" });
        }
    })
}

async fn remaining(ctx: &Context, shown: &[Alert], keep_unread: bool) -> Result<()> {
    let Some(status) = client::status(&ctx.paths).await? else {
        return Ok(());
    };
    // A listing kept unread still counts what it printed.
    let printed = if keep_unread { shown.len() } else { 0 };
    let remaining = status.unread_notifications.saturating_sub(printed as u64);
    if remaining > 0 {
        eprintln!(
            "{remaining} more unread alert{}; run shoal alert list --unread again",
            if remaining == 1 { "" } else { "s" }
        );
    }
    Ok(())
}

pub(super) async fn clear(ctx: &CommandContext<AlertClearArgs>) -> Result<i32> {
    refuse_workspace_processes(ctx)?;
    let cleared = alerts::clear(&ctx.paths).await?;
    ctx.show(cleared, |cleared| match cleared.cleared {
        0 => outln!("No alerts"),
        n => outln!("Cleared {n} alert{}", if n == 1 { "" } else { "s" }),
    })?;
    Ok(0)
}

/// The daemon takes a scoped process's alerts only as its scope and
/// `notifications` permission allow; this refuses a descendant that cleared
/// its scope token, which the daemon would take for the user.
pub(super) fn refuse_workspace_processes(ctx: &Context) -> Result<()> {
    ensure!(
        ctx.paths.is_scoped() || !ctx.inherits_scope(),
        "workspace processes read, send and withdraw alerts only with their scope token"
    );
    Ok(())
}

pub(super) async fn withdraw(
    ctx: &CommandContext<AlertWithdrawArgs>,
    id: i64,
    space: Option<SpaceSelector>,
) -> Result<i32> {
    let withdrawn = take_back(ctx, id, None, space).await?;
    let code = exit_code(&withdrawn);
    ctx.show(withdrawn, print_withdrawal)?;
    Ok(code)
}

/// Withdraw the alert `id` from each recipient that has not read it, or the
/// one a list `shown` it as, whose number a hub may since have given to a
/// newer alert.
async fn take_back(
    ctx: &Context,
    id: i64,
    shown: Option<ShownAlert>,
    space: Option<SpaceSelector>,
) -> Result<Withdrawn> {
    let from = sending_space(ctx).await?;
    alerts::withdraw(&ctx.paths, id, shown, space, from).await
}

fn exit_code(withdrawn: &Withdrawn) -> i32 {
    i32::from(!withdrawn.unreached.is_empty())
}

fn print_withdrawal(withdrawn: &Withdrawn) {
    for line in withdrawal(withdrawn) {
        outln!("{line}");
    }
}

/// What a withdrawal did, naming the spaces of an alert that went to
/// several, and what it could not take back.
fn withdrawal(withdrawn: &Withdrawn) -> Vec<String> {
    let Withdrawn {
        id,
        message,
        taken,
        waiting,
        unreached,
    } = withdrawn;
    let alert = shoal_protocol::alerts::selector(*id);
    let mut lines = vec![match taken.any() || !waiting.is_empty() {
        true => format!("Withdrew alert {alert}: {message}"),
        false => format!("Alert {alert} not withdrawn: {message}"),
    }];
    let several = taken.spaces.len() + taken.read_by.len() > 1;
    if several && !taken.spaces.is_empty() {
        lines.push("Taken back from:".to_owned());
        lines.extend(spaces(&taken.spaces));
    }
    if !taken.read_by.is_empty() {
        lines.push("Already read in:".to_owned());
        lines.extend(spaces(&taken.read_by));
    }
    for machine in waiting {
        lines.push(format!(
            "{} is offline and withdraws it once it connects.",
            machine.name
        ));
    }
    for failed in unreached {
        lines.push(format!(
            "Not withdrawn on {}: {}",
            failed.machine.name, failed.error
        ));
    }
    lines
}

fn spaces(spaces: &[AlertRecipient]) -> impl Iterator<Item = String> + '_ {
    spaces.iter().map(|space| format!("  {}", space.label()))
}

/// The daemon marks each alert read as it delivers it unless `keep_unread`. On
/// a terminal, each alert is also raised as a terminal notification, so the
/// emulator can show it while another window has focus.
async fn follow(
    ctx: &CommandContext<AlertListArgs>,
    keep_unread: bool,
    after: AlertCursor,
    machine: Option<&SelectedMachine>,
) -> Result<i32> {
    let recorded_on = machine.map(|machine| machine.location.clone());
    let mut watch = Watch::from_machine(&ctx.paths, keep_unread, after, recorded_on).await?;
    if !ctx.json {
        super::listing_machine::heading(machine);
    }
    let palette = Palette::stdout(ctx.json);
    let raise = !ctx.json && std::io::stdout().is_terminal();
    loop {
        // The installed release follows on from the alerts this one printed.
        let delivered = watch.delivered().to_string();
        installed::resume_with(move || arguments_with("--resume", Some(delivered)));
        let alert = watch.next(&ctx.paths).await?;
        ctx.show(
            crate::client::output::Listing::new(machine, alert.clone()),
            |_| {
                outln!("{}", render(&alert, palette, crate::time::UnixTime::now()));
            },
        )?;
        if raise {
            crate::stdout::write(|stdout| {
                stdout.write_all(terminal_notification(&alert).as_bytes())?;
                stdout.flush()
            })?;
        }
    }
}

/// OSC 9 desktop notification, shown by iTerm2, Ghostty, WezTerm, and Kitty
/// and ignored by terminals without it. Control characters would end or
/// corrupt the sequence, so they are dropped from the text.
fn terminal_notification(alert: &Alert) -> String {
    let text: String = format!("Shoal {}: {}", sender(alert), alert.rendered_message())
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    format!("\x1b]9;{text}\x07")
}

fn render(alert: &Alert, palette: Palette, now: crate::time::UnixTime) -> String {
    let line = ui::aligned(vec![cells(alert, now)], palette).concat();
    with_files(&line, alert)
}

fn with_files(line: &str, alert: &Alert) -> String {
    std::iter::once(line.to_owned())
        .chain((alert.files.iter()).map(|file| format!("  Attached file: {}", file.shown())))
        .collect::<Vec<_>>()
        .join("\n")
}

fn cells(alert: &Alert, now: crate::time::UnixTime) -> [ui::Cell; 5] {
    let recipient = match &alert.recipient {
        Some(recipient) => format!("to {}", recipient.label()),
        None => "to user".to_owned(),
    };
    [
        (alert.created_at.local_ago(now), Some(Style::Muted)),
        (
            shoal_protocol::alerts::selector(alert.id).to_string(),
            Some(Style::Muted),
        ),
        (sender(alert), Some(Style::Heading)),
        (recipient, Some(Style::Muted)),
        (alert.rendered_message(), None),
    ]
}

fn sender(alert: &Alert) -> String {
    let sender = match (alert.sender, alert.space_label(), &alert.space_id) {
        (Sender::User, ..) => "user".to_owned(),
        (_, Some(space), _) => space,
        (Sender::Space, None, Some(id)) => id.to_string(),
        (_, None, _) => "shoal".to_owned(),
    };
    match &alert.machine {
        Some(machine) => format!("{sender} on {}", machine.name),
        None => sender,
    }
}

#[cfg(test)]
mod tests;
