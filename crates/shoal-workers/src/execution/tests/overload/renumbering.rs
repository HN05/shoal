//! A running wrapper names its space by the number the hub gave it since
//! the launch.
use super::*;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::hub::numbering::{Numbering, Renumbering};
use shoal_selectors::Selector;

#[tokio::test]
async fn a_stopped_agent_names_the_number_its_space_took_while_it_ran() {
    let (_root, manager, workspace, serving) = fixture().await;
    let mut command = child_command(
        &manager,
        &workspace,
        "execution::tests::overload::tracked_agent_child",
    );
    let terminal = manager.paths.home.join("terminal");
    command.stderr(fs::File::create(&terminal).unwrap());
    let launched = run_child(command);
    wait_started(&manager, &workspace).await;
    let number = SpaceNumber::new(workspace.number.get() + 40);
    let numbering = Numbering {
        spares: Vec::new(),
        renumbered: vec![Renumbering {
            space: workspace.id.clone(),
            number,
        }],
        ..Numbering::default()
    };
    manager
        .hub
        .take_numbering(&*manager, numbering)
        .await
        .unwrap();
    bounded(manager.agents.stop_space(
        &*manager,
        &SpaceSelector::id(&workspace.id),
        StopRequest::manual(),
    ))
    .await
    .unwrap();
    bounded(launched).await.unwrap().unwrap();
    let terminal = fs::read_to_string(&terminal).unwrap();
    assert!(
        terminal.contains(&format!(
            "shoal resume {number} --execution",
            number = Selector::from(number)
        )),
        "{terminal}"
    );
    serving.abort();
}
