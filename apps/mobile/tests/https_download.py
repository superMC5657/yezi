"""Run the Core APK state machine against an isolated TLS mirror."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import ssl
import subprocess
import tempfile
import threading

HOST = "mirror.fixture.invalid"
PATH = "/https://github.com/localsend/localsend/releases/download/v99/LocalSend-universal.apk"


def main():
    seen = []

    class Mirror(BaseHTTPRequestHandler):
        def do_GET(self):
            seen.append(self.path)
            if self.path != PATH:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(bytes([43 if len(seen) == 1 else 42]) * (4 * 1024 * 1024))

    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Mirror) as server:
        cert, key = Path(tmp) / "fixture.pem", Path(tmp) / "fixture.key"
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes",
                        "-days", "1", "-subj", "/CN=" + HOST, "-addext", "subjectAltName=DNS:" + HOST,
                        "-keyout", key, "-out", cert], stderr=subprocess.DEVNULL, check=True)
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(cert, key)
        server.socket = ctx.wrap_socket(server.socket, server_side=True)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            env = dict(os.environ, YEZI_FIXTURE_TLS_PORT=str(server.server_port), YEZI_FIXTURE_TLS_CA=str(cert))
            subprocess.run(["cargo", "test", "--locked", "--offline", "-p", "yezi-core", "--lib",
                            "private_https_transfer_and_inspection", "--", "--ignored", "--test-threads=1"],
                           cwd=Path(__file__).resolve().parents[3], env=env, check=True)
            assert seen == [PATH] * 6, seen
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    main()
