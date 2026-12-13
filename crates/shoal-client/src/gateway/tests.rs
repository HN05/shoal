use std::{fmt::Debug, pin::pin};

use shoal_protocol::gateway::WebUrl;
use tokio::{io::AsyncReadExt as _, net::TcpListener};

pub(super) async fn silent_gateway() -> (TcpListener, WebUrl) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap())
        .parse()
        .unwrap();
    (listener, url)
}

pub(super) async fn unanswered<T: Debug>(
    listener: TcpListener,
    request: impl Future<Output = T>,
) -> T {
    let receive = async {
        let (mut connection, _) = listener.accept().await.unwrap();
        connection.read_u8().await.unwrap();
        connection
    };
    let mut request = pin!(request);
    let _connection = tokio::select! {
        connection = receive => connection,
        result = &mut request => panic!("request ended before the gateway received it: {result:?}"),
    };
    tokio::time::pause();
    request.await
}
