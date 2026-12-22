use super::*;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::{Member, availability::Availability};

impl Inventory<'_> {
    pub(super) async fn machines(&self, word: &str) -> Result<Vec<(Option<MemberId>, Group)>> {
        let manager = self.manager;
        let own = manager
            .hub
            .this_machine(manager)
            .await?
            .map(|machine| machine.id);
        let members = manager.hub.joined_machines(manager).await?;
        let mut groups = Vec::new();
        for member in &members {
            let here = Some(&member.id) == own.as_ref();
            let selector = Selector::Machine(member.number).to_string();
            if selected(word, "m", &selector) || (word == "m." && here) {
                let group = machine(manager, &selector, Some(member), here);
                groups.push((Some(member.id.clone()), group));
            }
        }
        if members.is_empty() && matches!(word, "" | "m" | "m.") {
            groups.push((own, machine(manager, "m.", None, true)));
        }
        Ok(groups)
    }
}

fn machine(manager: &Manager, selector: &str, member: Option<&Member>, here: bool) -> Group {
    let capacity = member.and_then(|member| member.capacity.as_ref());
    let (labels, paused) = if here {
        (
            manager.config().machine.label_sources.clone().platform(),
            manager.agents.paused_since().is_some(),
        )
    } else {
        (
            capacity.map(|room| room.labels.clone()).unwrap_or_default(),
            capacity.is_some_and(|room| room.paused.is_some()),
        )
    };
    let mut group = Group::new(selector, Owner::Machine, labels);
    group.state(states::of_machine(here || member.is_some_and(|member| member.connected)).name());
    if member.is_some_and(|member| member.hub) {
        group.state("hub");
    }
    if paused {
        group.state("paused");
    }
    let availability = member
        .and_then(|m| m.availability)
        .map(|a| a.availability)
        .or_else(|| {
            here.then(|| manager.config().machine.availability.set())
                .flatten()
        });
    match availability {
        Some(Availability::AlwaysOn) => group.state("always-on"),
        Some(Availability::Intermittent) => group.state("intermittent"),
        None => {}
    }
    group
}
