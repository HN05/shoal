use anyhow::{Context as _, Result};
use shoal_protocol::entities::Entity;
use shoal_protocol::status_lines::{Checks, Line};
use shoal_selectors::{Property, Selector, Value};

use crate::daemon::SpaceFacts;
use crate::lines::Describing;
use crate::sets::Candidate;

/// What a member's properties read: a space's facts and a repository's
/// name, which hold them without the forge reads their lines make, or any
/// other entity's line.
#[derive(Debug, Clone)]
pub(crate) enum Held {
    Space(Box<SpaceFacts>),
    Repository { name: String },
    Line(Line),
}

impl Held {
    /// The value of `property`; none where the entity does not record it,
    /// such as the free memory of a machine that never reported it.
    pub(crate) fn value(&self, property: Property) -> Option<Value> {
        match self {
            Self::Space(facts) => of_space(facts, property),
            Self::Repository { name } => {
                (property == Property::Name).then(|| Value::Text(name.clone()))
            }
            Self::Line(line) => of_line(line, property),
        }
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
            _ => Held::Line(self.line(candidate).await?),
        })
    }
}

fn of_space(facts: &SpaceFacts, property: Property) -> Option<Value> {
    Some(match property {
        Property::Name => Value::Text(facts.name.to_string()),
        Property::State => Value::Text(facts.status.to_string()),
        Property::Mode => Value::Text(facts.mode.as_ref()?.to_string()),
        Property::Chat => Value::Bool(facts.chat),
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
        (Line::Pr(pr), Property::Checks) => text(
            match pr.state.checks.as_ref()? {
                Checks::Passed => "passed",
                Checks::Pending => "pending",
                Checks::Failed { .. } => "failed",
            }
            .to_owned(),
        ),
        (Line::Pr(pr), Property::Decision) => text(pr.state.review?.to_string()),
        (Line::Pr(pr), Property::Conflicted) => Some(Value::Bool(pr.state.conflicts)),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
