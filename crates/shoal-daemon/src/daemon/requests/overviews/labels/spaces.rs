use super::*;

impl Inventory<'_> {
    pub(super) async fn spaces(
        &self,
        parent: Option<&str>,
        word: &str,
        report: &mut Report,
    ) -> Result<()> {
        let reached = Spaces::readable(self.manager, self.caller).await?;
        report.partial.extend(reached.unreachable);
        let mut spaces = reached.members;
        if word.starts_with('t') {
            if let Some(owner) = parent {
                let (name, conditions) = split(owner);
                spaces.retain(|space| {
                    let group = space_group(space);
                    selected(name, "s", &group.selector)
                        && conditions.is_none_or(|test| group.matches(test))
                });
            } else if let Some(Location::Space(context)) = self.context {
                spaces.retain(|space| &space.id == context);
            } else {
                anyhow::bail!("name the space for {word}, for example s3/{word}/labels");
            }
        } else if let Some(owner) = parent {
            self.related(&mut spaces, owner).await?;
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

    async fn related(&self, spaces: &mut Vec<SpaceFacts>, owner: &str) -> Result<()> {
        let (word, conditions) = split(owner);
        let matches = |group: &Group| conditions.is_none_or(|test| group.matches(test));
        match word.chars().next() {
            Some('r') => {
                let repos = self.repositories(word).await?;
                spaces.retain(|space| {
                    space.repository.is_some_and(|number| {
                        repos.iter().any(|repo| {
                            repo.selector == Selector::Repository(number).to_string()
                                && matches(repo)
                        })
                    })
                });
            }
            Some('m') => {
                let machines = self.machines(word).await?;
                spaces.retain(|space| {
                    machines
                        .iter()
                        .any(|(id, group)| space.machine == *id && matches(group))
                });
            }
            Some('s') => {
                let parents: Vec<_> = spaces
                    .iter()
                    .filter(|space| {
                        let group = space_group(space);
                        selected(word, "s", &group.selector) && matches(&group)
                    })
                    .map(|space| space.id.clone())
                    .collect();
                spaces.retain(|space| parents.contains(&space.parent));
            }
            _ => anyhow::bail!("unknown parent {word}"),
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
