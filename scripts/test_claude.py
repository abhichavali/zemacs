#!/usr/bin/env python3
"""End to end: `SPC a c` against a fake Messages API, in the real editor.

    python3 scripts/test_claude.py          # ZEMACS_BIN overrides target/debug/zemacs

What `crates/lisp/tests/claude.rs` cannot reach: the agent process itself
(`runtime/claude_sdk_agent.py` in ~/.zemacs.d/claude-venv), the SDK's tool loop,
the hooks, and the editor drawing what it is told. The editor runs headless
(`--control`, through scripts/zemacs_ctl.py) on a temp copy of the shipped
`runtime/init.lisp`, so the edits land in that copy and nothing of your own
config is read. The model is an HTTP server in this process speaking the
streaming Messages API (SSE), reached through ANTHROPIC_BASE_URL with a dummy
ANTHROPIC_API_KEY: it never reaches the real API and costs nothing. Each turn's
replies are scripted below, keyed by the question, and every request it was sent
is kept so the test can check what the model was told.

Skips (exit 0) when the venv is missing; exits 1 on the first failed check.
Needs only the standard library and a built editor. The first turn takes a few
seconds: the SDK starts a bundled Claude Code binary.
"""

import json
import os
import shutil
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "scripts"))
from zemacs_ctl import Zemacs, ZemacsError  # noqa: E402

VENV = os.path.expanduser("~/.zemacs.d/claude-venv")
BINARY = os.environ.get("ZEMACS_BIN") or os.path.join(ROOT, "target/debug/zemacs")
SHOTS = os.environ.get("ZEMACS_SHOTS")  # a directory: also save screenshots there
EVAL = "mcp__editor__eval_lisp"
READ_SOURCE = "mcp__editor__read_source"
EDIT_SOURCE = "mcp__editor__edit_source"

if not os.path.exists(os.path.join(VENV, "bin", "python")):
    print("skipped: no %s (M-x claude-setup makes it)" % VENV)
    sys.exit(0)
if not os.path.exists(BINARY):
    print("FAIL: no editor binary at %s (cargo build, or set ZEMACS_BIN)" % BINARY)
    sys.exit(1)

TMP = tempfile.mkdtemp(prefix="zemacs-claude-test-")
CONFIG = os.path.join(TMP, "init.lisp")
SECRET = os.path.join(TMP, "anthropic-key")  # outside the fence: must not be readable
SOURCE = os.path.join(TMP, "example.py")
shutil.copyfile(os.path.join(ROOT, "runtime", "init.lisp"), CONFIG)
with open(SECRET, "w") as f:
    f.write("not-a-real-key")
with open(SOURCE, "w") as f:
    f.write("value = 1")

ANSWER = ("Switched to rose-pine and saved it to your config. "
          "The tab width edit did not load, so it was undone, and you declined "
          "the change to eight. Nothing else was touched.")
QUIET = "Set tabs to two without asking, as you turned confirmation off for this session."
EDITED = "Updated the source buffer."
STALE = "The buffer changed before the edit was applied."
WHY = "It says:\n\n```python\nreturn 2\n```"


def tool(i, name, args):
    return {"type": "tool_use", "id": "toolu_%d" % i, "name": name, "input": args}


def text(words, delay=0.0, hang=0.0):
    return {"type": "text", "text": words, "delay": delay, "hang": hang}


# The question -> the model's replies to it, in order, one per request.
TURNS = {
    "switch to rose pine and keep it": [
        [tool(1, EVAL, {"code": '(load-theme "rose-pine") (+ 1 2)'}),
         tool(2, "Read", {"file_path": CONFIG}),
         tool(3, "Read", {"file_path": SECRET}),
         tool(4, "Bash", {"command": "echo hi"})],
        [tool(5, "Edit", {"file_path": CONFIG, "old_string": '(load-theme "tokyo-night")',
                          "new_string": '(load-theme "rose-pine")'})],
        [tool(6, "Edit", {"file_path": CONFIG, "old_string": "(set-tab-width 4)",
                          "new_string": "(set-tab-width 4"})],
        [tool(7, "Edit", {"file_path": CONFIG, "old_string": "(set-tab-width 4)",
                          "new_string": "(set-tab-width 8)"})],
        [text(ANSWER, delay=0.12)],
    ],
    "slow one": [[text("Working on it, this will take a while", delay=0.1, hang=60)]],
    "quick one": [
        [tool(8, "Edit", {"file_path": CONFIG, "old_string": "(set-tab-width 4)",
                          "new_string": "(set-tab-width 2)"})],
        [text(QUIET, delay=0.03)],
    ],
    "edit the source": [
        [tool(9, READ_SOURCE, {"offset": 0})],
        [tool(10, EDIT_SOURCE, {"old": "value = 1", "new": "value = 2"})],
        [text(EDITED)],
    ],
    "and why": [[text(WHY, delay=0.02)]],
    "attempt a stale edit": [
        [tool(11, EDIT_SOURCE, {"old": "value = 1", "new": "value = 3"})],
        [text(STALE)],
    ],
}
served = {q: 0 for q in TURNS}
requests = []  # every main-loop request body, in order
formats = []  # and every one of `ai-reformat`'s


def question(body):
    """The question of the turn this request belongs to: the last text that
    carries the editor's context. Last within a message too, because after an
    interrupt the next question shares a message with the stopped one."""
    for m in reversed(body.get("messages", [])):
        content = m.get("content")
        parts = [content] if isinstance(content, str) else [
            c.get("text", "") for c in content or [] if isinstance(c, dict)]
        for p in reversed(parts):
            if "</editor-state>" in p:
                return p.split("</editor-state>")[-1].strip()
    return None


def sse(blocks, model):
    def ev(kind, data):
        return ("event: %s\ndata: %s\n\n" % (kind, json.dumps(dict(data, type=kind)))).encode()
    yield ev("message_start", {"message": {
        "id": "msg_fake", "type": "message", "role": "assistant", "model": model, "content": [],
        "stop_reason": None, "stop_sequence": None,
        "usage": {"input_tokens": 10, "output_tokens": 1}}})
    for i, b in enumerate(blocks):
        if b["type"] == "text":
            yield ev("content_block_start", {"index": i, "content_block": {"type": "text", "text": ""}})
            for w in b["text"].split(" "):
                time.sleep(b["delay"])
                yield ev("content_block_delta", {"index": i, "delta": {"type": "text_delta", "text": w + " "}})
            time.sleep(b["hang"])
        else:
            yield ev("content_block_start", {"index": i, "content_block": {
                "type": "tool_use", "id": b["id"], "name": b["name"], "input": {}}})
            yield ev("content_block_delta", {"index": i, "delta": {
                "type": "input_json_delta", "partial_json": json.dumps(b["input"])}})
        yield ev("content_block_stop", {"index": i})
    stop = "tool_use" if any(b["type"] == "tool_use" for b in blocks) else "end_turn"
    yield ev("message_delta", {"delta": {"stop_reason": stop, "stop_sequence": None},
                               "usage": {"output_tokens": 20}})
    yield ev("message_stop", {})


class Fake(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.0"

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("content-length", 0))) or b"{}")
        if "count_tokens" in self.path:
            return self.reply("application/json", [b'{"input_tokens": 100}'])
        names = [t.get("name") for t in body.get("tools", [])]
        q = question(body) if EVAL in names else None
        if q in TURNS and served[q] < len(TURNS[q]):
            requests.append(body)
            blocks = TURNS[q][served[q]]
            served[q] += 1
        elif "You lay text out" in json.dumps(body.get("system")):
            formats.append(body)
            blocks = [text("<formatted>\n- milk\n- eggs\n</formatted>" if len(formats) == 1 else "<formatted>\n- mi")]
        else:  # a side request of the CLI's own (a title, a summary)
            blocks = [text("ok")]
        self.reply("text/event-stream", sse(blocks, body.get("model")))

    def reply(self, kind, chunks):
        try:
            self.send_response(200)
            self.send_header("content-type", kind)
            self.end_headers()
            for chunk in chunks:
                self.wfile.write(chunk)
                self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass  # the client hung up: an interrupt

    def do_GET(self):
        self.send_response(404)
        self.end_headers()

    def log_message(self, *args):
        pass


server = ThreadingHTTPServer(("127.0.0.1", 0), Fake)
threading.Thread(target=server.serve_forever, daemon=True).start()
os.environ.pop("ZEMACS_CLAUDE_MODEL", None)  # the default is what is tested
os.environ.update(
    ZEMACS_INIT=CONFIG,
    ZEMACS_RUNTIME=os.path.join(ROOT, "runtime"),
    ANTHROPIC_BASE_URL="http://127.0.0.1:%d" % server.server_port,
    ANTHROPIC_API_KEY="dummy-key-for-a-fake-server",
)

failures = []


def check(ok, what):
    print("%s %s" % ("ok  " if ok else "FAIL", what))
    if not ok:
        failures.append(what)
    return ok


def results(tool_id):
    """Every tool_result the model was sent for TOOL_ID, as (is_error, text)."""
    out = []
    for body in requests:
        for m in body.get("messages", []):
            for c in m.get("content") if isinstance(m.get("content"), list) else []:
                if isinstance(c, dict) and c.get("type") == "tool_result" and c.get("tool_use_id") == tool_id:
                    out.append((bool(c.get("is_error")), json.dumps(c.get("content"))))
    return out


def config():
    with open(CONFIG) as f:
        return f.read()


_tag = [0]


def ask(z, form, timeout=10):
    """The value of FORM in the image, printed with ~s."""
    _tag[0] += 1
    tag = "Q%d " % _tag[0]
    z.eval('(message (format nil "%s~s" %s))' % (tag, form))
    return z.wait_for_message(lambda t: t.startswith(tag), timeout=timeout)["text"][len(tag):]


def until(z, form, want="T", timeout=60):
    deadline = time.time() + timeout
    while time.time() < deadline:
        if ask(z, form) == want:
            return True
        time.sleep(0.1)
    return False


def shot(z, name):
    if SHOTS:
        z.screenshot(os.path.join(SHOTS, name))


def confirm(z, answer):
    """Wait for the confirm prompt and answer it by typing, as a user would."""
    up = until(z, "(and *claude-confirm* (notice-shown-p) t)")
    if up:
        shot(z, "confirm-%s.png" % answer)
        z.keys(" ".join(answer) + " <ret>")
        until(z, "(and *claude-confirm* t)", "NIL", timeout=10)
    return up


def answered(z, text, timeout=60):
    return z.wait_for_message(lambda t: t == "claude: " + text or t.startswith("claude: error"),
                              timeout=timeout)["text"]


with Zemacs(binary=BINARY, timeout=20) as z:
    try:
        z.eval('(progn (setf *claude-key-file* "%s") (message "TEST READY"))' % SECRET)
        z.wait_for_message(lambda t: t == "TEST READY")

        # No venv: one line, naming the fix, and no agent started.
        z.eval('(let ((*claude-venv* "%s/no-venv")) (claude-send "hello"))' % TMP)
        said = z.wait_for_message(lambda t: t.startswith("claude:"))["text"]
        check("no agent" in said and "claude-setup" in said, "missing venv says so and names M-x claude-setup: %r" % said)

        # No uv: claude-setup says what it needs instead of opening a pane.
        z.eval('(let ((path (ext:getenv "PATH"))) (ext:setenv "PATH" "%s") '
               '(unwind-protect (claude-setup) (ext:setenv "PATH" path)))' % TMP)
        said = z.wait_for_message(lambda t: t.startswith("claude:"))["text"]
        check("needs uv" in said, "claude-setup without uv says so: %r" % said)

        # Turn one: live eval, the fence, three confirmed edits, a streamed answer.
        z.eval('(claude-send "switch to rose pine and keep it")')
        check(confirm(z, "yes"), "the first edit is put to the user, with the diff in the panel")
        check(confirm(z, "yes"), "the broken edit is put to the user")
        check(confirm(z, "no"), "the third edit is put to the user")
        streaming = until(z, "(and *claude-busy* (notice-shown-p) t)", timeout=30)
        check(streaming, "the answer streams into the panel before the turn ends")
        if SHOTS:
            time.sleep(1.5)  # a few more words in the panel
        shot(z, "streaming.png")
        z.keys("<esc>")  # dismiss it mid-stream: it must stay down for this turn
        said = answered(z, ANSWER, timeout=90)
        check(said == "claude: " + ANSWER, "the final answer is logged: %r" % said)
        check(ask(z, "(notice-shown-p)") == "NIL", "a panel dismissed mid-stream is not put back")
        check(ask(z, "*current-theme*") == '"rose-pine"', "eval_lisp changed the theme live")

        txt = config()
        check('(load-theme "rose-pine")' in txt, "a confirmed edit is applied")
        check("(set-tab-width 4)\n" in txt, "a confirmed edit that breaks the config is undone")
        check("(set-tab-width 8)" not in txt, "a declined edit is not applied")
        check(os.path.exists(CONFIG + ".before-claude"), "the config before the first edit is kept")

        check(all(b.get("model") == "claude-sonnet-5-6" and (b.get("output_config") or {}).get("effort") == "low"
                  for b in requests), "every request asks for the default model at low effort: %r" % (
                      {(b.get("model"), json.dumps(b.get("output_config")), json.dumps(b.get("thinking"))) for b in requests},))
        check(any(not e and "3" in t for e, t in results("toolu_1")), "the eval result reached the model")
        check(any(not e for e, _ in results("toolu_2")), "Read of the config is allowed")
        check(any(e and "readable" in t for e, t in results("toolu_3")), "Read outside the fence is denied")
        check(any(e for e, _ in results("toolu_4")), "Bash is not available")
        check(any("UNDONE" in json.dumps(b["messages"][-1]) for b in requests),
              "the model is told the broken edit was undone")
        check(any(e and "declined" in t for e, t in results("toolu_7")), "the model is told the user declined")

        # Turn two: interrupted mid-stream; the conversation survives.
        z.eval('(claude-send "slow one")')
        check(until(z, "(and *claude-busy* (notice-shown-p) t)", timeout=60), "the slow answer starts streaming")
        z.eval("(claude-stop)")
        said = answered(z, "Stopped.", timeout=30)
        check(said == "claude: Stopped.", "claude-stop interrupts the turn: %r" % said)

        # Turn three: confirmation off — the edit applies with nobody asked.
        z.eval("(setf *claude-confirm-edits* nil)")
        z.eval('(claude-send "quick one")')
        said = answered(z, QUIET, timeout=60)
        check(said == "claude: " + QUIET, "a turn after the interrupt is answered: %r" % said)
        check("(set-tab-width 2)" in config(), "with *claude-confirm-edits* NIL the edit applies unasked")
        check(ask(z, "(notice-shown-p)") == "T", "the final answer stays in the panel")
        shot(z, "final.png")
        check(len(requests[-1]["messages"]) > 4, "the third turn carries the earlier conversation")

        z.eval('(find-file "%s")' % SOURCE)
        check(until(z, '(string= (buffer-name) "example.py")'), "the source opens in the editor")
        z.eval('(insert-at 0 "# unsaved λ\n")')
        z.eval('(setf *claude-confirm-edits* t)')
        z.keys("SPC a c")
        # Lisp puts the prompt up; letters sent before it would be vim's.
        until(z, "(plusp (hash-table-count *prompt-continuations*))")
        z.keys("e d i t SPC t h e SPC s o u r c e <ret>")
        check(until(z, "(and *claude-confirm* t)"), "the source edit awaits approval")
        z.eval('(progn (create-buffer "other buffer") (insert "other text"))')
        check(confirm(z, "yes"), "the edit can be approved after switching buffers")
        check(answered(z, EDITED) == "claude: " + EDITED, "the source turn finishes")
        check(any(not e and "unsaved" in t for e, t in results("toolu_9")), "the model reads unsaved text")
        check(any(not e and "Updated example.py" in t for e, t in results("toolu_10")), "the tool reports an applied edit")
        check(ask(z, '(string= "other text" (buffer-string))') == "T", "the active buffer is untouched")
        z.eval('(switch-to-buffer "example.py")')
        check(ask(z, '(and (buffer-modified-p) (search "value = 2" (buffer-string)) t)') == "T",
              "the originating source buffer contains the edit")
        with open(SOURCE) as f:
            check(f.read() == "value = 1", "the edit stays in the buffer until the user saves")
        z.eval("(undo)")
        check(ask(z, '(string= (format nil "# unsaved λ~%value = 1") (buffer-string))') == "T",
              "one undo restores the original unsaved source")

        z.eval('(claude-send "attempt a stale edit")')
        check(until(z, "(and *claude-confirm* t)"), "the second source edit awaits approval")
        z.eval('(insert-at 0 "# newer\n")')
        check(confirm(z, "yes"), "the stale edit is answered")
        check(answered(z, STALE) == "claude: " + STALE, "the stale turn finishes")
        check(any(e and "buffer changed" in t for e, t in results("toolu_11")), "the model is told the edit is stale")
        check(ask(z, '(string= (format nil "# newer~%# unsaved λ~%value = 1") (buffer-string))') == "T",
              "the stale edit preserves the newer typing")

        # ⌘⏎ over the answer keeps it, in a window that takes the next question.
        z.keys("M-<ret>")
        check(until(z, '(and (window-floating-p) (string= (buffer-name) *claude-buffer-name*))', timeout=10),
              "⌘⏎ opens the conversation in a floating window")
        z.keys("a n d SPC w h y")
        until(z, '(and (search "❯ and why" (buffer-string)) t)', timeout=10)
        z.keys("M-<ret>")
        check(until(z, '(and (not *claude-busy*) (search "return 2" (buffer-string)) t)'),
              "a question sent from the window is answered in it")
        window = ask(z, "(buffer-string)")
        check(STALE in window and WHY in window, "the whole conversation is there")
        check(window.rstrip('"').endswith("❯ "), "with a line for the next question")
        check(ask(z, "(notice-shown-p)") == "NIL", "the panel stays down while the window is up")
        sent = json.dumps(requests[-1]["messages"]).rpartition("reply shown in: window")
        check(sent[1] and "buffer: example.py" in sent[2],
              "the model is told of the window, and of the buffer it was opened over")
        shot(z, "window.png")

        # AI reformat: a call of its own, with no tools and none of the conversation.
        z.eval('(progn (claude-window-close) (create-buffer "list") (insert (format nil " milk,~%    eggs~%")))')
        check(until(z, '(string= (buffer-name) "list")', timeout=10), "a list to tidy")
        z.keys("<esc> SPC a =")
        check(until(z, '(string= (buffer-string) (format nil "- milk~%- eggs~%"))', timeout=30), "SPC a = reformats the buffer")
        body = json.dumps(formats[0]["messages"]) if formats else ""
        check(" milk," in body and STALE not in body, "only the text is sent")
        check(formats and not formats[0].get("tools"), "and no tools are offered")
        z.keys("SPC a =")
        said = z.wait_for_message(lambda t: t.startswith("reformat: "))["text"]
        check("whole text" in said and ask(z, "(length (buffer-string))") == "14", "an answer cut short is refused: %r" % said)

        log = z.messages()["messages"]
        check(not [m for m in log if m.startswith(("claude: thinking", "claude: eval", "claude: read",
                                                   "claude: waiting", "claude: editing"))],
              "progress lines stay out of the message log")
        check(log.count("claude: " + ANSWER) == 1, "the answer is logged once")
    except ZemacsError as e:
        check(False, "editor: %s" % e)
    finally:
        print("claude lines in the log:", [m[:90] for m in z.messages()["messages"] if m.startswith("claude")])

# Nothing of the user's own Claude Code reaches the model, and the agent keeps
# its state beside the key file it was given rather than in ~/.claude.
first = requests[0] if requests else {}
# The CLI adds a placeholder that is never called, to keep deferred loading on.
offered = sorted(t["name"] for t in first.get("tools", []) if t["name"] != "DeferredToolPlaceholder")
check(offered == sorted(["Read", "Grep", "Glob", "Edit", EVAL, READ_SOURCE, EDIT_SOURCE]),
      "tools offered: %s" % offered)
system = json.dumps(first.get("system"))
check("every knob" in system, "the system prompt carries docs/config.org")
home_claude = os.path.expanduser("~/.claude")
check(not any(home_claude in json.dumps(b) for b in requests), "nothing from ~/.claude is sent")
check(os.path.isdir(os.path.join(TMP, "claude-agent")), "the SDK's config directory is beside the key file")

shutil.rmtree(TMP, ignore_errors=True)
print("%d failed" % len(failures) if failures else "all passed")
sys.exit(1 if failures else 0)
