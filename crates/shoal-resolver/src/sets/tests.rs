use shoal_protocol::entities::{Members, Page};
use shoal_selectors::Query;

use super::*;
use crate::stand_in::stand_in;

async fn members_in(context: Option<&str>, selectors: &[&str], page: Page) -> Result<Members> {
    let context = context.map(|id| SpaceId::from(id.to_owned()));
    let selectors: Vec<Query> = (selectors.iter())
        .map(|text| text.parse().unwrap())
        .collect();
    let daemon = stand_in();
    resolve_set(&daemon, Caller::root(), context.as_ref(), &selectors, &page).await
}

async fn named(selectors: &[&str]) -> String {
    let members = members_in(None, selectors, Page::default()).await.unwrap();
    shown(&members)
}

fn shown(members: &Members) -> String {
    let selectors: Vec<String> = (members.members.iter())
        .map(|member| member.selector.to_string())
        .collect();
    selectors.join(" ")
}

#[tokio::test]
async fn a_machine_holds_the_spaces_on_it_that_the_caller_reads() {
    assert_eq!(named(&["m1/s"]).await, "s6 s3");
    assert_eq!(named(&["m1/s:-blocked"]).await, "s3");
}

#[tokio::test]
async fn a_space_holds_its_children_and_its_machine() {
    assert_eq!(named(&["s3/s"]).await, "s6 s5");
    assert_eq!(named(&["s3/s:done"]).await, "s5");
    assert_eq!(named(&["s5/m"]).await, "m2");
    assert_eq!(named(&["m:offline"]).await, "m2");
}

#[tokio::test]
async fn a_repository_holds_its_open_prs_unless_a_filter_reaches_past_them() {
    assert_eq!(named(&["r12/pr"]).await, "r12/pr44 r12/pr43 r12/pr42");
    assert_eq!(named(&["r12/pr:merged"]).await, "r12/pr40");
    assert_eq!(named(&["r12/pr:-open"]).await, "r12/pr40");
    assert_eq!(named(&["r12/pr:failing"]).await, "r12/pr42");
    assert_eq!(named(&["r12/ci"]).await, "r12/ci2766");
}

#[tokio::test]
async fn queued_prs_come_in_queue_order() {
    let daemon = crate::stand_in::StandIn {
        queued: vec![42, 44],
        ..stand_in()
    };
    let named = async |text: &str| {
        let selectors = [text.parse().unwrap()];
        let page = Page::default();
        let resolved = resolve_set(&daemon, Caller::root(), None, &selectors, &page).await;
        shown(&resolved.unwrap())
    };
    assert_eq!(named("r12/pr:queued").await, "r12/pr42 r12/pr44");
    assert_eq!(named("r12/pr:-queued").await, "r12/pr43 r12/pr40");
    assert_eq!(named("m1/pr:queued").await, "r12/pr42");
    let both = ["r12/pr:queued".parse().unwrap(), "r12/pr".parse().unwrap()];
    let page = Page::default();
    let combined = resolve_set(&daemon, Caller::root(), None, &both, &page);
    let combined = shown(&combined.await.unwrap());
    assert_eq!(combined, "r12/pr42 r12/pr44 r12/pr43");
}

#[tokio::test]
async fn a_queued_run_is_one_waiting_to_start_whatever_the_merge_queue_holds() {
    use crate::stand_in::{run, url};
    use shoal_forge_types::items::link::LinkKind;
    use shoal_protocol::model::Relation as Linked;
    let mut daemon = crate::stand_in::StandIn {
        queued: vec![42],
        ..stand_in()
    };
    daemon.runs.push(run(2768, "waiting", "fix", None));
    let three = (daemon.spaces.iter_mut())
        .find(|space| space.id.as_str() == "three")
        .unwrap();
    for number in [2765, 2768] {
        three
            .links
            .push((Linked::Related, url(LinkKind::Ci, number)));
    }
    let named = async |text: &str| {
        let selectors = [text.parse().unwrap()];
        let page = Page::default();
        let resolved = resolve_set(&daemon, Caller::root(), None, &selectors, &page).await;
        shown(&resolved.unwrap())
    };
    assert_eq!(named("s3/ci:queued").await, "r12/ci2768");
    assert_eq!(named("s3/ci:-queued").await, "r12/ci2765");
}

#[tokio::test]
async fn an_item_is_the_own_work_of_the_spaces_that_link_it_so() {
    assert_eq!(named(&["r12/i7/s"]).await, "s5");
    assert_eq!(named(&["r12/pr42/s"]).await, "s3");
    assert_eq!(named(&["r12/ci2765/s"]).await, "s3");
}

#[tokio::test]
async fn a_pr_holds_the_prs_stacked_on_it_and_its_runs() {
    assert_eq!(named(&["r12/pr42/pr"]).await, "r12/pr43");
    assert_eq!(named(&["r12/pr42/ci"]).await, "r12/ci2765");
    assert_eq!(named(&["r12/ci2766/pr"]).await, "r12/pr43");
}

#[tokio::test]
async fn an_issue_holds_the_sub_issues_its_forge_records() {
    assert_eq!(named(&["r12/i7/i"]).await, "r12/i9 r12/i8");
    assert_eq!(named(&["r12/i7/i:open"]).await, "r12/i8");
}

#[tokio::test]
async fn machines_reach_what_their_spaces_link() {
    assert_eq!(named(&["m1/pr"]).await, "r12/pr42");
    assert_eq!(named(&["m2/i"]).await, "r9/i7 r12/i7");
    assert_eq!(named(&["m1/pr:failing"]).await, "r12/pr42");
    assert_eq!(named(&["m1/pr:-failing"]).await, "");
    assert_eq!(named(&["m1/pr:open:-draft"]).await, "r12/pr42");
}

#[tokio::test]
async fn each_step_of_a_chain_steps_from_every_member_before_it() {
    assert_eq!(named(&["m1/s/pr"]).await, "r12/pr42");
    assert_eq!(named(&["m1/pr/ci"]).await, "r12/ci2765");
    assert_eq!(named(&["m1/s:-blocked/s:done"]).await, "s5");
    assert_eq!(named(&["r12/pr/s/m"]).await, "m1");
}

#[tokio::test]
async fn down_and_up_follow_the_space_tree_the_caller_reads() {
    assert_eq!(named(&["m1//s"]).await, "s6 s5 s3");
    assert_eq!(named(&["m1//s:done"]).await, "s5");
    assert_eq!(named(&["s6/.."]).await, "s3");
    assert_eq!(named(&["s3/s/.."]).await, "s3");
    assert_eq!(named(&["s3/.."]).await, "");
}

#[tokio::test]
async fn down_and_up_follow_sub_issues_until_their_records_loop() {
    assert_eq!(named(&["r12/i7//i"]).await, "r12/i10 r12/i9 r12/i8 r12/i7");
    assert_eq!(named(&["r12/i7//i:open"]).await, "r12/i10 r12/i8 r12/i7");
    assert_eq!(named(&["r12/i10/../.."]).await, "r12/i7");
}

#[tokio::test]
async fn down_and_up_follow_stacked_prs_of_the_repository() {
    assert_eq!(named(&["r12/pr42//pr"]).await, "r12/pr43");
    assert_eq!(named(&["r12/pr43/.."]).await, "r12/pr42");
    assert_eq!(named(&["r12/pr42/.."]).await, "");
}

#[tokio::test]
async fn a_kind_alone_takes_its_owner_from_the_context_and_reads_without_it() {
    let members = members_in(Some("three"), &["pr"], Page::default()).await;
    assert_eq!(shown(&members.unwrap()), "pr44 pr43 pr42");
    let refused = members_in(None, &["pr"], Page::default())
        .await
        .unwrap_err();
    let refused = format!("{refused:#}");
    assert!(refused.contains("r1/pr"), "{refused}");
}

#[tokio::test]
async fn several_selectors_are_one_set_each_member_once() {
    let members = members_in(None, &["s3", "m1/s", "a:unread"], Page::default()).await;
    let members = members.unwrap();
    assert_eq!(shown(&members), "s6 s3 a8");
    assert_eq!(members.total, 3);
}

#[tokio::test]
async fn a_page_starts_after_the_member_its_cursor_names() {
    let first = Page {
        limit: Some(2),
        after: None,
    };
    let members = members_in(None, &["s"], first).await.unwrap();
    assert_eq!((shown(&members), members.total), ("s7 s6".into(), 4));
    let next = members.next.expect("a page follows");
    let rest = Page {
        limit: Some(2),
        after: Some(next),
    };
    let members = members_in(None, &["s"], rest).await.unwrap();
    assert_eq!(shown(&members), "s5 s3");
    assert_eq!(members.next, None);
}

#[tokio::test]
async fn a_step_whose_records_shoal_lacks_is_refused() {
    let refused = members_in(None, &["r12/a"], Page::default())
        .await
        .unwrap_err();
    let refused = format!("{refused:#}");
    assert!(
        refused.contains("alerts are about a repository"),
        "{refused}"
    );
}

#[tokio::test]
async fn a_space_the_caller_does_not_read_is_refused_before_its_step() {
    let refused = members_in(None, &["s4/s"], Page::default())
        .await
        .unwrap_err();
    let refused = format!("{refused:#}");
    assert!(refused.contains("s4 is not a space you read"), "{refused}");
}

#[tokio::test]
async fn a_space_holds_only_the_threads_it_numbers() {
    assert_eq!(named(&["s3/t"]).await, "s3/t8 s3/t2");
}

#[tokio::test]
async fn a_space_of_another_machine_holds_the_threads_it_reported() {
    assert_eq!(named(&["m2/t"]).await, "s5/t1");
    assert_eq!(named(&["s5/t1/s"]).await, "s5");
}

#[tokio::test]
async fn a_set_names_each_source_that_listed_only_its_newest() {
    let members = members_in(None, &["r12/ci"], Page::default())
        .await
        .unwrap();
    assert_eq!(
        members.partial,
        ["the CI runs of r12 lists only its newest; older ones are left out"]
    );
    let members = members_in(None, &["m1/s"], Page::default()).await.unwrap();
    assert!(members.partial.is_empty(), "{:?}", members.partial);
}

#[tokio::test]
async fn a_repository_only_another_machine_registers_steps_from_the_hub() {
    assert_eq!(named(&["r9/m"]).await, "m2");
    let refused = members_in(None, &["r9/pr"], Page::default())
        .await
        .unwrap_err();
    let refused = format!("{refused:#}");
    assert!(
        refused.contains("registered on another machine"),
        "{refused}"
    );
}

#[tokio::test]
async fn a_chain_leaves_out_members_whose_forge_only_another_machine_reads() {
    let members = members_in(None, &["m2/i/i"], Page::default())
        .await
        .unwrap();
    assert_eq!(shown(&members), "r12/i9 r12/i8");
    assert!(
        members
            .partial
            .iter()
            .any(|note| note.contains("r9 is registered on another machine")),
        "{:?}",
        members.partial
    );
}

#[tokio::test]
async fn a_filter_leaves_out_only_the_members_whose_forge_another_machine_reads() {
    let members = members_in(None, &["r12/i11/i:open"], Page::default())
        .await
        .unwrap();
    assert_eq!(shown(&members), "r12/i8");
    assert!(
        (members.partial.iter()).any(|note| note.contains("r9 is registered on another machine")
            && note.contains("site/issues/3")),
        "{:?}",
        members.partial
    );
}

#[tokio::test]
async fn a_machine_holds_the_alerts_recorded_on_it() {
    assert_eq!(named(&["m1/a"]).await, "a9 a8 a7");
    assert_eq!(named(&["m2/a"]).await, "");
}

#[tokio::test]
async fn an_alert_to_a_set_is_one_member_unread_until_each_recipient_read_it() {
    let named_with = async |selector: &str, read: [bool; 2]| {
        let to = [("five", 5, read[0]), ("six", 6, read[1])];
        let daemon = crate::stand_in::StandIn {
            alerts: crate::stand_in::alert_to_set(20, "three", &to),
            ..stand_in()
        };
        let selectors = [selector.parse().unwrap()];
        let page = Page::default();
        let resolved = resolve_set(&daemon, Caller::root(), None, &selectors, &page).await;
        shown(&resolved.unwrap())
    };
    for from in ["m1/a", "s3/a", "s5/a", "s6/a"] {
        assert_eq!(named_with(from, [true, false]).await, "a20", "{from}");
    }
    assert_eq!(named_with("m1/a:unread", [true, false]).await, "a20");
    assert_eq!(named_with("m1/a:unread", [true, true]).await, "");
    assert_eq!(named_with("a20/s", [true, false]).await, "s6 s5 s3");
}

#[tokio::test]
async fn an_item_of_a_repository_only_another_machine_registers_steps_on() {
    assert_eq!(named(&["r9/i7/s"]).await, "s7");
}

#[tokio::test]
async fn a_thread_steps_to_the_space_numbering_it_not_its_holder() {
    assert_eq!(named(&["s3/t2/s"]).await, "s3");
}

#[tokio::test]
async fn a_thread_steps_to_every_space_numbering_it_from_either_number() {
    assert_eq!(named(&["s6/t1/s"]).await, named(&["s3/t8/s"]).await);
    assert_eq!(named(&["s6/t1/s"]).await, "s6 s3");
}

#[tokio::test]
async fn a_thread_two_spaces_number_is_one_member_of_their_set() {
    let members = named(&["m1/t"]).await;
    let shared = (members.split(' ')).filter(|member| ["s6/t1", "s3/t8"].contains(member));
    assert_eq!(shared.count(), 1, "{members}");
}

#[tokio::test]
async fn a_thread_named_by_two_spaces_numbers_is_one_member() {
    assert_eq!(named(&["s6/t1", "s3/t8"]).await, "s3/t8");
    assert_eq!(named(&["s6/t1", "s3/t"]).await, "s3/t8 s3/t2");
    assert_eq!(named(&["s6/t1:open", "s3/t8:open"]).await, "s3/t8");
}

#[tokio::test]
async fn a_post_named_through_two_spaces_numbers_of_its_thread_is_one_member() {
    assert_eq!(named(&["s6/t1/post1", "s3/t8/post1"]).await, "s6/t1/post1");
    let narrowed = ["s6/t1/post1[text!=\"x\"]", "s3/t8/post1[text!=\"x\"]"];
    assert_eq!(named(&narrowed).await, "s6/t1/post1");
}

#[tokio::test]
async fn a_fork_pr_is_owned_by_no_workspace_on_a_branch_of_the_same_name() {
    assert_eq!(named(&["r12/pr44/s"]).await, "");
    assert_eq!(named(&["r12/pr44/pr"]).await, "");
    assert_eq!(named(&["r12/ci2767/s"]).await, "");
}

#[tokio::test]
async fn a_linked_item_no_selector_names_is_left_out_by_name() {
    let members = members_in(None, &["s3/ci"], Page::default()).await.unwrap();
    assert_eq!(shown(&members), "");
    let partial = members.partial.join("; ");
    assert!(
        partial.contains("team/elsewhere/actions/runs/5"),
        "{partial}"
    );
}

#[tokio::test]
async fn a_set_says_it_lacks_the_other_machines_while_the_hub_cannot_be_asked() {
    let mut daemon = stand_in();
    daemon.unreachable = Some("connection refused".into());
    let selectors: Vec<Query> = vec!["s".parse().unwrap()];
    let page = Page::default();
    let members = resolve_set(&daemon, Caller::root(), None, &selectors, &page);
    let members = members.await.unwrap();
    let partial = members.partial.join("; ");
    assert!(partial.contains("connection refused"), "{partial}");
}

/// The members `selectors` name in the stand-in where space 6 has priority
/// 90 and machine 1 reported 1 GiB of free memory.
async fn conditioned(selectors: &[&str]) -> Members {
    let mut daemon = stand_in();
    daemon.spaces[2].priority = shoal_protocol::priority::Priority::try_from(90).unwrap();
    daemon.machines[0].place = crate::daemon::Place::Network {
        number: shoal_ids::member_ids::MemberNumber::new(1),
        reported: crate::daemon::Measured {
            memory_free: Some(1 << 30),
            paused: false,
        },
    };
    let selectors: Vec<Query> = (selectors.iter())
        .map(|text| text.parse().unwrap())
        .collect();
    let page = Page::default();
    let members = resolve_set(&daemon, Caller::root(), None, &selectors, &page);
    members.await.unwrap()
}

#[tokio::test]
async fn a_condition_keeps_the_members_whose_properties_and_states_hold() {
    assert_eq!(shown(&conditioned(&["s[priority>80]"]).await), "s6");
    assert_eq!(
        shown(&conditioned(&["s[priority>80 & !blocked]"]).await),
        ""
    );
    assert_eq!(
        shown(&conditioned(&["m1/s[priority>80 | working]"]).await),
        "s6 s3"
    );
    assert_eq!(shown(&conditioned(&[r#"s[name="three"]"#]).await), "s3");
    assert_eq!(
        shown(&conditioned(&["m:online/s[!(priority>80)]"]).await),
        "s3"
    );
}

#[tokio::test]
async fn a_comparison_leaves_out_a_member_without_the_value() {
    assert_eq!(shown(&conditioned(&["m[memory/free<2GiB]"]).await), "m1");
    assert_eq!(shown(&conditioned(&["m[memory/free>=2GiB]"]).await), "");
    assert_eq!(shown(&conditioned(&["m[!(memory/free<2GiB)]"]).await), "m2");
}

#[tokio::test]
async fn a_condition_that_names_a_state_reaches_past_the_default_filter() {
    let members = conditioned(&["r12/pr[failing | merged]"]).await;
    assert_eq!(shown(&members), "r12/pr42 r12/pr40");
    let members = conditioned(&[r#"r12/pr[title="PR 40"]"#]).await;
    assert_eq!(shown(&members), "");
}

#[tokio::test]
async fn an_empty_set_is_an_answer() {
    let members = conditioned(&["s[priority>100]"]).await;
    assert_eq!((members.members.len(), members.total), (0, 0));
}

#[tokio::test]
async fn a_narrowed_entity_is_there_while_it_is_in_that_state() {
    for (there, absent) in [
        ("s5:done", "s3:done"),
        ("m2:offline", "m2:online"),
        ("r12/pr40:merged", "r12/pr42:merged"),
        ("r12/pr42:failing", "r12/pr42:passing"),
        ("r12/i8:open", "r12/i9:open"),
        ("r12/ci2765:-queued:-running", "r12/ci2766:-queued:-running"),
        ("a8:unread", "a7:unread"),
        ("s3/t2:open", "s3/t2:resolved"),
        ("s3/review2:finished", "s3/review2:pending,cancelled"),
    ] {
        let entity = there.split(':').next().unwrap();
        assert_eq!(named(&[there]).await, entity, "{there}");
        assert_eq!(named(&[absent]).await, "", "{absent}");
    }
}

#[tokio::test]
async fn a_narrowed_entity_takes_a_condition_and_steps_on() {
    assert_eq!(named(&["s3[name=\"three\"]"]).await, "s3");
    assert_eq!(named(&["s3[name=\"other\"]"]).await, "");
    assert_eq!(named(&["s3:-done/s:done"]).await, "s5");
    assert_eq!(named(&["s3:done/s"]).await, "");
}

/// An empty set would say that the entity is in another state.
#[tokio::test]
async fn a_narrowed_entity_whose_state_cannot_be_read_is_refused() {
    for (text, why) in [
        ("s4:done", "s4 is not a space you read"),
        ("r9/pr1:merged", "registered on another machine"),
        ("r12/pr999:merged", "999"),
        ("r12/pr999:queued", "999"),
        ("r12/pr999:-queued", "999"),
        ("r12/pr999:failing", "999"),
        ("r12/pr999[title=\"x\"]", "999"),
        ("r9/pr1[!conflicted]", "another machine"),
    ] {
        let refused = members_in(None, &[text], Page::default()).await;
        let refused = format!("{:#}", refused.unwrap_err());
        assert!(refused.contains(why), "{refused}");
    }
}

#[tokio::test]
async fn a_condition_takes_no_failed_read_of_a_pr_for_a_value() {
    let daemon = crate::stand_in::StandIn {
        checks_error: Some("CI lookup failed: HTTP 500"),
        queue_error: Some("the merge queue does not answer"),
        ..stand_in()
    };
    let resolved = async |text: &str| {
        let selectors = [text.parse().unwrap()];
        resolve_set(&daemon, Caller::root(), None, &selectors, &Page::default()).await
    };
    for condition in ["checks=\"failed\"", "!checks=\"failed\""] {
        let refused = resolved(&format!("r12/pr42[{condition}]"))
            .await
            .unwrap_err();
        assert!(refused.to_string().contains("HTTP 500"), "{refused:#}");
    }
    let listed = resolved("r12/pr[!checks=\"failed\"]").await.unwrap();
    assert_eq!(shown(&listed), "");
    let partial = listed.partial.join("; ");
    assert!(partial.contains("HTTP 500"), "{partial}");
    let known = resolved("r12/pr42[!conflicted & title!=\"x\"]")
        .await
        .unwrap();
    assert_eq!(shown(&known), "r12/pr42");
    let known = resolved("r12/pr[!conflicted]").await.unwrap();
    assert_eq!(shown(&known), "r12/pr44 r12/pr43 r12/pr42");
    assert!(known.partial.is_empty(), "{:?}", known.partial);
}

#[tokio::test]
async fn conflicts_the_forge_has_not_worked_out_are_unknown() {
    let daemon = crate::stand_in::StandIn {
        untried_merges: vec![42],
        ..stand_in()
    };
    let resolved = async |text: &str| {
        let selectors = [text.parse().unwrap()];
        resolve_set(&daemon, Caller::root(), None, &selectors, &Page::default()).await
    };
    for condition in ["conflicted", "!conflicted"] {
        let refused = resolved(&format!("r12/pr42[{condition}]"))
            .await
            .unwrap_err();
        assert!(refused.to_string().contains("has not said"), "{refused:#}");
    }
    let listed = resolved("r12/pr[!conflicted]").await.unwrap();
    assert_eq!(shown(&listed), "r12/pr44 r12/pr43");
    let partial = listed.partial.join("; ");
    assert!(partial.contains("r12/pr42"), "{partial}");
}
