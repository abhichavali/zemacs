"""The child behind leetcode-mode: one LeetCode server's editor protocol.

JSON-RPC 2.0 on stdin/stdout, Content-Length framed, exactly as
`runtime/rpc.lisp' speaks it and as `jupyter_bridge.py' does. Standard library
only, for that file's reason: the editor runs this with whatever `python3' is on
PATH. The protocol is the server's own `/protocol' page, version 1.

It is a child and not Lisp because of the waiting. A run takes up to a minute
and the event poll never ends, and the Lisp image evaluates one form at a time.

Three rules live here rather than in Lisp, so there is one place to check them:

- *The token.* Read from its file for each request and sent only to the address
  the user configured, over HTTPS (or plain HTTP to this machine). Redirects are
  not followed, because urllib would take the header along to wherever they
  point. The user never sees it: a click in the browser brings it (`sign_in').
- *File names.* `open' creates a file only for a plain name, only in the
  solutions folder, and never over one that is there: it is someone's work.
- *Everything the server says is text.* It is passed on as JSON strings and
  nothing here or in `leetcode.lisp' evaluates it.
"""

import collections
import json
import os
import re
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request

AGENT = "leetcode-zemacs/1.0"
CLIENT = "zemacs"
UNAUTHORIZED = -32001  # `leetcode.lisp' signs in when it sees this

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
    """The next message, or None when the editor is gone."""
    length = 0
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        if not line.strip():
            break
        name, _, value = line.decode("latin-1").partition(":")
        if name.lower() == "content-length":
            length = int(value)
    body = sys.stdin.buffer.read(length)
    return json.loads(body) if len(body) == length else None


class Refusal(Exception):
    """Something to tell the user as it is, without a Python type in front."""

    def __init__(self, text, code=-32000, status=None):
        super().__init__(text)
        self.code = code
        self.status = status  # the HTTP status, or None when no answer came


# --- the server ---------------------------------------------------------------


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_):
        return None  # and urllib raises the 3xx as an HTTPError


_opener = urllib.request.build_opener(NoRedirect)


def base(p):
    url = p["url"].rstrip("/")
    at = urllib.parse.urlsplit(url)
    local = at.scheme == "http" and at.hostname in ("localhost", "127.0.0.1", "::1")
    if not at.hostname or not (at.scheme == "https" or local):
        raise Refusal(f"{url} is not an https:// address, and the token goes nowhere else")
    return url


def stored_token(p):
    """The token `wait_for_sign_in' kept, or `$LC_TOKEN' for a script that has no
    browser. In that order: a refused variable cannot be forgotten, and going first
    it would be refused again after every sign-in."""
    try:
        with open(p["token_file"], encoding="utf-8") as f:
            token = f.read().strip()
    except FileNotFoundError:
        token = ""
    token = token or os.environ.get("LC_TOKEN", "").strip()
    # Anything else in a header is an error with the header, and so the token, in it.
    return token if re.fullmatch(r"[\x21-\x7e]+", token) else ""


def forget_token(p, token):
    """Drop the stored token the server refused, unless a newer one is there."""
    if token and stored_token(p) == token:
        try:
            os.remove(p["token_file"])
        except FileNotFoundError:
            pass


def said(error):
    """What an HTTP error's body says, in the server's words when it has any."""
    raw = error.read().decode("utf-8", "replace")
    try:
        return str(json.loads(raw)["error"]["message"])
    except (ValueError, KeyError, TypeError):
        return f"HTTP {error.code} {raw.strip()[:200]}".strip()


def http(p, path, query=None, body=None, timeout=20, token=None):
    """One request, answered. TOKEN is the stored one unless given; "" sends none,
    for the two requests that are made in order to get one."""
    url = f"{base(p)}/api/v1/{path}".rstrip("/")
    if query:
        url += "?" + urllib.parse.urlencode(query)
    headers = {"User-Agent": AGENT, "Accept": "application/json"}
    if token is None:
        token = stored_token(p)
        if not token:
            raise Refusal("not connected yet", UNAUTHORIZED)
    if token:
        headers["Authorization"] = f"Bearer {token}"
    data = None
    if body is not None:
        data = json.dumps(body).encode()
        headers["Content-Type"] = "application/json"
    give_up = time.monotonic() + 60
    while True:
        try:
            with _opener.open(urllib.request.Request(url, data, headers), timeout=timeout) as r:
                return json.loads(r.read())
        except urllib.error.HTTPError as e:
            if e.code == 401 and token:
                forget_token(p, token)
                raise Refusal("the server refused the token", UNAUTHORIZED)
            if 300 <= e.code < 400:
                raise Refusal(f"the server points to {e.headers.get('Location')}; "
                              "set *leetcode-url* to that address if it is yours")
            wait = e.headers.get("Retry-After") or "2"
            wait = min(int(wait), 30) if wait.isdigit() else 2
            if e.code != 503 or time.monotonic() + wait > give_up:
                raise Refusal(said(e), status=e.code)
            time.sleep(wait)
        except ValueError:
            raise Refusal(f"{base(p)} did not answer in JSON")
        except TimeoutError:
            raise Refusal(f"no answer from {base(p)} in {timeout} seconds")
        except OSError as e:  # URLError is one, and so is a reset connection
            raise Refusal(f"cannot reach {base(p)}: {getattr(e, 'reason', e)}")


def problem_path(problem):
    return "problems/" + urllib.parse.quote(str(problem), safe="")


# --- what the editor asks for -------------------------------------------------


_asked = {}  # the sign-in waiting for a click in the browser, if there is one


def sign_in(p):
    """Ask to be let in. Answers the page to click Connect on, and its code."""
    asked = http(p, "connect", body={"client": CLIENT}, token="")
    # It is about to be handed to the desktop, which opens whatever it is given.
    if not re.fullmatch(re.escape(base(p)) + r"/[\x21-\x7e]*", str(asked["url"])):
        raise Refusal("the server sent a sign-in page that is not its own, so it was not opened")
    _asked.clear()
    _asked.update(secret=asked["secret"], every=min(max(asked.get("interval", 2), 1), 30),
                  until=time.monotonic() + min(asked.get("expires_in", 600), 3600))
    return {"url": asked["url"], "code": str(asked["code"])}


def wait_for_sign_in(p):
    """Wait for the click and keep the token it brings. True once it is kept, False
    when the wait was cancelled or a newer one took its place."""
    asked, late = dict(_asked), 0
    if not asked:
        return False  # cancelled before the wait began
    while time.monotonic() < asked["until"]:
        time.sleep(asked["every"] + late)
        if _asked.get("secret") != asked["secret"]:
            return False
        try:
            answer = http(p, "connect/status", body={"secret": asked["secret"]}, token="")
        except Refusal as e:
            if e.status:
                raise
            late = min(late * 2 or 2, 30)  # no network, which is no answer
            continue
        late = 0
        if _asked.get("secret") != asked["secret"]:
            return False
        if answer["status"] == "approved":
            _asked.clear()
            keep_token(p, answer["token"])
            return True
        if answer["status"] == "denied":
            raise Refusal("access was refused in the browser")
        if answer["status"] == "expired":
            break
    raise Refusal("nobody clicked Connect in time — SPC L c to start again")


def cancel_sign_in(p):
    _asked.clear()
    return True


def keep_token(p, token):
    try:
        http(p, "me", token=token)
    except Refusal as e:
        # Without this code the editor would open the browser again, for ever.
        raise Refusal(f"signed in, but {e}")
    path = p["token_file"]
    os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
    # Written beside it and renamed over it: 0600 from the first byte, even
    # where an older file with wider permissions is in the way.
    part = f"{path}.{os.getpid()}"
    with open(os.open(part, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w") as f:
        f.write(token)
    os.replace(part, path)


_list = {}  # url -> the problems, as the server sent them


def fetch_list(p):
    _list[p["url"]] = http(p, "problems", {"limit": 3000}, timeout=40)["items"]


def refresh_list(p):
    try:
        fetch_list(p)
    except Exception:
        pass  # the list from before is still a list


def row(item):
    tags = ", ".join(item.get("tags") or [])
    if item.get("track"):  # typing `jax' or `cpp' is how a track is listed, in its order
        tags = f"{item['track']} {item.get('step')} · {item.get('concept')} · {tags}"
    return (f"{item['id']:>5}  {item['title']:<38}  {item['difficulty']:<6}  "
            f"{'✓' if item.get('solved') else ' '}  {tags}").replace("\n", " ").rstrip()


def problems(p):
    """The picker's rows, as the one string the editor's picker takes. The whole
    list is fetched once; after that the answer is at once, and a fresh copy is
    fetched behind it for next time."""
    if p["url"] in _list:
        threading.Thread(target=refresh_list, args=(p,), daemon=True).start()
    else:
        fetch_list(p)
    return {"rows": "\n".join(map(row, _list[p["url"]]))}


def started(p):
    """The problems with a solution file in the folder: 0001-two-sum.py is two-sum's."""
    try:
        names = os.listdir(os.path.expanduser(p["folder"]))
    except OSError:
        return set()
    return {name.rsplit(".", 1)[0].partition("-")[2] for name in names}


def cells(item, begun):
    """One row of the page: the cells are what `*lc-columns*' in leetcode.lisp says."""
    state = ("solved" if item.get("solved") else
             "started" if item.get("tried") or item["slug"] in begun else "")
    return "\t".join(re.sub(r"\s+", " ", str(cell or "")) for cell in (
        state, item["id"], item["title"], item["difficulty"], ", ".join(item.get("tags") or []),
        item["slug"], item.get("track"), item.get("step"), item.get("concept")))


def browse(p):
    """The page's rows, the tags there are, most used first, and how many problems of
    each difficulty are solved. The list is kept as `problems' keeps it; `fresh' asks
    the server for it again."""
    if p["url"] not in _list or p.get("fresh"):
        fetch_list(p)
    else:
        threading.Thread(target=refresh_list, args=(p,), daemon=True).start()
    items, begun = _list[p["url"]], started(p)
    solved = {}
    for item in items:
        count = solved.setdefault(item["difficulty"], [0, 0])
        count[0] += bool(item.get("solved"))
        count[1] += 1
    tags = collections.Counter(tag for item in items for tag in item.get("tags") or [])
    return {"rows": "\n".join(cells(item, begun) for item in items), "total": len(items),
            "tags": [tag for tag, _ in tags.most_common()],
            "solved": [[name, *solved[name]] for name in ("Easy", "Medium", "Hard") if name in solved]}


def neighbour(p):
    """The problem after this one, or with `by' -1 the one before, in the order of the
    list; a track's in its own. None at either end."""
    if p["url"] not in _list:
        fetch_list(p)
    items = _list[p["url"]]
    here = next((item for item in items if item["slug"] == p["problem"]), None)
    if here is None:
        return None
    row = [item for item in items if item.get("track") == here.get("track")]
    if here.get("track"):
        row.sort(key=lambda item: item.get("step") or 0)
    at = row.index(here) + int(p["by"])
    return open_problem({**p, "problem": row[at]["slug"]}) if 0 <= at < len(row) else None


def in_folder(p, problem):
    """PROBLEM with the path of its solution file, which is there afterwards."""
    name = problem.get("filename")
    if not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9_-][A-Za-z0-9._-]*", name):
        raise Refusal(f"the server suggested {name!r} as a file name, so nothing was opened")
    folder = os.path.expanduser(p["folder"])
    os.makedirs(folder, exist_ok=True)
    path = os.path.join(folder, name)
    try:
        with open(path, "x", encoding="utf-8") as f:
            f.write(problem["template"])
    except FileExistsError:
        pass
    return {"problem": problem, "path": path}


def open_problem(p):
    return in_folder(p, http(p, problem_path(p["problem"])))


def random_problem(p):
    return in_folder(p, http(p, "random", {"solved": "false"}))


def tracks(p):
    """The ordered courses the server has, [] from one that is older than them."""
    return http(p, "").get("tracks") or []


def track_list(p):
    """The tracks with how far along each is: how many are solved, and the first that
    is not, which is what `next_problem' opens."""
    found = tracks(p)
    if found and p["url"] not in _list:
        fetch_list(p)
    out = []
    for track in found:
        steps = [item for item in _list[p["url"]] if item.get("track") == track["track"]]
        left = sorted((item for item in steps if not item.get("solved")),
                      key=lambda item: item.get("step") or 0)
        out.append({**track, "problems": len(steps) or track.get("problems") or 0,
                    "solved": len(steps) - len(left), "next": left[0] if left else None})
    return out


def next_problem(p):
    """The first problem of a track that is not solved, or None at its end."""
    left = http(p, "problems", {"track": p["track"], "solved": "false", "limit": 1})["items"]
    return in_folder(p, http(p, problem_path(left[0]["slug"]))) if left else None


def read_problem(p):
    return http(p, problem_path(p["problem"]))


def run(p):
    # No `language': a problem has one, and the server knows it.
    body = {k: p[k] for k in ("problem", "kind", "code", "inputs") if p.get(k)}
    result = http(p, "submissions", body=body, timeout=60)
    if p["kind"] == "submit" and result.get("status") == "accepted":
        for item in _list.get(p["url"], []):
            if item["slug"] == p["problem"]:
                item["solved"] = True
    return result


def solution(p):
    return http(p, problem_path(p["problem"]) + "/solution")


def history(p):
    return http(p, "submissions", {"problem": p["problem"], "limit": 50})


def submission(p):
    return http(p, f"submissions/{int(p['id'])}")


# --- listening for "Open in editor" -------------------------------------------

_listening = {"to": None, "thread": None}
_listening_lock = threading.Lock()


def listen(p):
    """Start or stop the poll. Asking twice is asking once."""
    with _listening_lock:
        _listening["to"] = p if p.get("on") else None
        if p.get("on") and _listening["thread"] is None:
            _listening["thread"] = threading.Thread(target=poll, daemon=True)
            _listening["thread"].start()
    return True


def poll():
    cursor, delay = None, 2
    while True:
        with _listening_lock:
            p = _listening["to"]
            if p is None:
                _listening["thread"] = None
                return
        started = time.monotonic()
        try:
            first = cursor is None
            if first:
                answer = http(p, "events", {"client": CLIENT})
            else:
                answer = http(p, "events", {"client": CLIENT, "after": cursor, "wait": 25},
                              timeout=40)
            cursor, delay = answer["cursor"], 2
            events = answer.get("events") or []
            # Switched off while the server was holding the request: the click
            # is not ours any more.
            for event in events if _listening["to"] else []:
                if event.get("type") == "open":
                    notify("leetcode/open", {"problem": str(event["data"]["slug"])})
            if not first and not events and time.monotonic() - started < 1:
                time.sleep(1)  # a server that does not hold is not to be hammered
        except Exception as e:
            if getattr(e, "code", None) == UNAUTHORIZED:
                # Nothing is said: this runs behind whatever you are doing. The
                # next command signs in, and then the editor asks to listen again.
                with _listening_lock:
                    _listening["thread"] = _listening["to"] = None
                return
            time.sleep(delay)
            delay = min(delay * 2, 60)


METHODS = {f.__name__: f for f in (sign_in, wait_for_sign_in, cancel_sign_in, problems, browse, open_problem, random_problem,
                                   neighbour, tracks, track_list, next_problem, read_problem, run, solution, history, submission, listen)}


def handle(msg):
    try:
        result = METHODS[msg["method"]](msg.get("params") or {})
        send({"jsonrpc": "2.0", "id": msg["id"], "result": result})
    except Exception as e:  # every failure is an answer, never a dead child
        known = isinstance(e, Refusal)
        text = str(e) if known else f"{type(e).__name__}: {e}"
        send({"jsonrpc": "2.0", "id": msg["id"],
              "error": {"code": e.code if known else -32000, "message": text}})


def main():
    while (msg := receive()) is not None:
        if "id" in msg and msg.get("method") in METHODS:
            threading.Thread(target=handle, args=(msg,), daemon=True).start()
        elif "id" in msg:
            send({"jsonrpc": "2.0", "id": msg["id"],
                  "error": {"code": -32601, "message": f"no method {msg.get('method')}"}})


if __name__ == "__main__":
    main()
