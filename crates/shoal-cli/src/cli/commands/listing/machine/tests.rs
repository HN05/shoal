use serde_json::json;

use super::*;

fn view() -> HubView {
    let machines: Vec<_> = (["here", "desk"].into_iter().enumerate())
        .map(|(index, id)| {
            json!({
                "id": id, "number": index + 1, "kind": "machine", "name": format!("{id}-name"),
                "joined_at": 0, "last_seen": 0, "connected": true, "hub": false,
            })
        })
        .collect();
    serde_json::from_value(json!({"machine": "here", "machines": machines, "spaces": []})).unwrap()
}

fn listed(machine: &str, pooled: bool) -> Listed {
    serde_json::from_value(json!({
        "machine": machine, "id": "space", "number": 7, "name": "space", "status": "working",
        "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0, "pooled": pooled,
    }))
    .unwrap()
}

fn resolved(selector: Option<MachineSelector>) -> MachineFilter {
    MachineFilter::resolve(selector.as_ref(), &view()).unwrap()
}

fn named(machine: &str) -> Option<MachineSelector> {
    Some(MachineSelector::Named(machine.into()))
}

#[test]
fn a_machine_resolves_by_its_name_number_or_id() {
    let desk = MachineFilter::Other("desk".to_owned().into());
    for selector in ["desk-name", "m2", "desk"] {
        assert_eq!(resolved(named(selector)), desk, "{selector}");
    }
}

#[test]
fn this_machine_by_its_name_or_without_a_value_keeps_only_its_own_spaces() {
    for filter in [
        resolved(named("here-name")),
        resolved(Some(MachineSelector::This)),
    ] {
        assert_eq!(filter, MachineFilter::Here);
        assert!(filter.keeps_here());
        assert!(!filter.keeps_remote(&listed("desk", false)));
    }
}

#[test]
fn another_machine_keeps_only_the_spaces_it_runs() {
    let desk = resolved(named("desk-name"));
    assert!(!desk.keeps_here());
    assert!(desk.keeps_remote(&listed("desk", false)));
    assert!(!desk.keeps_remote(&listed("laptop", false)));
    assert!(!desk.keeps_remote(&listed("desk", true)));
}

#[test]
fn no_machine_keeps_every_space() {
    let every = resolved(None);
    assert!(every.keeps_here());
    assert!(every.keeps_remote(&listed("desk", true)));
}

#[test]
fn a_machine_the_network_lacks_is_refused() {
    let unknown = MachineFilter::resolve(named("nowhere").as_ref(), &view()).unwrap_err();
    let unknown = format!("{unknown:#}");
    assert!(unknown.contains("no machine nowhere"), "{unknown}");
}

#[test]
fn without_a_view_the_daemon_s_selection_decides() {
    let selected = |location| SelectedMachine {
        name: "desk".into(),
        location,
        online: true,
    };
    assert_eq!(MachineFilter::selected(None), MachineFilter::Every);
    let here = selected(Location::Here);
    assert_eq!(MachineFilter::selected(Some(&here)), MachineFilter::Here);
    let desk = selected(Location::Other("desk".to_owned().into()));
    let other = MachineFilter::Other("desk".to_owned().into());
    assert_eq!(MachineFilter::selected(Some(&desk)), other);
}
