use super::*;
use crate::sessions::HostName;

fn block(server: &str, nested: bool) -> Origin {
    let mut block = Origin::created(HostName::Rex, "block:1".into());
    block.data.insert("server".into(), server.into());
    if nested {
        block.nested = Some(Box::new(Origin::created(HostName::Zmx, "session".into())));
    }
    block
}

#[test]
fn only_a_block_of_the_state_directorys_server_reports() {
    let state = Path::new("/state");
    let ours = block("/state/rex/control", false);
    assert_eq!(
        reporting_token(state, Some(&ours), Some("token")),
        Some("token")
    );
    let refused = [
        (Some(ours.clone()), None),
        (None, Some("token")),
        (Some(block("/state/rex/control", true)), Some("token")),
        (Some(block("/other/rex/control", false)), Some("token")),
        (
            Some(block("/home/user/.local/state/rex/personal", false)),
            Some("token"),
        ),
    ];
    for (place, token) in refused {
        assert_eq!(
            reporting_token(state, place.as_ref(), token),
            None,
            "{place:?}"
        );
    }
}

#[test]
fn a_report_encodes_each_word_and_authenticates_its_body() {
    let argv = ["/s/bin/shoal".into(), "a b".into()];
    let owner = Owner {
        pid: 7,
        time: 100,
        cwd: Path::new("/w"),
    };
    let report = report("token", &owner, &argv).unwrap();
    let body = "pid=7:time=100:argv=L3MvYmluL3Nob2Fs,YSBi:cwd=L3c=";
    let mac = hex::encode(Sha256::digest(format!("{body}:token")));
    assert_eq!(report, format!("\x1b]7577;{body}:mac={mac}\x1b\\"));
}
