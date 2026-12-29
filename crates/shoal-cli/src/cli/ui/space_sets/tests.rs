use super::*;

fn set(text: &str, members: &[(&str, &str)]) -> SetSpaces {
    let Ok(Query::Set(set)) = text.parse() else {
        panic!("{text} is a set");
    };
    let members = (members.iter())
        .map(|(id, line)| Member {
            id: SpaceId::from((*id).to_owned()),
            line: (*line).to_owned(),
        })
        .collect();
    SetSpaces { set, members }
}

#[test]
fn a_listing_names_each_set_with_every_member() {
    let sets = [
        set("m1/s:-done", &[("six", "s6  six"), ("three", "s3  three")]),
        set("i42/s", &[("five", "s5  five")]),
    ];
    let listing = listing(&sets);
    assert_eq!(
        listing,
        "m1/s:-done names 2 spaces:\n  s6  six\n  s3  three\ni42/s names 1 space:\n  s5  five\n"
    );
}

#[test]
fn a_picker_offers_the_members_the_command_takes_then_those_it_refuses() {
    use std::collections::HashMap;

    use shoal_protocol::model::Offer;

    let members = set("m1/s", &[("six", "s6"), ("five", "s5"), ("three", "s3")]).members;
    let id = |id: &str| SpaceId::from(id.to_owned());
    let refused = Offer::Refused {
        reason: "it runs no agent".into(),
    };
    let judged = HashMap::from([
        (id("six"), refused),
        (id("five"), Offer::Lacking),
        (id("three"), Offer::Accepted),
    ]);
    let offered = offered(members, &Offers::new(judged, None), false);
    let shown: Vec<(&str, Option<&str>)> = (offered.iter())
        .map(|(member, refusal)| (member.line.as_str(), refusal.as_deref()))
        .collect();
    assert_eq!(shown, [("s3", None), ("s6", Some("it runs no agent"))]);
}

#[test]
fn a_set_naming_no_space_is_refused_as_it_resolves() {
    let refused = set("s:done", &[]).named().unwrap_err().to_string();
    assert!(refused.contains("s:done matches no"), "{refused}");
    let narrowed = set("s3:done", &[]);
    let refused = "s3:done matches no space, since s3 is in another state";
    assert_eq!(narrowed.only(false).unwrap_err().to_string(), refused);
    assert_eq!(narrowed.named().unwrap_err().to_string(), refused);
    assert!(set("s:done", &[("six", "s6")]).named().is_ok());
}

#[test]
fn an_action_on_a_set_keeps_the_members_it_takes_but_its_own_space() {
    use std::collections::HashMap;

    use shoal_protocol::model::Offer;

    let named = set(
        "s",
        &[
            ("own", "s1"),
            ("six", "s6"),
            ("five", "s5"),
            ("three", "s3"),
        ],
    );
    let id = |id: &str| SpaceId::from(id.to_owned());
    let refused = Offer::Refused {
        reason: "outside your scope".into(),
    };
    let judged = HashMap::from([
        (id("own"), Offer::Accepted),
        (id("six"), refused),
        (id("five"), Offer::Lacking),
        (id("three"), Offer::Accepted),
    ]);
    let offers = Offers::new(judged, None);
    let taken = taken_but(named, &offers, false, Some(&id("own"))).unwrap();
    let lines: Vec<&str> = (taken.members.iter())
        .map(|member| member.line.as_str())
        .collect();
    assert_eq!(lines, ["s3"]);
    let only_own = set("s1:-done", &[("own", "s1")]);
    let refused = taken_but(only_own, &offers, false, Some(&id("own"))).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "s1:-done names no space but your own or those this command refuses"
    );
}
