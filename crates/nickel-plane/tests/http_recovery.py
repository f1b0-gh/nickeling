"""Real OpenTofu, a disposable loopback HTTP state backend and a durable controller store."""
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
from pathlib import Path
import tempfile
import threading
from urllib.parse import parse_qs, urlsplit

from local_e2e import ROOT, TOFU, invoke, prepare_bundle


class StateBackend(HTTPServer):
    state = None
    lock = None
    writes = 0
    refused = 0
    inaccessible = False
    failed_reads = 0


class Handler(BaseHTTPRequestHandler):
    timeout = 5

    def log_message(self, *args):
        """Keep state and lock IDs out of logs."""

    def reply(self, code, body=None):
        data = b"" if body is None else json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path != "/state":
            return self.reply(404)
        if self.server.inaccessible:
            self.server.failed_reads += 1
            return self.reply(503)
        self.reply(404 if self.server.state is None else 200, self.server.state)

    def change(self):
        size = int(self.headers.get("Content-Length", "0"))
        if not 0 < size <= 1024 * 1024:
            return self.reply(413)
        body = json.loads(self.rfile.read(size))
        backend = self.server
        if self.command == "LOCK" and self.path == "/lock":
            if backend.lock is not None:
                backend.refused += 1
                return self.reply(423, backend.lock)
            backend.lock = body
        elif self.command == "UNLOCK" and self.path == "/lock":
            if not backend.lock or body["ID"] != backend.lock["ID"]:
                return self.reply(409)
            backend.lock = None
            # The write succeeded and the lock was released. Lose access
            # before the adapter can confirm the result of the apply.
            if backend.state and not backend.failed_reads:
                backend.inaccessible = True
        elif self.command == "POST" and urlsplit(self.path).path == "/state":
            query = parse_qs(urlsplit(self.path).query)
            if not backend.lock or query.get("ID") != [backend.lock["ID"]]:
                return self.reply(409)
            backend.state = body
            backend.writes += 1
        else:
            return self.reply(404)
        self.reply(200)

    do_LOCK = do_UNLOCK = do_POST = change


def exercise(tmp, backend):
    endpoint = f"http://127.0.0.1:{backend.server_port}"
    config = {"binary": TOFU, "stack": "fixture", "backendConfig": {"kind": "http", "configuration": {
        "address": endpoint + "/state", "lock_address": endpoint + "/lock",
        "unlock_address": endpoint + "/lock", "retry_max": 0}}}
    targets = tmp / "targets.json"
    targets.write_text(json.dumps({"version": 1, "targets": {"local": {"backend": "opentofu", "config": config}}}))
    source = tmp / "main.ncl"
    source.write_text((ROOT / "examples/local/main.ncl").read_text().replace('mode="observe"', 'mode="manage"'))
    args = ["--config", source, "--resources", ROOT, "--targets", targets,
            "--tf-resources", ROOT.parent / "nickel-tf", "--schema", f"local={prepare_bundle(tmp)}",
            "--store", tmp / "store"]

    backend.lock = {"ID": "other-writer", "Operation": "OperationTypeApply"}
    invoke("plan", *args, good=False)
    assert backend.refused and backend.lock["ID"] == "other-writer" and not backend.writes
    backend.lock = None
    plan = invoke("plan", *args, "--retry-failed")
    operation = plan["units"]["settings"]["change"]["operation"]
    invoke("apply", *args, "--plan", operation, good=False)
    assert backend.failed_reads and backend.writes and backend.lock is None
    assert backend.state["outputs"]["message"]["value"] == "hello from OpenTofu"
    writes = backend.writes
    backend.inaccessible = False
    # Another process opens the same store and must observe the result. It
    # must neither apply the saved plan twice nor replace the remote state.
    state = invoke("reconcile", *args, "--once", "--retry-failed")
    unit = state["units"]["settings"]
    assert unit["conditions"]["Applied"] and not unit["conditions"]["Failed"], unit
    assert unit["outputs"]["message"]["value"] == "hello from OpenTofu"
    invoke("apply", *args, "--plan", operation, good=False)
    assert backend.writes == writes and backend.lock is None


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="plane-http-") as directory:
        with StateBackend(("127.0.0.1", 0), Handler) as server:
            worker = threading.Thread(target=server.serve_forever)
            worker.start()
            try:
                exercise(Path(directory), server)
            finally:
                server.shutdown()
                worker.join(timeout=10)
    print("Remote lock refusal and recovery after a committed HTTP state write passed")
