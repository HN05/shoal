use super::{pick_choice, space_here};
use crate::{
    cli::context::Context,
    client::{connection::CommandPaths, overviews},
};
use anyhow::{Result, ensure};
use shoal_protocol::{
    labels::{Change, Labels, Owner, Query},
    space_names::SpaceSelector,
};

pub async fn label_suggestions(
    paths: &CommandPaths,
    space: Option<SpaceSelector>,
    directory: Option<std::path::PathBuf>,
    owner: Owner,
) -> Result<Vec<String>> {
    let report = overviews::labels(paths, Query::Suggest, space, directory).await?;
    Ok(report
        .counts
        .into_keys()
        .filter(|name| !owner.reserved(name) && !name.chars().any(char::is_control))
        .collect())
}

pub async fn label_changes(
    ctx: &Context,
    owner: Owner,
    add: Option<Vec<String>>,
    remove: Option<Vec<String>>,
) -> Result<Change> {
    let select = async |prompt: &str, names: Option<Vec<String>>| -> Result<Labels> {
        match names {
            Some(names) if names.is_empty() => {
                let names = label_suggestions(
                    &ctx.paths,
                    space_here(ctx).await?,
                    super::current_directory()?,
                    owner,
                )
                .await?;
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
        add: select("Add label", add).await?,
        remove: select("Remove label", remove).await?,
    })
}
