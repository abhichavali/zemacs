#!/usr/bin/env python3
"""Claude, as a child of the editor — the other end of `runtime/modes/claude.lisp`.

The editor starts this with `rpc-start` and speaks JSON-RPC 2.0 to it over
stdin/stdout, `Content-Length` framed (the same pipe a language server gets).
The conversation is the reverse of an LSP's: the *editor* asks one thing —

    ask {prompt, context}            -> {text}

— and while answering it this process asks the editor to act, because the
editor is the only thing that can:

    eval {code}                      -> printed value, or "ERROR: ..."
    load-config {}                   -> "ok", or the error LOAD signalled
    status {text}                    (notification: one line of progress)

Between those it runs the tool loop against the Messages API. The history is
this process's memory and nothing else, so `M-x claude-new` is just the editor
hanging up and starting another.

Nothing is installed, on the rule `mathsync_transcribe.py` set: urllib and json
are stdlib, so there is no venv and no SDK to keep in step. The request shapes
below are the documented raw HTTP ones.

ponytail: not streamed — one blocking POST per turn, with `status` lines between
tool calls as the only sign of life. Ceiling: a long answer shows nothing until
it is whole. Upgrade path: `"stream": true` and an SSE reader, forwarding text
deltas as `status`.

Environment: ANTHROPIC_API_KEY (else the key file passed as argv[1]),
ZEMACS_CLAUDE_MODEL, ZEMACS_CLAUDE_URL (the test suite points this at a fake).
"""

import json
import os
import re
import shutil
import sys
import urllib.error
import urllib.request

URL = os.environ.get("ZEMACS_CLAUDE_URL", "https://api.anthropic.com/v1/messages")
MODEL = os.environ.get("ZEMACS_CLAUDE_MODEL", "claude-opus-5-5")
MAX_TURNS = 40          # tool round-trips per question, so a confused loop ends
MAX_RESULT = 20_000     # characters of any one tool result sent back

KEY_FILE, CONFIG, RUNTIME = (sys.argv + [None] * 4)[1:4]
DOCS = os.path.normpath(os.path.join(RUNTIME or ".", "..", "docs"))

SYSTEM = """\
You are Claude, running inside zemacs — a modal (vim-style) text editor whose \
configuration and most features are a live Common Lisp image (ECL). The user \
opened a prompt inside the editor and asked you something. You act on the \
running editor through tools; the user watches the result appear.

How to work:
- `eval_lisp` evaluates Common Lisp in the live image, in package ZEMACS. This \
is how you change the editor *now*: (load-theme "rose-pine"), (set-scale 18), \
(define-leader "SPC x y" "some-command"), (split-window-right), (find-file ...). \
It is also how you look: (buffer-name), (major-mode), (theme-names), \
(key-bindings), (where-is "command"), (messages 10).
- A live change lasts until restart. When the user wants it kept — and a \
request to change a setting, key or theme normally means kept — also make it \
in their config file with `edit_config`. Change the existing line that sets the \
thing rather than appending a second one; a setting stated twice is a bug the \
user finds months later.
- `edit_config` reloads the config after every edit and puts the file back if \
it no longer loads, so a failed edit leaves nothing behind. Read the file \
(`read_file` with path "config") before editing it; match its commenting style \
— comments there explain why.
- The configuration reference below is complete for everyday settings. For \
anything else, `search_docs` and `read_file` cover the full documentation and \
the shipped Lisp. Look a function up before calling one you are not sure exists: \
an unknown function is an error, and a wrong guess at a `%do` verb fails silently.

What to know about the image:
- It runs one form at a time and nothing can interrupt it. Never evaluate \
something that loops, sleeps or waits for input.
- Commands that need the application (find-file, save-file, git, dired, \
terminals) take effect a frame later: a reader in the same form still sees the \
old state. Check in a second `eval_lisp` call.
- Buffer offsets are character indices from 0. `replace-region` is the atomic edit.
- Do not touch files outside the config unless asked, and never read or print \
key files in ~/.zemacs.d.

When you are done, answer in one or two plain sentences: what changed, and \
whether it was saved to the config. The reply is shown in a status line, so no \
markdown and no lists.

# Configuration reference (docs/config.org)

"""

TOOLS = [
    {
        "name": "eval_lisp",
        "description": "Evaluate Common Lisp forms in the running editor (package ZEMACS) and "
        "return what was printed followed by the last value, or `ERROR: ...`. Use it to change "
        "editor state live and to inspect it.",
        "input_schema": {
            "type": "object",
            "properties": {"code": {"type": "string", "description": "One or more Lisp forms."}},
            "required": ["code"],
            "additionalProperties": False,
        },
        "strict": True,
    },
    {
        "name": "read_file",
        "description": "Read a file with line numbers. `path` is \"config\" for the user's "
        "init.lisp, or a path relative to the repository such as \"docs/reference.org\", "
        "\"runtime/library.lisp\" or \"runtime/themes/nord.lisp\". Only the config, runtime/ "
        "and docs/ are readable.",
        "input_schema": {
            "type": "object",
            "properties": {
                "path": {"type": "string"},
                "start_line": {"type": "integer", "description": "1-based; default 1."},
                "end_line": {"type": "integer", "description": "Inclusive; default start+399."},
            },
            "required": ["path"],
            "additionalProperties": False,
        },
    },
    {
        "name": "search_docs",
        "description": "Regex search (case-insensitive) across docs/ and runtime/*.lisp. Returns "
        "`file:line: text` for up to 60 hits. Use it to find a function, a setting or the "
        "section of the reference that documents one.",
        "input_schema": {
            "type": "object",
            "properties": {"pattern": {"type": "string"}},
            "required": ["pattern"],
            "additionalProperties": False,
        },
        "strict": True,
    },
    {
        "name": "edit_config",
        "description": "Replace `old_string` with `new_string` in the user's init.lisp, then "
        "reload it. `old_string` must occur exactly once. If the edited file does not load, the "
        "edit is undone and the error returned. Pass an empty `old_string` to append "
        "`new_string` just above the final `(refresh-commands)`.",
        "input_schema": {
            "type": "object",
            "properties": {"old_string": {"type": "string"}, "new_string": {"type": "string"}},
            "required": ["old_string", "new_string"],
            "additionalProperties": False,
        },
        "strict": True,
    },
]


# --- the pipe ---------------------------------------------------------------

def send(message):
    body = json.dumps(message).encode()
    out = sys.stdout.buffer
    out.write(b"Content-Length: %d\r\n\r\n" % len(body))
    out.write(body)
    out.flush()


def receive():
    """One framed message, or None when the editor has hung up."""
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
    if length is None:
        return None
    return json.loads(sys.stdin.buffer.read(length))


_next_id = 0
_backlog = []  # requests that arrived while we were waiting on an answer


def editor(method, params):
    """Ask the editor to do something and wait for its answer."""
    global _next_id
    _next_id += 1
    mine = "a%d" % _next_id  # a string, so it can never collide with the editor's integers
    send({"jsonrpc": "2.0", "id": mine, "method": method, "params": params})
    while True:
        message = receive()
        if message is None:
            sys.exit(0)
        if message.get("id") == mine and "method" not in message:
            if message.get("error"):
                return "ERROR: %s" % message["error"].get("message", message["error"])
            return message.get("result")
        _backlog.append(message)


def status(text):
    send({"jsonrpc": "2.0", "method": "status", "params": {"text": text}})


# --- tools ------------------------------------------------------------------

def resolve(path):
    """The file a tool may read, or None. Three roots and nothing else — in
    particular not the rest of ~/.zemacs.d, which is where the API keys live."""
    if path == "config":
        return CONFIG
    repo = os.path.normpath(os.path.join(RUNTIME, ".."))
    full = os.path.realpath(os.path.join(repo, path))
    for root in (RUNTIME, DOCS):
        if full.startswith(os.path.realpath(root) + os.sep):
            return full
    return None


def read_file(path, start_line=1, end_line=None):
    full = resolve(path)
    if not full or not os.path.isfile(full):
        return "ERROR: no such readable file: %s" % path
    with open(full, encoding="utf-8", errors="replace") as f:
        lines = f.readlines()
    start = max(1, start_line)
    end = min(len(lines), end_line or start + 399)
    body = "".join("%5d\t%s" % (i, lines[i - 1]) for i in range(start, end + 1))
    return "%s: lines %d-%d of %d\n%s" % (path, start, end, len(lines), body)


def search_docs(pattern):
    try:
        rx = re.compile(pattern, re.IGNORECASE)
    except re.error as e:
        return "ERROR: bad regex: %s" % e
    hits = []
    repo = os.path.normpath(os.path.join(RUNTIME, ".."))
    for root in (DOCS, RUNTIME):
        for folder, _, names in sorted(os.walk(root)):
            for name in sorted(names):
                if not name.endswith((".org", ".md", ".lisp")):
                    continue
                full = os.path.join(folder, name)
                with open(full, encoding="utf-8", errors="replace") as f:
                    for n, line in enumerate(f, 1):
                        if rx.search(line):
                            hits.append("%s:%d: %s" % (os.path.relpath(full, repo), n, line.strip()[:200]))
                            if len(hits) >= 60:
                                return "\n".join(hits) + "\n(more; narrow the pattern)"
    return "\n".join(hits) or "no matches"


def edit_config(old_string, new_string):
    with open(CONFIG, encoding="utf-8") as f:
        before = f.read()
    if old_string == "":
        # Above the closing `(refresh-commands)`, so a command defined in the
        # appended text is in the M-x list that call publishes.
        anchor = before.rfind("\n(refresh-commands)")
        cut = anchor + 1 if anchor >= 0 else len(before)
        after = before[:cut] + new_string.rstrip("\n") + "\n\n" + before[cut:]
    else:
        count = before.count(old_string)
        if count != 1:
            return "ERROR: old_string occurs %d times in the config; it must occur exactly once." % count
        after = before.replace(old_string, new_string)
    # One backup per session, of the file as it was before Claude first touched it.
    backup = CONFIG + ".before-claude"
    if not getattr(edit_config, "backed_up", False):
        shutil.copyfile(CONFIG, backup)
        edit_config.backed_up = True
    with open(CONFIG, "w", encoding="utf-8") as f:
        f.write(after)
    result = editor("load-config", {})
    if result != "ok":
        with open(CONFIG, "w", encoding="utf-8") as f:
            f.write(before)
        editor("load-config", {})
        return "ERROR: the edited config did not load, so the edit was undone. %s" % result
    return "ok: config edited and reloaded"


def run_tool(name, args):
    try:
        if name == "eval_lisp":
            status("claude: eval %s" % " ".join(args["code"].split())[:70])
            return str(editor("eval", {"code": args["code"]}))
        if name == "read_file":
            status("claude: reading %s" % args.get("path"))
            return read_file(args["path"], args.get("start_line") or 1, args.get("end_line"))
        if name == "search_docs":
            status("claude: searching for %s" % args["pattern"][:50])
            return search_docs(args["pattern"])
        if name == "edit_config":
            status("claude: editing the config")
            return edit_config(args["old_string"], args["new_string"])
        return "ERROR: no such tool: %s" % name
    except (KeyError, TypeError) as e:
        return "ERROR: bad tool input: %r" % e
    except OSError as e:
        return "ERROR: %s" % e


# --- the API ----------------------------------------------------------------

def api_key():
    key = os.environ.get("ANTHROPIC_API_KEY", "").strip()
    if not key and KEY_FILE and os.path.isfile(KEY_FILE):
        with open(KEY_FILE, encoding="utf-8") as f:
            key = f.read().strip()
    return key


def system_prompt():
    try:
        with open(os.path.join(DOCS, "config.org"), encoding="utf-8") as f:
            reference = f.read()
    except OSError:
        reference = "(docs/config.org is missing; use search_docs.)"
    return SYSTEM + reference


def call_api(messages):
    """One Messages API request. Answers the decoded response, or raises
    RuntimeError with something a person can act on."""
    body = {
        "model": MODEL,
        "max_tokens": 16000,
        "system": system_prompt(),
        "tools": TOOLS,
        "messages": messages,
        "output_config": {"effort": "medium"},
        # The system prompt and tool list never change within a session, and
        # every turn of the loop resends the whole history.
        "cache_control": {"type": "ephemeral"},
        # A safety classifier declining re-runs the request on another model
        # inside the same call instead of ending the turn.
        "fallbacks": "default",
    }
    request = urllib.request.Request(
        URL,
        data=json.dumps(body).encode(),
        headers={
            "content-type": "application/json",
            "x-api-key": api_key(),
            "anthropic-version": "2026-10-21",
            "anthropic-beta": "server-side-fallback-2026-07-01",
        },
    )
    try:
        with urllib.request.urlopen(request, timeout=600) as response:
            return json.loads(response.read())
    except urllib.error.HTTPError as e:
        detail = e.read().decode(errors="replace")
        try:
            detail = json.loads(detail)["error"]["message"]
        except (ValueError, KeyError, TypeError):
            detail = detail[:300]
        hint = {401: " — check the key (M-x claude-set-key)", 429: " — rate limited, try again shortly"}
        raise RuntimeError("API error %d: %s%s" % (e.code, detail, hint.get(e.code, "")))
    except (urllib.error.URLError, TimeoutError) as e:
        raise RuntimeError("cannot reach the API: %s" % getattr(e, "reason", e))


history = []


def ask(prompt, context):
    if not api_key():
        return "No API key. Run M-x claude-set-key, or set ANTHROPIC_API_KEY."
    mark = len(history)
    history.append({"role": "user", "content": "<editor-state>\n%s\n</editor-state>\n\n%s" % (context, prompt)})
    try:
        for _ in range(MAX_TURNS):
            status("claude: thinking…")
            response = call_api(history)
            # The whole content list goes back, not just its text: thinking
            # blocks have to be returned exactly as they arrived.
            history.append({"role": "assistant", "content": response["content"]})
            reason = response.get("stop_reason")
            text = "\n".join(b["text"] for b in response["content"] if b.get("type") == "text").strip()
            if reason == "tool_use":
                results = []
                for block in response["content"]:
                    if block.get("type") != "tool_use":
                        continue
                    out = run_tool(block["name"], block.get("input") or {})
                    result = {"type": "tool_result", "tool_use_id": block["id"], "content": out[:MAX_RESULT]}
                    if out.startswith("ERROR:"):
                        result["is_error"] = True
                    results.append(result)
                history.append({"role": "user", "content": results})
                continue
            if reason == "refusal":
                return text or "Claude declined this request."
            if reason == "max_tokens":
                return (text + " (cut off at the output limit)").strip()
            return text or "Done."
        return "Stopped after %d tool calls without finishing; ask again to continue." % MAX_TURNS
    except RuntimeError as e:
        # A failed request must not leave half a turn behind: the next question
        # would be sent after a dangling tool call and be rejected for it.
        del history[mark:]
        return str(e)


def main():
    while True:
        message = _backlog.pop(0) if _backlog else receive()
        if message is None:
            return
        if message.get("method") == "ask" and "id" in message:
            params = message.get("params") or {}
            text = ask(params.get("prompt", ""), params.get("context", ""))
            send({"jsonrpc": "2.0", "id": message["id"], "result": {"text": text}})
        elif "id" in message and "method" in message:
            send({"jsonrpc": "2.0", "id": message["id"],
                  "error": {"code": -32601, "message": "%s is not implemented" % message["method"]}})


if __name__ == "__main__":
    main()
