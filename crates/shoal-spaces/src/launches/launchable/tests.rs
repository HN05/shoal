use shoal_protocol::{
    hub::Member,
    placement::snapshot::{Capacity, Launches, Registered},
    repository::OriginKey,
};

use super::{listed, refusal};

fn origin() -> OriginKey {
    OriginKey::of("example.com/owner/app")
}

fn machine(name: &str, agents: &[&str]) -> Member {
    let mut member = Member::unlisted(name.into());
    member.connected = true;
    member.capacity = Some(Capacity {
        repositories: vec![Registered {
            origin: origin(),
            launches: Launches {
                agents: agents.iter().map(|agent| (*agent).into()).collect(),
                ..Launches::default()
            },
            ..Registered::default()
        }],
        ..Capacity::default()
    });
    member
}

#[test]
fn a_start_is_refused_where_the_hub_lists_the_machine_without_its_agent() {
    let (laptop, desk) = (
        machine("laptop", &["claude"]),
        machine("desk", &["claude", "codex"]),
    );
    let mut offline = machine("server", &["codex"]);
    offline.connected = false;
    let lists = |member: &Member, agent: &str| {
        listed(member, Some(&origin())).map(|agents| agents.iter().any(|a| a == agent))
    };
    assert_eq!(lists(&laptop, "codex"), Some(false));
    assert_eq!(lists(&desk, "codex"), Some(true));
    let machines = [laptop.clone(), desk, offline];
    let refused = refusal(&laptop, &machines, Some(&origin()), "codex");
    assert!(refused.contains("machines that can: desk"), "{refused}");
    let refused = refusal(&laptop, &machines, Some(&origin()), "pi");
    assert!(refused.contains("no connected machine can"), "{refused}");
}

#[test]
fn a_machine_the_hub_lists_nothing_for_decides_on_its_own() {
    let mut undescribed = machine("desk", &[]);
    undescribed.capacity = None;
    assert_eq!(listed(&undescribed, Some(&origin())), None);
    assert_eq!(
        listed(
            &machine("desk", &[]),
            Some(&OriginKey::of("example.com/owner/other"))
        ),
        None
    );
}
