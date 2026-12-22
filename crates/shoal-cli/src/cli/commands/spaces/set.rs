use anyhow::{Result, ensure};
use shoal_protocol::{
    agent_tiers::AgentSettingsChange,
    protocol::SpaceChange,
    space_names::{SpaceName, SpaceSelector},
};
use shoal_selectors::Selector;

use crate::{
    cli::{
        args::space::{SetArgs, SetTarget},
        context::{CommandContext, Context},
        leaf::{Effect, LeafCommand},
        ui::{self, Acting, Fallback},
    },
    client::{
        output::spaces::{Set, SpaceEdit},
        spaces,
    },
};

mod labels;
mod recursive;
mod request;

impl LeafCommand for SetArgs {
    const PATH: &'static [&'static str] = &["set"];
    const EFFECT: Effect = Effect::Action;
    type Output = Set;
}

pub(in crate::cli::commands) fn setting(args: &SetArgs) -> Acting {
    if args.request_name {
        return request::asking();
    }
    let change = match args.priority {
        Some(priority) => SpaceChange::priority(priority),
        None => SpaceChange::name("name".to_owned().into()),
    };
    Acting::request(move |space| spaces::set_space(space, change.clone()))
}

pub(in crate::cli::commands) async fn set(
    ctx: &CommandContext<SetArgs>,
    args: SetArgs,
) -> Result<i32> {
    let acting = setting(&args);
    let agent_settings = agent_settings_change(&args);
    let given = match args.space {
        Some(SetTarget::Entity(target)) => {
            let labels =
                ui::label_changes(ctx, Some(&target), None, args.add_label, args.remove_label)
                    .await?;
            ensure!(
                !labels.is_empty()
                    && args.by_item == Default::default()
                    && args.name.is_none()
                    && args.priority.is_none()
                    && args.add_blocker.is_empty()
                    && args.remove_blocker.is_empty()
                    && agent_settings.is_empty(),
                "use only --add-label or --remove-label with {}",
                target.selector()
            );
            let context = ui::space_here(ctx).await?;
            let report = crate::client::config::edit_labels(
                &ctx.paths,
                target,
                labels,
                context,
                ui::current_directory()?,
            )
            .await?;
            ctx.show(report, super::super::entity_labels::render)?;
            return Ok(0);
        }
        Some(SetTarget::Space(target)) => Some(target),
        None => None,
    };
    let target = ui::given_space(ctx, given, args.by_item).await?;
    if args.request_name {
        super::super::start::ensure_scope_token(ctx)?;
        let space = ui::select_space(ctx, target, Fallback::Picker(&acting)).await?;
        return request::request_name(ctx, space).await;
    }
    let space = ui::select_any_space(ctx, target, &acting).await?;
    let labels =
        ui::label_changes(ctx, None, Some(&space), args.add_label, args.remove_label).await?;
    let mut change = SpaceChange {
        labels,
        name: args.name,
        priority: args.priority,
        add_blocker: super::super::blockers::resolved_texts(ctx, args.add_blocker).await?,
        remove_blocker: super::super::blockers::resolved_texts(ctx, args.remove_blocker).await?,
        reason: args.reason,
        agent_settings,
    };
    if let Some(priority) = change.priority
        && args.recursive
    {
        return recursive::set_below(ctx, space, change, priority).await;
    }
    if change.name.is_none()
        && change.priority.is_none()
        && !change.edits_blockers()
        && change.labels.is_empty()
        && change.agent_settings.is_empty()
    {
        change.name = Some(ask_name(ctx).await?);
    }
    let edit = apply(ctx, space, change).await?;
    ctx.emit(&message(&edit), edit)?;
    Ok(0)
}

fn agent_settings_change(args: &SetArgs) -> AgentSettingsChange {
    let settings = args.agent_settings.settings();
    match (args.agent_defaults, settings.is_empty()) {
        (true, _) => AgentSettingsChange::Defaults,
        (false, true) => AgentSettingsChange::Unchanged,
        (false, false) => AgentSettingsChange::Set(settings),
    }
}

async fn ask_name(ctx: &Context) -> Result<SpaceName> {
    ui::input_until(
        ctx,
        "Name",
        None,
        |name| async move { SpaceName::parse(&name) },
    )
    .await
}

async fn apply(ctx: &Context, target: SpaceSelector, change: SpaceChange) -> Result<SpaceEdit> {
    let priority = change.priority;
    let updated = spaces::set_space(target, change).send(&ctx.paths).await?;
    labels::refresh(ctx, &updated).await;
    Ok(SpaceEdit::new(updated, priority))
}

fn message(edit: &SpaceEdit) -> String {
    let number = Selector::from(edit.number);
    let name = &edit.name;
    match (&edit.previous_name, edit.priority) {
        (Some(previous), Some(priority)) => {
            format!("Renamed space {number} {previous} to {name} and set priority to {priority}.")
        }
        (Some(previous), None) => format!("Renamed space {number} {previous} to {name}."),
        (None, Some(priority)) => format!("Set priority for {number} {name} to {priority}."),
        (None, None) => format!("Updated {number} {name}."),
    }
}

#[cfg(test)]
mod tests;
