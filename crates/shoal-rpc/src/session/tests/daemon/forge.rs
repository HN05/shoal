use super::*;

#[tokio::test]
async fn a_forge_api_path_outside_the_api_is_refused() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let outside = json!({"path": "../user", "space": fixture.space()});
    let refused = user.call("shoal/forge/api", outside).await;

    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{refused}"
    );
}

#[tokio::test]
async fn a_downloaded_file_lands_in_the_clients_directory() {
    let fixture = Fixture::start().await;
    let forge = Server::start(|request| match request.line.as_str() {
        "GET /api/v1/user" => (200, Vec::new(), br#"{"login": "shoal-user"}"#.to_vec()),
        "GET /attachments/shot" => {
            let png = vec!["Content-Type: image/png".to_owned()];
            (200, png, b"png".to_vec())
        }
        _ => (404, Vec::new(), Vec::new()),
    });
    let forge = serve_forge(&fixture, forge, "").await;
    let directory = tempfile::tempdir().unwrap();
    let mut user = Client::connect_in(fixture.user(), Some(directory.path().to_owned()));
    user.initialize().await;

    let url = format!("http://{}/attachments/shot", forge.host);
    let download = json!({"url": url, "output": "shot.png", "space": fixture.space()});
    let written = user.result("shoal/forge/download", download).await;

    conforms(&written, "shoal/forge/download");
    let path = directory.path().join("shot.png");
    assert_eq!(written["path"], json!(path), "{written}");
    assert_eq!(written["content_type"], "image/png", "{written}");
    assert_eq!(std::fs::read(&path).unwrap(), b"png");
}
