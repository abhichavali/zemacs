"""`runtime/dap_bridge.py' against the real debugpy, the real lldb-dap, and `ps'.

    python3 scripts/test_debugger.py [part of a check's name]

The bridge is one child per debugging session, and this drives it as the editor
does. What is pinned is what a mistake would cost most: that ending a session, or
killing the editor, leaves nothing of it running, and that nothing which is not
its own is ever killed. Then what you see: where it stops and why, the variables
as a tree, what an expression is worth, and what the program printed.

Python needs debugpy: in `~/.zemacs.d/debugpy', where `M-x debug-setup' puts it,
or in the environment of the interpreter `$ZEMACS_DEBUGPY' names. C++ needs a
compiler, `lldb-dap' and, on macOS, Developer Mode: without it macOS asks for a
password, so those checks are skipped rather than putting its window on your
screen. Standard library only; about half a minute.

The mode on top is pinned by `crates/lisp/tests/debug_mode.rs'.
"""

import os
import queue
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "runtime"))
import dap_bridge  # noqa: E402

DEBUGPY = os.environ.get("ZEMACS_DEBUGPY") or str(Path("~/.zemacs.d/debugpy/bin/python").expanduser())
SEP = "\x1f"

PROGRAM = '''\
import os, subprocess, sys, time


class Point:
    def __init__(self, x, y):
        self.x = x
        self.y = y


def add(a, b):
    c = a + b
    return c


def main():
    total = 0
    data = {"k": [1, 2, 3], "p": Point(1, 2)}
    for i in range(3):
        total = add(total, i)
    print("total", total, "λ")
    print("to stderr", file=sys.stderr)
    if "wait" in sys.argv:
        orphan = subprocess.Popen(["/bin/sh", "-c", "sleep 987 & echo $!"], stdout=subprocess.PIPE)
        print("orphan", orphan.stdout.readline().decode().strip(), "me", os.getpid(), "", flush=True)
        while True:
            time.sleep(0.01)
    return 1 / (total - 3)


main()
'''

CPP = '''\
#include <iostream>
#include <stdexcept>
#include <string>
#include <vector>
struct Point { int x; std::string name; };
int add(int a, int b) {
    int c = a + b;
    return c;
}
int main(int argc, char **argv) {
    std::vector<int> numbers{1, 2, 3};
    Point p{4, "four"};
    int total = 0;
    for (int i : numbers) {
        total = add(total, i);
    }
    std::cout << "total " << total << " " << p.name << std::endl;
    if (argc > 1) throw std::runtime_error("too many");
    return 0;
}
'''


class Bridge:
    """The bridge as a child, and what it has said."""

    def __init__(self):
        self.child = subprocess.Popen([sys.executable, str(ROOT / "runtime/dap_bridge.py")],
                                      stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.next, self.answers, self.notes, self.all = 0, {}, queue.Queue(), []
        self.arrived = threading.Condition()
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        while (msg := dap_bridge.receive(self.child.stdout)) is not None:
            if "id" not in msg:
                self.all.append(msg)
                self.notes.put(msg)
                continue
            with self.arrived:
                self.answers[msg["id"]] = msg
                self.arrived.notify_all()

    def send(self, method, **params):
        self.next += 1
        self.child.stdin.write(dap_bridge.frame({"jsonrpc": "2.0", "id": self.next, "method": method,
                                                 "params": params}))
        self.child.stdin.flush()
        return self.next

    def __call__(self, method, **params):
        n = self.send(method, **params)
        with self.arrived:
            assert self.arrived.wait_for(lambda: n in self.answers, 40), f"no answer to {method}"
        answer = self.answers.pop(n)
        if "error" in answer:
            raise dap_bridge.Refusal(answer["error"]["message"])
        return answer["result"]

    def note(self, *methods, timeout=40):
        """The next notification called one of METHODS; the others are passed over."""
        end = time.monotonic() + timeout
        while True:
            try:
                msg = self.notes.get(timeout=max(0, end - time.monotonic()))
            except queue.Empty:
                raise AssertionError(f"no {' or '.join(methods)}; the last were {self.all[-5:]}")
            if msg["method"] in methods:
                return msg["params"]

    def printed(self):
        return "".join(m["params"]["text"] for m in self.all if m["method"] == "output")

    def wait_printed(self, text):
        for _ in range(400):
            if text in self.printed():
                return self.printed()
            time.sleep(0.05)
        raise AssertionError(f"never printed {text!r}: {self.printed()!r}")


def running(pid):
    return pid in dap_bridge.process_table()


def gone(*pids):
    for _ in range(100):
        left = [p for p in pids if running(p)]
        if not left:
            return
        time.sleep(0.05)
    raise AssertionError(f"still running: {left}")


def below(pid):
    table, out = dap_bridge.process_table(), [pid]
    for p in out:
        out.extend(q for q, (parent, _) in table.items() if parent == p)
    return out[1:]


def refused(call, *args, **params):
    try:
        call(*args, **params)
    except dap_bridge.Refusal as e:
        return str(e)
    raise AssertionError("it was not refused")


def row(rows, name):
    return next(r for r in rows if r["name"] == name)


# --- processes, which need no adapter ---------------------------------------------------


def only_its_own_processes_are_killed(d):
    """A bystander, a number that has been used again, and one an adapter should not
    have named."""
    bystander = subprocess.Popen(["sleep", "986"])
    mine = dap_bridge.Processes()
    leader = mine.start(["/bin/sh", "-c", "sleep 985 & sleep 984 & echo $!; exec sleep 983"],
                        stdout=subprocess.PIPE)
    child = int(leader.stdout.readline())
    try:
        # It started before the session did, whatever the adapter says.
        mine.began = int(time.time()) + 5
        mine.adopt(bystander.pid)
        assert bystander.pid not in mine.seen
        # It was ours, ended, and the number now belongs to something else.
        mine.seen[bystander.pid] = "Thu Jan  1 00:00:00 1970"
        mine.remember()
        assert {leader.pid, child} <= set(mine.seen)
        mine.kill()
        gone(leader.pid, child)
        assert running(bystander.pid), "killed a process that was not its own"
        assert "stopped" in refused(mine.start, ["sleep", "1"])
    finally:
        bystander.kill()
        bystander.wait()


def an_orphan_of_the_program_is_found(d):
    mine = dap_bridge.Processes()
    leader = mine.start(["/bin/sh", "-c", "sleep 982 >/dev/null & echo $!"], stdout=subprocess.PIPE)
    orphan = int(leader.stdout.readline())
    leader.stdout.read()
    for _ in range(100):
        if dap_bridge.process_table()[orphan][0] == 1:
            break
        time.sleep(0.02)
    else:
        raise AssertionError("it still has a parent, so this tests nothing")
    mine.kill()
    gone(orphan)


# --- Python -------------------------------------------------------------------------------


def python(d, bridge, lines=(), text=PROGRAM, python=None, **p):
    path = d / "prog.py"
    path.write_text(text)
    p = dict({"kind": "python", "file": str(path), "python": python or DEBUGPY, "debugpy": DEBUGPY,
              "cwd": str(d), "mine": True, "open": ["Locals"],
              "breakpoints": [{"path": str(path), "lines": [b if isinstance(b, dict) else {"line": b}
                                                            for b in lines]}]}, **p)
    bridge("start", **p)
    return str(path)


def a_stop_a_step_and_the_variables(d, **p):
    b = Bridge()
    path = python(d, b, [11], **p)
    placed = b.note("breakpoint")
    assert (placed["path"], placed["line"], placed["ok"]) == (path, 11, True), placed
    stop = b.note("stopped")
    top = stop["frames"][0]
    assert (stop["reason"], top["name"], top["path"], top["line"]) == ("breakpoint", "add", path, 11), stop
    view = b.note("view")
    assert [r["name"] for r in view["scopes"]][0] == "Locals"
    local = view["scopes"][0]["children"]
    assert [(r["name"], r["value"]) for r in local] == [("a", "0"), ("b", "0")], local

    b("resume", how="next")
    assert b.note("stopped")["frames"][0]["line"] == 12
    c = row(b.note("view")["scopes"][0]["children"], "c")
    assert c["value"] == "0"
    b("resume", how="stepOut")
    assert b.note("stopped")["frames"][0]["name"] == "main"

    # The caller's frame, with a value opened: a tree on demand.
    main = b("view", frame=0, open=["Locals", SEP.join(["Locals", "data"]),
                                    SEP.join(["Locals", "data", "'k'"])], watches=["total + 1", "nope"])
    data = row(main["scopes"][0]["children"], "data")
    assert data["open"] and row(row(data["children"], "'k'")["children"], "0")["value"] == "1", data
    assert not row(main["scopes"][0]["children"], "total").get("children")
    assert main["watches"][0]["value"] == "1", main["watches"]
    assert main["watches"][1]["bad"] and "nope" in main["watches"][1]["value"], main["watches"]

    b("resume")
    b.note("stopped")
    view = b.note("view")
    assert row(view["scopes"][0]["children"], "b")["changed"], "b was 0 and is 1"
    assert not row(view["scopes"][0]["children"], "a")["changed"], "a was 0 and is"
    # What you type may change the program, and that is seen at once.
    assert b("evaluate", expression="a + 40")["value"] == "40"
    b("evaluate", expression="a = 100", console=True)
    assert row(b.note("view")["scopes"][0]["children"], "a")["value"] == "100"
    assert "SyntaxError" in refused(b, "evaluate", expression="a +")
    b("breakpoints", path=path, lines=[])
    b("resume")
    # 100 + 1, then 2 more; and the line after divides by that less 3.
    assert b.note("ended")["code"] == 0
    assert "total 103 λ" in b.printed() and "to stderr" in b.printed(), b.printed()
    assert b.child.wait(5) == 0


def an_older_debugpy_runs_a_newer_python(d):
    """Its own interpreter runs the adapter and the project's runs the program."""
    for name in ("python3.13", "python3.12"):
        found = shutil.which(name)
        if found:
            a_stop_a_step_and_the_variables(d, python=found)
            return
    print("  skipped: no other python3 here")


def conditions_log_points_and_run_to_cursor(d):
    b = Bridge()
    path = python(d, b, [{"line": 11, "condition": "b == 2"}, {"line": 19, "log": "i is {i}"}])
    b.note("stopped")
    assert row(b.note("view")["scopes"][0]["children"], "b")["value"] == "2"
    assert "i is 0\ni is 1\ni is 2\n" in b.printed(), b.printed()
    b("resume", target={"path": path, "line": 20})
    stop = b.note("stopped")
    assert stop["frames"][0]["line"] == 20, stop
    b("stop")
    b.note("ended")


def an_uncaught_exception_stops_there(d):
    b = Bridge()
    path = python(d, b)
    stop = b.note("stopped")
    top = stop["frames"][stop["frame"]]
    assert stop["reason"] == "exception" and stop["text"] == "ZeroDivisionError: division by zero", stop
    assert (top["path"], top["line"]) == (path, 27), stop
    b("resume")
    assert b.note("ended")["code"] == 1
    assert "ZeroDivisionError" in b.printed()


def a_failing_test_stops_where_it_fails(d):
    if subprocess.run([DEBUGPY, "-c", "import pytest"], capture_output=True).returncode:
        print("  skipped: no pytest beside debugpy")
        return
    (d / "test_it.py").write_text("def test_good():\n    pass\n\n\ndef test_bad():\n    n = 2\n    assert n == 3\n")
    b = Bridge()
    b("start", kind="python", module="pytest", words=["-q", "test_it.py::test_bad"], python=DEBUGPY,
      debugpy=DEBUGPY, cwd=str(d), mine=True, tests=True, open=["Locals"])
    stop = b.note("stopped")
    top = stop["frames"][stop["frame"]]
    assert stop["reason"] == "exception" and "AssertionError" in stop["text"], stop
    assert (top["name"], top["line"]) == ("test_bad", 7), stop
    b("resume")
    b.note("ended")
    assert "1 failed" in b.printed(), b.printed()


def pausing_and_ending_leave_nothing(d):
    """However it ends: asked to, hung up on, or the editor killed outright."""
    for how in ("stop", "end of input", "SIGKILL"):
        b = Bridge()
        python(d, b, args="wait")
        said = b.wait_printed("me ").split()
        orphan, me = int(said[said.index("orphan") + 1]), int(said[said.index("me") + 1])
        family = below(b.child.pid)
        assert me in family and running(orphan) and len(family) >= 4, (family, me)
        if how == "stop":
            assert "running" in refused(b, "resume")
            b("pause")
            stop = b.note("stopped")
            assert stop["reason"] == "pause", stop
            assert "already" in refused(b, "pause")
            b("stop")
            b.note("ended")
            assert b.child.wait(5) == 0
        elif how == "end of input":
            b.child.stdin.close()
        else:
            # What `rpc-stop' does, and quitting: killed, and the pipe closed.
            b.child.kill()
            b.child.stdin.close()
        gone(orphan, *family)


def a_dead_bridge_takes_the_program_with_it(d):
    """If the bridge itself is killed, all that is left to do it is the adapter."""
    b = Bridge()
    python(d, b, args="wait")
    said = b.wait_printed("me ").split()
    orphan, me = int(said[said.index("orphan") + 1]), int(said[said.index("me") + 1])
    worker = next(p for p, (parent, _) in dap_bridge.process_table().items() if parent == b.child.pid)
    os.kill(worker, signal.SIGKILL)
    b.child.wait(5)
    gone(me, orphan)


def a_program_that_reads_input_gets_a_terminal(d):
    """The editor is asked to run it in one, and this stands in for that pane."""
    b = Bridge()
    path = d / "ask.py"
    path.write_text("name = input('who? ')\nprint('hello', name)\nimport time\ntime.sleep(60)\n")
    n = b.send("start", kind="python", file=str(path), python=DEBUGPY, debugpy=DEBUGPY, cwd=str(d),
               mine=True, terminal=True, breakpoints=[{"path": str(path), "lines": [{"line": 2}]}])
    t = b.note("terminal")
    pane = subprocess.Popen(t["words"], cwd=t["cwd"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            start_new_session=True)
    try:
        pane.stdin.write(b"you\n")
        pane.stdin.flush()
        stop = b.note("stopped")
        assert stop["frames"][0]["line"] == 2, stop
        assert b.answers[n]["result"] is True
        family = below(pane.pid)
        assert family, "the program is not the pane's"
        assert b("evaluate", expression="name")["value"] == "'you'"
        b("stop")
        b.note("ended")
        gone(*family)
    finally:
        pane.kill()
        pane.wait()


def a_flood_is_cut_and_kept_in_order(d):
    b = Bridge()
    python(d, b, text="for i in range(100000):\n    print(i)\nprint('last')\n")
    b.note("ended")
    assert b.printed().rstrip().endswith("99999\nlast"), b.printed()[-200:]
    assert len(b.printed()) < 1000000


def what_cannot_start_says_why(d):
    bare = "/usr/bin/python3"
    wrong = [({"python": "/no/such/python"}, "no /no/such/python"),
             ({"debugpy": "/no/such/python"}, "cannot run /no/such/python"),
             ({"args": "'open"}, "arguments do not read")]
    if subprocess.run([bare, "-I", "-c", "import debugpy"], capture_output=True).returncode:
        wrong.append(({"debugpy": bare}, "No module named"))
    for p, why in wrong:
        b = Bridge()
        said = refused(python, d, b, **p)
        assert why in said, said
        assert why in b.note("ended")["text"]
        assert b.child.wait(5) == 0


# --- C and C++ ------------------------------------------------------------------------------


def native(d, bridge, lines=(), text=CPP, **p):
    path = d / "prog.cpp"
    path.write_text(text)
    program = d / "run" / "prog"
    p = dict({"kind": "native", "file": str(path), "program": str(program), "cwd": str(d),
              "build": ["c++", "-std=c++20", "-g", str(path), "-o", str(program)], "open": ["Locals"],
              "breakpoints": [{"path": str(path), "lines": [{"line": n} for n in lines]}]}, **p)
    bridge("start", **p)
    return str(path)


def what_does_not_compile_is_not_started(d):
    b = Bridge()
    said = refused(native, d, b, text="int main() { return nope; }\n")
    assert "does not compile" in said, said
    assert "does not compile" in b.note("ended")["text"]
    assert "nope" in b.printed(), b.printed()


def stopping_while_it_compiles_or_waits(d):
    """A compiler that does not end, and an adapter that never answers, which is what
    lldb is while macOS waits for a password."""
    for slow in ("build", "lldb"):
        script = d / slow
        script.write_text("#!/bin/sh\nsleep 981 &\nexec sleep 980\n")
        script.chmod(0o755)
        p = {"build": [str(script)]} if slow == "build" else {"lldb": str(script)}
        path = d / "prog.cpp"
        path.write_text(CPP)
        b = Bridge()
        b.send("start", **dict({"kind": "native", "file": str(path), "program": "/bin/ls",
                                "cwd": str(d)}, **p))
        for _ in range(100):
            family = below(b.child.pid)
            if len(family) >= 3:
                break
            time.sleep(0.05)
        assert len(family) >= 3, family
        b("stop")
        b.note("ended")
        gone(*family)


STAND_IN = '''\
#!%s
"""An adapter that says things in lldb-dap's order and way, over no program."""
import sys, time
sys.dont_write_bytecode = True
sys.path.insert(0, %r)
from dap_bridge import frame, receive
def say(**m):
    sys.stdout.buffer.write(frame(m)); sys.stdout.buffer.flush()
def event(name, **body): say(type="event", event=name, body=body)
while True:
    m = receive(sys.stdin.buffer)
    if m is None: break
    c, body = m["command"], {}
    if c == "threads": body = {"threads": [{"id": 7, "name": "main"}]}
    if c == "stackTrace": body = {"stackFrames": [{"id": 1, "name": "abort", "line": 0}]}
    if c == "scopes": body = {"scopes": []}
    if c == "setBreakpoints": body = {"breakpoints": []}
    say(type="response", request_seq=m["seq"], command=c, success=True, body=body)
    if c == "launch": time.sleep(0.3); event("initialized")
    if c == "configurationDone": event("continued", threadId=7)
    if c == "pause": event("stopped", reason="exception", description="signal SIGSTOP", threadId=7)
    if c == "continue":
        event("output", category="stdout", output="libc++abi: terminating due to uncaught exception of type std::runtime_error: too many\\n")
        event("stopped", reason="exception", description="signal SIGABRT", threadId=7)
'''


def lldbs_way_of_saying_things_is_understood(d):
    """What has to hold for lldb and can be looked at without its permission: `launch'
    answered before the adapter is ready, a pause that comes as a signal, and an
    uncaught exception that comes as an abort."""
    script = d / "adapter"
    script.write_text(STAND_IN % (sys.executable, str(ROOT / "runtime")))
    script.chmod(0o755)
    b = Bridge()
    b("start", kind="native", program="/bin/ls", cwd=str(d), lldb=str(script))
    b.note("running")
    b("pause")
    assert b.note("stopped")["reason"] == "pause"
    b.note("view")
    b("resume")
    stop = b.note("stopped")
    assert stop["reason"] == "exception", stop
    assert stop["text"] == "uncaught exception of type std::runtime_error: too many", stop
    b("stop")
    assert b.note("ended")["code"] is None


def cpp_stops_steps_and_shows_its_variables(d):
    b = Bridge()
    path = native(d, b, [7], args="one")
    stop = b.note("stopped")
    top = stop["frames"][0]
    assert (stop["reason"], top["path"], top["line"]) == ("breakpoint", path, 7), stop
    local = b.note("view")["scopes"][0]["children"]
    assert row(local, "a")["value"] == "0" and row(local, "b")["value"] == "1", local
    b("resume", how="next")
    assert b.note("stopped")["frames"][0]["line"] == 8
    b("resume", how="stepOut")
    assert "main" in b.note("stopped")["frames"][0]["name"]
    main = b("view", frame=0, open=["Locals", SEP.join(["Locals", "numbers"])])
    numbers = row(main["scopes"][0]["children"], "numbers")
    assert [k["value"] for k in numbers["children"][:3]] == ["1", "2", "3"], numbers
    assert b("evaluate", expression="total * 2 + 1")["value"] == "1"
    b("breakpoints", path=path, lines=[])
    b("resume")
    stop = b.note("stopped")
    assert stop["reason"] == "exception" and "too many" in stop["text"], stop
    assert stop["frames"][stop["frame"]]["path"] == path, stop
    family = below(b.child.pid)
    b.child.kill()
    b.child.stdin.close()
    gone(*family)


CHECKS = [only_its_own_processes_are_killed, an_orphan_of_the_program_is_found]
PYTHON = [a_stop_a_step_and_the_variables, an_older_debugpy_runs_a_newer_python,
          conditions_log_points_and_run_to_cursor, an_uncaught_exception_stops_there,
          a_failing_test_stops_where_it_fails, pausing_and_ending_leave_nothing,
          a_dead_bridge_takes_the_program_with_it, a_program_that_reads_input_gets_a_terminal,
          a_flood_is_cut_and_kept_in_order, what_cannot_start_says_why]
NATIVE = [what_does_not_compile_is_not_started, stopping_while_it_compiles_or_waits,
          lldbs_way_of_saying_things_is_understood]
LLDB = [cpp_stops_steps_and_shows_its_variables]


def has_debugpy():
    try:
        return subprocess.run([DEBUGPY, "-c", "import debugpy"], capture_output=True).returncode == 0
    except OSError:
        return False


def main():
    checks = list(CHECKS)
    if has_debugpy():
        checks += PYTHON
    else:
        print(f"skipped: Python, there is no debugpy for {DEBUGPY}")
    if not shutil.which("c++"):
        print("skipped: C++, no compiler")
    elif dap_bridge.developer_mode() is False:
        checks += NATIVE
        print("skipped: C++ under lldb, which macOS would ask your password for. "
              "Once: sudo DevToolsSecurity -enable")
    else:
        checks += NATIVE + LLDB
    wanted, failed = sys.argv[1] if len(sys.argv) > 1 else "", 0
    for check in checks:
        name = check.__name__.replace("_", " ")
        if wanted.replace("_", " ") not in name:
            continue
        began = time.monotonic()
        with tempfile.TemporaryDirectory(prefix="zemacs-debug-") as d:
            try:
                check(Path(d))  # as a user would write it, which on macOS is through a link
                print(f"ok   {name} ({time.monotonic() - began:.1f}s)", flush=True)
            except Exception as e:
                failed += 1
                print(f"FAIL {name}: {type(e).__name__}: {e}", flush=True)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
