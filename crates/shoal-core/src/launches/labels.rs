use anyhow::Result;
use shoal_protocol::launches::{LabelledMode, Launch, SeveralModes};

use super::{fit::fit, named_issue, named_pull};
use crate::config::modes::{ModeName, ModeShapes};

pub fn names_item(launch: &Launch) -> Result<bool> {
    Ok(named_pull(launch).is_some() || named_issue(launch)?.is_some())
}

pub fn labelled<'a>(launch: &Launch, modes: &'a ModeShapes) -> Result<Vec<(&'a str, &'a str)>> {
    let fit = fit(launch)?;
    Ok((modes.iter())
        .filter(|(_, shape)| fit.admits(shape))
        .filter_map(|(name, shape)| Some((name.as_str(), shape.label.as_deref()?)))
        .collect())
}

pub fn labelled_mode<'a>(
    item: String,
    modes: impl IntoIterator<Item = (&'a str, &'a str)>,
    labels: &[String],
) -> LabelledMode {
    let mut called: Vec<_> = (modes.into_iter())
        .filter(|(_, label)| labels.iter().any(|carried| carried == label))
        .map(|(mode, label)| (ModeName::from(mode), label.to_owned()))
        .collect();
    match called.len() {
        0 => LabelledMode::Unlabelled,
        1 => LabelledMode::Called(called.remove(0).0),
        _ => LabelledMode::Several(SeveralModes {
            item,
            modes: called,
        }),
    }
}

#[cfg(test)]
mod tests;
