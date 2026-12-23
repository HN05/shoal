use super::*;
use crate::{
    test_support::{Server, agent_on, client, repo_on},
    transport::api::TransportRequests,
};
use shoal_forge_types::backends::ForgeKind;

fn signed(token: &str) -> Option<Signature> {
    Some(vec![("authorization", format!("token {token}"))])
}

#[tokio::test]
async fn repeated_reads_of_one_host_share_one_connection() {
    let server = Server::start(|_| (200, Vec::new(), b"{}".to_vec()));
    let account = agent_on(&server, "agent");
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/project");
    for number in 1..=3 {
        let read = Request::get(format!("repos/team/project/issues/{number}"));
        repo.send(&account, &read).await.unwrap();
    }
    assert_eq!(server.received().len(), 3);
    assert_eq!(server.connections(), 1);
}

#[tokio::test]
async fn a_redirect_keeps_the_login_only_on_its_own_host() {
    let storage = Server::start(|_| (200, Vec::new(), b"stored".to_vec()));
    let elsewhere = format!("http://{}/file", storage.host);
    let forge = Server::start(move |request| match request.line.as_str() {
        "GET /attachments/1" => (302, vec!["Location: /attachments/2".into()], Vec::new()),
        _ => (302, vec![format!("Location: {elsewhere}")], Vec::new()),
    });
    let url = format!("http://{}/attachments/1", forge.host);
    let request = Request::download(url.clone());
    let fetched = fetch(&client(), &url, signed("secret"), &request)
        .await
        .unwrap();
    assert_eq!((fetched.status, fetched.body), (200, b"stored".to_vec()));
    let received = forge.received();
    assert_eq!(received.len(), 2);
    assert!(
        received
            .iter()
            .all(|request| request.header("authorization") == Some("token secret")),
        "{received:?}"
    );
    assert_eq!(storage.received()[0].header("authorization"), None);
}

#[tokio::test]
async fn a_request_that_does_not_follow_redirects_gets_the_redirect() {
    let forge = Server::start(|_| (302, vec!["Location: /elsewhere".into()], Vec::new()));
    let url = format!("http://{}/api/v1/version", forge.host);
    let request = Request::get("version".into());
    let response = send(&client(), &url, None, &request).await.unwrap();
    assert_eq!(response.status, 302);
    assert_eq!(forge.received().len(), 1);
}

#[tokio::test]
async fn redirects_stop_after_five() {
    let forge = Server::start(|_| (302, vec!["Location: /again".into()], Vec::new()));
    let url = format!("http://{}/file", forge.host);
    let failed = fetch(&client(), &url, None, &Request::download(url.clone()))
        .await
        .unwrap_err();
    assert!(failed.to_string().contains("more than 5"), "{failed:#}");
    assert_eq!(forge.received().len(), 6);
}

#[tokio::test]
async fn a_response_over_the_bound_names_it() {
    let forge = Server::start(|_| (200, Vec::new(), vec![b'x'; 64]));
    let url = format!("http://{}/api/v1/version", forge.host);
    let request = Request::get("version".into()).limited(16);
    let failed = send(&client(), &url, None, &request).await.unwrap_err();
    assert!(failed.to_string().contains("16 bytes"), "{failed:#}");
}

#[tokio::test]
async fn a_request_keeping_the_tail_gets_the_end_of_a_longer_response() {
    let forge = Server::start(|_| (200, Vec::new(), b"0123456789".to_vec()));
    let url = format!("http://{}/api/v1/log", forge.host);
    let request = Request::get("log".into()).tail_limited(4);
    let response = send(&client(), &url, None, &request).await.unwrap();
    assert_eq!((response.body.as_str(), response.omitted), ("6789", 6));
}

#[tokio::test]
async fn an_upload_sends_the_file_raw_or_as_a_form_field() {
    let forge = Server::start(|_| (201, Vec::new(), b"{}".to_vec()));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    std::fs::write(&path, "PNGDATA").unwrap();
    let url = format!("http://{}/upload", forge.host);
    for field in [None, Some("attachment")] {
        let upload = Upload {
            path: path.clone(),
            content_type: "image/png",
            field,
        };
        let request = Request::upload("upload".into(), upload);
        send(&client(), &url, None, &request).await.unwrap();
    }
    let received = forge.received();
    assert_eq!(received[0].header("content-type"), Some("image/png"));
    assert_eq!(received[0].body, "PNGDATA");
    let form = &received[1];
    let content_type = form.header("content-type").unwrap_or_default();
    assert!(
        content_type.starts_with("multipart/form-data"),
        "{content_type}"
    );
    for part in [
        "name=\"attachment\"",
        "filename=\"shot.png\"",
        "image/png",
        "PNGDATA",
    ] {
        assert!(form.body.contains(part), "{}", form.body);
    }
}

#[tokio::test]
async fn an_unreachable_host_fails_unsent_then_on_hold() {
    let refusing = tokio::net::TcpSocket::new_v4().unwrap();
    refusing.bind(([127, 0, 0, 1], 0).into()).unwrap();
    let url = format!("http://{}/api/v1/version", refusing.local_addr().unwrap());
    let client = client();
    let failed = send(&client, &url, None, &Request::get("version".into()))
        .await
        .unwrap_err();
    assert!(
        matches!(failed.downcast_ref(), Some(Transient::Unsent(_))),
        "{failed:#}"
    );
    let held = send(&client, &url, None, &Request::get("version".into()))
        .await
        .unwrap_err();
    assert!(
        held.downcast_ref::<shoal_http::Unreachable>().is_some(),
        "{held:#}"
    );
}
