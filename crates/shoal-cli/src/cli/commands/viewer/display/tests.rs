use super::*;

fn shown(link: Link) -> Shown {
    let resume = Resume {
        state: "/state".into(),
        space: "ui".into(),
        machine: "fedora".into(),
    };
    Shown {
        machine: "fedora".into(),
        link,
        resume,
        clipboard: Clipboard::default(),
    }
}

#[test]
fn ctrl_c_stops_only_while_the_follower_is_not_attached() {
    let typed = || Some(vec![b'a', CTRL_C]);
    let sent = shown(Link::Attached).typed(typed()).unwrap();
    assert_eq!(sent, ToSession::Keys(vec![b'a', CTRL_C]));

    let stopped = shown(Link::Attaching).typed(typed()).unwrap_err();
    let stopped = format!("{stopped:#}");
    assert!(stopped.contains("stopped attaching to"), "{stopped}");
    let stopped = shown(Link::Down).typed(typed()).unwrap_err();
    let stopped = format!("{stopped:#}");
    assert!(stopped.contains("stopped attaching again"), "{stopped}");

    let keys = shown(Link::Down).typed(Some(b"a".to_vec())).unwrap();
    assert_eq!(keys, ToSession::Keys(b"a".to_vec()));
}

#[test]
fn a_move_names_the_space_s_new_machine_from_then_on() {
    let mut shown = shown(Link::Attached);
    let moved = Event::Moved {
        machine: "laptop".into(),
    };
    assert!(
        shown
            .show(Some(moved), &Environment::default())
            .unwrap()
            .is_none()
    );
    assert_eq!(shown.resume.machine, "laptop");

    // It attaches anew there, which Ctrl-C stops.
    let stopped = shown.typed(Some(vec![CTRL_C])).unwrap_err();
    let stopped = format!("{stopped:#}");
    assert!(stopped.contains("attaching to machine laptop"), "{stopped}");
}
