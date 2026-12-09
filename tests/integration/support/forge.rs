//! The scripted forge from `fixtures/forge.py`: the server a test daemon
//! sends every forge request to, answering from `forge/responses.json`, and
//! HTTP servers that serve Forgejo's API on a loopback port.
use serde_json::Value;
use std::{
    fs,
    net::TcpListener,
    os::fd::{AsRawFd, BorrowedFd},
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command, Stdio},
};

use crate::support;

/// Where the server that stands in for every remote forge writes its port.
const DIVERSION_PORT: &str = "forge/diversion-port";

/// Install the scripted forge in `root`, and start the server every Shoal
/// process [`support::isolated`] starts there sends its forge requests to,
/// answering no request until a test scripts it. It runs until the test
/// ends.
pub fn install(root: &Path) {
    respond_nothing_yet(root);
    if root.join(DIVERSION_PORT).exists() {
        return;
    }
    support::install_test_script(
        root.join("forge.py"),
        include_str!("../../fixtures/forge.py"),
    );
    fs::write(
        root.join("forge/tls.pem"),
        include_str!("../../fixtures/forge-tls.pem"),
    )
    .unwrap();
    // The server serves on a socket that listens before it starts, so the
    // daemon starts meanwhile, and its first requests wait in the backlog.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut command = support::isolated(root, "python3");
    command
        .arg(root.join("forge.py"))
        .args(["divert", &listener.as_raw_fd().to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    inherit(&mut command, &listener);
    let mut server = command.spawn().unwrap();
    drop(listener);
    fs::write(root.join(DIVERSION_PORT), port.to_string()).unwrap();
    // The server stops once its stdin closes, which the test's exit does:
    // this thread holds it open and reaps the server until then.
    let stdin = server.stdin.take();
    std::thread::spawn(move || {
        let _open = stdin;
        let _ = server.wait();
    });
}

/// Have `command`'s process inherit `listener` under its own descriptor
/// number, which this process and its other children keep closed on exec.
fn inherit(command: &mut Command, listener: &TcpListener) {
    let descriptor = listener.as_raw_fd();
    // SAFETY: the hook makes one system call, which is async-signal-safe,
    // and allocates nothing. The descriptor stays open until the spawn
    // returns, since `listener` outlives it.
    unsafe {
        command.pre_exec(move || {
            let listening = BorrowedFd::borrow_raw(descriptor);
            rustix::io::fcntl_setfd(listening, rustix::io::FdFlags::empty())?;
            Ok(())
        });
    }
}

/// The URL of the server that stands in for every remote forge in `root`,
/// once [`install`] started it.
pub fn diversion(root: &Path) -> Option<String> {
    let port = fs::read_to_string(root.join(DIVERSION_PORT)).ok()?;
    Some(format!("http://127.0.0.1:{port}"))
}

fn respond_nothing_yet(root: &Path) {
    fs::create_dir_all(root.join("forge")).unwrap();
    fs::create_dir_all(root.join("bin")).unwrap();
    respond(root, &Value::Object(Default::default()));
}

/// Answer later forge requests in `root` with `responses`, replacing the
/// earlier ones.
pub fn respond(root: &Path, responses: &Value) {
    fs::write(root.join("forge/responses.json"), responses.to_string()).unwrap();
}

/// The scripted Forgejo server, stopped when dropped.
pub struct Server {
    child: Child,
    /// The `host:port` it listens on.
    pub host: String,
}

impl Server {
    pub fn start(root: &Path) -> Self {
        Self::serve(root, "port", &[])
    }

    /// Start the server installed in `root` over HTTPS, with a certificate
    /// for `127.0.0.1`, the one [`Server::certificate`] names.
    pub fn start_tls(root: &Path) -> Self {
        Self::serve(root, "tls-port", &[Self::certificate(root)])
    }

    /// The certificate the HTTPS server presents, to trust.
    pub fn certificate(root: &Path) -> String {
        root.join("forge/tls.pem").to_str().unwrap().to_owned()
    }

    /// Start the server, writing its port to `forge/<port>`, with `args`
    /// after the port file.
    fn serve(root: &Path, port: &str, args: &[String]) -> Self {
        let port_file = root.join("forge").join(port);
        // Owned before it listens, so a failed start also stops it.
        let mut server = Self {
            child: support::isolated(root, "python3")
                .arg(root.join("forge.py"))
                .args(["serve", port_file.to_str().unwrap()])
                .args(args)
                .spawn()
                .unwrap(),
            host: String::new(),
        };
        // A hang guard only: the server writes its port once it listens.
        support::wait::wait_until("forge server to start", || port_file.exists());
        let port = fs::read_to_string(port_file).unwrap();
        server.host = format!("127.0.0.1:{port}");
        server
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// GitHub's search request for `query`, page `page`, newest first, as a
/// listing without text sends it.
pub fn github_search(query: &str, page: u32) -> String {
    github_search_in(query, "&sort=created&order=desc", page)
}

/// GitHub's search request for `query`, page `page`, best match first, as a
/// search with text sends it.
pub fn github_text_search(query: &str, page: u32) -> String {
    github_search_in(query, "", page)
}

fn github_search_in(query: &str, order: &str, page: u32) -> String {
    let query: String = query
        .bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect();
    format!("GET search/issues?q={query}{order}&per_page=100&page={page}")
}
