"""`runtime/leetcode_bridge.py' against `scripts/fake_leetcode.py'.

    python3 scripts/test_leetcode.py

What is pinned is what a mistake would cost most: the token goes only where the
user said and is kept 0600, a solution file is never written over or outside its
folder, a busy judge is waited for, a track is gone through in its order, and the
"Open in editor" poll survives the network going away. The mode on top is `crates/lisp/tests/leetcode_mode.rs'.
Standard library only; takes about ten seconds, most of it backing off.
"""

import json
import os
import queue
import stat
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


# A server answering `sign_in' with a page that is not its own.
ELSEWHERE = """
import sys; sys.path.insert(0, sys.argv[1]); sys.dont_write_bytecode = True
import leetcode_bridge as b
for url in ("https://evil.example/x", "https://good.example.evil.example/", "file:///etc/passwd",
            "https://good.example@evil.example/", "https://good.example/a b"):
    b.http = lambda *a, **k: {"url": url, "code": "C", "secret": "s"}
    try:
        b.sign_in({"url": "https://good.example/"}); print("opened", url)
    except b.Refusal:
        print("refused")
"""


class Bridge:
    def __init__(self):
        self.child = subprocess.Popen([sys.executable, ROOT / "runtime/leetcode_bridge.py"],
                                      stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.next, self.answers, self.notes = 0, {}, queue.Queue()
        self.arrived = threading.Condition()
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        while line := self.child.stdout.readline():
            size = int(line.split(b":")[1])
            self.child.stdout.readline()
            msg = json.loads(self.child.stdout.read(size))
            if "id" not in msg:
                self.notes.put(msg)
                continue
            with self.arrived:
                self.answers[msg["id"]] = msg
                self.arrived.notify_all()

    def __call__(self, method, **params):
        self.next += 1
        n = self.next
        body = json.dumps({"jsonrpc": "2.0", "id": n, "method": method, "params": params}).encode()
        self.child.stdin.write(b"Content-Length: %d\r\n\r\n%s" % (len(body), body))
        self.child.stdin.flush()
        with self.arrived:
            assert self.arrived.wait_for(lambda: n in self.answers, 30), f"no answer to {method}"
        return self.answers.pop(n)


def main():
    fake = subprocess.Popen([sys.executable, ROOT / "scripts/fake_leetcode.py"],
                            stdout=subprocess.PIPE, text=True)
    bridge = Bridge()
    try:
        url = f"http://localhost:{fake.stdout.readline().strip()}"

        def site(path, data=b""):
            return json.load(urllib.request.urlopen(f"{url}/{path}", data=data))

        with tempfile.TemporaryDirectory() as tmp:
            token_file, folder = f"{tmp}/dir/token", f"{tmp}/solutions"
            p = {"url": url, "token_file": token_file, "folder": folder}
            code = lambda r: r["error"]["code"]

            # Signing in: a page of the server's own, one click, and the token is
            # kept where only the user can read it.
            assert code(bridge("problems", **p)) == -32001
            page = bridge("sign_in", **p)["result"]
            assert page == {"url": f"{url}/connect/KTRW-BXCM", "code": "KTRW-BXCM"}, page
            threading.Timer(1.5, site, ["approve"]).start()
            assert bridge("wait_for_sign_in", **p)["result"] is True
            assert open(token_file).read() == "good-token"
            assert stat.S_IMODE(os.stat(token_file).st_mode) == 0o600
            assert os.listdir(f"{tmp}/dir") == ["token"], "a temporary copy was left behind"

            # Refused in the browser, cancelled in the editor, and a page elsewhere.
            bridge("sign_in", **p)
            site("deny")
            assert "refused in the browser" in bridge("wait_for_sign_in", **p)["error"]["message"]
            bridge("sign_in", **p)
            threading.Timer(0.3, bridge, ["cancel_sign_in"], p).start()
            assert bridge("wait_for_sign_in", **p)["result"] is False
            assert bridge("wait_for_sign_in", **p)["result"] is False, "nothing to wait for"
            sent = subprocess.run([sys.executable, "-c", ELSEWHERE, str(ROOT / "runtime")],
                                  capture_output=True, text=True)
            assert sent.stdout.split() == ["refused"] * 5, sent.stdout + sent.stderr

            # A token that stops working is forgotten, and that is the sign to sign in.
            site("token/other-token")
            assert code(bridge("problems", **p)) == -32001 and not os.path.exists(token_file)
            site("token/good-token")
            Path(token_file).write_text("good-token\n")

            # It goes to the address given: over https, and not where that points.
            for bad in ("http://example.com", "ftp://localhost", "localhost:1", ""):
                assert "https" in bridge("problems", **{**p, "url": bad})["error"]["message"]
            before = len(site("seen", None))
            assert "*leetcode-url*" in bridge("problems", **{**p, "url": url + "/moved"})["error"]["message"]
            assert len(site("seen", None)) == before + 1, "a redirect was followed"

            rows = bridge("problems", **p)["result"]["rows"].split("\n")
            assert rows[0].split() == ["1", "Two", "Sum", "Easy", "Array,", "Hash", "Table"], rows[0]

            # The page's rows: a cell each for what `leetcode.lisp' names, and the topics.
            page = bridge("browse", **p)["result"]
            assert page["rows"].split("\n")[0].split("\t") == ["", "1", "Two Sum", "Easy", "Array, Hash Table",
                                                             "two-sum", "", "", ""], page["rows"]
            assert page["tags"][0] == "Array" and page["total"] == 6, page
            assert page["solved"] == [["Easy", 0, 4], ["Medium", 0, 1], ["Hard", 0, 1]], page

            # A solution file is made once, in its folder, under a plain name.
            path = bridge("open_problem", problem="two-sum", **p)["result"]["path"]
            assert path == f"{folder}/0001-two-sum.py"
            assert open(path).readline() == "# leetcode: two-sum\n"
            Path(path).write_text("# leetcode: two-sum\nmine\n")
            assert bridge("open_problem", problem=1, **p)["result"]["path"] == path
            assert Path(path).read_text().endswith("mine\n"), "an existing solution was written over"
            assert "evil.py" in bridge("open_problem", problem="evil", **p)["error"]["message"]
            assert os.listdir(folder) == ["0001-two-sum.py"] and "evil.py" not in os.listdir(tmp)
            assert "no problem named two-summ" in bridge("open_problem", problem="two-summ", **p)["error"]["message"]

            # The judge is busy the first time it is asked, and waited for.
            good = bridge("solution", problem="two-sum", **p)["result"]["code"]
            ran = bridge("run", problem="two-sum", kind="submit", code=good, **p)["result"]
            assert (ran["status"], ran["passed"], ran["total"]) == ("accepted", 3, 3), ran
            assert "✓" in bridge("problems", **p)["result"]["rows"].split("\n")[0]
            page = bridge("browse", **p)["result"]
            assert page["rows"].startswith("solved\t1\t") and page["solved"][0] == ["Easy", 1, 4], page

            # The one after it in the list, and nothing past either end.
            beside = lambda slug, by: (bridge("neighbour", problem=slug, by=by, **p)["result"] or {}).get("path")
            assert beside("two-sum", 1) == f"{folder}/0004-median-of-two-sorted-arrays.py"
            assert beside("two-sum", -1) is None and beside("owning-buffer", 1) is None
            assert beside("owning-buffer", -1) == f"{folder}/10001-smallest-and-largest.c"
            os.remove(f"{folder}/10001-smallest-and-largest.c")
            assert "\nstarted\t4\t" in bridge("browse", **p)["result"]["rows"], "a file of yours is a start"

            # A track: its problems are found by its name and come in their order, in
            # their own language; what is solved is passed over, and its end is said.
            assert bridge("tracks", **p)["result"][0]["title"] == "C and C++"
            track = bridge("track_list", **p)["result"][0]
            assert (track["solved"], track["problems"], track["next"]["step"]) == (0, 2, 1), track
            row = next(r for r in bridge("problems", **p)["result"]["rows"].split("\n") if "Owning" in r)
            assert "cpp 2 · Idea 2 · C++" in row, row
            first = bridge("next_problem", track="cpp", **p)["result"]
            assert first["path"] == f"{folder}/10001-smallest-and-largest.c", first["path"]
            code = open(first["path"]).read()
            assert code.startswith("// leetcode: smallest-and-largest\n")
            ran = bridge("run", problem="smallest-and-largest", kind="test", code=code + "int x = ;\n", **p)["result"]
            assert (ran["status"], ran["line"], ran["cases"]) == ("error", 4, []), ran
            for step in ("10001-smallest-and-largest.c", "10002-owning-buffer.cpp"):
                step_at = bridge("next_problem", track="cpp", **p)["result"]
                assert os.path.basename(step_at["path"]) == step, step_at["path"]
                ran = bridge("run", problem=step_at["problem"]["slug"], kind="submit",
                             code=open(step_at["path"]).read(), **p)["result"]
                assert ran["status"] == "accepted", ran
            assert bridge("next_problem", track="cpp", **p)["result"] is None

            # The poll: a click arrives, the network goes and comes back, another does.
            bridge("listen", on=True, **p)
            time.sleep(0.5)
            site("click/two-sum")
            assert bridge.notes.get(timeout=2)["params"] == {"problem": "two-sum"}
            site("down")
            time.sleep(1)
            assert "error" in bridge("problems", **{**p, "url": url + "/"})
            site("up")
            site("click/number-of-islands")
            assert bridge.notes.get(timeout=8)["params"] == {"problem": "number-of-islands"}
            # Refused, it stops without a word, until the editor has signed in again.
            Path(token_file).write_text("stale")
            site("click/two-sum")  # ends the request being held, so the next one is refused
            assert bridge.notes.get(timeout=2)["method"] == "leetcode/open"
            time.sleep(0.5)
            polls = len(site("seen", None))
            site("click/two-sum")
            time.sleep(1.5)
            assert len(site("seen", None)) == polls and bridge.notes.empty()
            Path(token_file).write_text("good-token")
            bridge("listen", on=True, **p)
            time.sleep(0.5)
            site("click/two-sum")
            assert bridge.notes.get(timeout=2)["method"] == "leetcode/open"

            assert all(agent == "leetcode-zemacs/1.0" for *_, agent in site("seen", None))
        bridge.child.stdin.close()
        assert bridge.child.wait(timeout=5) == 0, "the child outlived the editor"
        print("ok")
    finally:
        bridge.child.kill()
        fake.kill()


if __name__ == "__main__":
    main()
