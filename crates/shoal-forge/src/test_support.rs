//! Test fixtures: a forge on a loopback port, and accounts that sign in to it.

/// A request a [`Server`] received.
#[derive(Debug, Clone)]
pub struct Received {
    /// `METHOD path`, the path with its query.
    pub line: String,
    /// Each header line as sent.
    pub headers: Vec<String>,
    pub body: String,
}

impl Received {
    /// The value of header `name`, matched in any letter case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find_map(|header| {
            let (key, value) = header.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }
}

/// A reply: status, extra header lines and body.
pub type Reply = (u16, Vec<String>, Vec<u8>);

/// A forge on a loopback port that answers each request with what `reply`
/// returns for it, each connection on its own thread and kept open for the
/// next request, and keeps every request it received.
pub struct Server {
    /// `127.0.0.1:<port>`.
    pub host: String,
    received: std::sync::Arc<std::sync::Mutex<Vec<Received>>>,
    connections: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Server {
    pub fn start(reply: impl Fn(&Received) -> Reply + Send + Sync + 'static) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let received = std::sync::Arc::<std::sync::Mutex<Vec<Received>>>::default();
        let connections = std::sync::Arc::<std::sync::atomic::AtomicUsize>::default();
        let (log, accepted) = (received.clone(), connections.clone());
        let reply = std::sync::Arc::new(reply);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                accepted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let (log, reply) = (log.clone(), reply.clone());
                std::thread::spawn(move || answer(stream, &*reply, &log));
            }
        });
        Self {
            host,
            received,
            connections,
        }
    }

    /// Every request received so far.
    pub fn received(&self) -> Vec<Received> {
        self.received.lock().unwrap().clone()
    }

    /// How many connections the server accepted so far.
    pub fn connections(&self) -> usize {
        self.connections.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// Answer each request on `stream` with what `reply` returns, logging it,
/// until the client closes the connection.
fn answer(
    stream: std::net::TcpStream,
    reply: &(impl Fn(&Received) -> Reply + ?Sized),
    log: &std::sync::Mutex<Vec<Received>>,
) {
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut reader = std::io::BufReader::new(stream);
    while let Some(request) = read_request(&mut reader) {
        let answer = reply(&request);
        log.lock().unwrap().push(request);
        if write_reply(&mut writer, answer).is_err() {
            return;
        }
    }
}

/// Write `reply` as a response that keeps the connection open.
fn write_reply(writer: &mut impl std::io::Write, reply: Reply) -> std::io::Result<()> {
    let (status, headers, body) = reply;
    let mut head = format!(
        "HTTP/1.1 {status} Scripted\r\nContent-Length: {}\r\n",
        body.len()
    );
    for header in headers {
        head += &format!("{header}\r\n");
    }
    writer.write_all(format!("{head}\r\n").as_bytes())?;
    writer.write_all(&body)
}

fn read_request(reader: &mut std::io::BufReader<std::net::TcpStream>) -> Option<Received> {
    use std::io::{BufRead, Read};
    let mut line = String::new();
    if reader.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let mut parts = line.split_whitespace();
    let line = format!("{} {}", parts.next()?, parts.next()?);
    let mut headers = Vec::new();
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        let header = header.trim_end().to_owned();
        if header.is_empty() {
            break;
        }
        headers.push(header);
    }
    let mut request = Received {
        line,
        headers,
        body: String::new(),
    };
    let length = request
        .header("Content-Length")
        .and_then(|length| length.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    request.body = String::from_utf8_lossy(&body).into_owned();
    Some(request)
}

/// A check that holds each caller until `parts` callers are waiting, and
/// says whether they all arrived before a generous hang guard ran out.
pub fn together(parts: usize) -> impl Fn() -> bool + Send + Sync {
    let arrivals = std::sync::Arc::new((std::sync::Mutex::new(0), std::sync::Condvar::new()));
    move || {
        let (count, arrived) = &*arrivals;
        let mut count = count.lock().unwrap();
        *count += 1;
        arrived.notify_all();
        let guard = std::time::Duration::from_secs(60);
        let wait = arrived.wait_timeout_while(count, guard, |count| *count < parts);
        !wait.unwrap().1.timed_out()
    }
}

/// The repository `path` of a `kind` forge that `server` stands in for.
pub fn repo_on(
    server: &Server,
    kind: shoal_forge_types::backends::ForgeKind,
    path: &str,
) -> shoal_forge_types::ForgeRepo {
    let mut repo = shoal_forge_types::ForgeRepo::host(&server.host, "http", kind);
    repo.path = path.into();
    repo
}

/// A token that is always the one it holds.
pub struct Fixed(pub &'static str);

impl shoal_forge_types::transport::account::Token for Fixed {
    fn fetch(&self) -> futures_util::future::BoxFuture<'_, anyhow::Result<String>> {
        Box::pin(async move { Ok(self.0.to_owned()) })
    }
}

/// A client that sends directly, without proxies.
pub fn client() -> shoal_http::Client {
    shoal_http::Client::new(&shoal_http::Proxies::default()).unwrap()
}

/// An agent account whose token for `server`'s host is `token`.
pub fn agent_on(server: &Server, token: &'static str) -> crate::transport::account::Account {
    let mut logins = shoal_forge_types::transport::account::Logins::default();
    logins.insert(
        &server.host,
        shoal_forge_types::transport::account::Login {
            token: Box::new(Fixed(token)),
            email: None,
        },
    );
    crate::transport::account::Account::agent(logins, Default::default(), client())
}
