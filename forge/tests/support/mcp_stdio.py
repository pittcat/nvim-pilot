"""Minimal local MCP stdio client used by tests to drive the real nvim-pilot binary."""

from __future__ import annotations

import json
import os
import queue
import subprocess
import threading
import time
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from typing import Any, Literal, overload


class McpCallError(RuntimeError):
    """JSON-RPC error returned by the MCP server for a tool call."""

    def __init__(self, code: Any, message: str, data: Any = None) -> None:
        super().__init__(message)
        self.code = code
        self.message = message
        self.data = data


@dataclass
class ToolResult:
    structured: dict[str, Any]
    text: str | None
    raw: dict[str, Any]

    @property
    def data(self) -> dict[str, Any]:
        value = self.structured.get("data")
        return value if isinstance(value, dict) else self.structured


class McpStdioClient:
    """Newline-delimited JSON-RPC MCP client over stdio."""

    def __init__(
        self,
        argv: Sequence[str],
        *,
        cwd: str | os.PathLike[str] | None = None,
        env: Mapping[str, str] | None = None,
    ) -> None:
        self.argv = list(argv)
        self._queue: queue.Queue[str | None] = queue.Queue()
        self._stderr_lines: list[str] = []
        self._next_id = 0
        full_env = dict(os.environ) if env is None else dict(env)
        self.process = subprocess.Popen(
            self.argv,
            cwd=str(cwd) if cwd is not None else None,
            env=full_env,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
        )
        threading.Thread(target=self._read_stdout, daemon=True).start()
        threading.Thread(target=self._read_stderr, daemon=True).start()
        self.initialize()

    def _read_stdout(self) -> None:
        assert self.process.stdout is not None
        for line in self.process.stdout:
            self._queue.put(line)
        self._queue.put(None)

    def _read_stderr(self) -> None:
        assert self.process.stderr is not None
        for line in self.process.stderr:
            if len(self._stderr_lines) < 500:
                self._stderr_lines.append(line.rstrip("\n"))

    @property
    def stderr_text(self) -> str:
        return "\n".join(self._stderr_lines)

    def send(self, message: dict[str, Any]) -> None:
        assert self.process.stdin is not None
        self.process.stdin.write(json.dumps(message) + "\n")
        self.process.stdin.flush()

    def request(
        self, method: str, params: dict[str, Any], *, timeout: float = 120.0
    ) -> dict[str, Any]:
        self._next_id += 1
        request_id = self._next_id
        self.send({"jsonrpc": "2.0", "id": request_id, "method": method, "params": params})
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            try:
                line = self._queue.get(timeout=0.2)
            except queue.Empty:
                if self.process.poll() is not None:
                    tail = self.stderr_text[-1000:]
                    raise RuntimeError(
                        f"nvim-pilot exited with code {self.process.returncode}: {tail}"
                    ) from None
                continue
            if line is None:
                raise RuntimeError(f"nvim-pilot stdout closed: {self.stderr_text[-1000:]}")
            try:
                message = json.loads(line)
            except json.JSONDecodeError:
                continue
            if message.get("id") == request_id:
                return message
        raise TimeoutError(f"timed out waiting for MCP response to {method}")

    def initialize(self) -> dict[str, Any]:
        response = self.request(
            "initialize",
            {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "nvim-forge-test-driver", "version": "0.1.0"},
            },
            timeout=30,
        )
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}})
        return response

    def tools_list(self) -> list[dict[str, Any]]:
        response = self.request("tools/list", {})
        if "error" in response:
            raise McpCallError(
                response["error"].get("code"),
                str(response["error"].get("message", "tools/list failed")),
                response["error"].get("data"),
            )
        return list(response["result"]["tools"])

    @overload
    def call_tool(
        self,
        name: str,
        arguments: dict[str, Any],
        *,
        timeout: float = 120.0,
        raise_on_error: Literal[True] = True,
    ) -> ToolResult: ...

    @overload
    def call_tool(
        self,
        name: str,
        arguments: dict[str, Any],
        *,
        timeout: float = 120.0,
        raise_on_error: Literal[False],
    ) -> dict[str, Any]: ...

    def call_tool(
        self,
        name: str,
        arguments: dict[str, Any],
        *,
        timeout: float = 120.0,
        raise_on_error: bool = True,
    ) -> ToolResult | dict[str, Any]:
        response = self.request(
            "tools/call",
            {"name": name, "arguments": arguments},
            timeout=timeout,
        )
        if "error" in response:
            if not raise_on_error:
                return response
            error = response["error"]
            raise McpCallError(
                error.get("code"),
                str(error.get("message", "MCP call failed")),
                error.get("data"),
            )
        result = response.get("result") or {}
        structured = result.get("structuredContent")
        text = None
        if not isinstance(structured, dict):
            content = result.get("content") or []
            if content and isinstance(content[0], dict) and content[0].get("type") == "text":
                text = content[0].get("text")
                try:
                    parsed = json.loads(text)
                    if isinstance(parsed, dict):
                        structured = parsed
                except (TypeError, json.JSONDecodeError):
                    structured = {}
            else:
                structured = {}
        if text is None and "content" in result:
            content = result.get("content") or []
            if content and isinstance(content[0], dict):
                text = content[0].get("text")
        if not isinstance(structured, dict):
            structured = {}
        return ToolResult(structured=structured, text=text, raw=response)

    def close(self) -> None:
        if self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait(timeout=5)
        for stream in (self.process.stdin, self.process.stdout, self.process.stderr):
            try:
                if stream is not None:
                    stream.close()
            except OSError:
                pass
