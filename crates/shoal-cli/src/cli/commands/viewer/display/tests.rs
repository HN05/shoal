use super::*;

fn shown(link: Link) -> Shown<'static> {
    let resume = Resume {
        state: "/state".into(),
        space: "ui".into(),
        machine: "fedora".into(),
    };
    Shown {
        machine: "fedora",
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
