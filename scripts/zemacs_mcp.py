#!/usr/bin/env python3
"""An MCP server that drives the zemacs you are sitting in.

Model Context Protocol over stdio: JSON-RPC 2.0, one message per line, stdout
for protocol and stderr for anything else. It implements the initialize-based
revision 2025-11-25 (and answers 2025-06-18, 2025-03-26 and 2024-11-05 clients
in their own version). Revision 2026-07-28 dropped the handshake for per-request
metadata; a client of that era probing with `server/discover` gets "method not
found" here, which the spec tells it to read as a legacy server and fall back.

The editor must be listening: put `(server-start)` in ~/.zemacs.d/init.lisp.
This connects to $ZEMACS_SERVER, else ~/.zemacs.d/server/server.sock, once per
tool call, so an editor restarted in between is simply found again.

    claude mcp add zemacs -- python3 /path/to/zemacs/scripts/zemacs_mcp.py

Standard library only. See docs/control-mode.md.
"""

import json
import os
import sys
import tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from zemacs_ctl import Zemacs, ZemacsError  # noqa: E402

LATEST = "2025-11-25"
SUPPORTED = (LATEST, "2025-06-18", "2025-03-26", "2024-11-05")

NO_ARGS = {"type": "object", "additionalProperties": False}
TOOLS = [
    {
        "name": "eval_lisp",
        "title": "Evaluate Lisp in zemacs",
        "description": (
            "Evaluate one or more Common Lisp forms in the running zemacs editor "
            "(package ZEMACS) and return what they printed followed by the last "
            "value printed with ~s. The forms run on the editor's Lisp thread with "
            "full access to buffers, files and commands. A Lisp error is returned "
            "as an error result."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "code": {"type": "string", "description": "Lisp source, e.g. \"(buffer-name)\""},
                "timeout": {
                    "type": "number",
                    "description": "Seconds to wait for the answer (default 10)",
                },
            },
            "required": ["code"],
            "additionalProperties": False,
        },
    },
    {
        "name": "editor_state",
        "title": "zemacs state",
        "description": (
            "The live buffer, its file, major mode, modal state, cursor line and "
            "column, whether it is modified, the status line, and frame and "
            "window counts, as JSON."
        ),
        "inputSchema": NO_ARGS,
    },
    {
        "name": "messages",
        "title": "zemacs message log",
        "description": (
            "Recent entries of the editor's message log, oldest first. Lisp errors "
            "and init-file failures appear here."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "last": {"type": "integer", "description": "How many entries (default 50)"},
            },
            "additionalProperties": False,
        },
    },
    {
        "name": "screenshot",
        "title": "zemacs screenshot",
        "description": "Save a PNG of the focused frame and return its path.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Where to write the PNG (default: a new temp file)",
                },
            },
            "additionalProperties": False,
        },
    },
]


class ToolError(Exception):
    """Reported to the model as a result with isError, so it can act on it."""


def call_tool(name, args):
    try:
        z = Zemacs.attach()
    except ZemacsError as e:  # already says to put (server-start) in init.lisp
        raise ToolError(str(e))
    with z:
        try:
            if name == "eval_lisp":
                code = args.get("code")
                if not isinstance(code, str):
                    raise ToolError("eval_lisp needs a string `code`")
                timeout = args.get("timeout")
                return z.eval_value(code, timeout=timeout if isinstance(timeout, (int, float)) else None)
            if name == "editor_state":
                return json.dumps(z.state(), indent=2)
            if name == "messages":
                last = args.get("last", 50)
                msgs = z.messages()["messages"]
                return "\n".join(msgs[-last:] if isinstance(last, int) and last > 0 else msgs)
            if name == "screenshot":
                path = args.get("path")
                if not path:
                    fd, path = tempfile.mkstemp(prefix="zemacs-", suffix=".png")
                    os.close(fd)
                return z.screenshot(path)["path"]
        except ZemacsError as e:
            raise ToolError(str(e))
    raise KeyError(name)


def handle(msg):
    """The response to one message, or None for a notification."""
    method, params, mid = msg.get("method"), msg.get("params") or {}, msg.get("id")
    if "id" not in msg:  # a notification: notifications/initialized, cancelled, ...
        return None

    def ok(result):
        return {"jsonrpc": "2.0", "id": mid, "result": result}

    def err(code, message):
        return {"jsonrpc": "2.0", "id": mid, "error": {"code": code, "message": message}}

    if method == "initialize":
        asked = params.get("protocolVersion")
        return ok({
            "protocolVersion": asked if asked in SUPPORTED else LATEST,
            "capabilities": {"tools": {"listChanged": False}},
            "serverInfo": {"name": "zemacs", "title": "zemacs editor", "version": "0.1.0"},
            "instructions": (
                "Tools act on the zemacs editor the user is running, live. eval_lisp "
                "runs arbitrary Lisp in it: prefer reading state before changing it."
            ),
        })
    if method == "ping":
        return ok({})
    if method == "tools/list":
        return ok({"tools": TOOLS})
    if method == "tools/call":
        name = params.get("name")
        if name not in {t["name"] for t in TOOLS}:
            return err(-32602, f"Unknown tool: {name}")
        try:
            text, failed = call_tool(name, params.get("arguments") or {}), False
        except ToolError as e:
            text, failed = str(e), True
        return ok({"content": [{"type": "text", "text": text}], "isError": failed})
    return err(-32601, f"Method not found: {method}")


def main():
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            msg = json.loads(line)
        except json.JSONDecodeError as e:
            reply = {"jsonrpc": "2.0", "id": None, "error": {"code": -32700, "message": f"Parse error: {e}"}}
        else:
            if not isinstance(msg, dict):
                reply = {"jsonrpc": "2.0", "id": None, "error": {"code": -32600, "message": "Invalid Request"}}
            else:
                try:
                    reply = handle(msg)
                except Exception as e:  # never die on one bad request
                    reply = {"jsonrpc": "2.0", "id": msg.get("id"), "error": {"code": -32603, "message": f"Internal error: {e}"}}
        if reply is not None:
            sys.stdout.write(json.dumps(reply) + "\n")
            sys.stdout.flush()


if __name__ == "__main__":
    main()
