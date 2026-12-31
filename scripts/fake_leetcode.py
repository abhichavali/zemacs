"""A stand-in for the LeetCode server `leetcode-mode' talks to, for tests.

    python3 scripts/fake_leetcode.py [PORT [MANY]]      # prints the port it got

Speaks version 1 of the editor protocol (the real server's `/protocol' page) for
a handful of problems, on 127.0.0.1 only. It judges Two Sum
by running the code, in a child with a time limit, so a test can send it a
syntax error or an endless loop; point it at nothing but your own files. The C and
C++ problems, which are the track, it only compiles: what does is accepted. With MANY it
has that many more problems, which are Two Sum under other names: a list as long as the
real one, to look at and to time.

For a test to steer and to read back:
  POST /click/SLUG    what "Open in editor" on the site does
  GET  /seen          every request so far, as [METHOD, PATH, TOKEN-OK, AGENT]
  POST /approve       what Connect on the sign-in page does; /deny, what Refuse does
  POST /token/NEW     change the token, so that the one given out before is refused
  POST /down, /up     refuse everything with a dropped connection, and stop
"""

import json
import re
import subprocess
import sys
import threading
import time
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

STATEMENT = """Given an array of integers `nums` and an integer `target`, return indices of the two numbers such that they add up to `target`.

You may assume that each input would have exactly one solution, and you may not use the same element twice. You can return the answer in any order.

Example 1:

Input: nums = [2,7,11,15], target = 9
Output: [0,1]
Explanation: Because nums[0] + nums[1] == 9, we return [0, 1].

Example 2:

Input: nums = [3,2,4], target = 6
Output: [1,2]

Constraints:

2 <= nums.length <= 10^4
-10^9 <= nums[i] <= 10^9
Only one valid answer exists.

Follow-up: Can you come up with an algorithm that is less than O(n^2) time complexity?"""
STARTER = "class Solution:\n    def twoSum(self, nums: List[int], target: int) -> List[int]:\n        "
SOLUTION = STARTER + """seen = {}
        for i, n in enumerate(nums):
            if target - n in seen:
                return [seen[target - n], i]
            seen[n] = i
"""


TRACK_STATEMENT = """Return the smallest and the largest of `n` numbers through **two pointers**.

## Rules

- `values` holds *at least* one number,
  and is not yours to change
- `2 * 3 * 4` is no emphasis, and neither is 2 * 3 * 4

```c
int lo, hi; // both are set
```

| in | out |
| --- | --- |
| `1 2` | `1 2` |
"""


def problem(id, slug, title, difficulty, tags, filename=None, **more):
    return {"id": id, "slug": slug, "title": title, "difficulty": difficulty, "tags": tags,
            "solved": False, "url": f"http://localhost/p/{slug}", "statement": STATEMENT,
            "examples": [{"input": "nums = [2,7,11,15], target = 9", "expected": "[0, 1]"},
                         {"input": "nums = [3,2,4], target = 6", "expected": "[1, 2]"}],
            "filename": filename or f"{id:04}-{slug}.py",
            "template": f"# leetcode: {slug}\n# {id}. {title} ({difficulty})\n\n{STARTER}\n",
            "starter_code": STARTER, "method": "twoSum", "checker": "unordered", "test_count": 3,
            "language": "python3", **more}


def step(step, slug, title, language, body, builds_on):
    return problem(10000 + step, slug, title, "Easy", ["C++" if language == "cpp" else "C"],
                   f"{10000 + step}-{slug}.{language}", language=language, track="cpp", step=step,
                   concept=f"Idea {step}", builds_on=builds_on, statement=TRACK_STATEMENT,
                   template=f"// leetcode: {slug}\n{body}", starter_code=body, method=slug,
                   interview=[{"q": "Why `const`?", "a": "It is a **promise** to the caller."},
                              {"q": "And `restrict`?", "a": "No aliasing."}])


PROBLEMS = [problem(1, "two-sum", "Two Sum", "Easy", ["Array", "Hash Table"]),
            problem(4, "median-of-two-sorted-arrays", "Median of Two Sorted Arrays", "Hard",
                    ["Array", "Binary Search"]),
            problem(200, "number-of-islands", "Number of Islands", "Medium", ["Graph"]),
            problem(666, "evil", "A name with a path in it", "Easy", [], "../evil.py"),
            step(1, "smallest-and-largest", "Smallest and Largest", "c",
                 "void smallest_and_largest(const int *values, int n, int *lo, int *hi) {\n}\n", []),
            step(2, "owning-buffer", "Owning Buffer", "cpp",
                 "#include <memory>\nclass Buffer { std::unique_ptr<int[]> data; };\n",
                 ["smallest-and-largest"])]
EXPLANATION = """Keep what each number still *needs* in a table, and look there before adding to it.

- Every number is looked at **once**
- `seen[n]` is where `n` was

It takes O(n) time and O(n) space."""


def many(count):
    """COUNT problems with names, topics and difficulties like the real ones."""
    kinds = ("Longest", "Shortest", "Maximum", "Minimum", "Number of", "Valid", "Merge", "Design", "Reverse", "Split")
    what = ("Substring", "Subarray Sum", "Palindrome Partitions", "Binary Tree Paths", "Intervals", "Islands",
            "Linked List", "Matrix Cells", "Increasing Subsequence", "Parentheses", "LRU Cache", "Word Ladder", "Stock Trades")
    more = ("", " II", " III", " in a Circular Array", " With Cooldown", " After Deletions", " Without Repeating Characters After at Most K Replacements")
    topics = ("Array", "String", "Hash Table", "Dynamic Programming", "Math", "Sorting", "Greedy", "Tree", "Graph",
              "Binary Search", "Two Pointers", "Stack", "Heap", "Sliding Window")
    for n in range(count):
        title = f"{kinds[n % 10]} {what[n // 10 % 13]}{more[n // 130 % 7]}"
        yield {**problem(700 + n, f"{title.lower().replace(' ', '-')}-{n}", title, ("Easy", "Medium", "Medium", "Hard")[n * 7 % 4],
                         list(dict.fromkeys(topics[n * k % 14] for k in (1, 3, 5)[:1 + n % 3]))), "solved": n % 9 == 0}


CASES = ["nums = [2,7,11,15], target = 9", "nums = [3,2,4], target = 6", "nums = [3,3], target = 6"]

JUDGE = """
import contextlib, io, json, sys, traceback
from typing import *
code, inputs = json.load(sys.stdin)
def line(e):
    if isinstance(e, SyntaxError): return e.lineno
    return next((f.lineno for f in reversed(traceback.extract_tb(e.__traceback__)) if f.filename == 'solution.py'), None)
def want(nums, target):
    return next(([i, j] for i in range(len(nums)) for j in range(i + 1, len(nums)) if nums[i] + nums[j] == target), None)
env, cases = dict(globals()), []
try:
    exec(compile(code, 'solution.py', 'exec'), env)
except BaseException as e:
    print(json.dumps({'error': ''.join(traceback.format_exception_only(type(e), e)), 'line': line(e), 'cases': []})); sys.exit()
for i, text in enumerate(inputs):
    args, out, c = eval(f'dict({text})'), io.StringIO(), {'index': i, 'input': text, 'error': None, 'line': None, 'actual': None}
    c['expected'] = str(want(**args))
    try:
        with contextlib.redirect_stdout(out):
            c['actual'] = str(env['Solution']().twoSum(**args))
        c['ok'] = c['actual'] == c['expected']
    except Exception as e:
        c.update(ok=False, error=traceback.format_exc(), line=line(e))
    c.update(stdout=out.getvalue(), runtime_ms=0.01)
    cases.append(c)
print(json.dumps({'error': None, 'line': None, 'cases': cases}))
"""

changed = threading.Condition()
state = {"events": [], "seen": [], "runs": [], "down": False, "busy": 1,
         "asked": None, "token": "good-token"}


def compiled(code, language):
    """What the compiler makes of CODE, in the shape JUDGE answers in."""
    out = subprocess.run(["cc", "-x", {"c": "c", "cpp": "c++"}[language], "-std=" + {"c": "c11", "cpp": "c++17"}[language],
                          "-fsyntax-only", "-"], input=code, text=True, capture_output=True)
    at = re.search(r"^<stdin>:(\d+):\d+: error", out.stderr, re.M)
    if out.returncode:
        return {"error": out.stderr, "line": int(at[1]) if at else None, "cases": []}
    return {"error": None, "line": None, "cases": [
        {"index": i, "ok": True, "input": text, "expected": "1", "actual": "1", "stdout": "",
         "error": None, "line": None, "runtime_ms": 0.01} for i, text in enumerate(CASES)]}


def judge(body):
    slug, kind = body["problem"], body["kind"]
    p = next(p for p in PROBLEMS if p["slug"] == slug)
    inputs = body.get("inputs") or (CASES[:2] if kind == "test" else CASES)
    r = {"error": None, "line": None, "cases": []}
    try:
        if p["language"] != "python3":
            r = compiled(body["code"], p["language"])
            r["cases"] = r["cases"][:len(inputs)]
        else:
            out = subprocess.run([sys.executable, "-I", "-c", JUDGE], text=True, capture_output=True,
                                 input=json.dumps([body["code"], inputs]), timeout=2)
            r = json.loads(out.stdout)
        bad = next((c for c in r["cases"] if not c["ok"]), None)
        status = ("error" if r["error"] or (bad and bad["error"]) else
                  "wrong_answer" if bad else "accepted")
        r["error"] = r["error"] or (bad and bad["error"])
        r["line"] = r["line"] or (bad and bad["line"])
    except subprocess.TimeoutExpired:
        bad, status = None, "time_limit"
    passed = sum(c["ok"] for c in r["cases"])
    if status == "accepted" and kind == "submit":
        p["solved"] = True
    result = {"id": len(state["runs"]) + 1, "kind": kind, "status": status, "passed": passed,
              "total": len(inputs), "runtime_ms": 3.2, "error": r["error"], "line": r["line"],
              "cases": r["cases"] if kind == "test" else [bad] if bad else [],
              "problem": {k: p[k] for k in ("id", "slug", "title")}, "new_field": {"ignore": "me"},
              "created_at": "2026-12-22T18:04:05Z", "url": "http://localhost/s/1"}
    state["runs"].append({**result, "code": body["code"]})
    return result


class Server(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def answer(self, status, body, **headers):
        raw = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(raw)))
        for k, v in headers.items():
            self.send_header(k.replace("_", "-"), v)
        self.end_headers()
        self.wfile.write(raw)

    def error(self, status, code, message, **headers):
        self.answer(status, {"error": {"code": code, "message": message}}, **headers)

    def do_POST(self):
        self.serve(json.loads(self.rfile.read(int(self.headers.get("Content-Length") or 0)) or "{}"))

    def do_GET(self):
        self.serve(None)

    def connect(self, part, body):
        if part == []:
            state["asked"] = {"secret": f"s-{time.monotonic_ns()}", "status": "pending"}
            return self.answer(200, {"code": "KTRW-BXCM", "secret": state["asked"]["secret"],
                                     "url": f"http://{self.headers['Host']}/connect/KTRW-BXCM",
                                     "expires_in": 600, "interval": 1})
        asked = state["asked"]
        if not asked or asked["secret"] != body["secret"]:
            return self.answer(200, {"status": "expired"})
        if asked["status"] != "pending":
            state["asked"] = None  # one answer, once
        token = {"token": state["token"]} if asked["status"] == "approved" else {}
        self.answer(200, {"status": asked["status"], **token})

    def serve(self, body):
        at = urllib.parse.urlsplit(self.path)
        q = dict(urllib.parse.parse_qsl(at.query))
        part = at.path.strip("/").split("/")
        if part[0] == "seen":
            return self.answer(200, state["seen"])
        if part[0] in ("up", "down"):
            with changed:
                state["down"] = part[0] == "down"
                changed.notify_all()
            return self.answer(200, {})
        if part[0] == "token":
            state["token"] = part[1]
            return self.answer(200, {})
        if part[0] in ("approve", "deny"):
            state["asked"]["status"] = {"approve": "approved", "deny": "denied"}[part[0]]
            return self.answer(200, {})
        if part[0] == "click":
            with changed:
                p = next(p for p in PROBLEMS if p["slug"] == part[1])
                state["events"].append({"type": "open", "id": len(state["events"]) + 1,
                                        "data": {k: p[k] for k in ("id", "slug", "title")}})
                changed.notify_all()
            return self.answer(200, {})
        if state["down"]:
            self.close_connection = True
            return self.connection.close()
        known = self.headers.get("Authorization") == f"Bearer {state['token']}"
        state["seen"].append([self.command, self.path, known, self.headers.get("User-Agent")])
        if part[0] == "moved":  # a base address that sends you elsewhere
            return self.answer(302, {}, Location=f"http://{self.headers['Host']}/api/v1/me")
        if (self.headers.get("User-Agent") or "").startswith("Python-urllib"):
            return self.answer(403, "error code: 1010")
        if part[:2] != ["api", "v1"]:
            return self.error(404, "not_found", "No such page.")
        if part == ["api", "v1"]:  # needs no token
            return self.answer(200, {"version": 1, "languages": ["python3", "c", "cpp"], "tracks": [
                {"track": "cpp", "title": "C and C++", "problems": 2}]})
        if part[2:3] == ["connect"]:
            return self.connect(part[3:], body)
        if not known:
            return self.error(401, "unauthorized", "The token is missing or wrong.")
        part = part[2:]
        if part == ["me"]:
            return self.answer(200, {"ok": True, "editors": []})
        if part == ["problems"]:
            keep = ("id", "slug", "title", "difficulty", "tags", "solved", "url", "track", "step", "concept")
            found = [p for p in PROBLEMS if q.get("track") in (None, p.get("track", "leetcode"))
                     and q.get("solved") in (None, str(p["solved"]).lower())]
            return self.answer(200, {"total": len(found), "items": [
                {k: p[k] for k in keep if k in p} for p in found[:int(q.get("limit", 50))]]})
        if part == ["random"]:
            return self.answer(200, next(p for p in PROBLEMS if not p["solved"] and "track" not in p))
        if part[0] == "problems":
            p = next((p for p in PROBLEMS if part[1] in (p["slug"], str(p["id"]))), None)
            if p is None:
                return self.error(404, "not_found", f"There is no problem named {part[1]}.")
            return self.answer(200, {"code": SOLUTION, "explanation": EXPLANATION} if part[2:] == ["solution"] else p)
        if part == ["submissions"] and body is not None:
            if state["busy"]:  # the first run finds the judge occupied, once
                state["busy"] -= 1
                return self.error(503, "busy", "The judge is occupied.", Retry_After="1")
            return self.answer(200, judge(body))
        if part == ["submissions"]:
            mine = [r for r in state["runs"] if r["problem"]["slug"] == q["problem"]]
            return self.answer(200, {"total": len(mine), "items": [
                {k: v for k, v in r.items() if k not in ("cases", "code")} for r in mine[::-1]]})
        if part[0] == "submissions":
            return self.answer(200, state["runs"][int(part[1]) - 1])
        if part == ["events"]:
            with changed:
                after = int(q.get("after", len(state["events"])))
                changed.wait_for(lambda: len(state["events"]) > after or state["down"],
                                 float(q.get("wait", 0)))
                if state["down"]:
                    self.close_connection = True
                    return self.connection.close()
                return self.answer(200, {"cursor": len(state["events"]),
                                         "events": state["events"][after:]})
        self.error(404, "not_found", "No such page.")


if __name__ == "__main__":
    PROBLEMS += many(int(sys.argv[2]) if len(sys.argv) > 2 else 0)
    server = ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1]) if len(sys.argv) > 1 else 0), Server)
    server.daemon_threads = True
    print(server.server_port, flush=True)
    server.serve_forever()
