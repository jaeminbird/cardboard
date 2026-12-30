"""A registry of one image, for the tests of fetching: it serves what lies in a folder, and hands nothing out
before it has been shown the pass that it hands out at /token.

The same image is there as `test/busy` too, where the first time anything is asked for the answer is to slow down.
And as `test/private`, which is handed out only with the pass that /token hands to the name `user` with the
password `the password`, and as `test/each-time`, which wants that name and password with every request.
`test/elsewhere` and `test/option` say that their passes are handed out by a file of this machine, and by what
curl would take for an option.

`test/pushed` takes what is sent to it by `user`, whose pass is `pass-to-write`, and hands it out like the others.
`test/moved` says that its parts are to be sent to another place, a second server that takes them from anybody and none
that shows it a pass.

What is kept of the signatures of `test/small` lies in `signed`, each file named by its path with `_` for `/` and `-` for `:`.

Argument: the folder, with `index.json`, `manifest.json` and `blobs/HEX`. Prints `ready PORT`.
"""
import hashlib
import http.server
import pathlib
import sys
import threading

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
        if self.command != "HEAD":
            self.wfile.write(body)

    def wants(self, scope):
        at = f'Bearer realm="http://{self.headers["Host"]}/token",service="test",scope="repository:{scope}"'
        return self.send(401, b"{}", [("WWW-Authenticate", at)])

    def takes(self, needs_pass=True):
        shown, body = self.headers.get("Authorization"), self.rfile.read(int(self.headers.get("Content-Length") or 0))
        name = "/".join(self.path.split("/")[2:4])
        if needs_pass and shown != "Bearer pass-to-write" and not (shown == "Bearer pass-1" and self.command == "HEAD"):
            return self.wants(f"{name}:pull,push" if self.command != "HEAD" else f"{name}:pull")
        if self.command == "HEAD" and "/manifests/" in self.path and (folder / "sent-list").is_file():
            kind = ("Content-Type", "application/vnd.oci.image.manifest.v1+json")
            return self.send(200, (folder / "sent-list").read_bytes(), [kind, ("Docker-Content-Digest", named(folder / "sent-list"))])
        if not needs_pass and shown:
            return self.send(400, b"a pass was shown where none is for")
        sent = folder / "sent"
        sent.mkdir(exist_ok=True)
        if self.command == "HEAD" and name == "test/moved" and (sent / self.path.rsplit(":", 1)[-1]).is_file():
            return self.send(307, b"", [("Location", f"http://127.0.0.1:{other.server_address[1]}/asks")])
        if self.command == "HEAD":
            return self.send(200 if (sent / self.path.rsplit(":", 1)[-1]).is_file() else 404, b"")
        if self.command == "POST":
            place = f"/v2/{name}/blobs/uploads/1?state=a%20b"
            if name == "test/moved":
                place = f"http://127.0.0.1:{other.server_address[1]}{place}"
            return self.send(202, b"", [("Location", place)])
        named = "sha256:" + hashlib.sha256(body).hexdigest()
        if "/manifests/" in self.path:
            (folder / "sent-list").write_bytes(body)
            (sent / named[7:]).write_bytes(body)
            return self.send(201, b"")
        if f"digest={named}" not in self.path or "state=a%20b" not in self.path:
            return self.send(400, b"not what it is called")
        (sent / named[7:]).write_bytes(body)
        self.send(201, b"")

    do_POST = do_PUT = do_HEAD = takes

    def do_GET(self):
        shown = self.headers.get("Authorization")
        if self.path.startswith("/token"):
            (folder / "passes").open("a").write(f"{shown} {self.path}\n")
        if self.path.startswith("/token") and self.path.endswith(":pull,push"):
            return self.send(200, b'{"token": "pass-to-write"}' if shown == USER else b'{"token": "pass-1"}')
        if "/test/lured/" in self.path:
            return self.send(307, b"", [("Location", f"http://127.0.0.1:{other.server_address[1]}/lured")])
        if self.path == "/lured":
            at = f'Bearer realm="http://127.0.0.1:{server.server_address[1]}/token",scope="a:pull,push"'
            return self.send(401, b"{}", [("WWW-Authenticate", at)])
        if "/test/pushed/" in self.path or "/test/moved/" in self.path:
            if shown != "Bearer pass-1":
                return self.wants("test/pushed:pull")
            if "/manifests/" in self.path:
                kind = [("Content-Type", "application/vnd.oci.image.manifest.v1+json")]
                return self.send(200, (folder / "sent-list").read_bytes(), kind)
            return self.send(200, (folder / "sent" / self.path.rsplit(":", 1)[-1]).read_bytes())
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
        signed = folder / "signed" / self.path.removeprefix("/v2/test/small/").replace("/", "_").replace(":", "-")
        if self.path.startswith("/v2/test/small/") and signed.is_file():
            return self.send(200, signed.read_bytes(), [("Content-Type", "application/vnd.oci.image.index.v1+json")])
        index, manifest = folder / "index.json", folder / "manifest.json"
        if self.path == "/v2/test/small/manifests/1":
            return self.send(200, index.read_bytes(), [("Content-Type", "application/vnd.oci.image.index.v1+json")])
        if self.path == "/v2/test/small/manifests/" + named(manifest):
            return self.send(200, manifest.read_bytes(), [("Content-Type", "application/vnd.oci.image.manifest.v1+json")])
        blob = folder / "blobs" / self.path.rsplit(":", 1)[-1]
        if self.path.startswith("/v2/test/small/blobs/sha256:") and blob.is_file():
            (folder / "handed").open("a").write(f"{self.path}\n")
            return self.send(200, blob.read_bytes())
        self.send(404, b"{}")

    def log_message(self, *words):
        pass


class Other(Registry):
    def takes(self):
        (folder / "told-another").open("a").write(f"{self.command} {self.path} {self.headers.get('Authorization')}\n")
        Registry.takes(self, needs_pass=False)

    do_POST = do_PUT = do_HEAD = takes


other = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Other)
threading.Thread(target=other.serve_forever, daemon=True).start()
server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Registry)
print("ready", server.server_address[1], flush=True)
server.serve_forever()
