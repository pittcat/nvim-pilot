"""Local smart-HTTP git mirror server for offline/reliable Lux tests."""

from __future__ import annotations

import os
import shutil
import ssl
import subprocess
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


def ensure_bare_repo(root: Path, name: str, url: str, tags: list[str], timeout: float = 60) -> Path:
    repo = root / name
    git = shutil.which("git")
    if not git:
        raise RuntimeError("git executable not found")
    temp_repo = root / f".{name}.tmp-{os.getpid()}-{id(tags)}"
    if temp_repo.exists():
        shutil.rmtree(temp_repo)
    temp_repo.mkdir(parents=True)
    env = dict(os.environ)
    for key in (
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
        "no_proxy",
    ):
        env.pop(key, None)
    env["GIT_TERMINAL_PROMPT"] = "0"
    try:
        subprocess.run([git, "init", "-q", "--bare", str(temp_repo)], check=True, timeout=timeout)
        for tag in tags:
            result = subprocess.run(
                [
                    git,
                    "--git-dir",
                    str(temp_repo),
                    "fetch",
                    "--no-tags",
                    url,
                    f"+refs/tags/{tag}:refs/tags/{tag}",
                ],
                env=env,
                capture_output=True,
                text=True,
                timeout=timeout,
                check=False,
            )
            if result.returncode != 0:
                raise RuntimeError(f"failed to mirror {url} tag {tag}: {result.stderr[-500:]}")
        subprocess.run(
            [git, "--git-dir", str(temp_repo), "symbolic-ref", "HEAD", "refs/heads/main"],
            capture_output=True,
            check=False,
        )
        if repo.exists():
            shutil.rmtree(repo)
        temp_repo.rename(repo)
    except BaseException:
        shutil.rmtree(temp_repo, ignore_errors=True)
        raise
    return repo


class _Handler(BaseHTTPRequestHandler):
    project_root = ""
    server_version = "nvim-forge-git-http/1.0"
    protocol_version = "HTTP/1.0"

    def log_message(self, format: str, *args: object) -> None:
        return

    def _read_request_body(self) -> bytes:
        if self.headers.get("Transfer-Encoding", "").lower() == "chunked":
            chunks: list[bytes] = []
            while True:
                line = self.rfile.readline().strip()
                if not line:
                    break
                size = int(line.split(b";", 1)[0], 16)
                if size == 0:
                    self.rfile.readline()
                    break
                chunks.append(self.rfile.read(size))
                self.rfile.read(2)
            return b"".join(chunks)
        length = int(self.headers.get("Content-Length", "0") or "0")
        return self.rfile.read(length) if length > 0 else b""

    def _handle(self) -> None:
        git = shutil.which("git")
        if not git:
            self.send_error(500, "git not found")
            return
        body = self._read_request_body()
        path = self.path.split("?", 1)[0]
        query = self.path.split("?", 1)[1] if "?" in self.path else ""
        env = {
            "PATH": os.environ.get("PATH", ""),
            "GIT_PROJECT_ROOT": self.project_root,
            "GIT_HTTP_EXPORT_ALL": "1",
            "REQUEST_METHOD": self.command,
            "PATH_INFO": path,
            "QUERY_STRING": query,
            "CONTENT_TYPE": self.headers.get("Content-Type", ""),
            "CONTENT_LENGTH": str(len(body)),
            "REMOTE_ADDR": "127.0.0.1",
            "REMOTE_USER": "local",
        }
        git_protocol = self.headers.get("Git-Protocol")
        if git_protocol:
            env["GIT_PROTOCOL"] = git_protocol
        result = subprocess.run(
            [git, "http-backend"],
            input=body,
            capture_output=True,
            env=env,
            timeout=60,
            check=False,
        )
        output = result.stdout
        if os.environ.get("GIT_HTTP_DEBUG"):
            import sys

            print(
                "REQ",
                self.command,
                self.path,
                "hdr",
                dict(self.headers),
                "body",
                len(body),
                "outlen",
                len(output),
                "rc",
                result.returncode,
                file=sys.stderr,
            )
            print("RESP_HEAD", output[:400], file=sys.stderr)
        header_bytes, _, payload = output.partition(b"\r\n\r\n")
        if not _:
            header_bytes, _, payload = output.partition(b"\n\n")
        status = 200
        headers: list[tuple[str, str]] = []
        for line in header_bytes.decode("latin-1").splitlines():
            if ":" not in line:
                continue
            name, value = line.split(":", 1)
            name = name.strip()
            value = value.strip()
            if name.lower() == "status":
                try:
                    status = int(value.split()[0])
                except ValueError:
                    status = 500
                continue
            if name.lower() in {"connection", "transfer-encoding", "content-length"}:
                continue
            headers.append((name, value))
        self.send_response(status)
        for name, value in headers:
            self.send_header(name, value)
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(payload)

    do_GET = _handle
    do_POST = _handle
    do_HEAD = _handle


class GitHttpServer:
    def __init__(
        self,
        project_root: Path,
        *,
        certfile: Path | None = None,
        keyfile: Path | None = None,
    ) -> None:
        handler = type(
            "BoundGitHttpHandler",
            (_Handler,),
            {"project_root": str(project_root)},
        )
        self._server = ThreadingHTTPServer(("127.0.0.1", 0), handler)
        self.scheme = "http"
        if certfile is not None:
            context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            context.load_cert_chain(str(certfile), str(keyfile) if keyfile else None)
            self._server.socket = context.wrap_socket(self._server.socket, server_side=True)
            self.scheme = "https"
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)
        self.port = self._server.server_address[1]

    @property
    def base_url(self) -> str:
        return f"{self.scheme}://127.0.0.1:{self.port}"

    def start(self) -> GitHttpServer:
        self._thread.start()
        return self

    def stop(self) -> None:
        self._server.shutdown()
        self._server.server_close()
        self._thread.join(timeout=5)

    def __enter__(self) -> GitHttpServer:
        return self.start()

    def __exit__(self, *exc_info: object) -> None:
        self.stop()
