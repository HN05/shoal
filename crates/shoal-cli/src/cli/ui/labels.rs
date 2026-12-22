use super::{pick_choice, space_here};
use crate::{
    cli::context::Context,
    client::{connection::CommandPaths, overviews},
};
use anyhow::{Result, ensure};
use shoal_protocol::{
    labels::{Change, EditTarget, Labels, Owner, Query},
    space_names::SpaceSelector,
};

pub async fn label_suggestions(
    paths: &CommandPaths,
    space: Option<SpaceSelector>,
    directory: Option<std::path::PathBuf>,
    target: Option<&EditTarget>,
    removing: bool,
    limit: std::time::Duration,
) -> Result<Vec<String>> {
    let owner = target.map_or(Owner::Space, EditTarget::owner);
    let query = if removing {
        Query::Removable(target.cloned())
    } else {
        Query::Suggest(limit)
    };
    let report = overviews::labels(paths, query, space, directory).await?;
    Ok(report
        .counts
        .into_keys()
        .filter(|name| !owner.reserved(name) && !name.chars().any(char::is_control))
        .collect())
}

pub async fn label_changes(
    ctx: &Context,
    target: Option<&EditTarget>,
    space: Option<&SpaceSelector>,
    add: Option<Vec<String>>,
    remove: Option<Vec<String>>,
) -> Result<Change> {
    let select =
        async |prompt: &str, removing: bool, names: Option<Vec<String>>| -> Result<Labels> {
            match names {
                Some(names) if names.is_empty() => {
                    let names = label_suggestions(
                        &ctx.paths,
                        match space {
                            Some(space) => Some(space.clone()),
                            None => space_here(ctx).await?,
                        },
                        super::current_directory()?,
                        target,
                        removing,
                        std::time::Duration::from_millis(300),
                    )
                    .await?;
                    if removing && names.is_empty() {
                        let name = target
                            .map(EditTarget::selector)
                            .or_else(|| space.map(ToString::to_string))
                            .unwrap_or_else(|| "the current space".into());
                        anyhow::bail!("{name} has no labels to remove");
                    }
                    ensure!(
                        !names.is_empty(),
                        "no visible labels to pick, supply a label value"
                    );
                    let choices = names
                        .iter()
                        .map(|name| (name.clone(), name.as_str()))
                        .collect::<Vec<_>>();
                    Ok(Labels::from([pick_choice(ctx, prompt, &choices)?]))
                }
                Some(names) => Ok(names.into_iter().collect()),
                None => Ok(Labels::new()),
            }
        };
    Ok(Change {
        add: select("Add label", false, add).await?,
        remove: select("Remove label", true, remove).await?,
    })
}
