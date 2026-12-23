"""A Forgejo that serves lists of made-up issues over TLS on localhost, for
measuring what a daemon's forge reads cost. Each list carries an ETag and is
confirmed unchanged by a repeated read, as a real forge confirms it."""
import contextlib
import hashlib
import http.server
import json
import ssl
import subprocess
import threading

ITEMS = 50
WORDS = ("queue", "worktree", "daemon", "agent", "review", "branch", "lease", "thread")


def user(number):
    return {"id": number, "login": f"user-{number}", "full_name": "", "email": "",
            "avatar_url": f"https://localhost/avatars/{number:032x}", "is_admin": False,
            "html_url": f"https://localhost/user-{number}", "visibility": "public",
            "followers_count": 0, "following_count": 0, "starred_repos_count": 0}


def issue(number):
    digest = hashlib.sha256(str(number).encode()).hexdigest()
    body = " ".join(WORDS[int(digit, 16) % len(WORDS)] for digit in digest * 6)
    return {"id": number, "number": number, "title": f"Fix the {body[:60]}", "body": body,
            "url": f"https://localhost/api/v1/repos/demo/project/issues/{number}",
            "html_url": f"https://localhost/demo/project/issues/{number}", "state": "open",
            "user": user(number % 7), "assignees": [user(number % 5), user(number % 3)],
            "labels": [{"id": at, "name": f"area/{word}", "color": "ededed",
                        "description": f"Work on the {word}"}
                       for at, word in enumerate(WORDS[:4])],
            "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-02T00:00:00Z",
            "comments": number % 9, "is_locked": False, "milestone": None, "assets": []}


def listing(path):
    """The list a read of `path` gets, which differs from every other path's."""
    first = int(hashlib.sha256(path.encode()).hexdigest()[:6], 16)
    return json.dumps([issue(first + at) for at in range(ITEMS)]).encode()


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_GET(self):
        if "/issues" not in self.path:
            return self.answer(404, b"{}")
        etag = f'"{hashlib.sha256(self.path.encode()).hexdigest()[:16]}"'
        if self.headers.get("If-None-Match") == etag:
            self.server.confirmed += 1
            return self.answer(304, b"", etag)
        self.server.served += 1
        return self.answer(200, listing(self.path), etag)

    def answer(self, status, body, etag=None):
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        if etag:
            self.send_header("ETag", etag)
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True
    served = confirmed = 0

    @property
    def host(self):
        return f"localhost:{self.server_address[1]}"


def certify(directory):
    """Write an authority and a certificate for localhost into `directory`.
    An authority's own certificate cannot serve, so there are two."""
    def openssl(*args):
        subprocess.run(["openssl", *args], cwd=directory, check=True, capture_output=True)
    openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj",
            "/CN=Fake forge authority", "-addext", "keyUsage=critical,keyCertSign",
            "-keyout", "ca.key", "-out", "ca.pem")
    openssl("req", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=localhost",
            "-keyout", "server.key", "-out", "server.csr")
    (directory / "server.ext").write_text("subjectAltName=DNS:localhost\n"
                                         "authorityKeyIdentifier=keyid\n"
                                         "subjectKeyIdentifier=hash\n")
    openssl("x509", "-req", "-in", "server.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-CAcreateserial", "-days", "2", "-extfile", "server.ext", "-out", "server.pem")
    return directory / "ca.pem"


@contextlib.contextmanager
def serving(directory):
    """A running server, with its files in the new directory `directory`,
    and the authority a client must trust to reach it."""
    directory.mkdir()
    authority = certify(directory)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(directory / "server.pem", directory / "server.key")
    server = Server(("127.0.0.1", 0), Handler)
    server.socket = context.wrap_socket(server.socket, server_side=True,
                                        do_handshake_on_connect=False)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        yield server, authority
    finally:
        server.shutdown()
        server.server_close()
