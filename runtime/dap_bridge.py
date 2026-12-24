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

- *Nothing is left running, and nothing else is stopped.* `Processes' says which
  processes are this session's and is the only place that kills one.
- *It outlives the editor for a moment.* The editor hangs up on a child by killing
  it, which leaves no time to stop a debugged program in. So the process it starts
  only waits (`main'); the work is in a fork of it, which sees its input close and
  takes the adapter and the program down.
- *No shell.* Paths and arguments go to `exec' as they are. The one string that is
  split into words, what you type for a program's arguments, is split by `shlex'.
- *What the program says is text.* It is passed on as JSON strings, and nothing
  here or in `debug.lisp' evaluates it.
"""

import json
import os
import queue
import re
import shlex
import shutil
import signal
import subprocess
import sys
import threading
import time

# --- the pipe to the editor ---------------------------------------------------

_out = threading.Lock()


def frame(message):
    body = json.dumps(message).encode()
    return b"Content-Length: %d\r\n\r\n" % len(body) + body


def send(message):
    with _out:
        try:
            sys.stdout.buffer.write(frame(message))
            sys.stdout.buffer.flush()
        except OSError:
            pass  # the editor is gone; the end of our input says so too, and is acted on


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


# --- what is said and how much of it --------------------------------------------

CHILDREN = 100  # of one value, before a row that says there are more
FRAMES = 50
VALUE = 300  # characters of one value on its row
FLOOD = 16000  # characters of output passed on at a time, ten times a second


def short(text):
    text = " ".join(str(text or "").split("\n"))
    return text if len(text) <= VALUE else text[: VALUE - 1] + "…"


# Colours and cursor movement, which a buffer would show as text; and a line written
# over by the next, as a progress bar does, of which the last is what counts.
NOISE = re.compile(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|[^\n]*\r(?!\n)|\r")


class Output:
    """The program's output on its way to the console, ten times a second.

    A program printing in a loop can write faster than an editor can draw, and
    faster than anyone can read: of what is over FLOOD, the end is passed on."""

    def __init__(self):
        self.lock, self.parts, self.last = threading.RLock(), [], ""
        threading.Thread(target=self.run, daemon=True).start()

    def add(self, kind, text):
        """KIND is stdout, stderr or console, which is the debugger's own. A line begun
        before the other stream's is finished where it began: Python writes one `print'
        in several pieces."""
        with self.lock:
            begun = next((part for part in reversed(self.parts) if part[0] == kind), None)
            if begun and begun[1] and not begun[1].endswith("\n"):
                head, newline, text = text.partition("\n")
                begun[1] += head + newline
            if not self.parts or self.parts[-1][0] != kind:
                self.parts.append([kind, "", False])
            part = self.parts[-1]
            part[1] += text
            if len(part[1]) > 4 * FLOOD:  # not kept only to be thrown away later
                part[1], part[2] = part[1][-FLOOD:], True

    def run(self):
        while True:
            time.sleep(0.1)
            self.flush()

    def flush(self):
        with self.lock:  # held while it is sent, so two flushes cannot swap their halves
            parts, self.parts = self.parts, []
            for kind, text, cut in parts[-20:]:
                self.last = (self.last + text)[-2000:]
                if cut or len(text) > FLOOD:
                    text = "\n… too much to show …\n" + text[-FLOOD:]
                text = NOISE.sub("", text)
                if text:
                    notify("output", kind=kind, text=text)


# --- processes --------------------------------------------------------------------


def process_table():
    """pid -> (parent, when it started), of every process that has not ended."""
    try:
        rows = subprocess.run(["/bin/ps", "-axo", "pid=,ppid=,stat=,lstart="], capture_output=True,
                              text=True, timeout=5, env={"LC_ALL": "C"}).stdout.splitlines()
    except (OSError, subprocess.SubprocessError):
        return {}
    table = {}
    for row in rows:
        pid, parent, state, started = row.split(None, 3)
        if not state.startswith("Z"):
            table[int(pid)] = (int(parent), started.strip())
    return table


class Processes:
    """Which processes are this session's, and the end of them.

    A process is known by its number *and* when it started: numbers are used
    again, and one that was the program's a minute ago may be your shell's now. A
    process is ours when it is

    - in the session (`setsid') of something we started ourselves. We never wait for
      those children, so the system cannot give their number to anybody else while
      we run. It is what finds a process whose own parent has ended;
    - below one of ours in the tree, now or when last looked at;
    - the program itself where a terminal of the editor's started it for us, by the
      number the adapter gave. That must have started after we did, so no answer from
      an adapter can name a program that was already there.

    ponytail: a program that makes itself a daemon, in a session of its own and with
    its parent gone, is not found unless it was seen before that. It has asked not to
    be; the upgrade is to look every second."""

    def __init__(self):
        self.lock = threading.Lock()
        self.leaders, self.seen, self.closed = set(), {}, False
        self.began = int(time.time())

    def start(self, argv, **options):
        """Run ARGV as the head of a session of its own, which is also why a ^C where
        the editor was started from is not one here."""
        with self.lock:
            if self.closed:
                raise Refusal("stopped")
            try:
                child = subprocess.Popen(argv, start_new_session=True, **options)
            except OSError as e:
                raise Refusal(f"cannot run {argv[0]}: {e.strerror}")
            self.leaders.add(child.pid)
        return child

    def finish(self, child):
        """CHILD's exit code, for one that has closed its output. Its number is anybody's
        after this, so it stops being ours in the same moment."""
        with self.lock:
            code = child.wait()
            self.leaders.discard(child.pid)
        return code

    def adopt(self, pid):
        """The program, by the number its adapter gave."""
        with self.lock:
            here = process_table().get(pid)
            try:
                started = time.mktime(time.strptime(" ".join(here[1].split()), "%a %b %d %H:%M:%S %Y"))
            except (TypeError, ValueError):
                return
            if started >= self.began:
                self.seen[pid] = here[1]

    def look(self):
        """Ours that are running, as pid -> when it started. The caller has the lock."""
        table = process_table()
        ours = {}
        for pid, (_, started) in table.items():
            try:
                led = pid in self.leaders or os.getsid(pid) in self.leaders
            except OSError:  # it has just ended
                continue
            if led or self.seen.get(pid) == started:
                ours[pid] = started
        grew = True
        while grew:
            below = {pid: started for pid, (parent, started) in table.items()
                     if parent in ours and pid not in ours}
            ours.update(below)
            grew = bool(below)
        ours.pop(os.getpid(), None)
        self.seen.update(ours)
        return ours

    def remember(self):
        """Look now, while the tree is whole: what the program started is an orphan
        once the program has been stopped."""
        with self.lock:
            self.look()

    def kill(self):
        """All of them, and let no more be started. More than once, since one may be
        starting another meanwhile."""
        with self.lock:
            self.closed = True
            for _ in range(20):
                ours = self.look()
                if not ours:
                    return
                for pid in ours:
                    try:
                        os.kill(pid, signal.SIGKILL)
                    except OSError:
                        pass
                time.sleep(0.05)


# --- the adapter ------------------------------------------------------------------


class Adapter:
    """A process speaking DAP. What it says of itself goes to ON_EVENT and ON_REQUEST,
    on the thread that reads it."""

    def __init__(self, processes, argv, on_event, on_request):
        # From `/', so that no `json.py' beside the program being debugged is
        # imported by the debugger.
        self.child = processes.start(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.PIPE, cwd="/")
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
            except (OSError, ValueError):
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
                self.on_request(msg)
        with self.lock:
            self.alive = False
            waiting, self.waiting = self.waiting, {}
        for box in waiting.values():
            box.put({"success": False, "message": self.last_words()})
        self.on_event("gone", {})

    def last_words(self):
        said = "; ".join(line for line in self.said[-3:] if line.strip())
        return "the debugger stopped" + (f": {said}" if said else "")

    def write(self, message):
        with self.lock:
            if not self.alive:
                raise Refusal(self.last_words())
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
        return self.answer(self.request(command, arguments), command, timeout)

    def request(self, command, arguments):
        """Send COMMAND and answer the box its answer will be in, for a caller that has
        something to do meanwhile."""
        return self.write({"type": "request", "command": command, "arguments": arguments})

    def answer(self, box, command, timeout):
        try:
            msg = box.get(timeout=timeout)
        except queue.Empty:
            raise Refusal(f"the debugger did not answer {command} in {timeout} seconds")
        if not msg.get("success"):
            raise Refusal(why(msg))
        return msg.get("body") or {}

    def reply(self, request, error=None):
        self.write({"type": "response", "request_seq": request["seq"], "command": request["command"],
                    "success": error is None, "message": error, "body": {}})


def why(msg):
    """What a refusal says, in the adapter's words. The long form is a template."""
    error = (msg.get("body") or {}).get("error") or {}
    text = error.get("format") or msg.get("message") or "the debugger refused"
    for key, value in (error.get("variables") or {}).items():
        text = text.replace("{" + key + "}", str(value))
    # clang points at the mistake as it would in a file, which this is not.
    text, clang = re.subn(r"^error: <user expression \d+>:\d+:\d+: ", "", text.strip())
    return text.partition("\n")[0] if clang else text


# --- lldb and macOS -----------------------------------------------------------------


def developer_mode():
    """False when macOS will ask for a password before one program may debug
    another. None where there is no such question."""
    try:
        said = subprocess.run(["/usr/sbin/DevToolsSecurity", "-status"], capture_output=True,
                              text=True, timeout=5)
    except (OSError, subprocess.SubprocessError):
        return None
    return "enabled" in said.stdout + said.stderr


PERMISSION = ("macOS asks for your password before lldb may debug a program, in a window that "
              "may be behind this one. To be asked no more, run this once in a terminal:\n"
              "    sudo DevToolsSecurity -enable\n")


def find_lldb(named):
    if named:
        return named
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


SYSTEM = ("/usr/include/", "/usr/lib/", "/Library/Developer/", "/Applications/Xcode",
          "/System/", "/site-packages/", "/lib/python")


# --- the session --------------------------------------------------------------------


class Session:
    """What is being debugged. Everything below runs on one thread, in the order it
    was asked for, but `pause' and `stop', which are for when that thread waits."""

    def __init__(self):
        self.work = queue.Queue()
        self.output = Output()
        self.processes = Processes()
        self.adapter = None
        self.ready, self.over = threading.Event(), threading.Event()
        self.ending = threading.Lock()
        # `turn' counts the times it set off or stopped, so that a timer can tell
        # whether what it was set for is still so.
        self.running, self.turn, self.pausing = True, 0, False
        self.thread, self.frames, self.at = None, [], 0
        self.breakpoints, self.ids, self.target, self.spelt = {}, {}, None, {}
        self.tests = False
        self.open, self.watches, self.before, self.seen = [], [], {}, {}
        self.kind = self.code = None

    # ... starting

    def start(self, p):
        self.kind = p["kind"]
        for b in p.get("breakpoints") or []:
            self.know(b["path"], b.get("lines"))
        self.spell(p.get("file"))
        self.open, self.watches = p.get("open") or [], p.get("watches") or []
        self.tests, self.target = bool(p.get("tests")), p.get("target")
        if self.target:  # placed with the others, and gone at the first stop
            self.breakpoints.setdefault(self.target["path"], [])
        try:
            args = shlex.split(p.get("args") or "")
        except ValueError as e:
            raise Refusal(f"the arguments do not read: {e}")
        launch = (self.python if self.kind == "python" else self.native)(p, args)
        self.adapter.ask("initialize", clientID="zemacs", clientName="zemacs", adapterID=self.kind,
                         pathFormat="path", linesStartAt1=True, columnsStartAt1=True,
                         supportsVariableType=True, supportsRunInTerminalRequest=True,
                         supportsStartDebuggingRequest=False)
        launched = self.adapter.request("launch", dict(launch, cwd=p["cwd"]))
        answered = self.wait_until_ready(launched)
        for path in list(self.breakpoints):
            self.place(path)
        self.set_exceptions(p)
        self.adapter.ask("configurationDone")
        if not answered:
            self.adapter.answer(launched, "launch", 60)
        self.go()
        return True

    def python(self, p, args):
        python = shutil.which(p["python"])
        if not python:
            raise Refusal(f"no {p['python']} to run the program with")
        self.adapter = Adapter(self.processes, [p["debugpy"], "-I", "-m", "debugpy.adapter"],
                               self.event, self.asked)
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
        self.adapter = Adapter(self.processes, [find_lldb(p.get("lldb"))], self.event, self.asked)
        return {"program": p["program"], "args": args, "runInTerminal": bool(p.get("terminal"))}

    def build(self, p):
        notify("note", text="compiling…")
        os.makedirs(os.path.dirname(p["program"]), exist_ok=True)
        compiler = self.processes.start(p["build"], cwd=p["cwd"], stdin=subprocess.DEVNULL,
                                        stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        said = compiler.stdout.read().decode("utf-8", "replace")
        failed = self.processes.finish(compiler)
        self.output.add("stderr" if failed else "console", said)
        if self.over.is_set():
            raise Refusal("stopped")
        if failed:
            raise Refusal("it does not compile; the console has the errors")

    def wait_until_ready(self, launched):
        """Until the adapter asks for the breakpoints, which it does once there is a
        program to put them in. Whether LAUNCHED has been answered by then: debugpy
        answers after the breakpoints, and lldb-dap a moment before it asks for them."""
        asked, answered, began = self.kind == "python", False, time.monotonic()
        while not self.ready.wait(0.05):
            if self.over.is_set():
                raise Refusal("stopped")
            if not answered and not launched.empty():
                self.adapter.answer(launched, "launch", 0)
                answered, began = True, time.monotonic()
            waited = time.monotonic() - began
            if not asked and not answered and waited > 3:
                asked = True
                if developer_mode() is False:
                    notify("note", text="waiting for your password")
                    self.output.add("console", PERMISSION)
            # Ten minutes for whoever has to go and find a password.
            if waited > (60 if self.kind == "python" or answered else 600):
                raise Refusal("the debugger did not start the program")
        return answered

    def set_exceptions(self, p):
        """What to stop at beside breakpoints. Python's debugger is told to stop where
        nothing catches one; lldb does that by itself, since it is an abort."""
        if self.kind == "python":
            filters = ["uncaught"]
            if self.tests:  # the runner catches it, so for a test it is where it leaves your code
                filters.append("userUnhandled")
            if p.get("raised"):
                filters.append("raised")
        else:
            filters = ["cpp_throw"] if p.get("raised") else []
        self.adapter.ask("setExceptionBreakpoints", filters=filters)
        return True

    # ... breakpoints

    def spell(self, path):
        """Remember how the editor writes PATH: an adapter follows links, and
        `/tmp/a.py' and `/private/tmp/a.py' would be two buffers."""
        if path:
            self.spelt[os.path.realpath(path)] = path

    def know(self, path, lines):
        self.spell(path)
        self.breakpoints[path] = lines or []

    def place(self, path):
        """Tell the adapter all of PATH's breakpoints, which is the only way to tell
        it any, and the editor how each was taken."""
        mine = self.breakpoints.get(path) or []
        lines = list(mine)
        if self.target and self.target["path"] == path:
            lines.append({"line": self.target["line"]})
        asked = [{to: b[of] for to, of in (("line", "line"), ("condition", "condition"),
                                           ("logMessage", "log")) if b.get(of)} for b in lines]
        said = self.adapter.ask("setBreakpoints", breakpoints=asked, lines=[b["line"] for b in lines],
                                source={"path": path, "name": os.path.basename(path)})
        self.ids = {i: where for i, where in self.ids.items() if where[0] != path}
        for b, got in zip(mine, said.get("breakpoints") or []):
            if got.get("id") is not None:
                self.ids[got["id"]] = (path, b["line"])
            self.placed(path, b["line"], got)

    def placed(self, path, line, got):
        notify("breakpoint", path=path, line=line, ok=bool(got.get("verified")),
               at=got.get("line") or line, text=got.get("message") or "")

    def set_breakpoints(self, p):
        self.know(p["path"], p.get("lines"))
        if self.adapter and self.ready.is_set():
            self.place(p["path"])
        return True

    # ... going

    def go(self):
        """The program is moving. Said only if it still is in a moment: a step is over
        in less, and the panel would blink."""
        self.running, self.turn = True, self.turn + 1
        timer = threading.Timer(0.15, self.work.put, [{"event": "still", "body": {"turn": self.turn}}])
        timer.daemon = True
        timer.start()

    def resume(self, p):
        """HOW is DAP's word for it: continue, next, stepIn, stepOut."""
        self.stopped_or_refuse()
        if p.get("target"):
            self.target = p["target"]
            self.spell(self.target["path"])
            self.place(self.target["path"])
        self.go()
        try:
            self.adapter.ask(p.get("how") or "continue", threadId=self.thread)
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
        if self.over.is_set() or not self.adapter or not self.ready.is_set():
            raise Refusal("nothing is running yet")
        if not self.running:
            raise Refusal("it has already stopped")
        threads = self.adapter.ask("threads").get("threads") or [{"id": 1}]
        self.pausing = True
        self.adapter.ask("pause", threadId=self.thread or threads[0]["id"])
        return True

    # ... stopping

    def on_stopped(self, body):
        self.running, self.turn = False, self.turn + 1
        reason, text = body.get("reason") or "", body.get("description") or body.get("text") or ""
        if self.pausing:  # to lldb that is a signal, and a signal is an exception
            self.pausing, reason, text = False, "pause", ""
        if self.target:  # reached, or something else came first: either way it is spent
            path, self.target = self.target["path"], None
            self.place(path)
        self.thread = body.get("threadId") or self.thread
        if self.thread is None:
            self.thread = self.adapter.ask("threads")["threads"][0]["id"]
        self.look_at_stack(reason in ("exception", "pause"))
        self.output.flush()
        if reason == "exception":
            text = self.exception(body)
        notify("stopped", reason=reason, text=short(text), frames=self.frames, frame=self.at)
        # Someone holding F10 down is not reading the variables on the way.
        with self.work.mutex:
            moving = any(m and m.get("method") == "resume" for m in self.work.queue)
        if not moving:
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
            for line in reversed(self.output.last.splitlines()):
                if "terminating due to" in line:
                    return line.partition("terminating due to ")[2]
            return text or name
        # debugpy explains itself in the middle of the message when the exception is
        # on its way through somebody else's code.
        name, text = (re.sub(r"\s*\(note: full exception trace.*?\)", "", said) for said in (name, text))
        return f"{name}: {text}" if text and name not in text else text or name

    def look_at_stack(self, yours):
        """The stack, and which frame to show: the innermost there is a text of, or with
        YOURS the innermost in code that is not the system's. An abort is six frames
        down in what nobody wants to read, but a step into a library is meant."""
        said = self.adapter.ask("stackTrace", threadId=self.thread, startFrame=0, levels=FRAMES)
        self.frames = []
        for f in said.get("stackFrames") or []:
            path = (f.get("source") or {}).get("path")
            path = path if path and os.path.isfile(path) else None
            self.frames.append({"id": f["id"], "name": (f.get("name") or "?").replace(" (Current frame)", ""),
                                "line": f.get("line") or 0,
                                "path": path and self.spelt.get(os.path.realpath(path), path),
                                "yours": bool(path) and f.get("presentationHint") != "subtle"
                                and not any(s in path for s in SYSTEM)})
        self.at = next((i for i, f in enumerate(self.frames) if yours and f["yours"]),
                       next((i for i, f in enumerate(self.frames) if f["path"]), 0))

    # ... looking

    def view(self, p):
        """The variables as a tree, opened as asked. OPEN is the paths of the rows
        that are, as names joined by a unit separator, and is kept for the next stop:
        the adapter's own handles are worth nothing after a step."""
        self.open = p.get("open") or []
        self.watches = p.get("watches") or []
        self.stopped_or_refuse()
        if p.get("thread") and p["thread"] != self.thread:
            self.thread = p["thread"]
            self.look_at_stack(True)
        elif p.get("frame") is not None and 0 <= p["frame"] < len(self.frames):
            self.at = p["frame"]
        # Not a step, so what the last one changed is still what changed.
        return self.look(again=True)

    def look(self, again=False):
        frame = self.frames[self.at] if self.frames else None
        of = {"frameId": frame["id"]} if frame else {}
        name = frame and frame["name"]
        if not again:
            self.before, self.seen = {**self.before, **self.seen}, {}
        old, new = self.before.get(name) or {}, self.seen.setdefault(name, {})
        scopes, watches, threads = [], [], []
        threads = [{"id": t["id"], "name": t.get("name") or str(t["id"])}
                   for t in self.adapter.ask("threads").get("threads") or []]
        if frame:
            for s in self.adapter.ask("scopes", **of).get("scopes") or []:
                scopes.append(self.node(s["name"], {"variablesReference": s["variablesReference"]},
                                        "", old, new))
        for w in self.watches:
            try:
                got = self.adapter.ask("evaluate", expression=w, context="watch", **of)
                watches.append(self.node(w, dict(got, value=got.get("result")), "Watch\x1f", old, new))
            except Refusal as e:
                if not self.adapter.alive:
                    raise
                watches.append({"name": w, "value": short(e), "path": "Watch\x1f" + w, "bad": True})
        return {"frames": self.frames, "frame": self.at, "thread": self.thread, "threads": threads,
                "scopes": scopes, "watches": watches}

    def node(self, name, v, above, old, new):
        path, value, ref = above + name, short(v.get("value")), v.get("variablesReference") or 0
        out = {"name": name, "value": value, "type": v.get("type") or "", "path": path, "more": ref > 0}
        if value:
            new[path] = value
            out["changed"] = path in old and old[path] != value
        if ref and path in self.open:
            out["open"] = True
            kids = self.kids(ref)
            out["children"] = [self.node(k.get("name") or "?", k, path + "\x1f", old, new)
                               for k in kids[:CHILDREN]]
            if len(kids) > CHILDREN:
                out["children"].append({"name": f"… more than {CHILDREN}", "value": "",
                                        "path": path + "\x1f…"})
        return out

    def kids(self, ref):
        # The count is only a hint, and debugpy does not take it; lldb would otherwise
        # format every element of a vector of a million.
        kids = self.adapter.ask("variables", variablesReference=ref, start=0,
                                count=CHILDREN + 1).get("variables") or []
        # `@py_assert1' and the like are what pytest rewrites an assertion with.
        return [k for k in kids if not (k.get("name") or "").startswith("@py_")]

    def evaluate(self, p):
        """The value of an expression, with one level of what is in it where the value
        does not say. From the console it may also change the program."""
        self.stopped_or_refuse()
        text, console = p["expression"], bool(p.get("console"))
        if self.kind == "python":
            context = "repl" if console else "hover"
        else:
            # lldb-dap reads what a console says as a command where it can, and `x' is
            # one. So a C++ console is for expressions, and a command says it is one.
            context = "repl" if console and text.startswith("`") else "watch"
        frame = {"frameId": self.frames[self.at]["id"]} if self.frames else {}
        got = self.adapter.ask("evaluate", timeout=30, expression=text, context=context, **frame)
        value = str(got.get("result") or "").rstrip("\n")
        if len(value) > FLOOD:
            value = value[:FLOOD] + "…"
        inside = []
        # Where the value is only what it is and where: `<Point object at 0x..>',
        # `Point @ 0x..', `size=3'.
        if got.get("variablesReference") and re.match(r"<|\S.* @ 0x|size=\d", value):
            kids = self.kids(got["variablesReference"])
            inside = [f"{k.get('name')} = {short(k.get('value'))}" for k in kids[:20]]
            if len(kids) > 20:
                inside.append("…")
        self.output.flush()  # what it printed comes before what it answered
        if console and not self.running:
            notify("view", **self.look(again=True))
        return {"value": value, "type": got.get("type") or "", "inside": inside}

    # ... what the adapter says

    def event(self, name, body):
        """On the adapter's reading thread, so nothing here waits for the adapter."""
        if name == "initialized":
            self.ready.set()
        elif name == "process" and body.get("systemProcessId"):
            self.processes.adopt(body["systemProcessId"])
        elif name == "output" and body.get("category") != "telemetry":
            kind = body.get("category")
            self.output.add(kind if kind in ("stdout", "stderr") else "console", body.get("output") or "")
        elif name == "exited":
            self.code = body.get("exitCode")
        elif name in ("stopped", "continued", "breakpoint", "terminated", "gone"):
            self.work.put({"event": name, "body": body})

    def happened(self, name, body):
        if name == "stopped":
            self.on_stopped(body)
        elif name == "continued" and not self.running:
            self.go()
        elif name == "still" and self.running and self.turn == body["turn"]:
            notify("running")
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
            words = (msg.get("arguments") or {}).get("args")
            if msg.get("command") == "runInTerminal" and words:
                a = msg["arguments"]
                env = [f"{k}={v}" for k, v in (a.get("env") or {}).items() if v is not None]
                notify("terminal", words=(["/usr/bin/env"] + env if env else []) + words,
                       cwd=a.get("cwd") or "/")
                self.adapter.reply(msg)
            else:
                self.adapter.reply(msg, error=f"zemacs does not do {msg.get('command')}")
        except Refusal:
            pass

    # ... ending

    def end(self, text="", stopped=False):
        """Take everything down and say so, once. The exit code of a program that was
        STOPPED is only how it was killed."""
        with self.ending:
            if self.over.is_set():
                return
            self.over.set()
        self.take_down()
        self.output.flush()
        notify("ended", code=None if stopped else self.code, text=text)
        self.work.put(None)

    def stop(self, p=None):
        self.end(stopped=True)
        return True

    def take_down(self):
        self.processes.remember()
        if self.adapter and self.ready.is_set():
            # Politely first, on a thread, because an adapter that has hung may not even
            # read the question.
            asking = threading.Thread(target=self.hang_up, daemon=True)
            asking.start()
            asking.join(1)
        # And whatever that left, or could not reach.
        self.processes.kill()

    def hang_up(self):
        try:
            self.adapter.ask("disconnect", timeout=1, restart=False, terminateDebuggee=True)
        except Refusal:
            pass


METHODS = {"start": Session.start, "breakpoints": Session.set_breakpoints, "resume": Session.resume,
           "view": Session.view, "evaluate": Session.evaluate, "pause": Session.pause,
           "exceptions": Session.set_exceptions, "stop": Session.stop}


def handle(session, msg):
    def answer(**what):
        if "id" in msg:
            send(dict(what, jsonrpc="2.0", id=msg["id"]))

    method = METHODS.get(msg.get("method"))
    if not method:
        answer(error={"code": -32601, "message": f"no method {msg.get('method')}"})
        return
    try:
        answer(result=method(session, msg.get("params") or {}))
    except Exception as e:  # every failure is an answer, never a dead child
        text = str(e) if isinstance(e, Refusal) else f"{type(e).__name__}: {e}"
        answer(error={"code": -32000, "message": text})
        if method is Session.start:
            session.end(text)


def serve():
    session = Session()

    def read():
        while True:
            try:
                msg = receive(sys.stdin.buffer)
            except (OSError, ValueError):
                msg = None
            if msg is None:
                break
            if msg.get("method") in ("stop", "pause"):
                threading.Thread(target=handle, args=(session, msg), daemon=True).start()
            else:
                session.work.put(msg)
        # The editor is gone, or has hung up. There is nobody to tell, and if `end' is
        # already at it, doing it twice does no harm.
        session.over.set()
        session.take_down()
        os._exit(0)

    threading.Thread(target=read, daemon=True).start()
    while True:
        msg = session.work.get()
        if msg is None:
            return
        if "event" not in msg:
            handle(session, msg)
            continue
        try:
            session.happened(msg["event"], msg["body"])
        except Refusal:
            pass  # it moved on, or ended, while being asked about; that is an event too
        except Exception as e:
            notify("note", text=f"{type(e).__name__}: {e}")


def main():
    child = os.fork()
    if child == 0:
        # A session of its own, so that whatever stops the editor's does not stop this
        # before it has cleaned up.
        os.setsid()
        serve()
        os._exit(0)
    signal.signal(signal.SIGINT, signal.SIG_IGN)
    os.waitpid(child, 0)


if __name__ == "__main__":
    main()
