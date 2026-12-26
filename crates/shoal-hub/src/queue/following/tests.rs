use super::*;

fn member(id: &str) -> Option<MemberId> {
    Some(MemberId::from(id))
}

fn laptop() -> MemberId {
    MemberId::from("laptop")
}

#[test]
fn a_space_s_calls_go_to_the_machine_that_claimed_it_before_it_reports_the_space() {
    let restored = Whereabouts {
        claimant: member("desk"),
        holder: member("laptop"),
        given_up: false,
    };
    assert_eq!(machine(&restored, &laptop()), member("desk"));
    let handed_over = Whereabouts {
        claimant: member("desk"),
        holder: member("laptop"),
        given_up: true,
    };
    assert_eq!(machine(&handed_over, &laptop()), member("desk"));
}

#[test]
fn a_space_s_calls_go_to_its_holder_until_it_gives_the_space_up() {
    let holds = Whereabouts {
        holder: member("laptop"),
        ..Whereabouts::default()
    };
    assert_eq!(machine(&holds, &laptop()), member("laptop"));
    let gave_up = Whereabouts {
        holder: member("laptop"),
        given_up: true,
        ..Whereabouts::default()
    };
    assert_eq!(machine(&gave_up, &laptop()), None);
}

#[test]
fn a_call_for_a_space_that_ended_goes_to_the_machine_it_was_sent_to() {
    assert_eq!(
        machine(&Whereabouts::default(), &laptop()),
        member("laptop")
    );
}
