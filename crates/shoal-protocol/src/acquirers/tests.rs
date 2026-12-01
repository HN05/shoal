use super::*;

#[test]
fn serializes_the_kind_beside_the_agents_space() -> Result<()> {
    let space_id = SpaceId::generate();
    let agent = Acquirer::Agent {
        space_id: space_id.clone(),
    };
    let json = serde_json::to_value(&agent)?;
    assert_eq!(
        json,
        serde_json::json!({"kind": "agent", "space_id": space_id.to_string()})
    );
    assert_eq!(serde_json::from_value::<Acquirer>(json)?, agent);
    assert_eq!(
        serde_json::to_value(Acquirer::User)?,
        serde_json::json!({"kind": "user"})
    );
    Ok(())
}

#[test]
fn rejects_an_unknown_kind() {
    let unknown = serde_json::json!({"kind": "robot", "execution_id": "x"});
    assert!(serde_json::from_value::<Acquirer>(unknown).is_err());
}

#[test]
fn each_acquirer_is_stored_with_its_id_and_the_user_with_space_0() -> Result<()> {
    let demo = Acquirer::Demo {
        execution_id: ExecutionId::generate(),
    };
    let space = SpaceId::generate();
    let agent = Acquirer::Agent {
        space_id: space.clone(),
    };
    for acquirer in [demo, agent, Acquirer::User] {
        let stored = Acquirer::from_parts(acquirer.kind(), acquirer.id().to_owned())?;
        assert_eq!(stored, acquirer);
    }
    assert_eq!(Acquirer::User.id(), SpaceId::ROOT);
    assert!(Acquirer::from_parts(AcquirerKind::User, space.to_string()).is_err());
    Ok(())
}

#[test]
fn only_the_users_acquire_takes_a_lease_over() {
    let agent = Acquirer::Agent {
        space_id: SpaceId::generate(),
    };
    let other = Acquirer::Agent {
        space_id: SpaceId::generate(),
    };
    assert_eq!(agent.renewed_by(&Acquirer::User), Acquirer::User);
    assert_eq!(Acquirer::User.renewed_by(&agent), Acquirer::User);
    assert_eq!(agent.renewed_by(&other), agent);
}
