"""A scripted stand-in for `shoal rpc` on standard input and output. It logs
each request it receives to $SCRIPTED_LOG as `<pid> <method>`, and answers
the test methods as their names say."""
import json
import os
import sys

LOG = os.environ["SCRIPTED_LOG"]
PROTOCOL = os.environ.get("SCRIPTED_PROTOCOL")
CANCELLED = -32800


def read():
    length = None
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        line = line.strip()
        if not line:
            break
        name, _, value = line.partition(b":")
        if name.lower() == b"content-length":
            length = int(value)
    return json.loads(sys.stdin.buffer.read(length))


def write(message):
    body = json.dumps(dict(message, jsonrpc="2.0")).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    sys.stdout.buffer.flush()


def log(method):
    with open(LOG, "a") as file:
        file.write(f"{os.getpid()} {method}\n")


def received(method):
    with open(LOG) as file:
        return sum(1 for line in file if line.split()[1] == method)


def update(subscription, update):
    write({"method": "shoal/subscriptions/update",
           "params": {"subscription": subscription, "update": update}})


def removed(key):
    return {"kind": "removed", "key": {"id": key, "kind": "space"}}


def main():
    waiting = {}
    subscriptions = 0
    while True:
        message = read()
        if message is None:
            return
        method, id = message.get("method"), message.get("id")
        if method == "$/cancelRequest":
            cancelled = message["params"]["id"]
            if cancelled in waiting:
                answer = waiting.pop(cancelled)
                if answer == "cancelled":
                    write({"id": cancelled,
                           "error": {"code": CANCELLED, "message": "the request was cancelled"}})
                else:
                    write({"id": cancelled, "result": answer})
            continue
        log(method)
        params = message.get("params") or {}
        if method == "shoal/initialize":
            if PROTOCOL is not None and params["protocol"] != PROTOCOL:
                failure = {"code": "protocol_mismatch",
                           "details": {"kind": "protocol_mismatch", "client": params["protocol"],
                                       "server": PROTOCOL}}
                write({"id": id, "error": {"code": 1, "message": "another protocol",
                                           "data": failure}})
            else:
                write({"id": id, "result": {"protocol": params["protocol"], "version": "0.0.0"}})
        elif method == "test/echo":
            write({"id": id, "result": {"cwd": os.getcwd(), "pid": os.getpid(),
                                        "scope": os.environ.get("SHOAL_SCOPE_TOKEN"),
                                        "params": params}})
        elif method == "test/exit":
            sys.stderr.write("the scripted server exits\n")
            return
        elif method == "test/exit_once":
            if received(method) == 1:
                return
            write({"id": id, "result": os.getpid()})
        elif method == "test/wait":
            waiting[id] = "cancelled"
        elif method == "test/wait_then_answer":
            waiting[id] = "answered"
        elif method == "test/end":
            update(params["subscription"], {"kind": "ended", "message": "the space went",
                                            "failure": {"code": "not_found"}})
            write({"id": id, "result": None})
        elif method == "shoal/subscriptions/subscribe":
            if os.environ.get("SCRIPTED_SUBSCRIBE_ONCE") and received(method) > 1:
                return
            subscriptions += 1
            subscription = str(subscriptions)
            write({"id": id, "result": {"subscription": subscription}})
            update(subscription, {"kind": "snapshot", "records": [], "resynced": False})
            update(subscription, removed(f"s{subscriptions}"))
        elif method == "shoal/subscriptions/unsubscribe":
            write({"id": id, "result": None})
        else:
            write({"id": id, "error": {"code": -32601, "message": f"no method {method}"}})


main()
