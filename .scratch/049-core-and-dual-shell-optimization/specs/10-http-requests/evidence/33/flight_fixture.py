#!/usr/bin/env python3
"""Local HTTP/TLS upstream and held-response oracle for issue 33, not a YeZi benchmark."""
import argparse
import http.server
import json
import select
import socket
import ssl
import subprocess
import threading
import time
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

HOSTS = ("github.com", "api.github.com", "trend.doforce.dpdns.org", "cdn.simpleicons.org")
FAKE_AUTH = {f"{scheme} fixture-{value}": label for scheme in ("bearer", "token")
             for value, label in (("a", "A"), ("b", "B"), ("shared", "same"))}
GOOD_HTML = """<div class="Box"><article class="Box-row"><h2 class="h3 lh-condensed">
<a href="/acme/tool">acme / tool</a></h2><p class="col-9 color-fg-muted my-1 pr-4">fixture-{label}</p>
<div class="f6 color-fg-muted mt-2"><a href="/acme/tool/stargazers">12,000</a>
<a href="/acme/tool/forks">400</a><span>1,234 stars today</span></div></article></div>"""


def make_tls(path):
    root_pem, root_key = path / "ca.pem", path / "ca.key"
    cert, key = path / "server.pem", path / "server.key"
    csr, exts = path / "server.csr", path / "server.ext"
    exts.write_text("basicConstraints=critical,CA:FALSE\nextendedKeyUsage=serverAuth\nsubjectAltName=" +
                    ",".join(f"DNS:{hostname}" for hostname in HOSTS) + ",IP:127.0.0.1\n")
    calls = [
        ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj",
         "/CN=YeZi issue 33 loopback test CA", "-addext", "basicConstraints=critical,CA:TRUE",
         "-keyout", str(root_key), "-out", str(root_pem)],
        ["req", "-new", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=YeZi issue 33 loopback server",
         "-keyout", str(key), "-out", str(csr)],
        ["x509", "-req", "-days", "2", "-in", str(csr), "-CA", str(root_pem),
         "-CAkey", str(root_key), "-CAcreateserial", "-extfile", str(exts), "-out", str(cert)],
    ]
    with (path / "openssl.log").open("w") as log:
        for call in calls:
            subprocess.run(["openssl", *call], check=True, stdout=log, stderr=subprocess.STDOUT)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(cert, key)
    root_key.unlink()
    return context


def route(path):
    if path.startswith("/trending"):
        return "trend"
    if path.startswith("/repos/"):
        if "/git/trees/" in path:
            return "tree"
        if path.endswith("/releases/latest"):
            return "release"
        if path.endswith("/readme"):
            return "readme"
        if "/contents" in path:
            return "contents"
        return "repo"
    if path.startswith("/users/"):
        return "developer-repos" if path.endswith("/repos") else "developer"
    if path == "/search/repositories":
        return "search"
    if path == "/user/starred":
        return "affinity-starred"
    if path == "/user/repos":
        return "affinity-repos"
    if path == "/repo":
        return "doforce"
    return "unhandled"


class Oracle:
    def __init__(self):
        self.lock = threading.Lock()
        self.plan = {"label": "base", "gates": [], "status": {}}
        self.gates = {}
        self.rows = []

    def update(self, plan):
        assert set(plan) <= {"label", "gates", "status"}
        label = plan.get("label", "base")
        assert label and label.isascii() and label.replace("-", "").isalnum()
        assert all(len(g) == 3 and isinstance(g[2], str) for g in plan.get("gates", []))
        assert all(v in (200, 401, 403, 404, 429, 503) for v in plan.get("status", {}).values())
        with self.lock:
            for _kind, _auth, name in plan.get("gates", []):
                self.gates.setdefault(name, threading.Event())
            self.plan = {"label": label, "gates": plan.get("gates", []), "status": plan.get("status", {})}

    def start(self, target, host, auth, etag, tls, method):
        parts = urlsplit(target)
        kind = route(parts.path)
        with self.lock:
            plan = self.plan
            name = next((name for rk, ra, name in plan["gates"]
                         if rk in ("*", kind) and ra in ("*", auth)), None)
            event = self.gates[name] if name else None
            code = plan["status"].get(f"{kind}:{auth}", plan["status"].get(kind, 200))
            row = {
                "ordinal": len(self.rows) + 1, "path": parts.path, "query": parts.query,
                "route": kind, "host": host, "tls": tls, "auth": auth, "if_none_match": etag,
                "method": method,
                "label": plan["label"], "gate": name, "state": "received",
                "arrived_ns": time.monotonic_ns(),
            }
            self.rows.append(row)
            return row, code, event

    def finish(self, row, status):
        with self.lock:
            row.update(state=status, finished_ns=time.monotonic_ns())

    def snapshot(self):
        with self.lock:
            return [dict(r) for r in self.rows]

    def release(self, name):
        with self.lock:
            return self.gates[name].set()


def body_for(row):
    label, kind = row["label"], row["route"]
    repo = {"name": f"fixture-{label}", "full_name": "acme/tool", "default_branch": "main",
            "description": f"fixture-{label}", "private": row["auth"] in ("A", "B", "same"),
            "stargazers_count": 173, "forks_count": 17, "license": {"spdx_id": "MIT"},
            "html_url": "https://github.com/acme/tool", "owner": {"login": "acme", "avatar_url": ""}}
    if kind == "trend":
        return GOOD_HTML.format(label=label).encode(), "text/html; charset=utf-8"
    if kind == "readme":
        return f"# fixture-{label}\n".encode(), "text/plain; charset=utf-8"
    if kind == "release":
        value = {"tag_name": f"v1.0.0-{label}", "body": f"notes-{label}", "assets": []}
    elif kind == "developer":
        value = {"login": "acme", "name": f"fixture-{label}", "id": 1, "public_repos": 1}
    elif kind == "developer-repos":
        value = [repo]
    elif kind == "search":
        value = {"total_count": 1, "items": [repo]}
    elif kind in ("affinity-starred", "affinity-repos", "contents"):
        value = []
    elif kind == "repo":
        value = repo
    elif kind == "doforce":
        value = [{"full_name": "acme/tool", "owner": "acme", "repo": "tool", "stars": 137,
                  "stars_gained": 28, "forks": 12}]
    else:
        value = {"message": "undefined synthetic route"}
    return json.dumps(value, separators=(",", ":")).encode(), "application/json"


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, _fmt, *_args):
        pass

    def response(self, status, body, content_type, headers=()):
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Content-Type", content_type)
        self.send_header("Connection", "close")
        for name, value in headers:
            self.send_header(name, value)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)
        self.close_connection = True

    def do_HEAD(self):
        self.do_GET()

    def do_GET(self):
        if not self.server.origin:
            if self.path == "/counts":
                self.response(200, json.dumps(self.server.oracle.snapshot()).encode(), "application/json")
            else:
                self.response(404, b"", "text/plain")
            return
        value = self.headers.get("Authorization", "")
        auth = "none" if not value else FAKE_AUTH.get(value.lower(), "unexpected")
        tls = isinstance(self.connection, ssl.SSLSocket)
        etag = self.headers.get("If-None-Match")
        row, status, pending = self.server.oracle.start(
            self.path, self.headers.get("Host", ""), auth, etag, tls, self.command)
        label = row["label"]
        if row["route"] in ("unhandled", "tree"):
            # Probes still reach and are counted by the real local transport;
            # no synthetic selected image is persisted for the test.
            status = 404
        if auth == "unexpected":
            self.response(403, b"", "text/plain")
            self.server.oracle.finish(row, "rejected-nonfixture-auth")
            return
        try:
            if pending:
                deadline = time.monotonic() + 8
                while not pending.wait(.025):
                    if time.monotonic() >= deadline:
                        self.response(503, b"", "text/plain")
                        self.server.oracle.finish(row, "fixture-gate-timeout")
                        return
                    if select.select([self.connection], [], [], 0)[0]:
                        self.connection.settimeout(.05)
                        try:
                            more = self.connection.recv(1)
                        except (TimeoutError, ssl.SSLWantReadError):
                            continue
                        if not more:
                            self.server.oracle.finish(row, "cancelled-before-reply")
                            return
                        self.server.oracle.finish(row, "unexpected-pipelined-data")
                        return
            body, content_type = body_for(row)
            expected = f'"fixture-{label}-{row["route"]}"'
            if status == 200 and etag == expected:
                status, body = 304, b""
            elif status != 200:
                body = b'{"message":"synthetic failure"}'
            self.response(status, body, content_type, [("ETag", expected)])
        except (ConnectionError, OSError):
            self.server.oracle.finish(row, "cancelled-before-reply")
        else:
            self.server.oracle.finish(row, f"completed-{status}")

    def do_POST(self):
        if self.server.origin:
            self.response(404, b"", "text/plain")
            return
        try:
            if self.path == "/plan":
                size = int(self.headers["Content-Length"])
                assert 0 <= size <= 8192
                plan = json.loads(self.rfile.read(size))
                self.server.oracle.update(plan)
            elif self.path.startswith("/release?"):
                name = parse_qs(urlsplit(self.path).query)["gate"][0]
                self.server.oracle.release(name)
            else:
                self.response(404, b"", "text/plain")
                return
        except (ValueError, KeyError, AssertionError):
            self.response(400, b"", "text/plain")
        else:
            self.response(200, b"{}", "application/json")


def bound(oracle, origin, context=None):
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    server.oracle, server.origin = oracle, origin
    if context:
        server.socket = context.wrap_socket(server.socket, server_side=True)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    args.out.mkdir(mode=0o700, parents=True, exist_ok=False)
    oracle = Oracle()
    context = make_tls(args.out)
    plain, secure, control = bound(oracle, True), bound(oracle, True, context), bound(oracle, False)
    endpoint = args.out / "endpoints.json"
    temp = endpoint.with_suffix(".new")
    temp.write_text(json.dumps({
        "http": f"http://127.0.0.1:{plain.server_port}", "tls_port": secure.server_port,
        "control": f"http://127.0.0.1:{control.server_port}", "ca": str(args.out.resolve()/"ca.pem"),
        "tls_hosts": HOSTS,
    })+"\n")
    temp.replace(endpoint)
    try:
        threading.Event().wait()
    finally:
        for service in (plain, secure, control):
            service.shutdown()


if __name__ == "__main__":
    main()
