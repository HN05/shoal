#[derive(Debug, Clone)]
pub struct Received {
    pub line: String,
    pub headers: Vec<String>,
    pub body: String,
    /// The body as it arrived, which may not be text, such as Git's packs.
    pub raw: Vec<u8>,
}

impl Received {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find_map(|header| {
            let (key, value) = header.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }
}

pub type Reply = (u16, Vec<String>, Vec<u8>);

pub struct Server {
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

    pub fn received(&self) -> Vec<Received> {
        self.received.lock().unwrap().clone()
    }

    pub fn connections(&self) -> usize {
        self.connections.load(std::sync::atomic::Ordering::SeqCst)
    }
}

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
        raw: Vec::new(),
    };
    let body = match request.header("Transfer-Encoding") {
        Some(encoding) if encoding.eq_ignore_ascii_case("chunked") => read_chunks(reader)?,
        _ => {
            let length = request
                .header("Content-Length")
                .and_then(|length| length.parse().ok())
                .unwrap_or(0);
            let mut body = vec![0; length];
            reader.read_exact(&mut body).ok()?;
            body
        }
    };
    request.body = String::from_utf8_lossy(&body).into_owned();
    request.raw = body;
    Some(request)
}

fn read_chunks(reader: &mut std::io::BufReader<std::net::TcpStream>) -> Option<Vec<u8>> {
    use std::io::{BufRead, Read};
    let mut body = Vec::new();
    loop {
        let mut size = String::new();
        reader.read_line(&mut size).ok()?;
        let size = usize::from_str_radix(size.trim().split(';').next()?, 16).ok()?;
        let mut chunk = vec![0; size + 2];
        reader.read_exact(&mut chunk).ok()?;
        if size == 0 {
            return Some(body);
        }
        body.extend(&chunk[..size]);
    }
}
