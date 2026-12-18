use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use anyhow::{Result, bail};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{
    Request, Response, StatusCode,
    body::Incoming,
    header::{CONNECTION, UPGRADE},
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{UnixListener, UnixStream},
};

use crate::{Recorder, creates::Created};

/// What the recorder and the runtime saw, in order.
type Events = Arc<Mutex<Vec<String>>>;

struct Recording {
    events: Events,
    refuse: bool,
}

impl Recorder for Recording {
    async fn record(&self, created: Created) -> Result<()> {
        if self.refuse {
            bail!("the daemon refused the record");
        }
        let event = format!("recorded {created:?}");
        self.events.lock().unwrap().push(event);
        Ok(())
    }
}

/// A runtime and the proxy in front of it, each on its own socket.
struct Fixture {
    _dir: tempfile::TempDir,
    proxy: PathBuf,
    events: Events,
}

impl Fixture {
    fn start(refuse: bool) -> Self {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let (runtime, proxy) = (
            dir.path().join("runtime.sock"),
            dir.path().join("proxy.sock"),
        );
        let events = Events::default();
        tokio::spawn(serve_runtime(
            UnixListener::bind(&runtime).unwrap(),
            events.clone(),
        ));
        let recorder = Recording {
            events: events.clone(),
            refuse,
        };
        let listener = UnixListener::bind(&proxy).unwrap();
        tokio::spawn(crate::serve(listener, runtime, recorder));
        Self {
            _dir: dir,
            proxy,
            events,
        }
    }

    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }
}

async fn serve_runtime(listener: UnixListener, events: Events) {
    while let Ok((stream, _)) = listener.accept().await {
        let events = events.clone();
        let service = service_fn(move |request| {
            let events = events.clone();
            async move { Ok::<_, std::convert::Infallible>(runtime_answer(request, &events)) }
        });
        tokio::spawn(
            hyper::server::conn::http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .with_upgrades(),
        );
    }
}

/// Creates answer with a new container's ID; an attach upgrades to a
/// stream that answers what it reads in capitals.
fn runtime_answer(mut request: Request<Incoming>, events: &Events) -> Response<Full<Bytes>> {
    let uri = request.uri().clone();
    if uri.path().ends_with("/attach") {
        let upgrade = hyper::upgrade::on(&mut request);
        tokio::spawn(async move {
            let mut stream = TokioIo::new(upgrade.await.unwrap());
            let mut read = Vec::new();
            stream.read_to_end(&mut read).await.unwrap();
            stream.write_all(&read.to_ascii_uppercase()).await.unwrap();
            stream.shutdown().await.unwrap();
        });
        return Response::builder()
            .status(StatusCode::SWITCHING_PROTOCOLS)
            .header(CONNECTION, "Upgrade")
            .header(UPGRADE, "tcp")
            .body(Full::default())
            .unwrap();
    }
    if uri.path().ends_with("/create") {
        events
            .lock()
            .unwrap()
            .push(format!("runtime created {uri}"));
        return Response::builder()
            .status(StatusCode::CREATED)
            .body(Full::from(r#"{"Id": "c0ffee", "Warnings": []}"#))
            .unwrap();
    }
    Response::new(Full::from("OK"))
}

async fn send(socket: &Path, request: Request<Full<Bytes>>) -> Response<Incoming> {
    let stream = UnixStream::connect(socket).await.unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(connection.with_upgrades());
    sender.send_request(request).await.unwrap()
}

fn post(path: &str, body: &'static str) -> Request<Full<Bytes>> {
    Request::post(path)
        .header("host", "docker")
        .header("content-type", "application/json")
        .body(Full::from(body))
        .unwrap()
}

async fn text(response: Response<Incoming>) -> String {
    let body = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(body.to_vec()).unwrap()
}

#[tokio::test]
async fn a_create_reaches_the_runtime_only_once_recorded() {
    let fixture = Fixture::start(false);
    let body = r#"{"HostConfig": {"Binds": ["act-env:/var/run/act"]}}"#;
    let request = post("/v1.43/containers/create?name=job-7", body);
    let response = send(&fixture.proxy, request).await;
    assert_eq!(response.status(), StatusCode::CREATED);

    let recorded = Created {
        containers: vec!["job-7".into()],
        volumes: vec!["act-env".into()],
        networks: vec![],
    };
    assert_eq!(
        fixture.events(),
        [
            format!("recorded {recorded:?}"),
            "runtime created /v1.43/containers/create?name=job-7".to_owned(),
        ]
    );
}

#[tokio::test]
async fn a_refused_record_keeps_the_create_from_the_runtime() {
    let fixture = Fixture::start(true);
    let request = post("/networks/create", r#"{"Name": "job-net"}"#);
    let response = send(&fixture.proxy, request).await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let message = text(response).await;
    assert!(
        message.contains("the daemon refused the record"),
        "{message}"
    );
    assert!(fixture.events().is_empty(), "{:?}", fixture.events());
}

#[tokio::test]
async fn a_nameless_container_is_recorded_from_the_runtimes_answer() {
    let fixture = Fixture::start(false);
    let response = send(&fixture.proxy, post("/containers/create", "{}")).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let answer = text(response).await;
    assert!(answer.contains("c0ffee"), "{answer}");

    let recorded = Created {
        containers: vec!["c0ffee".into()],
        ..Created::default()
    };
    assert_eq!(
        fixture.events(),
        [
            "runtime created /containers/create".to_owned(),
            format!("recorded {recorded:?}"),
        ]
    );
}

#[tokio::test]
async fn other_requests_pass_through_unrecorded() {
    let fixture = Fixture::start(false);
    let ping = Request::get("/_ping").body(Full::default()).unwrap();
    let response = send(&fixture.proxy, ping).await;
    assert_eq!(text(response).await, "OK");
    assert!(fixture.events().is_empty(), "{:?}", fixture.events());
}

#[tokio::test]
async fn a_hijacked_attach_stream_passes_both_ways() {
    let fixture = Fixture::start(false);
    let attach = Request::post("/containers/job-7/attach?stream=1&stdin=1&stdout=1")
        .header(CONNECTION, "Upgrade")
        .header(UPGRADE, "tcp")
        .body(Full::default())
        .unwrap();
    let mut response = send(&fixture.proxy, attach).await;
    assert_eq!(response.status(), StatusCode::SWITCHING_PROTOCOLS);

    let upgraded = hyper::upgrade::on(&mut response).await.unwrap();
    let mut stream = TokioIo::new(upgraded);
    stream.write_all(b"echo hello").await.unwrap();
    stream.shutdown().await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    assert_eq!(answer, "ECHO HELLO");
}
