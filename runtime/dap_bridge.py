"""The child behind the debugger: one debugging session, over a debug adapter.

JSON-RPC 2.0 on stdin/stdout, Content-Length framed, exactly as
`runtime/rpc.lisp' speaks it and as `jupyter_bridge.py' does. On the far side is
an adapter speaking the Debug Adapter Protocol: `debugpy' for Python, `lldb-dap'
for C and C++. That protocol frames its messages the same way and is not
JSON-RPC, which is why there is a child in between. Standard library only: the
editor runs this with whatever `python3' is on PATH, down to 3.9.

What is here and not in Lisp is what needs waiting for. One stop is a dozen
questions to the adapter, each from the answer to the last, and the image
evaluates one form at a time. So a stop is told in two messages: `stopped', with
the stack, as soon as that is known, and `view', the variables as one finished
tree. The editor draws each once.

One child is one session: `start' begins it, `ended' is the last thing it says,
and then it exits.

- *Nothing is left running.* The editor hangs up on a child by killing it, which
  leaves no moment to stop a debugged program in. So the process it starts only
  waits (`main'); the work is in a fork of it, which outlives the kill long enough
  to see its input close and take the adapter and the program down.
- *No shell.* Paths and arguments go to `exec' as they are. The one string that is
  split into words, what you type for a program's arguments, is split by `shlex'.
- *What the program says is text.* It is passed on as JSON strings, and nothing
  here or in `debug.lisp' evaluates it.
"""

import json
import os
import queue
import shlex
import shutil
import signal
import subprocess
import sys
import threading
import time

# --- the pipe to the editor -------------------------------------------------

_out = threading.Lock()


def frame(message):
    body = json.dumps(message).encode()
    return b"Content-Length: %d\r\n\r\n" % len(body) + body


def send(message):
    with _out:
        sys.stdout.buffer.write(frame(message))
        sys.stdout.buffer.flush()


def notify(method, **params):
    send({"jsonrpc": "2.0", "method": method, "params": params})


def receive(pipe):
    """The next message on PIPE, or None when the far end is gone."""
    length = 0
    while True:
        line = pipe.readline()
        if not line:
            return None
        if not line.strip():
            break
        name, _, value = line.decode("latin-1").partition(":")
        if name.lower() == "content-length":
            length = int(value)
    body = pipe.read(length)
    return json.loads(body) if len(body) == length else None


class Refusal(Exception):
    """Something to tell the user as it is, without a Python type in front."""


# --- what is said and how much of it ------------------------------------------

CHILDREN = 100  # of one value, before a row that says how many more there are
FRAMES = 50
VALUE = 300  # characters of one value on its row
FLOOD = 16000  # characters of output passed on at a time, ten times a second


def short(text):
    text = " ".join(str(text or "").split("\n"))
    return text if len(text) <= VALUE else text[: VALUE - 1] + "…"


class Output:
    """The program's output on its way to the console, ten times a second.

    A program printing in a loop can write faster than an editor can draw, and
    faster than anyone can read: past FLOOD what is kept is the end."""

    def __init__(self):
        self.lock, self.parts, self.last = threading.Lock(), [], ""
        threading.Thread(target=self.run, daemon=True).start()

    def add(self, kind, text):
        if not text:
            return
        with self.lock:
            if self.parts and self.parts[-1][0] == kind:
                self.parts[-1][1] += text
            else:
                self.parts.append([kind, text])
            for part in self.parts:
                if len(part[1]) > 4 * FLOOD:  # a flood is not kept to be thrown away
                    part[1] = part[1][-FLOOD:]
                    part[0] = kind = "cut"

    def run(self):
        while True:
            time.sleep(0.1)
            self.flush()

    def flush(self):
        with self.lock:
            parts, self.parts = self.parts, []
        for kind, text in parts[-20:]:
            self.last = (self.last + text)[-2000:]
            if kind == "cut" or len(text) > FLOOD:
                text = "\n… too much to show …\n" + text[-FLOOD:]
            notify("output", kind="stdout" if kind == "cut" else kind, text=text)


# --- the adapter --------------------------------------------------------------


class Adapter:
    """A process speaking DAP. Events go to EVENTS as they come."""

    def __init__(self, argv, on_event, on_request):
        try:
            # A session of its own, so that a ^C where the editor was started from
            # is not one here too. From `/', so that no `json.py' beside the
            # program being debugged is imported by the debugger.
            self.child = subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                          stderr=subprocess.PIPE, cwd="/", start_new_session=True)
        except OSError as e:
            raise Refusal(f"cannot run {argv[0]}: {e.strerror}")
        self.lock, self.seq, self.waiting = threading.Lock(), 0, {}
        self.alive, self.said = True, []
        self.on_event, self.on_request = on_event, on_request
        threading.Thread(target=self.read, daemon=True).start()
        threading.Thread(target=self.drain, daemon=True).start()

    def drain(self):
        for line in self.child.stderr:
            self.said = self.said[-20:] + [line.decode("utf-8", "replace").rstrip()]

    def read(self):
        while True:
            try:
                msg = receive(self.child.stdout)
            except ValueError:
                msg = None  # not a frame, so nothing after it can be trusted either
            if msg is None:
                break
            if msg.get("type") == "response":
                box = self.waiting.pop(msg.get("request_seq"), None)
                if box:
                    box.put(msg)
            elif msg.get("type") == "event":
                self.on_event(msg.get("event"), msg.get("body") or {})
            elif msg.get("type") == "request":
                # It may take a while to answer, and the answer may need this thread.
                threading.Thread(target=self.on_request, args=(msg,), daemon=True).start()
        self.alive = False
        for box in list(self.waiting.values()):
            box.put({"success": False, "message": self.last_words()})
        self.on_event("gone", {})

    def last_words(self):
        said = "; ".join(line for line in self.said[-3:] if line.strip())
        return "the debugger stopped" + (f": {said}" if said else "")

    def write(self, message):
        with self.lock:
            self.seq += 1
            message["seq"] = self.seq
            box = None
            if message["type"] == "request":
                box = self.waiting[self.seq] = queue.Queue()
            try:
                self.child.stdin.write(frame(message))
                self.child.stdin.flush()
            except OSError:
                self.waiting.pop(self.seq, None)
                raise Refusal(self.last_words())
        return box

    def ask(self, command, timeout=15, **arguments):
        """COMMAND's answer. The box is all there is to wait on, so a caller that
        cannot wait uses `write' and looks in it later."""
        box = self.write({"type": "request", "command": command, "arguments": arguments})
        return self.answer(box, command, timeout)

    def answer(self, box, command, timeout):
        try:
            msg = box.get(timeout=timeout)
        except queue.Empty:
            raise Refusal(f"no answer to {command} in {timeout} seconds")
        if not msg.get("success"):
            raise Refusal(why(msg))
        return msg.get("body") or {}

    def reply(self, request, body=None, error=None):
        self.write({"type": "response", "request_seq": request["seq"], "command": request["command"],
                    "success": error is None, "message": error, "body": body or {}})


def why(msg):
    """What a refusal says, in the adapter's words. The long form is a template."""
    error = (msg.get("body") or {}).get("error") or {}
    text = error.get("format") or msg.get("message") or "the debugger refused"
    for key, value in (error.get("variables") or {}).items():
        text = text.replace("{" + key + "}", str(value))
    return text.strip()


# --- processes ------------------------------------------------------------------


def tree(roots):
    """ROOTS and everything started from them, however deep, outermost first."""
    try:
        rows = subprocess.run(["/bin/ps", "-axo", "pid=,ppid="], capture_output=True, text=True,
                              timeout=5).stdout.splitlines()
    except (OSError, subprocess.SubprocessError):
        return list(roots)
    children = {}
    for pid, parent in (map(int, row.split()) for row in rows if row.strip()):
        children.setdefault(parent, []).append(pid)
    out = list(roots)
    for pid in out:  # grows as it goes
        out.extend(p for p in children.get(pid, []) if p not in out)
    return out


def kill(pids):
    for pid in pids:
        if pid > 1 and pid != os.getpid():
            try:
                os.kill(pid, signal.SIGKILL)
            except OSError:
                pass


def developer_mode():
    """False when macOS will ask for a password before one program may debug
    another. None where there is no such question."""
    try:
        said = subprocess.run(["/usr/sbin/DevToolsSecurity", "-status"], capture_output=True,
                              text=True, timeout=5)
    except (OSError, subprocess.SubprocessError):
        return None
    return "enabled" in said.stdout + said.stderr


PERMISSION = ("macOS is asking for your password before it lets lldb debug a program. To be asked "
              "no more, run this once in a terminal: sudo DevToolsSecurity -enable")


def find_lldb(p):
    if p.get("lldb"):
        return p["lldb"]
    found = shutil.which("lldb-dap") or shutil.which("lldb-vscode")
    if not found:
        try:
            found = subprocess.run(["xcrun", "-f", "lldb-dap"], capture_output=True, text=True,
                                   timeout=20).stdout.strip()
        except (OSError, subprocess.SubprocessError):
            pass
    if not found:
        raise Refusal("no lldb-dap, which debugs C and C++: xcode-select --install brings it")
    return found


SYSTEM = ("/usr/include/", "/usr/lib/", "/Library/Developer/", "/Applications/Xcode")


def yours(path):
    return bool(path) and os.path.isfile(path) and not path.startswith(SYSTEM)


# --- the session ----------------------------------------------------------------


class Session:
    """What is being debugged. Everything below runs on one thread, in the order it
    was asked for, but `pause' and `stop', which are for when that thread waits."""

    def __init__(self):
        self.work = queue.Queue()
        self.output = Output()
        self.adapter = self.builder = self.pid = None
        self.ready, self.over = threading.Event(), threading.Event()
        self.running, self.turn, self.thread, self.frames, self.at = True, 0, None, [], 0
        self.breakpoints, self.ids, self.target = {}, {}, None
        self.open, self.watches, self.before = [], [], {}
        self.kind = self.code = None

    # ... starting

    def start(self, p):
        self.kind = p["kind"]
        self.breakpoints = {b["path"]: b["lines"] for b in p.get("breakpoints") or []}
        self.open, self.watches = p.get("open") or [], p.get("watches") or []
        self.target = p.get("target")
        try:
            args = shlex.split(p.get("args") or "")
        except ValueError as e:
            raise Refusal(f"the arguments do not read: {e}")
        launch = (self.python if self.kind == "python" else self.native)(p, args)
        launch.update(cwd=p["cwd"])
        self.adapter.ask("initialize", clientID="zemacs", clientName="zemacs", adapterID=self.kind,
                         pathFormat="path", linesStartAt1=True, columnsStartAt1=True,
                         supportsVariableType=True, supportsRunInTerminalRequest=True,
                         supportsStartDebuggingRequest=False)
        launched = self.adapter.write({"type": "request", "command": "launch", "arguments": launch})
        self.wait_until_ready(launched)
        for path in self.breakpoints:
            self.place(path)
        filters = p.get("exceptions") or []
        self.adapter.ask("setExceptionBreakpoints", filters=filters)
        self.adapter.ask("configurationDone")
        self.adapter.answer(launched, "launch", 60)
        if self.running:
            notify("running")
        return True

    def python(self, p, args):
        self.adapter = Adapter([p["debugpy"], "-I", "-m", "debugpy.adapter"], self.event, self.asked)
        python = shutil.which(p["python"])
        if not python:
            raise Refusal(f"no {p['python']} to run the program with")
        what = {"module": p["module"]} if p.get("module") else {"program": p["file"]}
        return dict(
            what, args=(p.get("words") or []) + args, python=[python],
            # Python 3.11 keeps its library frozen, where no breakpoint can be put,
            # and debugpy says so at length on every start. An older one ignores it.
            pythonArgs=["-X", "frozen_modules=off"],
            console="integratedTerminal" if p.get("terminal") else "internalConsole",
            justMyCode=bool(p.get("mine")),
            # ponytail: a program's own child processes run and are not debugged.
            # Following them is a session per child, each with an adapter connection
            # of its own; `startDebugging' is where it would begin.
            subProcess=False,
            variablePresentation={"special": "hide", "function": "hide", "class": "hide",
                                  "protected": "inline", "all": "inline"})

    def native(self, p, args):
        if p.get("build"):
            self.build(p)
        if not os.access(p["program"], os.X_OK) or os.path.isdir(p["program"]):
            raise Refusal(f"{p['program']} is not a program")
        self.adapter = Adapter([find_lldb(p)], self.event, self.asked)
        return {"program": p["program"], "args": args, "runInTerminal": bool(p.get("terminal"))}

    def build(self, p):
        notify("note", text="compiling…")
        os.makedirs(os.path.dirname(p["program"]), exist_ok=True)
        try:
            self.builder = subprocess.Popen(p["build"], cwd=p["cwd"], stdin=subprocess.DEVNULL,
                                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        except OSError as e:
            raise Refusal(f"cannot run {p['build'][0]}: {e.strerror}")
        said = self.builder.communicate()[0].decode("utf-8", "replace")
        failed, self.builder = self.builder.returncode, None
        self.output.add("stderr" if failed else "console", said)
        if failed:
            raise Refusal("it does not compile; the console has the errors")

    def wait_until_ready(self, launched):
        """Until the adapter asks for the breakpoints, which it does once there is a
        program to put them in."""
        asked, began = False, time.monotonic()
        while not self.ready.wait(0.05):
            if not launched.empty():
                self.adapter.answer(launched, "launch", 0)
            waited = time.monotonic() - began
            if not asked and self.kind != "python" and waited > 3:
                asked = True
                if developer_mode() is False:
                    notify("note", text=PERMISSION, keep=True)
            if waited > (60 if self.kind == "python" else 600):
                raise Refusal("the debugger did not start")

    # ... breakpoints

    def place(self, path):
        """Tell the adapter all of PATH's breakpoints, which is the only way to tell
        it any. Answers how each was taken."""
        lines = list(self.breakpoints.get(path) or [])
        if self.target and self.target["path"] == path:
            lines.append({"line": self.target["line"]})
        said = self.adapter.ask(
            "setBreakpoints", source={"path": path, "name": os.path.basename(path)},
            breakpoints=[{k: v for k, v in (("line", b["line"]), ("condition", b.get("condition")),
                                            ("logMessage", b.get("log"))) if v} for b in lines],
            lines=[b["line"] for b in lines]).get("breakpoints") or []
        for asked, got in zip(self.breakpoints.get(path) or [], said):
            if got.get("id") is not None:
                self.ids[got["id"]] = (path, asked["line"])
            self.placed(path, asked["line"], got)

    def placed(self, path, line, got):
        notify("breakpoint", path=path, line=line, ok=bool(got.get("verified")),
               at=got.get("line") or line, text=got.get("message") or "")

    def set_breakpoints(self, p):
        self.breakpoints[p["path"]] = p.get("lines") or []
        if self.adapter and self.ready.is_set():
            self.place(p["path"])
        return True

    # ... going

    def go(self):
        """The program is moving. Said only if it still is in a moment: a step is over
        in less, and the panel would blink."""
        self.running, self.turn = True, self.turn + 1
        turn = self.turn

        def still():
            if self.running and self.turn == turn and not self.over.is_set():
                notify("running")

        timer = threading.Timer(0.15, still)
        timer.daemon = True
        timer.start()

    def resume(self, p):
        """HOW is DAP's word for it: continue, next, stepIn, stepOut."""
        self.stopped_or_refuse()
        if p.get("target"):
            self.target = p["target"]
            self.place(self.target["path"])
        how = p.get("how") or "continue"
        self.go()
        try:
            self.adapter.ask(how, threadId=self.thread)
        except Refusal:
            self.running = False
            raise
        return True

    def stopped_or_refuse(self):
        if self.over.is_set() or not self.adapter:
            raise Refusal("nothing is being debugged")
        if self.running:
            raise Refusal("the program is running; SPC d p pauses it")

    def pause(self, p):
        if not self.running or not self.adapter:
            raise Refusal("it is not running")
        threads = self.adapter.ask("threads").get("threads") or [{"id": 1}]
        self.adapter.ask("pause", threadId=self.thread or threads[0]["id"])
        return True

    # ... stopping

    def on_stopped(self, body):
        self.running, self.turn = False, self.turn + 1
        if self.target:  # reached, or something else came first: either way it is spent
            path, self.target = self.target["path"], None
            self.place(path)
        self.thread = body.get("threadId") or self.thread
        if self.thread is None:
            self.thread = self.adapter.ask("threads")["threads"][0]["id"]
        reason, text = body.get("reason") or "", body.get("description") or body.get("text") or ""
        self.look_at_stack()
        if reason == "exception":
            text = self.exception(body)
        notify("stopped", reason=reason, text=short(text), frames=self.frames, frame=self.at)
        # Someone holding F10 down is not reading the variables on the way.
        if not any(m.get("method") == "resume" for m in list(self.work.queue)):
            notify("view", **self.look())

    def exception(self, body):
        """What was raised, in one line."""
        try:
            info = self.adapter.ask("exceptionInfo", threadId=self.thread)
        except Refusal:
            info = {}
        name = info.get("exceptionId") or body.get("text") or ""
        text = info.get("description") or body.get("description") or ""
        if self.kind != "python":
            # An uncaught C++ exception is an abort by the time lldb sees it, and
            # what was thrown is only in what the library printed on the way.
            self.output.flush()
            for line in reversed(self.output.last.splitlines()):
                if "terminating due to" in line:
                    return line.partition("terminating due to ")[2]
            return text or name
        return f"{name}: {text}" if name and name not in text else text or name

    def look_at_stack(self):
        frames = self.adapter.ask("stackTrace", threadId=self.thread, levels=FRAMES)["stackFrames"]
        self.frames = []
        for f in frames:
            path = (f.get("source") or {}).get("path")
            self.frames.append({"id": f["id"], "name": f.get("name") or "?", "line": f.get("line") or 0,
                                "path": path if path and os.path.isfile(path) else None})
        paths = [f["path"] for f in self.frames]
        # Yours before the library's, and any before none: an abort is six frames
        # down in code there is no text of.
        self.at = next((i for i, path in enumerate(paths) if yours(path)),
                       next((i for i, path in enumerate(paths) if path), 0))

    # ... looking

    def view(self, p):
        """The variables as a tree, opened as asked. OPEN is the paths of the rows
        that are, as names joined by a unit separator, and is kept for the next stop:
        the adapter's own handles are worth nothing after a step."""
        if p.get("open") is not None or "open" in p:
            self.open = p.get("open") or []
        if "watches" in p:
            self.watches = p.get("watches") or []
        self.stopped_or_refuse()
        if p.get("thread") and p["thread"] != self.thread:
            self.thread = p["thread"]
            self.look_at_stack()
        elif p.get("frame") is not None and 0 <= p["frame"] < len(self.frames):
            self.at = p["frame"]
        return self.look()

    def look(self):
        frame = self.frames[self.at]["id"] if self.frames else None
        name = self.frames[self.at]["name"] if self.frames else None
        old, self.seen = self.before.get(name) or {}, {}
        scopes, watches, threads = [], [], []
        try:
            threads = [{"id": t["id"], "name": t.get("name") or str(t["id"])}
                       for t in self.adapter.ask("threads").get("threads") or []]
            if frame is not None:
                for s in self.adapter.ask("scopes", frameId=frame).get("scopes") or []:
                    scopes.append(self.node(s["name"], {"variablesReference": s["variablesReference"]},
                                            "", old))
            for w in self.watches:
                try:
                    got = self.adapter.ask("evaluate", expression=w, context="watch",
                                           **({"frameId": frame} if frame is not None else {}))
                    watches.append(self.node(w, dict(got, value=got.get("result")), "Watch\x1f", old))
                except Refusal as e:
                    watches.append({"name": w, "value": short(e), "path": "Watch\x1f" + w, "bad": True})
        except Refusal as e:
            if self.running or not self.adapter.alive:
                raise
            self.output.add("console", f"{e}\n")
        self.before[name] = self.seen
        return {"frames": self.frames, "frame": self.at, "thread": self.thread, "threads": threads,
                "scopes": scopes, "watches": watches}

    def node(self, name, v, above, old):
        path, value, ref = above + name, short(v.get("value")), v.get("variablesReference") or 0
        out = {"name": name, "value": value, "type": v.get("type") or "", "path": path, "more": ref > 0}
        if value:
            self.seen[path] = value
            out["changed"] = path in old and old[path] != value
        if ref and path in self.open:
            out["open"] = True
            kids = self.adapter.ask("variables", variablesReference=ref).get("variables") or []
            out["children"] = [self.node(k.get("name") or "?", k, path + "\x1f", old)
                               for k in kids[:CHILDREN]]
            if len(kids) > CHILDREN:
                out["children"].append({"name": f"… {len(kids) - CHILDREN} more", "value": "",
                                        "path": path + "\x1f…"})
        return out

    def evaluate(self, p):
        """The value of an expression, with one level of what is in it where the value
        does not say. From the console (`repl') it may also change the program."""
        self.stopped_or_refuse()
        frame = {"frameId": self.frames[self.at]["id"]} if self.frames else {}
        got = self.adapter.ask("evaluate", timeout=30, expression=p["expression"],
                               context=p.get("context") or "hover", **frame)
        value = str(got.get("result") or "").rstrip("\n")
        if len(value) > FLOOD:
            value = value[:FLOOD] + "…"
        inside = []
        if got.get("variablesReference") and (self.kind != "python" or value.startswith("<")):
            kids = self.adapter.ask("variables", variablesReference=got["variablesReference"])
            kids = kids.get("variables") or []
            inside = [f"{k.get('name')} = {short(k.get('value'))}" for k in kids[:20]]
            if len(kids) > 20:
                inside.append(f"… {len(kids) - 20} more")
        if p.get("context") == "repl" and not self.running:
            notify("view", **self.look())
        return {"value": value, "type": got.get("type") or "", "inside": inside}

    # ... what the adapter says

    def event(self, name, body):
        """On the adapter's reading thread, so nothing here waits."""
        if name == "initialized":
            self.ready.set()
        elif name == "process":
            self.pid = body.get("systemProcessId")
        elif name == "output" and body.get("category") != "telemetry":
            kind = body.get("category") or "console"
            self.output.add(kind if kind in ("stdout", "stderr") else "console", body.get("output"))
        elif name == "exited":
            self.code, self.pid = body.get("exitCode"), None
        elif name in ("stopped", "continued", "breakpoint", "terminated", "gone"):
            self.work.put({"event": name, "body": body})

    def happened(self, name, body):
        if name == "stopped":
            self.on_stopped(body)
        elif name == "continued" and not self.running:
            self.go()
        elif name == "breakpoint":
            got = body.get("breakpoint") or {}
            if got.get("id") in self.ids and body.get("reason") != "removed":
                self.placed(*self.ids[got["id"]], got)
        elif name in ("terminated", "gone"):
            self.end()

    def asked(self, msg):
        """A request from the adapter's side. Every one of them is answered: an adapter
        waits for that."""
        try:
            if msg["command"] == "runInTerminal":
                a = msg.get("arguments") or {}
                env = [f"{k}={v}" for k, v in (a.get("env") or {}).items() if v is not None]
                words = (["/usr/bin/env"] + env if env else []) + a["args"]
                notify("terminal", words=words, cwd=a.get("cwd") or "/")
                self.adapter.reply(msg)
            else:
                self.adapter.reply(msg, error=f"zemacs does not do {msg['command']}")
        except (Refusal, KeyError):
            pass

    # ... ending

    def end(self, text=""):
        """Take everything down and say so, once."""
        if self.over.is_set():
            return
        self.over.set()
        self.kill()
        self.output.flush()
        notify("ended", code=self.code, text=text)
        self.work.put(None)

    def stop(self, p=None):
        self.end()
        return True

    def kill(self):
        if self.builder:
            kill(tree([self.builder.pid]))
        a = self.adapter
        if not a:
            return
        if a.alive and self.ready.is_set():
            try:
                a.ask("disconnect", timeout=1, restart=False, terminateDebuggee=True)
            except Refusal:
                pass
        # And whatever that left, or could not reach: an adapter waiting for macOS to
        # let it debug answers nothing. The program is looked for by its own number
        # too, since one in a terminal, and one lldb started, is nobody's child here.
        kill(tree([a.child.pid] + ([self.pid] if self.pid else [])))


METHODS = {"start": Session.start, "breakpoints": Session.set_breakpoints, "resume": Session.resume,
           "view": Session.view, "evaluate": Session.evaluate, "pause": Session.pause,
           "stop": Session.stop}


def handle(session, msg):
    def answer(**what):
        if "id" in msg:
            send(dict(what, jsonrpc="2.0", id=msg["id"]))

    try:
        answer(result=METHODS[msg["method"]](session, msg.get("params") or {}))
    except KeyError if msg.get("method") not in METHODS else ():
        answer(error={"code": -32601, "message": f"no method {msg.get('method')}"})
    except Exception as e:  # every failure is an answer, never a dead child
        text = str(e) if isinstance(e, Refusal) else f"{type(e).__name__}: {e}"
        answer(error={"code": -32000, "message": text})
        if msg["method"] == "start":
            session.end(text)


def serve():
    session = Session()

    def read():
        while (msg := receive(sys.stdin.buffer)) is not None:
            if msg.get("method") in ("stop", "pause"):
                threading.Thread(target=handle, args=(session, msg), daemon=True).start()
            else:
                session.work.put(msg)
        # The editor is gone, or has hung up. There is nobody to tell.
        session.over.set()
        session.kill()
        os._exit(0)

    threading.Thread(target=read, daemon=True).start()
    while (msg := session.work.get()) is not None:
        if "event" in msg:
            try:
                session.happened(msg["event"], msg["body"])
            except Refusal:
                pass  # it moved on, or ended, while being asked about; that is an event too
        else:
            handle(session, msg)


def main():
    child = os.fork()
    if child == 0:
        os.setsid()
        serve()
        sys.stdout.flush()
        os._exit(0)
    signal.signal(signal.SIGINT, signal.SIG_IGN)
    os.waitpid(child, 0)


if __name__ == "__main__":
    main()
