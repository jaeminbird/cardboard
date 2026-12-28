"""A registry of one image, for the tests of fetching: it serves what lies in a folder, and hands nothing out
before it has been shown the pass that it hands out at /token.

The same image is there as `test/busy` too, where the first time anything is asked for the answer is to slow down.
And as `test/private`, which is handed out only with the pass that /token hands to the name `user` with the
password `the password`, and as `test/each-time`, which wants that name and password with every request.
`test/elsewhere` and `test/option` say that their passes are handed out by a file of this machine, and by what
curl would take for an option.

Argument: the folder, with `index.json`, `manifest.json` and `blobs/HEX`. Prints `ready PORT`.
"""
import hashlib
import http.server
import pathlib
import sys

folder = pathlib.Path(sys.argv[1])
asked = set()
# The name `user` and the password `the password`, as a program shows them.
USER = "Basic dXNlcjp0aGUgcGFzc3dvcmQ="


def named(file):
    return "sha256:" + hashlib.sha256(file.read_bytes()).hexdigest()


class Registry(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def send(self, code, body, more=()):
        self.send_response(code)
        for key, value in more:
            self.send_header(key, value)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        shown = self.headers.get("Authorization")
        if self.path.startswith("/token"):
            if shown == USER:
                return self.send(200, b'{"token": "pass-of-user"}')
            return self.send(401 if shown else 200, b'{"token": "pass-1"}' if not shown else b"{}")
        if "/test/elsewhere/" in self.path:
            return self.send(401, b"{}", [("WWW-Authenticate", 'Bearer realm="file:///etc/hostname",service="test"')])
        if "/test/option/" in self.path:
            return self.send(401, b"url = file:///etc/hostname\n", [("WWW-Authenticate", 'Bearer realm="-K/etc/hostname"')])
        if "/test/each-time/" in self.path:
            if shown != USER:
                return self.send(401, b"{}", [("WWW-Authenticate", 'Basic realm="test"')])
            self.path = self.path.replace("/test/each-time/", "/test/small/")
        elif "/test/private/" in self.path and shown in ("Bearer pass-1", "Bearer pass-of-user"):
            if shown != "Bearer pass-of-user":
                return self.send(401, b"{}")
            self.path = self.path.replace("/test/private/", "/test/small/")
        elif shown != "Bearer pass-1":
            at = f'Bearer realm="http://{self.headers["Host"]}/token",service="test",scope="repository:test/small:pull"'
            return self.send(401, b"{}", [("WWW-Authenticate", at)])
        if "/test/busy/" in self.path:
            if self.path not in asked:
                asked.add(self.path)
                return self.send(429, b"{}")
            self.path = self.path.replace("/test/busy/", "/test/small/")
        index, manifest = folder / "index.json", folder / "manifest.json"
        if self.path == "/v2/test/small/manifests/1":
            return self.send(200, index.read_bytes(), [("Content-Type", "application/vnd.oci.image.index.v1+json")])
        if self.path == "/v2/test/small/manifests/" + named(manifest):
            return self.send(200, manifest.read_bytes(), [("Content-Type", "application/vnd.oci.image.manifest.v1+json")])
        blob = folder / "blobs" / self.path.rsplit(":", 1)[-1]
        if self.path.startswith("/v2/test/small/blobs/sha256:") and blob.is_file():
            return self.send(200, blob.read_bytes())
        self.send(404, b"{}")

    def log_message(self, *words):
        pass


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Registry)
print("ready", server.server_address[1], flush=True)
server.serve_forever()
