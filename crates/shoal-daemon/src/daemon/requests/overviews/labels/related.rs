use super::*;

pub(super) type SelectionSet = std::collections::BTreeSet<Selector>;

impl Inventory<'_> {
    pub(super) async fn related(
        &self,
        parent: &str,
        word: &str,
        report: &mut Report,
    ) -> Result<SelectionSet> {
        let kind = Selection::parse(word)?.kind();
        let direct = direct_owner(parent, kind)?;
        let parents = self.parent_paths(parent, report).await?;
        let mut queries = Vec::new();
        for path in parents {
            if path == "m." {
                ensure!(
                    kind == Kind::Space,
                    "unsupported label path {parent}/{word}"
                );
                return self.spaces_here(report).await;
            }
            let path = if direct {
                path
            } else {
                format!("{path}/{}", kind.prefix())
            };
            queries.push(Selection::parse(&path)?);
        }
        if queries.is_empty() {
            return Ok(SelectionSet::new());
        }
        let space = match self.context {
            Some(Location::Space(id)) => Some(id),
            _ => None,
        };
        let (members, partial) =
            shoal_resolver::whole_selectors(self.manager, self.caller, space, &queries).await?;
        report.partial.extend(partial);
        Ok(members.into_iter().collect())
    }

    async fn parent_paths(&self, path: &str, report: &mut Report) -> Result<Vec<String>> {
        if !path.contains(':') {
            return Ok(vec![path.to_owned()]);
        }
        let groups = Box::pin(self.groups(path)).await?;
        report.partial.extend(groups.partial);
        Ok(groups
            .entities
            .into_iter()
            .map(|group| group.selector)
            .collect())
    }

    async fn spaces_here(&self, report: &mut Report) -> Result<SelectionSet> {
        let here = self.manager.hub.selectable_here(self.manager).await?;
        let spaces = Spaces::readable(self.manager, self.caller).await?;
        report.partial.extend(spaces.unreachable);
        Ok(spaces
            .members
            .into_iter()
            .filter(|space| space.machine.as_ref() == Some(&here))
            .map(|space| Selector::Space(space.number))
            .collect())
    }
}

fn direct_owner(parent: &str, kind: Kind) -> Result<bool> {
    let name = parent.rsplit('/').next().unwrap_or(parent);
    let owner = if name == "m." {
        Kind::Machine
    } else {
        Selection::parse(split(name).0)?.kind()
    };
    let direct = kind.owner() == Some(owner);
    ensure!(
        kind != Kind::Thread || direct,
        "name a space before a thread"
    );
    if !direct {
        Selection::parse(&format!("{}/{}", owner.prefix(), kind.prefix()))?;
    }
    Ok(direct)
}
