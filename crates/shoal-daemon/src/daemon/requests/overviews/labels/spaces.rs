use super::*;

impl Inventory<'_> {
    pub(super) async fn spaces(
        &self,
        selection: Option<&SelectionSet>,
        word: &str,
        report: &mut Report,
    ) -> Result<()> {
        let reached = Spaces::readable(self.manager, self.caller).await?;
        report.partial.extend(reached.unreachable);
        let mut spaces = reached.members;
        if let Some(selected) = selection {
            spaces.retain(|space| selected.contains(&Selector::Space(space.number)));
        } else if word.starts_with('t') {
            if let Some(Location::Space(context)) = self.context {
                spaces.retain(|space| &space.id == context);
            } else {
                anyhow::bail!("name the space for {word}, for example s3/{word}/labels");
            }
        }
        for space in spaces {
            if word.is_empty() || word.starts_with('s') {
                let selector = Selector::Space(space.number);
                if selected(word, "s", &selector.to_string()) {
                    report.entities.push(space_group(&space));
                }
            }
            if (word.is_empty() || word.starts_with('t'))
                && let Err(error) = self.threads(&space, word, report).await
            {
                if !word.is_empty() {
                    return Err(error);
                }
                report
                    .partial
                    .push(format!("{}/t", Selector::Space(space.number)));
            }
        }
        Ok(())
    }

    async fn threads(&self, space: &SpaceFacts, word: &str, report: &mut Report) -> Result<()> {
        let threads = match &space.reported {
            Some(listed) => listed.threads.clone(),
            None => {
                NumberedItems::threads(self.manager, self.caller, &space.id)
                    .await?
                    .members
            }
        };
        for thread in threads {
            let number = thread.number_of(&space.id).unwrap_or(thread.number);
            if number.space != space.number || !selected(word, "t", &format!("t{}", number.item)) {
                continue;
            }
            let selector = if word.is_empty() {
                thread.canonical()
            } else {
                number
            };
            let mut group = Group::new(selector.thread(), Owner::Thread, Sources::default());
            for state in states::of_thread(&thread) {
                group.state(state.name());
            }
            report.entities.push(group);
        }
        Ok(())
    }
}

fn space_group(space: &SpaceFacts) -> Group {
    let mut group = Group::new(
        Selector::Space(space.number),
        Owner::Space,
        Sources::default(),
    );
    group.labels.extend(&space.labels, Source::Record);
    for state in states::of_space(space.state.as_ref(), space.status) {
        group.state(state.name());
    }
    group
}

#[cfg(test)]
mod tests;
