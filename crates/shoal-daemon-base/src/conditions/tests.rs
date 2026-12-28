use super::*;

pub(super) fn told() -> Vec<Told> {
    let told = Condition::ALL.iter().map(|&condition| Told {
        ongoing: Ongoing::new(condition, "/home"),
        recipients: [SpaceId::root(), SpaceId::from("space")].into(),
    });
    told.collect()
}

#[tokio::test]
async fn each_recipient_hears_of_a_cause_once_until_it_ends() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.db");
    let store = shoal_store::test_support::unsynced_store_with(path, crate::migrations::TESTED)
        .await
        .unwrap();
    let [first, later] = [SpaceId::from("first"), SpaceId::from("later")];
    let both = || vec![first.clone(), later.clone()];
    let home = Ongoing::new(Condition::LowDisk, "/home");
    let var = Ongoing::new(Condition::LowDisk, "/var");
    assert!(home.is_new(&store.state()));
    let (told, heard) = ([home.clone(), var.clone()], [first.clone()]);
    (store.write(move |tx| {
        for ongoing in &told {
            ongoing.tell(tx, &heard);
        }
        Ok(())
    }))
    .await
    .unwrap();
    let state = store.state();
    assert!(!home.is_new(&state));
    assert_eq!(home.untold(&state, both()), std::slice::from_ref(&later));
    let ended = ended(&state, Condition::LowDisk, |cause| cause == "/var");
    assert_eq!(ended, std::slice::from_ref(&home));
    (store.write(move |tx| {
        clear(tx, &ended);
        Ok(())
    }))
    .await
    .unwrap();
    let state = store.state();
    assert_eq!(home.untold(&state, both()), both());
    assert_eq!(var.untold(&state, both()), [later]);
}
