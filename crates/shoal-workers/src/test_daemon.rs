/// A daemon at `paths` that answers each request with protocol `version`,
/// as an upgraded one does to an older client, and keeps the name of each
/// request's method.
pub(crate) fn daemon_speaking(
    paths: &crate::paths::Paths,
    version: u32,
) -> (
    tokio::task::JoinHandle<()>,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) {
    daemon_refusing(paths, version, &[])
}

/// [`daemon_speaking`], refusing the requests at the places `refused`
/// names, counted from 0, with an error, which it keeps as
/// `refused <method>`.
pub(crate) fn daemon_refusing(
    paths: &crate::paths::Paths,
    version: u32,
    refused: &[usize],
) -> (
    tokio::task::JoinHandle<()>,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) {
    std::fs::create_dir_all(paths.socket.parent().unwrap()).unwrap();
    let listener = tokio::net::UnixListener::bind(&paths.socket).unwrap();
    let methods = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let received = methods.clone();
    let refused = refused.to_vec();
    let serving = tokio::spawn(async move {
        let mut place = 0;
        while let Ok((stream, _)) = listener.accept().await {
            let (read, mut write) = stream.into_split();
            let mut read = tokio::io::BufReader::new(read);
            let request: serde_json::Value = crate::protocol::read(&mut read).await.unwrap();
            let method = &request["method"];
            let name = method
                .as_object()
                .and_then(|method| method.keys().next().cloned())
                .unwrap_or_else(|| method.as_str().unwrap_or_default().to_owned());
            let refuse = refused.contains(&place);
            place += 1;
            let body = if refuse {
                received.lock().unwrap().push(format!("refused {name}"));
                crate::protocol::Body::error(crate::protocol::ErrorCode::OperationFailed, "busy")
            } else {
                received.lock().unwrap().push(name);
                crate::protocol::Body::Ok
            };
            let id = request["id"].as_u64().unwrap();
            let mut response = crate::protocol::Response::new(id, body);
            response.protocol = version;
            crate::protocol::write(&mut write, &response).await.unwrap();
        }
    });
    (serving, methods)
}
