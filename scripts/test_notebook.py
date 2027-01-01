"""`runtime/jupyter_bridge.py' against a stand-in Jupyter server, `fake_jupyter.py'.

    python3 scripts/test_notebook.py [part of a check's name]

The bridge is the child behind `notebook-mode', and this drives it as the editor does:
cells run in the order they were asked for, what they print arrives while they print it,
and each says how it stands and how long it took. A traceback, a picture and a table of
pandas' are told apart from text. Standard library only; some seconds. Files in and out,
and the mode on top, are pinned by `crates/lisp/tests/notebook_mode.rs'.
"""

import json
import queue
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.dont_write_bytecode = True
sys.path[:0] = [str(ROOT / "runtime"), str(ROOT / "scripts")]
import fake_jupyter  # noqa: E402
import jupyter_bridge  # noqa: E402

FRAME = '''<div><style scoped>.dataframe { color: red }</style>
<table border="1" class="dataframe"><thead>
<tr style="text-align: right;"><th></th><th>city</th><th>people</th></tr></thead>
<tbody><tr><th>0</th><td>Oslo &amp; Ski</td><td>709037</td></tr>
<tr><th>1</th><td>Bergen</td><td>291940</td></tr></tbody></table>
<p>2 rows × 2 columns</p></div>'''


class Bridge:
    """The bridge as a child, with one kernel, and what it has said."""

    def __init__(self, url):
        self.child = subprocess.Popen([sys.executable, str(ROOT / "runtime/jupyter_bridge.py")],
                                      stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.next, self.answers, self.notes = 0, queue.Queue(), queue.Queue()
        threading.Thread(target=self.read, daemon=True).start()
        self("attach", key="1", url=url, token=None, spec="python3")

    def read(self):
        f = self.child.stdout
        while line := f.readline():
            size = int(line.split(b":")[1])
            f.readline()
            msg = json.loads(f.read(size))
            (self.answers if "id" in msg else self.notes).put(msg)

    def __call__(self, method, **params):
        self.next += 1
        body = json.dumps({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params}).encode()
        self.child.stdin.write(b"Content-Length: %d\r\n\r\n%s" % (len(body), body))
        self.child.stdin.flush()
        answer = self.answers.get(timeout=20)
        assert "error" not in answer, answer
        return answer["result"]

    def run(self, cell, code):
        self("execute", key="1", cell=cell, code=code)

    def until(self, done, timeout=20):
        """Everything said up to and with the first note DONE is true of."""
        notes, end = [], time.monotonic() + timeout
        while True:
            try:
                msg = self.notes.get(timeout=max(0, end - time.monotonic()))
            except queue.Empty:
                raise AssertionError(f"never said it; the last were {notes[-5:]}")
            notes.append((msg["method"].split("/")[1], msg["params"]))
            if done(*notes[-1]):
                return notes

    def over(self, cell):
        """How the run of CELL ended."""
        return self.until(lambda what, p: what == "output" and p["cell"] == cell and p["done"])[-1][1]


def a_cell_says_when_it_starts_how_long_it_has_been_and_how_it_went(b):
    b.run("slow", "import time\nprint('on')\ntime.sleep(1.3)")
    b.run("next", "1 + 1")
    notes = b.until(lambda what, p: what == "output" and p["cell"] == "next" and p["done"])
    slow = [p for _, p in notes if p["cell"] == "slow"]
    assert slow[0]["state"] == "running" and not slow[0]["done"], slow[0]
    ticks = [p["took"] for what, p in notes if what == "tick"]
    assert len(ticks) == 1 and 1 <= ticks[0] < 1.3, ticks
    end = [p for p in slow if p.get("done")][0]
    assert end["state"] == "done" and 1.3 <= end["took"] < 3, end
    # The one that waited is not counted as running while it did.
    assert notes.index(("output", end)) < min(i for i, (_, p) in enumerate(notes) if p["cell"] == "next")
    last = notes[-1][1]
    assert last["state"] == "done" and last["took"] < 1 and last["display"] == [["text", "2"]], last


def after_an_error_what_was_waiting_is_skipped(b):
    b.run("bad", "import time\ntime.sleep(0.3)\n\ndef f(x):\n    return x / 0\n\nf(1)")
    b.run("waiting", "print('no')")
    bad, waiting = b.over("bad"), b.over("waiting")
    assert bad["state"] == "failed"
    [[kind, text, name]] = bad["display"]
    assert (kind, name) == ("traceback", "ZeroDivisionError"), bad["display"]
    assert "----> 5     return x / 0" in text and text.endswith("ZeroDivisionError: division by zero"), text
    assert waiting["state"] == "skipped" and waiting["took"] is None and waiting["display"] == [], waiting
    b.run("after", "print('yes')")
    assert b.over("after")["display"] == [["text", "yes"]]


def what_pandas_shows_is_a_table_and_other_html_is_its_text(b):
    b.run("frame", f"class F:\n def __repr__(self): return 'F'\n def _repr_html_(self): return {FRAME!r}\nF()")
    [[kind, text, table]] = b.over("frame")["display"]
    assert (kind, text) == ("table", "F")
    assert table == {"head": [["", "city", "people"]], "foot": "2 rows × 2 columns",
                     "rows": [["0", "Oslo & Ski", "709037"], ["1", "Bergen", "291940"]]}, table
    b.run("html", "class G:\n def __repr__(self): return 'G'\n def _repr_html_(self): return '<b>G</b>'\nG()")
    assert b.over("html")["display"] == [["text", "G"]]


def a_heading_over_several_columns_keeps_them_in_line(_):
    got = jupyter_bridge.table('<table class="dataframe"><thead><tr><th></th><th colspan="2">a</th></tr>'
                               '</thead><tbody><tr><th>x</th><td>1</td><td>2</td></tr></tbody></table>')
    assert got == {"head": [["", "a", ""]], "rows": [["x", "1", "2"]], "foot": ""}, got
    assert jupyter_bridge.table('<table class="dataframe"></table>') is None


def a_cell_over_several_rows_leaves_the_others_in_their_columns(_):
    """What pandas writes for an index of two levels, and one that is at the end."""
    cells = ('<tr><th rowspan="2">a</th><th>x</th><td>1</td></tr><tr><th>y</th><td>2</td></tr>'
             '<tr><th>b</th><th>x</th><td rowspan="2">3</td></tr><tr><th>c</th><th>z</th></tr>')
    got = jupyter_bridge.table(f'<table class="dataframe"><tbody>{cells}</tbody></table>')
    assert got["rows"] == [["a", "x", "1"], ["", "y", "2"], ["b", "x", "3"], ["c", "z", ""]], got


def an_interrupt_and_a_restart_end_what_is_running(b):
    b.run("long", "import time\ntime.sleep(30)")
    b.until(lambda what, p: what == "tick")
    b("interrupt", key="1")
    end = b.over("long")
    assert end["state"] == "failed" and end["display"][0][2] == "KeyboardInterrupt", end
    b.run("long", "time.sleep(30)")
    b.until(lambda what, p: what == "tick")
    b("restart", key="1")
    # Nothing counts the seconds of a run that is gone.
    time.sleep(1.5)
    while not b.notes.empty():
        b.notes.get()
    time.sleep(1.2)
    assert b.notes.empty(), b.notes.get()
    b.run("new", "print('fresh')")
    assert b.over("new")["count"] == 1


if __name__ == "__main__":
    server, url = fake_jupyter.start()
    part = sys.argv[1] if len(sys.argv) > 1 else ""
    bridge = Bridge(url)
    try:
        for check in (a_cell_says_when_it_starts_how_long_it_has_been_and_how_it_went,
                      after_an_error_what_was_waiting_is_skipped,
                      what_pandas_shows_is_a_table_and_other_html_is_its_text,
                      a_heading_over_several_columns_keeps_them_in_line,
                      an_interrupt_and_a_restart_end_what_is_running):
            if part in check.__name__:
                began = time.monotonic()
                check(bridge)
                print(f"ok   {check.__name__.replace('_', ' ')} ({time.monotonic() - began:.1f}s)", flush=True)
    finally:
        bridge.child.stdin.close()
        bridge.child.wait(timeout=10)
        server.shutdown()
