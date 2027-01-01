"""A stand-in Jupyter server: the few requests `runtime/jupyter_bridge.py' makes of one,
and kernels that run Python in this process.

    python3 scripts/fake_jupyter.py            prints its URL, and serves until it is killed

It listens on this machine only and asks for a token it prints with the URL. What a
cell leaves as its last expression is shown as Jupyter would show it, by `_repr_html_'
and `_repr_png_' where there are any, and so are matplotlib's figures if this Python has
matplotlib. An interrupt ends a `time.sleep'. Standard library only.
"""

import ast
import base64
import ctypes
import hashlib
import http.server
import io
import json
import queue
import secrets
import struct
import sys
import threading
import time
import traceback
import uuid

TOKEN = secrets.token_hex(8)
_sleep = time.sleep


def sleep(seconds):
    """In slices, or an interrupt would wait for the end of it."""
    end = time.monotonic() + seconds
    while (left := end - time.monotonic()) > 0:
        _sleep(min(left, 0.02))


class Kernel:
    def __init__(self, name):
        self.id, self.name, self.asks, self.sockets = uuid.uuid4().hex, name, queue.Queue(), []
        self.start()

    def start(self):
        self.count, self.space, self.failed_at, self.parent = 0, {"__name__": "__main__"}, -1.0, None
        self.thread = threading.Thread(target=self.work, args=(self.asks,), daemon=True)
        self.thread.start()

    def restart(self):
        self.asks.put(None)
        self.interrupt()
        self.asks = queue.Queue()
        self.start()

    def interrupt(self):
        if self.parent:
            ctypes.pythonapi.PyThreadState_SetAsyncExc(ctypes.c_ulong(self.thread.ident),
                                                       ctypes.py_object(KeyboardInterrupt))

    def say(self, kind, **content):
        message = {"header": {"msg_id": uuid.uuid4().hex, "msg_type": kind}, "msg_type": kind,
                   "parent_header": {"msg_id": self.parent}, "metadata": {}, "content": content,
                   "channel": "iopub"}
        for s in list(self.sockets):
            try:
                s.say(json.dumps(message))
            except OSError:
                self.sockets.remove(s)

    def work(self, asks):
        while (ask := asks.get()) is not None:
            at, self.parent, code = ask
            self.say("status", execution_state="busy")
            # What was asked for before an error is not run after it, as in Jupyter.
            if at > self.failed_at:
                self.count += 1
                self.say("execute_input", code=code, execution_count=self.count)
                try:
                    self.run(code)
                except BaseException as e:
                    self.failed_at = time.monotonic()
                    self.say("error", ename=type(e).__name__, evalue=str(e), traceback=self.trace(e, code))
            self.say("status", execution_state="idle")
            self.parent = None

    def run(self, code):
        here = self

        class Stream(io.TextIOBase):
            def __init__(self, name):
                self.called = name

            def write(self, text):
                here.say("stream", name=self.called, text=text)
                return len(text)

        tree = ast.parse(code, "cell", "exec")
        last = ast.Expression(tree.body.pop().value) if tree.body and isinstance(tree.body[-1], ast.Expr) else None
        was, slept = (sys.stdout, sys.stderr), time.sleep
        sys.stdout, sys.stderr, time.sleep = Stream("stdout"), Stream("stderr"), sleep
        try:
            exec(compile(tree, "cell", "exec"), self.space)
            value = eval(compile(last, "cell", "eval"), self.space) if last else None
            plot = sys.modules.get("matplotlib.pyplot")
            for n in plot.get_fignums() if plot else ():
                png = io.BytesIO()
                plot.figure(n).savefig(png, format="png", dpi=150, bbox_inches="tight")
                plot.close(n)
                self.say("display_data", metadata={}, data={
                    "text/plain": "<Figure>", "image/png": base64.b64encode(png.getvalue()).decode()})
            if value is not None:
                data = {"text/plain": repr(value)}
                if hasattr(value, "_repr_html_"):
                    data["text/html"] = value._repr_html_()
                self.say("execute_result", execution_count=self.count, metadata={}, data=data)
        finally:
            (sys.stdout, sys.stderr), time.sleep = was, slept

    def trace(self, e, code):
        """As IPython has it: colours, and an arrow at the line in each frame."""
        out = ["\x1b[31m" + "-" * 75 + "\x1b[39m",
               f"\x1b[31m{type(e).__name__}\x1b[39m" + "Traceback (most recent call last)".rjust(75 - len(type(e).__name__))]
        lines = code.split("\n")
        for frame in traceback.extract_tb(e.__traceback__):
            if frame.filename == "cell":
                n = frame.lineno
                said = [f"Cell \x1b[32mIn[{self.count}]\x1b[39m, line {n}"]
                for i in range(max(1, n - 2), min(len(lines), n + 2) + 1):
                    said.append(f"{'----> ' if i == n else '      '}{i} {lines[i - 1]}")
                out.append("\n".join(said) + "\n")
        return out + [f"\x1b[31m{type(e).__name__}\x1b[39m: {e}"]


class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True
    kernels = {}


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def answer(self, body, status=200):
        raw = b"" if body is None else json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def serve(self):
        path, _, _ = self.path.partition("?")
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        if TOKEN not in (self.headers.get("Authorization") or "") and TOKEN not in self.path:
            return self.answer({"message": "Forbidden"}, 403)
        parts = [p for p in path.split("/") if p]
        kernels = self.server.kernels
        if parts == ["api", "sessions"] and self.command == "POST":
            k = Kernel(json.loads(body)["kernel"]["name"])
            kernels[k.id] = k
            return self.answer({"id": uuid.uuid4().hex, "kernel": {"id": k.id, "name": k.name}}, 201)
        if parts == ["api", "sessions"]:
            return self.answer([])
        if parts == ["api", "kernelspecs"]:
            spec = {"name": "python3", "spec": {"display_name": "Python 3", "language": "python"}}
            return self.answer({"default": "python3", "kernelspecs": {"python3": spec}})
        if parts == ["api", "kernels"]:
            return self.answer([{"id": k.id, "name": k.name, "execution_state": "idle"} for k in kernels.values()])
        if parts == ["api"]:
            return self.answer({"version": "2"})
        k = kernels.get(parts[2]) if len(parts) > 2 else None
        if not k:
            return self.answer({"message": "no such thing"}, 404)
        if parts[3:] == ["channels"]:
            return self.channels(k)
        if parts[3:] in (["interrupt"], ["restart"]):
            getattr(k, parts[3])()
            return self.answer(None, 204)
        return self.answer({"id": k.id, "name": k.name})

    do_GET = do_POST = do_DELETE = serve

    def channels(self, k):
        """The websocket: what is asked of the kernel in, and what it says out."""
        key = self.headers["Sec-WebSocket-Key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
        self.send_response(101)
        self.send_header("Upgrade", "websocket")
        self.send_header("Connection", "Upgrade")
        self.send_header("Sec-WebSocket-Accept", base64.b64encode(hashlib.sha1(key.encode()).digest()).decode())
        self.end_headers()
        self.close_connection, lock = True, threading.Lock()

        def say(text):
            raw = text.encode()
            size = bytes([len(raw)]) if len(raw) < 126 else (
                b"\x7e" + struct.pack(">H", len(raw)) if len(raw) < 65536 else b"\x7f" + struct.pack(">Q", len(raw)))
            with lock:
                self.wfile.write(b"\x81" + size + raw)
                self.wfile.flush()

        self.say = say
        k.sockets.append(self)
        while True:
            head = self.rfile.read(2)
            if len(head) < 2 or head[0] & 15 == 8:
                break
            n = head[1] & 127
            if n > 125:
                n = struct.unpack(">H" if n == 126 else ">Q", self.rfile.read(2 if n == 126 else 8))[0]
            mask = self.rfile.read(4)
            raw = bytes(b ^ mask[i % 4] for i, b in enumerate(self.rfile.read(n)))
            if head[0] & 15 == 1:
                ask = json.loads(raw)
                if ask["header"]["msg_type"] == "execute_request":
                    k.asks.put((time.monotonic(), ask["header"]["msg_id"], ask["content"]["code"]))
        if self in k.sockets:
            k.sockets.remove(self)


def start():
    """A server on a port of its own, on a thread, and its URL."""
    server = Server(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server, f"http://127.0.0.1:{server.server_address[1]}/?token={TOKEN}"


if __name__ == "__main__":
    print(start()[1], flush=True)
    threading.Event().wait()
