use super::stop;
use crate::cli::{
    Command,
    args::{
        lifecycle::{LifecycleCommand, StopArgs},
        space_arg::SpaceArg,
    },
};
use shoal_protocol::space_names::SpaceSelector;

#[test]
fn the_stop_key_stops_a_space_with_its_children() {
    let space = SpaceSelector::parse("3").unwrap();

    let command = stop(Some(space.clone()));

    let Command::Lifecycle(LifecycleCommand::Stop(StopArgs {
        targets,
        skip_children: false,
        processes: false,
        leftovers: false,
        ..
    })) = command
    else {
        panic!("not a stop");
    };
    assert_eq!(targets.space, [SpaceArg::from(space)]);
    assert!(!targets.all);
}
