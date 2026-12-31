use anyhow::{Context as _, Result, bail};
use shoal_forge_types::activity::status::StatusRead;
use shoal_protocol::entities::Entity;
use shoal_protocol::status_lines::{Checks, Line};
use shoal_selectors::{Property, Selector, Value};

use crate::daemon::SpaceFacts;
use crate::lines::{Describing, ReadPr};
use crate::sets::Candidate;

/// What a member's properties read: a space's facts and a repository's
/// name, which hold them without the forge reads their lines make, or any
/// other entity's line.
#[derive(Debug, Clone)]
pub(crate) enum Held {
    Space(Box<SpaceFacts>),
    Repository { name: String },
    Pr(ReadPr),
    Line(Line),
}

impl Held {
    /// The value of `property`; none where the entity does not record it,
    /// such as the free memory of a machine that never reported it. An error
    /// where a failed lookup leaves the value unknown.
    pub(crate) fn value(&self, property: Property) -> Result<Option<Value>> {
        Ok(match self {
            Self::Space(facts) => of_space(facts, property),
            Self::Repository { name } => {
                (property == Property::Name).then(|| Value::Text(name.clone()))
            }
            Self::Pr(pr) => return of_pr(pr, property),
            Self::Line(line) => of_line(line, property),
        })
    }
}

impl Describing<'_> {
    pub(crate) async fn held(&self, candidate: &Candidate) -> Result<Held> {
        Ok(match (candidate.selector, &candidate.entity) {
            (_, Entity::Space { id, .. }) => Held::Space(Box::new(self.facts(id).await?)),
            (Selector::Repository(number), _) => {
                let registered = (self.graph.repository(number))
                    .with_context(|| format!("{} is not registered", candidate.selector))?;
                Held::Repository {
                    name: registered.repository.name.clone(),
                }
            }
            (Selector::Pr(item), Entity::Item { .. }) => Held::Pr(self.pr(item).await?),
            _ => Held::Line(self.line(candidate).await?),
        })
    }
}

/// The value of a PR's `property`, an error where the read that gives it
/// failed or the forge has not worked it out.
fn of_pr(pr: &ReadPr, property: Property) -> Result<Option<Value>> {
    let ReadPr {
        line,
        conflicts,
        failed,
    } = pr;
    let checks = line.state.checks.as_ref();
    let read = match property {
        Property::State | Property::Conflicted => Some(StatusRead::Pull),
        // A failed check outweighs whatever else a read would find.
        Property::Checks if matches!(checks, Some(Checks::Failed { .. })) => None,
        Property::Checks => Some(StatusRead::Checks),
        Property::Decision => Some(StatusRead::Reviews),
        _ => None,
    };
    if let Some(why) = read.and_then(|read| failed.why(read)) {
        bail!("{property} is unknown: {why}");
    }
    let text = |text: &str| Some(Value::Text(text.to_owned()));
    Ok(match property {
        Property::Checks => checks.and_then(|checks| {
            text(match checks {
                Checks::Passed => "passed",
                Checks::Pending => "pending",
                Checks::Failed { .. } => "failed",
            })
        }),
        Property::Decision => (line.state.review).and_then(|review| text(&review.to_string())),
        Property::Conflicted => match conflicts {
            Some(conflicts) => Some(Value::Bool(*conflicts)),
            None => bail!("{property} is unknown: the forge has not said whether the PR conflicts"),
        },
        _ => of_line(&Line::Pr(line.clone()), property),
    })
}

fn of_space(facts: &SpaceFacts, property: Property) -> Option<Value> {
    Some(match property {
        Property::Name => Value::Text(facts.name.to_string()),
        Property::State => Value::Text(facts.status.to_string()),
        Property::Mode => Value::Text(facts.mode.as_ref()?.to_string()),
        Property::Worktree => Value::Bool(facts.worktree),
        Property::Priority => Value::Number(facts.priority.value().into()),
        _ => return None,
    })
}

fn of_line(line: &Line, property: Property) -> Option<Value> {
    let text = |text: String| Some(Value::Text(text));
    match (line, property) {
        (
            _,
            Property::Name
            | Property::Title
            | Property::Workflow
            | Property::Message
            | Property::Text,
        ) => text(line.name()?),
        (Line::Review(review), Property::State) => text(review.status.clone()),
        (_, Property::State) => text(line.state()?),
        (Line::Machine(machine), Property::Agents) => {
            Some(Value::Number(u64::try_from(machine.agents).ok()?))
        }
        (Line::Machine(machine), Property::MemoryFree) => machine.memory_free.map(Value::Bytes),
        (Line::Machine(machine), Property::Paused) => Some(Value::Bool(machine.paused)),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
