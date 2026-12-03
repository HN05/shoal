use super::{Action, chat_action};
use crate::cli::{
    Command,
    args::{
        lifecycle::{LifecycleCommand, StopArgs},
        space_arg::SpaceArg,
    },
};
use shoal_protocol::space_names::SpaceSelector;

#[test]
fn the_stop_key_stops_a_chat() {
    let chat = SpaceSelector::parse("3").unwrap();

    let command = chat_action(Action::Stop, chat.clone()).unwrap();

    let Command::Lifecycle(LifecycleCommand::Stop(StopArgs {
        targets,
        skip_children: false,
        interrupt: false,
        processes: false,
        leftovers: false,
        ..
    })) = command
    else {
        panic!("not a stop");
    };
    assert_eq!(targets.space, [SpaceArg::from(chat)]);
    assert!(!targets.all);
}
