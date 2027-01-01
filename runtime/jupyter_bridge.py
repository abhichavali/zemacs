"""The child behind notebook-mode: .ipynb in and out, and Jupyter kernels.

JSON-RPC 2.0 on stdin/stdout, Content-Length framed, exactly as
`runtime/rpc.lisp' speaks it. Standard library only, deliberately: the editor
runs this with whatever `python3' is on PATH, and a notebook should open on a
machine that has never seen pip. That is why it speaks to *a Jupyter server*
(REST plus one websocket per kernel) and never to a kernel's ZeroMQ sockets
directly: HTTP and a websocket are a few dozen lines over `socket', ZeroMQ is a
compiled dependency. A local kernel is therefore a local `jupyter server' this
process starts, and a remote one is the same code with another URL.

Two jobs, and the line between them is what makes saving safe:

- *Files.* `parse' turns notebook JSON into cells. Lisp keeps each cell's text;
  everything else about a cell (metadata, outputs, attachments) comes back as
  `pairs', key and value **already serialised** exactly as nbformat writes
  them (indent 1, sorted keys, at the depth the key sits at). Lisp writes the
  file by concatenation and never decodes those values, so a `false' or an
  empty `{}' in someone's metadata survives the round trip — the editor's JSON
  decoder maps both to NIL and could not.
- *Kernels.* `attach' starts or joins a kernel on a server, `execute' runs a
  cell and streams `jupyter/output' notifications: what to show (`display'), the
  new `outputs' / `execution_count' pairs for the file, and how the run stands:
  `state' is "running" from when the kernel takes the cell up, for it may have
  others to do first, then "done", "failed", or "skipped" for one it was asked to
  run and did not, an earlier one having failed. `took' is its seconds, and while
  it goes on `jupyter/tick' says them once a second.

Requests run on threads of their own, because several of them (starting a
server, an ssh round trip) take seconds and the editor should not queue behind
them — except `execute', which is only a socket send and runs on the reader
thread, so cells reach the kernel in the order the editor sent them (run all).
Replies and notifications share one locked stdout.
"""

import base64
import hashlib
import html.parser
import json
import os
import re
import secrets
import shlex
import socket
import ssl
import struct
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid

# --- the pipe to the editor -------------------------------------------------

_out = threading.Lock()


def send(message):
    body = json.dumps(message).encode()
    with _out:
        sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body))
        sys.stdout.buffer.write(body)
        sys.stdout.buffer.flush()


def notify(method, params):
    send({"jsonrpc": "2.0", "method": method, "params": params})


def receive():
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
    return None if length is None else json.loads(sys.stdin.buffer.read(length))


class Refusal(Exception):
    """An error whose message is meant for the status line as it stands."""


# --- nbformat, byte for byte ------------------------------------------------
#
# nbformat writes `json.dumps(nb, sort_keys=True, indent=1, ensure_ascii=False)`
# after splitting multi-line strings into lists of lines. Matching that exactly
# is what keeps a save from rewriting every line of a notebook in `git diff`.

_UNSPLIT = {"application/json"}


def _lines(s):
    return s.splitlines(True) if isinstance(s, str) else s


def split_output(out):
    out = dict(out)
    if "text" in out:
        out["text"] = _lines(out["text"])
    if isinstance(out.get("data"), dict):
        out["data"] = {
            k: (_lines(v) if isinstance(v, str) and k not in _UNSPLIT
                and (k.startswith("text/") or k == "image/svg+xml"
                     or k == "application/javascript") else v)
            for k, v in out["data"].items()
        }
    return out


def dump(value, depth):
    """VALUE as nbformat writes it when its key sits DEPTH spaces in."""
    text = json.dumps(value, sort_keys=True, indent=1, ensure_ascii=False)
    return text.replace("\n", "\n" + " " * depth)


def cell_pairs(cell):
    """Every key of CELL Lisp does not own, serialised for a cell at depth 3."""
    pairs = []
    for key in sorted(cell):
        if key in ("cell_type", "id", "source"):
            continue
        value = cell[key]
        if key == "outputs":
            value = [split_output(o) for o in value]
        pairs.append([key, dump(value, 3)])
    return pairs


def joined(s):
    return "".join(s) if isinstance(s, list) else (s or "")


def parse(params):
    try:
        # A new .ipynb the editor just created is empty, and is a notebook with
        # no cells rather than a broken file.
        nb = (json.loads(params["text"]) if params["text"].strip() else
              {"cells": [], "metadata": {}, "nbformat": 4, "nbformat_minor": 5})
    except ValueError as e:
        raise Refusal(f"not notebook JSON: {e}")
    if not isinstance(nb, dict) or nb.get("nbformat") != 4:
        raise Refusal("only nbformat 4 is supported — "
                      "`jupyter nbconvert --to notebook` upgrades an older one")
    # Cell ids arrived in 4.5 and every cell needs one here, so an older file is
    # upgraded the way Jupyter itself upgrades it on save.
    nb["nbformat_minor"] = max(5, nb.get("nbformat_minor", 0))
    cells = []
    seen = set()
    for cell in nb.get("cells", []):
        cid = cell.get("id")
        if not isinstance(cid, str) or not cid or cid in seen or not re.fullmatch(r"[A-Za-z0-9_-]+", cid):
            cid = secrets.token_hex(4)
        seen.add(cid)
        cells.append({
            "id": cid,
            "type": cell.get("cell_type", "code"),
            "source": joined(cell.get("source")),
            "pairs": cell_pairs(cell),
            "count": cell.get("execution_count"),
            "display": render_outputs(cell.get("outputs", [])),
        })
    meta = nb.get("metadata", {})
    spec = meta.get("kernelspec", {}) or {}
    language = (spec.get("language") or (meta.get("language_info") or {}).get("name") or "python")
    tail = [[k, dump(v, 1)] for k, v in sorted(nb.items()) if k != "cells"]
    return {"cells": cells, "tail": tail, "language": language.lower(),
            "kernel": spec.get("name") or "python3"}


# --- what an output looks like in a buffer ----------------------------------

_ANSI = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")
_IMAGES = os.path.join(tempfile.gettempdir(), "zemacs-jupyter")


def terminal_text(s):
    """What a terminal would show: colours dropped, `\\r' overwriting the line
    it is on, which is how a progress bar draws itself."""
    s = _ANSI.sub("", joined(s))
    return "\n".join(line.rsplit("\r", 1)[-1] for line in s.split("\n"))


def image(data, ext):
    os.makedirs(_IMAGES, exist_ok=True)
    raw = data.encode() if ext == "svg" else base64.b64decode(data)
    path = os.path.join(_IMAGES, hashlib.sha1(raw).hexdigest()[:16] + "." + ext)
    if not os.path.exists(path):
        with open(path, "wb") as f:
            f.write(raw)
    return path


class Frame(html.parser.HTMLParser):
    """The one table in what pandas calls HTML, or nothing: HTML of any other kind
    is a page, and its text/plain is shown."""

    def __init__(self):
        super().__init__()
        self.rows, self.heads, self.row, self.cell, self.inside, self.foot = [], 0, None, None, 0, ""
        self.words, self.skip = [], 0
        self.down = {}  # column: how many rows more a cell from above is in it

    def handle_starttag(self, tag, attrs):
        if tag == "table":
            self.inside += 1
        elif tag in ("style", "script"):
            self.skip += 1
        elif tag == "tr":
            self.row = []
        elif tag in ("td", "th") and self.row is not None:
            a = dict(attrs)
            self.hang()
            self.cell, self.wide = [], min(int(a.get("colspan") or 1), 50)
            self.tall = min(int(a.get("rowspan") or 1), 10000)
        elif tag == "p":
            self.words = []

    def hang(self, whole=False):
        """Blanks where cells of the rows above reach into this one: up to the next that
        is its own or, at its end, all there are."""
        at = len(self.row)
        while self.down.get(at) or (whole and any(n and c > at for c, n in self.down.items())):
            self.down[at] = max(self.down.get(at, 0) - 1, 0)
            self.row.append("")
            at += 1

    def handle_data(self, data):
        if self.skip:
            return
        if self.cell is not None:
            self.cell.append(data)
        else:
            self.words.append(data)

    def handle_endtag(self, tag):
        if tag in ("style", "script"):
            self.skip -= 1
        elif tag in ("td", "th") and self.row is not None and self.cell is not None:
            for column in range(len(self.row), len(self.row) + self.wide):
                self.down[column] = self.tall - 1
            self.row += [" ".join("".join(self.cell).split())] + [""] * (self.wide - 1)
            self.cell = None
        elif tag == "tr" and self.row is not None:
            self.hang(whole=True)
            self.rows.append(self.row)
            self.row = None
        elif tag == "thead":
            self.heads = len(self.rows)
        elif tag == "p":
            self.foot = " ".join("".join(self.words).split())


def table(markup):
    """{"head": [ROW...], "rows": [ROW...], "foot": TEXT} for a DataFrame's HTML, a ROW
    being the text of its cells, or None for anything else."""
    if 'class="dataframe"' not in markup:
        return None
    frame = Frame()
    try:
        frame.feed(markup)
    except (AssertionError, ValueError):
        return None
    wide = max(map(len, frame.rows), default=0)
    if not wide or frame.inside != 1:
        return None
    rows = [row + [""] * (wide - len(row)) for row in frame.rows]
    return {"head": rows[:frame.heads], "rows": rows[frame.heads:], "foot": frame.foot}


def render_outputs(outputs):
    """[[KIND, TEXT-OR-PATH, MORE?], ...], in order. KIND is "text"; "error" for what
    went to stderr; "traceback", with the exception's name for MORE; "image"; or
    "table", with its `table' for MORE and the text it is where nothing draws one."""
    items = []
    for out in outputs:
        kind = out.get("output_type")
        if kind == "stream":
            items.append(["error" if out.get("name") == "stderr" else "text",
                          terminal_text(out.get("text", ""))])
        elif kind == "error":
            items.append(["traceback", terminal_text("\n".join(out.get("traceback") or [
                f"{out.get('ename')}: {out.get('evalue')}"])), out.get("ename") or ""])
        elif kind in ("execute_result", "display_data"):
            data = out.get("data", {})
            if "image/png" in data:
                items.append(["image", image(joined(data["image/png"]), "png")])
            elif "image/svg+xml" in data:
                items.append(["image", image(joined(data["image/svg+xml"]), "svg")])
            elif "text/plain" in data:
                frame = table(joined(data.get("text/html")))
                items.append((["table", terminal_text(data["text/plain"]), frame] if frame else
                              ["text", terminal_text(data["text/plain"])]))
            elif "text/markdown" in data:
                items.append(["text", joined(data["text/markdown"])])
            elif data:
                items.append(["text", "[" + ", ".join(sorted(data)) + "]"])
    # One trailing newline per item is the cell's business, not the output's.
    return [[k, v.rstrip("\n") if k != "image" else v, *more] for k, v, *more in items]


# --- a Jupyter server, over HTTP ---------------------------------------------

def server(url, token=None):
    """(BASE, TOKEN) from whatever the user pasted: a bare host:port, a lab URL
    with ?token=, or a JupyterHub /user/NAME/ path."""
    url = url.strip()
    if "://" not in url:
        url = "http://" + url
    u = urllib.parse.urlsplit(url)
    token = token or urllib.parse.parse_qs(u.query).get("token", [None])[0]
    path = re.split(r"/(?:lab|tree|notebooks|doc|edit|api)(?:/|$)", u.path, maxsplit=1)[0]
    return f"{u.scheme}://{u.netloc}{path.rstrip('/')}/", token or ""


def http(base, token, method, path, body=None, timeout=20):
    req = urllib.request.Request(base + path, method=method,
                                 data=None if body is None else json.dumps(body).encode())
    req.add_header("Content-Type", "application/json")
    if token:
        req.add_header("Authorization", f"token {token}")
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            text = r.read().decode()
    except urllib.error.HTTPError as e:
        hint = " — wrong or missing token?" if e.code in (401, 403) else ""
        raise Refusal(f"{base}{path}: HTTP {e.code}{hint}")
    except (urllib.error.URLError, OSError) as e:
        raise Refusal(f"cannot reach {base}: {getattr(e, 'reason', e)}")
    return json.loads(text) if text else None


def kernels(params):
    """What can be attached to on a server: sessions (a notebook someone has
    open), bare kernels, and the specs a new kernel can be started from."""
    base, token = server(params["url"], params.get("token"))
    specs = http(base, token, "GET", "api/kernelspecs")
    # A session whose notebook is set to "No Kernel" has a null kernel; there is
    # nothing in it to attach to.
    return {
        "url": base, "token": token,
        "sessions": [{"path": s.get("path"), "kernel": s["kernel"]["id"],
                      "name": s["kernel"].get("name"),
                      "state": s["kernel"].get("execution_state")}
                     for s in http(base, token, "GET", "api/sessions") or [] if s.get("kernel")],
        "kernels": [{"kernel": k["id"], "name": k.get("name"),
                     "state": k.get("execution_state")}
                    for k in http(base, token, "GET", "api/kernels") or []],
        "specs": [{"name": n, "display": s.get("spec", {}).get("display_name", n)}
                  for n, s in sorted((specs or {}).get("kernelspecs", {}).items())],
        "default": (specs or {}).get("default"),
    }


# --- finding and starting servers, here or over ssh --------------------------

def ssh_argv(host):
    return shlex.split(os.environ.get("ZEMACS_SSH", "ssh")) + [
        "-o", "BatchMode=yes", "-o", "ConnectTimeout=10", host]


def run(argv, timeout=30, input=""):
    try:
        p = subprocess.run(argv, capture_output=True, text=True, timeout=timeout,
                           input=input)
    except FileNotFoundError:
        raise Refusal(f"{argv[0]}: not found")
    except subprocess.TimeoutExpired:
        raise Refusal(f"{' '.join(argv[:3])}…: timed out")
    return p.returncode, p.stdout, p.stderr


def on_host(host, command):
    """COMMAND (a shell string) on HOST through its login shell, so a PATH set in
    the profile — conda, pyenv, a module system — is the one it runs with."""
    if host:
        return ssh_argv(host) + [f"exec $SHELL -lc {shlex.quote(command)}"]
    return ["/bin/sh", "-c", command]


def shell_program(host, program):
    """PROGRAM as a word of a shell command on HOST. Here it is one path, which
    may hold a space (a venv under "Google Drive"). On a remote host it is left
    as the user wrote it, a shell word, so `~/miniconda3/bin/jupyter' expands."""
    return program if host else shlex.quote(program)


def servers(params):
    host, program = params.get("host"), params.get("program") or "jupyter"
    code, out, err = run(on_host(host, f"{shell_program(host, program)} server list --json"))
    if code != 0 and not out.strip():
        raise Refusal((err.strip().splitlines() or [f"{program} server list failed"])[-1])
    found = []
    for line in out.splitlines():
        try:
            s = json.loads(line)
        except ValueError:
            continue
        found.append({"url": s.get("url"), "token": s.get("token", ""),
                      "port": s.get("port"), "root": s.get("root_dir") or s.get("notebook_dir")})
    return {"servers": found}


_children = []


def guarded(argv, cwd=None, env=None):
    """ARGV under a `sh' that kills it once this process's end of the pipe on
    its stdin closes — which happens however this process ends, SIGKILL from the
    editor's quit included, so neither a server nor a tunnel outlives it. The
    `sh' itself exits when ARGV does, so a failure to start is still seen.

    Its stderr goes to an unlinked temporary file, not a pipe: nobody reads a
    pipe once the server is up, and a full one (64 KB of logs) blocks it."""
    # Asked again, and then not asked: a Jupyter server whose first stop fails on a
    # kernel it cannot clean up after goes on as if nothing had been said.
    script = ('exec 3<&0; "$@" </dev/null & pid=$!; '
              '(read _ <&3; for s in TERM TERM KILL; do kill -$s $pid 2>/dev/null || exit; sleep 10; done) & '
              'wait $pid')
    # ponytail: the log grows for the server's life; rotate it if that matters.
    log = tempfile.TemporaryFile()
    child = subprocess.Popen(["/bin/sh", "-c", script, "sh"] + argv, stdin=subprocess.PIPE, cwd=cwd,
                             env=env, stdout=subprocess.DEVNULL, stderr=log)
    child.log = log
    return child


def last_words(child):
    """What a `guarded' child said before it failed, having made sure it is gone."""
    child.stdin.close()
    child.kill()
    child.wait()
    child.log.seek(0)
    text = child.log.read().decode(errors="replace").strip()
    child.log.close()
    return text


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def wait_for(base, token, seconds, child=None):
    deadline = time.time() + seconds
    while time.time() < deadline and (child is None or child.poll() is None):
        try:
            http(base, token, "GET", "api/status", timeout=2)
            return True
        except Refusal:
            time.sleep(0.3)
    return False


def start_server(params):
    """A Jupyter server of our own. Here it is a child of this process and dies
    with it; on a remote host it is left running, as `jupyter lab &' would be,
    so the next connection — or JupyterLab in a browser — finds it."""
    host, program = params.get("host"), params.get("program") or "jupyter"
    # The token travels in JUPYTER_TOKEN, which jupyter_server reads, never on a
    # command line: there `ps' would show it to every user of the machine.
    token = secrets.token_hex(24)
    if not host:
        port = free_port()
        cwd = params.get("cwd") or os.getcwd()
        child = guarded([program, "server", "--no-browser", f"--port={port}",
                         "--ServerApp.port_retries=0"], cwd,
                        dict(os.environ, JUPYTER_TOKEN=token))
        _children.append(child)
        base = f"http://127.0.0.1:{port}/"
        if not wait_for(base, token, 60, child):
            tail = last_words(child).splitlines()[-3:]
            raise Refusal("local jupyter server did not start: " + (" ".join(tail) or "no output"))
        return {"url": base, "token": token}
    log = "~/.zemacs-jupyter.log"
    # Over ssh the token goes on stdin and the remote shell reads it, so it is on
    # neither command line, ours or the remote one.
    code, _, err = run(on_host(host, "read -r JUPYTER_TOKEN; export JUPYTER_TOKEN; "
                               f"nohup {shell_program(host, program)} server --no-browser "
                               f">{log} 2>&1 </dev/null &"), input=token + "\n")
    if code != 0:
        raise Refusal(f"{host}: {err.strip() or 'could not start jupyter'}")
    deadline = time.time() + 60
    while time.time() < deadline:
        time.sleep(1)
        mine = [s for s in servers(params)["servers"] if s["token"] == token]
        if mine:
            return mine[0]
    raise Refusal(f"{host}: jupyter did not come up in a minute — see {log} there")


def tunnel(params):
    """A local port forwarded to a server on HOST. ssh owns the forward and is a
    child of this process, so the tunnel goes when the editor does."""
    host = params["host"]
    u = urllib.parse.urlsplit(params["url"])
    port = free_port()
    remote = f"{u.hostname or 'localhost'}:{u.port or 80}"
    if u.hostname in ("0.0.0.0", "::", None):
        remote = f"localhost:{u.port or 80}"
    child = guarded(ssh_argv(host)[:-1] + ["-N", "-o", "ExitOnForwardFailure=yes",
                                           "-L", f"{port}:{remote}", host])
    _children.append(child)
    base = f"http://127.0.0.1:{port}{u.path or '/'}"
    if not wait_for(base, params.get("token", ""), 20, child):
        raise Refusal(f"ssh tunnel to {host} failed: " + last_words(child)[-200:])
    return {"url": base, "token": params.get("token", "")}


# --- a websocket, the part of RFC 6455 a kernel needs -------------------------

class WebSocket:
    def __init__(self, url, headers):
        u = urllib.parse.urlsplit(url)
        secure = u.scheme == "wss"
        port = u.port or (443 if secure else 80)
        sock = socket.create_connection((u.hostname, port), timeout=20)
        if secure:
            sock = ssl.create_default_context().wrap_socket(sock, server_hostname=u.hostname)
        key = base64.b64encode(os.urandom(16)).decode()
        path = u.path + ("?" + u.query if u.query else "")
        lines = [f"GET {path} HTTP/1.1", f"Host: {u.netloc}", "Upgrade: websocket",
                 "Connection: Upgrade", f"Sec-WebSocket-Key: {key}",
                 "Sec-WebSocket-Version: 13"] + [f"{k}: {v}" for k, v in headers.items()]
        sock.sendall(("\r\n".join(lines) + "\r\n\r\n").encode())
        self.f = sock.makefile("rb")
        status = self.f.readline().decode(errors="replace")
        while self.f.readline() not in (b"\r\n", b""):
            pass
        if " 101 " not in status:
            raise Refusal(f"kernel websocket refused: {status.strip()}")
        sock.settimeout(None)
        self.sock, self.lock = sock, threading.Lock()

    def _frame(self, opcode, payload):
        n = len(payload)
        head = bytes([0x80 | opcode])
        if n < 126:
            head += bytes([0x80 | n])
        elif n < 65536:
            head += bytes([0x80 | 126]) + struct.pack(">H", n)
        else:
            head += bytes([0x80 | 127]) + struct.pack(">Q", n)
        mask = os.urandom(4)
        body = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
        with self.lock:
            self.sock.sendall(head + mask + body)

    def send(self, text):
        self._frame(1, text.encode())

    def recv(self):
        """The next whole message as bytes, or None once the socket closes."""
        parts = []
        while True:
            head = self.f.read(2)
            if len(head) < 2:
                return None
            opcode, n = head[0] & 0x0F, head[1] & 0x7F
            if n == 126:
                n = struct.unpack(">H", self.f.read(2))[0]
            elif n == 127:
                n = struct.unpack(">Q", self.f.read(8))[0]
            mask = self.f.read(4) if head[1] & 0x80 else None
            payload = self.f.read(n)
            if mask:
                payload = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
            if opcode == 8:
                return None
            if opcode == 9:
                self._frame(10, payload)
                continue
            if opcode == 10:
                continue
            parts.append(payload)
            if head[0] & 0x80:
                return b"".join(parts)

    def close(self):
        # close() alone leaves the fd open under the makefile a reader is
        # blocked in; shutdown() is what wakes it, with end of file.
        for end in (lambda: self.sock.shutdown(socket.SHUT_RDWR), self.sock.close):
            try:
                end()
            except OSError:
                pass


# --- kernels ----------------------------------------------------------------

class Kernel:
    """One notebook's connection: a kernel on a server and its channels."""

    def __init__(self, key, base, token, kernel_id, name):
        self.key, self.base, self.token, self.id, self.name = key, base, token, kernel_id, name
        self.session = uuid.uuid4().hex
        self.runs = {}  # msg_id -> the cell it is running and what it has said
        # Held while a run's outputs change or are reported: the listener and a
        # report's flush timer both touch them.
        self.lock = threading.RLock()
        ws = base.replace("http", "ws", 1) + f"api/kernels/{kernel_id}/channels?session_id={self.session}"
        self.ws = WebSocket(ws, {"Authorization": f"token {token}"} if token else {})
        threading.Thread(target=self.listen, daemon=True).start()

    def message(self, msg_id, msg_type, content, channel="shell"):
        self.ws.send(json.dumps({
            "header": {"msg_id": msg_id, "msg_type": msg_type, "username": "zemacs",
                       "session": self.session, "version": "5.3",
                       "date": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())},
            "parent_header": {}, "metadata": {}, "content": content,
            "channel": channel, "buffers": []}))

    def execute(self, cell, code):
        # Registered before the frame goes out: a fast kernel's first reply can
        # beat the return from send, and an unclaimed idle would leave the cell
        # marked running for good.
        msg_id = uuid.uuid4().hex
        self.runs[msg_id] = {"cell": cell, "outputs": [], "count": None, "began": None,
                             "clear": False, "sent": 0.0, "timer": None, "done": False}
        try:
            self.message(msg_id, "execute_request", {
                "code": code, "silent": False, "store_history": True,
                "user_expressions": {}, "allow_stdin": False, "stop_on_error": True})
        except BaseException:
            self.runs.pop(msg_id, None)
            raise
        return msg_id

    def report(self, run, done):
        """Tell the editor what the cell now shows. While output is streaming,
        at most ten times a second: a progress bar prints hundreds of times a
        second and each report is a rewrite of the buffer. A report held back
        is sent by a timer when its tenth of a second is up, so a `print' before
        a long computation shows while it runs; one sent after `done' is dropped,
        so the final report is always the last."""
        with self.lock:
            if run["done"]:
                return
            now = time.monotonic()
            if not done and now - run["sent"] < 0.1:
                if run["timer"] is None:
                    run["timer"] = threading.Timer(run["sent"] + 0.1 - now, self.flush, (run,))
                    run["timer"].daemon = True
                    run["timer"].start()
                return
            if run["timer"] is not None:
                run["timer"].cancel()
            run["sent"], run["timer"], run["done"] = now, None, done
            if _kernels.get(self.key) is not self:
                return  # detached or replaced: the notebook has another kernel now
            outs = run["outputs"]
            failed = any(o["output_type"] == "error" for o in outs)
            state = ("skipped" if run["began"] is None else "failed" if failed else "done") if done else "running"
            notify("jupyter/output", {
                "key": self.key, "cell": run["cell"], "done": done, "state": state,
                "took": run["began"] and round(now - run["began"], 3),
                "display": render_outputs(outs), "count": run["count"],
                "pairs": [["execution_count", dump(run["count"], 3)],
                          ["outputs", dump([split_output(o) for o in outs], 3)]]})

    def flush(self, run):
        with self.lock:
            run["timer"] = None
            self.report(run, False)

    def tick(self, run):
        """Say how long RUN has been going, once a second while it is."""
        with self.lock:
            if run["done"] or _kernels.get(self.key) is not self:
                return
            took = time.monotonic() - run["began"]
            if took >= 1:
                notify("jupyter/tick", {"key": self.key, "cell": run["cell"], "took": round(took, 3)})
            clock = threading.Timer(1 - took % 1 + 0.01, self.tick, (run,))
            clock.daemon = True
            clock.start()

    def forget(self):
        """The kernel was started over, and will say nothing more about what it was
        running or had yet to."""
        with self.lock:
            for run in self.runs.values():
                run["done"] = True
            self.runs.clear()

    def listen(self):
        while True:
            try:
                raw = self.ws.recv()
            except (OSError, ValueError):
                raw = None  # reset, or the socket closed under the reader
            if raw is None:
                if _kernels.get(self.key) is self:
                    notify("jupyter/closed", {"key": self.key})
                return
            try:
                msg = json.loads(raw)
            except ValueError:
                continue  # a binary-buffer frame (widgets); nothing to show
            run = self.runs.get((msg.get("parent_header") or {}).get("msg_id"))
            if run is None:
                continue
            kind, c = msg.get("msg_type") or msg["header"]["msg_type"], msg.get("content", {})
            with self.lock:
                self.take(run, msg, kind, c)

    def take(self, run, msg, kind, c):
        """Fold one kernel message into RUN and report what changed."""
        outs = run["outputs"]
        if kind in ("stream", "execute_result", "display_data", "error") and run["clear"]:
            outs.clear()
            run["clear"] = False
        if kind == "execute_input":
            run["count"], run["began"] = c.get("execution_count"), time.monotonic()
            self.tick(run)
        elif kind == "stream":
            # Consecutive writes to one stream are one output in the file,
            # as Jupyter stores them.
            if outs and outs[-1].get("output_type") == "stream" and outs[-1]["name"] == c["name"]:
                outs[-1]["text"] += c["text"]
            else:
                outs.append({"output_type": "stream", "name": c["name"], "text": c["text"]})
        elif kind in ("execute_result", "display_data"):
            o = {"output_type": kind, "data": c.get("data", {}), "metadata": c.get("metadata", {})}
            if kind == "execute_result":
                o["execution_count"] = c.get("execution_count")
            outs.append(o)
        elif kind == "error":
            outs.append({"output_type": "error", "ename": c.get("ename", ""),
                         "evalue": c.get("evalue", ""), "traceback": c.get("traceback", [])})
        elif kind == "clear_output":
            if c.get("wait"):
                run["clear"] = True
            else:
                outs.clear()
        elif kind == "status" and c.get("execution_state") == "idle":
            self.runs.pop(msg["parent_header"]["msg_id"], None)
            self.report(run, True)
            return
        else:
            return
        self.report(run, False)

    def close(self):
        self.ws.close()


_kernels = {}


def attach(params):
    """Join KEY's notebook to a kernel: an existing one by id, or a new one from
    a spec. A new one is started as a *session* for the notebook's path, so it
    shows up as that notebook's kernel in JupyterLab too."""
    key = params["key"]
    base, token = server(params["url"], params.get("token"))
    if params.get("kernel"):
        k = http(base, token, "GET", f"api/kernels/{params['kernel']}")
    else:
        s = http(base, token, "POST", "api/sessions", {
            "path": params.get("path") or key, "name": os.path.basename(params.get("path") or key),
            "type": "notebook", "kernel": {"name": params.get("spec") or "python3"}}, timeout=60)
        k = s["kernel"]
    # The old connection goes only once the new one is up: a failed attach
    # leaves the notebook with the kernel it had.
    new = Kernel(key, base, token, k["id"], k.get("name"))
    old, _kernels[key] = _kernels.get(key), new
    if old:
        old.close()
    return {"kernel": k["id"], "name": k.get("name"), "url": base}


def kernel(params):
    k = _kernels.get(params["key"])
    if k is None:
        raise Refusal("no kernel — SPC m k connects one")
    return k


def execute(params):
    return {"msg": kernel(params).execute(params["cell"], params["code"])}


def interrupt(params):
    k = kernel(params)
    http(k.base, k.token, "POST", f"api/kernels/{k.id}/interrupt")
    return True


def restart(params):
    k = kernel(params)
    http(k.base, k.token, "POST", f"api/kernels/{k.id}/restart", timeout=60)
    k.forget()
    return True


def detach(params):
    k = _kernels.pop(params["key"], None)
    if k:
        k.close()
        if params.get("shutdown"):
            http(k.base, k.token, "DELETE", f"api/kernels/{k.id}")
    return True


METHODS = {f.__name__: f for f in (parse, kernels, servers, start_server, tunnel,
                                   attach, execute, interrupt, restart, detach)}


def handle(msg):
    try:
        result = METHODS[msg["method"]](msg.get("params") or {})
        send({"jsonrpc": "2.0", "id": msg["id"], "result": result})
    except Exception as e:  # every failure is an answer, never a dead child
        text = str(e) if isinstance(e, Refusal) else f"{type(e).__name__}: {e}"
        send({"jsonrpc": "2.0", "id": msg["id"], "error": {"code": -32000, "message": text}})


def main():
    try:
        while (msg := receive()) is not None:
            if "id" in msg and msg.get("method") == "execute":
                handle(msg)
            elif "id" in msg and msg.get("method") in METHODS:
                threading.Thread(target=handle, args=(msg,), daemon=True).start()
            elif "id" in msg:
                send({"jsonrpc": "2.0", "id": msg["id"],
                      "error": {"code": -32601, "message": f"no method {msg.get('method')}"}})
    finally:
        for child in _children:
            child.kill()


if __name__ == "__main__":
    main()
