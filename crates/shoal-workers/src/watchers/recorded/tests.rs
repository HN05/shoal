use super::*;
use crate::{
    paths::Paths,
    protocol::{self, Body, ErrorCode, Method, Operation, PlaceMethod, Request, Response},
};
use tokio::{io::BufReader, net::UnixListener};

/// Answer the next request on `listener` with `body`, returning it.
async fn answer(listener: &UnixListener, body: Body) -> PlaceMethod {
    let (stream, _) = listener.accept().await.unwrap();
    let mut stream = BufReader::new(stream);
    let request: Request = protocol::read_buffered(&mut stream).await.unwrap();
    let response = Response::new(request.id, body);
    protocol::write(stream.get_mut(), &response).await.unwrap();
    match request.method {
        Method::Operation(Operation::Place(method)) => method,
        other => panic!("expected a place request, got {}", other.name()),
    }
}

fn refusal() -> Body {
    Body::error(ErrorCode::OperationFailed, "busy")
}

#[tokio::test]
async fn a_watcher_records_its_place_until_the_daemon_takes_it_and_forgets_it_at_the_end() {
    let temp = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(temp.path());
    paths.prepare().unwrap();
    let listener = UnixListener::bind(&paths.socket).unwrap();
    let paths = CommandPaths::new(paths, None);
    let place = Watched {
        id: "%3".into(),
        workspace: "workspace".into(),
        instance: Some("7:9".into()),
    };
    let server = "/tmp/tmux-1000/default";
    let recorded = RecordedWatch::new(
        (HostName::Tmux, &Default::default()),
        server.into(),
        &place,
        Some("head".into()),
    )
    .unwrap();

    // The daemon refuses the first record, so the next poll sends it again.
    let ((), refused) = tokio::join!(recorded.record(&paths), answer(&listener, refusal()));
    let ((), method) = tokio::join!(recorded.record(&paths), answer(&listener, Body::Ok));
    let PlaceMethod::WatchPlace { workspace, watch } = method else {
        panic!("expected the watch to be recorded");
    };
    assert!(matches!(refused, PlaceMethod::WatchPlace { watch: ref first, .. } if *first == watch));
    assert_eq!(workspace, "workspace");
    assert_eq!(
        (watch.host, watch.server.as_str(), watch.place.as_str()),
        (HostName::Tmux, server, "%3")
    );
    assert_eq!(watch.instance.as_deref(), Some("7:9"));
    assert_eq!(watch.kept_at.as_deref(), Some("head"));
    assert_eq!(watch.watcher.pid, std::process::id());

    // An exemption's end the daemon refuses is sent again with the next poll.
    let ((), _) = tokio::join!(recorded.end_exemption(&paths), answer(&listener, refusal()));
    let ((), method) = tokio::join!(recorded.record(&paths), answer(&listener, Body::Ok));
    let PlaceMethod::WatchPlace { watch: ended, .. } = method else {
        panic!("expected the watch to be recorded again");
    };
    assert_eq!(
        ended,
        PlaceWatch {
            kept_at: None,
            ..watch.clone()
        }
    );

    let ((), method) = tokio::join!(recorded.forget(&paths), answer(&listener, Body::Ok));
    let PlaceMethod::UnwatchPlace {
        workspace,
        host,
        server: forgotten_server,
        place,
        watcher,
    } = method
    else {
        panic!("expected the watch to be forgotten");
    };
    assert_eq!(
        (
            workspace.as_str(),
            host,
            forgotten_server.as_str(),
            place.as_str()
        ),
        ("workspace", HostName::Tmux, server, "%3")
    );
    assert_eq!(watcher, watch.watcher);
}
