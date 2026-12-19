"""A minimal test transport: one `shoal rpc` session over a Unix socket,
which answers each request before the next goes out."""
import json
import socket

from shoal.rpc import ResponseError


class Session:
    def __init__(self, path):
        self.socket = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.socket.connect(path)
        self.reader = self.socket.makefile("rb")
        self.last = 0
        self.handlers = {}
        self.sent = []

    def request(self, method, params, notification=None, write=False):
        self.last += 1
        self.sent.append((method, params))
        self.write({"jsonrpc": "2.0", "id": self.last, "method": method, "params": params})
        if notification is not None:
            self.handlers[notification[0]] = notification[1]
        while True:
            message = self.read()
            if message.get("id") == self.last:
                if "error" in message:
                    error = message["error"]
                    raise ResponseError(error["code"], error["message"], error.get("data"))
                return message["result"]
            self.dispatch(message)

    def pump(self):
        """Read and dispatch the next notification."""
        self.dispatch(self.read())

    def dispatch(self, message):
        handler = self.handlers.get(message.get("method"))
        if handler is None:
            raise AssertionError(f"unexpected message {message}")
        handler(message["params"])

    def write(self, message):
        body = json.dumps(message).encode()
        self.socket.sendall(b"Content-Length: %d\r\n\r\n" % len(body) + body)

    def read(self):
        length = None
        while True:
            line = self.reader.readline()
            if not line:
                raise EOFError("the session ended")
            line = line.strip()
            if not line:
                break
            name, _, value = line.partition(b":")
            if name.lower() == b"content-length":
                length = int(value)
        return json.loads(self.reader.read(length))

    def close(self):
        self.reader.close()
        self.socket.close()
