"""Exercise the installer download session against a private, pinned loopback HTTPS mirror."""
import http.server
import os
from pathlib import Path
import ssl
import subprocess
import tempfile
import threading

HOST = "mirror.fixture.invalid"
NAME = "tool-macos-arm64.rar"
PATH = "/https://github.com/fixture/builds/releases/download/v2/" + NAME
TEST = "installer::download::tests::actual_manual_archive_through_trusted_https_mirror"


def main():
    seen = []
    class Mirror(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            seen.append(self.path)
            if self.path != PATH or len(seen) == 2:
                self.send_error(404)
                return
            body = b"obsolete release" if len(seen) == 3 else b"opaque manual release"
            self.send_response(200)
            self.send_header("Connection", "close")  # Deliberately unknown total size.
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *args):
            pass

    with tempfile.TemporaryDirectory() as tmp, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Mirror) as srv:
        cert, key = (Path(tmp) / name for name in ("ca.pem", "leaf.key"))
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes",
                        "-days", "1", "-subj", "/CN=" + HOST, "-addext", "subjectAltName=DNS:" + HOST,
                        "-keyout", str(key), "-out", str(cert)], stderr=subprocess.DEVNULL, check=True)
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(cert, key)
        srv.socket = ctx.wrap_socket(srv.socket, server_side=True)
        thread = threading.Thread(target=srv.serve_forever, daemon=True)
        thread.start()
        try:
            env = dict(os.environ, YEZI_FIXTURE_TLS_PORT=str(srv.server_port), YEZI_FIXTURE_TLS_CA=str(cert))
            subprocess.run(["cargo", "test", "--locked", "--offline", "-p", "yezi-desktop", "--lib",
                            "--", "--ignored", "--exact", TEST, "--test-threads=1"],
                           cwd=Path(__file__).resolve().parents[1], env=env, check=True)
            assert seen == [PATH] * 4, seen
        finally:
            srv.shutdown()
            thread.join()


if __name__ == "__main__":
    main()
