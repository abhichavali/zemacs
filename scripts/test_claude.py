#!/usr/bin/env python3
"""End to end: `SPC a c` against a fake Messages API, in the real editor.

    python3 scripts/test_claude.py          # ZEMACS_BIN overrides target/debug/zemacs

What `crates/lisp/tests/claude.rs` cannot reach: the agent process
(`runtime/claude_agent.py`) and a real `ant` behind it, and the editor drawing
what it is told. The editor runs headless (`--control`, through
scripts/zemacs_ctl.py) on a temp copy of the shipped `runtime/init.lisp` and with
a home directory of its own, so the edits land in that copy and nothing of your
own config is read. The model is `scripts/fake_claude.py`, reached with a dummy
key and an empty config directory: it never reaches the real API and costs
nothing. Each turn's replies are scripted below, keyed by the question, and every
request it was sent is kept so the test can check what the model was told.

What the agent owes the API is `scripts/test_claude_agent.py`'s, which needs no
editor. Skips (exit 0) without `ant`; exits 1 when a check fails. Needs only the
standard library and a built editor.
"""

import json
import os
import shutil
import sys
import tempfile
import time

sys.dont_write_bytecode = True
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "scripts"))
from fake_claude import ANT, FakeClaude, fails, text, thinking, tool  # noqa: E402
from zemacs_ctl import Zemacs, ZemacsError  # noqa: E402

BINARY = os.environ.get("ZEMACS_BIN") or os.path.join(ROOT, "target/debug/zemacs")
SHOTS = os.environ.get("ZEMACS_SHOTS")  # a directory: also save screenshots there

if not os.access(ANT, os.X_OK):
    print("skipped: no ant (M-x claude-setup says how to install it)")
    sys.exit(0)
if not os.path.exists(BINARY):
    print("FAIL: no editor binary at %s (cargo build, or set ZEMACS_BIN)" % BINARY)
    sys.exit(1)

TMP = os.path.realpath(tempfile.mkdtemp(prefix="zemacs-claude-test-"))
CONFIG = os.path.join(TMP, "init.lisp")
SECRET = os.path.join(TMP, "some-key")  # outside the fence: must not be readable
SOURCE = os.path.join(TMP, "example.py")
STUB = os.path.join(TMP, "stub-ant")  # what `claude-login` runs here: never the real sign-in
shutil.copyfile(os.path.join(ROOT, "runtime", "init.lisp"), CONFIG)
with open(SECRET, "w") as f:
    f.write("not-a-real-key")
with open(SOURCE, "w") as f:
    f.write("value = 1")
with open(STUB, "w") as f:
    f.write('#!/bin/sh\necho "stub called with: $*"\nsleep 30\n')
os.chmod(STUB, 0o755)

ANSWER = ("Switched to rose-pine and saved it to your config. "
          "The tab width edit did not load, so it was undone, and you declined "
          "the change to eight. Nothing else was touched.")
QUIET = "Set tabs to two without asking, as you turned confirmation off for this session."
EDITED = "Updated the source buffer."
STALE = "The buffer changed before the edit was applied."
WHY = "It says:\n\n```python\nreturn 2\n```"

# The question -> the model's replies to it, in order, one per request.
TURNS = {
    "before signing in": [fails(401, "authentication_error", "invalid x-api-key")] * 2,
    "switch to rose pine and keep it": [
        [thinking(), tool(1, "eval_lisp", {"code": '(load-theme "rose-pine") (+ 1 2)'}),
         tool(2, "read_file", {"path": CONFIG}),
         tool(3, "read_file", {"path": SECRET}),
         tool(4, "Bash", {"command": "echo hi"})],
        [tool(5, "edit_config", {"old": '(load-theme "tokyo-night")', "new": '(load-theme "rose-pine")'})],
        [tool(6, "edit_config", {"old": "(set-tab-width 4)", "new": "(set-tab-width 4"})],
        [tool(7, "edit_config", {"old": "(set-tab-width 4)", "new": "(set-tab-width 8)"})],
        [text(ANSWER, delay=0.05)],
    ],
    "slow one": [[text("Working on it, this will take a while", delay=0.1, hang=60)]],
    "quick one": [
        [tool(8, "edit_config", {"old": "(set-tab-width 4)", "new": "(set-tab-width 2)"})],
        [text(QUIET, delay=0.03)],
    ],
    "edit the source": [
        [tool(9, "read_source", {"offset": 0})],
        [tool(10, "edit_source", {"old": "value = 1", "new": "value = 2"})],
        [text(EDITED)],
    ],
    "and why": [[thinking(hang=1.5), tool(12, "grep", {"pattern": "defun claude-new"})],
                [thinking(hang=1.5), text(WHY, delay=0.15)]],
    "go on for ever": [[text("On and on. " * 100, delay=0.1)]],
    "attempt a stale edit": [
        [tool(11, "edit_source", {"old": "value = 1", "new": "value = 3"})],
        [text(STALE)],
    ],
    "another stale edit": [
        [tool(13, "edit_source", {"old": "value = 1", "new": "value = 3"})],
        [text(STALE)],
    ],
}
FORMATS = [[text("<formatted>\n- milk\n- eggs\n</formatted>")], [text("<formatted>\n- mi")]]

api = FakeClaude(TURNS, FORMATS).__enter__()
requests, formats, results = api.requests, api.reformats, api.results
for k in [k for k in os.environ if k.startswith(("ANTHROPIC_", "ZEMACS_CLAUDE"))]:
    del os.environ[k]  # the default model is what is tested, and nobody's token is
os.environ.update(
    api.env,
    HOME=TMP,
    PATH=os.path.dirname(ANT) + os.pathsep + os.environ["PATH"],
    ZEMACS_INIT=CONFIG,
    ZEMACS_RUNTIME=os.path.join(ROOT, "runtime"),
)

failures = []


def check(ok, what):
    print("%s %s" % ("ok  " if ok else "FAIL", what))
    if not ok:
        failures.append(what)
    return ok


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


def page(z, *words, timeout=10):
    """Whether the live window's page comes to say all of WORDS."""
    return until(z, "(let ((page (or (scene-words) \"\"))) (and %s t))"
                 % " ".join("(search %s page)" % json.dumps(w, ensure_ascii=False) for w in words), timeout=timeout)


def answered(z, text, timeout=60):
    return z.wait_for_message(lambda t: t == "claude: " + text or t.startswith("claude: error"),
                              timeout=timeout)["text"]


with Zemacs(binary=BINARY, timeout=20) as z:
    try:
        z.eval('(message "TEST READY")')
        z.wait_for_message(lambda t: t == "TEST READY")

        # No `ant`: one line, naming the command that helps, and no agent started.
        z.eval('(let ((*claude-ant* "no-such-ant")) (claude-send "hello"))')
        said = z.wait_for_message(lambda t: t.startswith("claude:"))["text"]
        check("no `ant'" in said and "claude-setup" in said and ask(z, "*claude-conn*") == "NIL",
              "a missing ant says so and names M-x claude-setup: %r" % said)
        z.eval('(let ((*claude-ant* "no-such-ant")) (claude-setup))')
        check(until(z, '(and (string= (buffer-name) "*claude-setup*") (search "install/ant.sh" (scene-words)) t)', timeout=10),
              "claude-setup without ant says how to install it")
        z.eval("(claude-setup)")
        check(until(z, '(and (search "ant version" (scene-words)) (search "ANTHROPIC_API_KEY" (scene-words)) t)', timeout=10),
              "with it, claude-setup shows its version and what it is signed in with")
        shot(z, "setup.png")
        z.eval('(let ((*claude-ant* "%s")) (claude-login))' % STUB)
        check(until(z, '(and (search "stub called with: auth login" (buffer-string)) t)', timeout=10),
              "claude-login runs `ant auth login' in a terminal")
        z.eval('(progn (terminal "kill") (create-buffer "elsewhere"))')
        z.eval('(claude-send "before signing in")')
        said = z.wait_for_message(lambda t: t.startswith("claude:"))["text"]
        check("invalid x-api-key" in said and "ANTHROPIC_API_KEY is set" in said, "a refused key says whose it is: %r" % said)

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

        check(all(b.get("model") == "claude-opus-5-6" and (b.get("output_config") or {}).get("effort") == "low"
                  for b in requests), "every request asks for the default model at low effort: %r" % (
                      {(b.get("model"), json.dumps(b.get("output_config")), json.dumps(b.get("thinking"))) for b in requests},))
        check(any(not e and "3" in t for e, t in results("toolu_1")), "the eval result reached the model")
        check(any(not e for e, _ in results("toolu_2")), "reading the config is allowed")
        check(any(e and "readable" in t for e, t in results("toolu_3")), "reading outside the fence is denied")
        check(any(e for e, _ in results("toolu_4")), "Bash is not available")
        check(any("UNDONE" in json.dumps(b["messages"][-1]) for b in requests),
              "the model is told the broken edit was undone")
        check(any(e and "declined" in t for e, t in results("toolu_7")), "the model is told the user declined")

        # Interrupted mid-stream; the conversation survives.
        z.eval('(claude-send "slow one")')
        check(until(z, "(and *claude-busy* (notice-shown-p) t)", timeout=60), "the slow answer starts streaming")
        z.eval("(claude-stop)")
        said = z.wait_for_message(lambda t: t.endswith("Stopped."), timeout=30)["text"]
        check(said.startswith("claude: Working"), "claude-stop interrupts the turn, and what was said stays: %r" % said)

        # Confirmation off — the edit applies with nobody asked.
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
        check(page(z, "switch to rose pine and keep it", STALE), "with the whole of it on the page")
        # Every state there has been: a tool that takes a moment is not caught by looking.
        z.eval("(progn (defvar *doing* nil) (let ((progress #'%claude-progress)) "
               "(defun %claude-progress (text) (push text *doing*) (funcall progress text))))")
        z.keys("a n d SPC w h y")
        check(until(z, '(string= (buffer-string) "and why")', timeout=10), "the buffer is what you write, and only that")
        z.keys("M-<ret>")
        check(page(z, "claude-opus-5-6", "and why", "thinking…"), "the window names the model and says it is thinking")
        z.keys("n e x t")
        shot(z, "working.png")
        check(until(z, '(and (find "searching for defun claude-new" *doing* :test #\'string=) t)', timeout=20),
              "and which tool is running")
        z.keys("SPC o n e")
        check(until(z, '(and (not *claude-busy*) (search "return 2" (scene-words)) t)'),
              "a question sent from the window is answered in it")
        check(ask(z, '(list (buffer-string) (evil-state) (search "thinking…" (scene-words)))') == '("next one" "insert" NIL)',
              "the progress is gone, and what was typed meanwhile is all there")
        check(any("runtime/modes/claude.lisp" in t for _, t in results("toolu_12")), "the grep reached the model")
        check(page(z, "grep defun claude-new") and "answered" not in z.eval_value("(scene-words)"),
              "a tool is one line")
        z.keys("<esc> SPC m t")
        check(page(z, "answered", "runtime/modes/claude.lisp"), "which SPC m t opens, on what it answered")
        z.keys("SPC m t SPC m z")
        check(until(z, '(and (search "return 2" (buffer-string)) (search "❯ and why" (buffer-string)) (null (scene-words)) t)', timeout=10),
              "SPC m z shows the conversation as text")
        z.keys("SPC m z")
        check(until(z, '(and (string= (buffer-string) "next one") (scene-words) t)', timeout=10), "and the page again")
        z.keys("<esc> c c")  # to be written again
        check(ask(z, "(notice-shown-p)") == "NIL", "the panel stays down while the window is up")
        sent = json.dumps(requests[-1]["messages"]).rpartition("reply shown in: window")
        check(sent[1] and "buffer: example.py" in sent[2],
              "the model is told of the window, and of the buffer it was opened over")

        # An edit is asked about on the page when the page is there to ask.
        z.eval('(claude-send "another stale edit")')
        check(page(z, "Claude wants to change example.py", "- value = 1", "+ value = 3"), "an edit is put to you on the page")
        check(ask(z, '(list (notice-shown-p) (buffer-name) (evil-state))') == '(NIL "*ask-claude*" "insert")',
              "and nothing takes the keyboard from what you were writing")
        shot(z, "confirm-window.png")
        z.keys("C-c C-k")
        check(answered(z, STALE) == "claude: " + STALE and any(e and "declined" in t for e, t in results("toolu_13")),
              "C-c C-k declines it, from Insert")
        check(page(z, "declined"), "which its line says")

        # Another model, for the rest of the conversation.
        z.keys("<esc> SPC m m")
        check(until(z, "(plusp (hash-table-count *prompt-continuations*))", timeout=10), "SPC m m lists the models")
        shot(z, "models.png")
        z.keys("o p u s - 5 - 5 <ret>")
        check(page(z, "claude-opus-5-5"), "the window names the model picked")
        z.eval('(progn (goto-char (point-max)) (set-evil-state "insert"))')
        until(z, '(string= (evil-state) "insert")', timeout=10)  # or the letters are commands
        z.keys("g o SPC o n SPC f o r SPC e v e r <esc> <ret>")
        check(page(z, "On and on. On"), "RET in Normal sends too")
        check(requests[-1]["model"] == "claude-opus-5-5" and len(requests[-1]["messages"]) > 10,
              "the conversation goes on with it")
        # It stays at its end while more arrives, until you go up.
        at = lambda: int(ask(z, "(scene-scroll)"))
        end = at()
        check(until(z, "(> (scene-scroll) %d)" % end, timeout=10), "the page follows what is arriving")
        z.keys("C-u")
        time.sleep(0.6)
        up, said = at(), len(z.eval_value("*claude-said*"))
        until(z, "(> (length *claude-said*) %d)" % (said + 60), timeout=20)
        check(at() == up and up < end, "but not once you have gone up to read")
        shot(z, "streaming-window.png")
        z.keys("SPC m s")
        check(until(z, '(and (not *claude-busy*) (search "Stopped." (%turn-answer (first *claude-chat*))) t)', timeout=10)
              and page(z, "Stopped."), "SPC m s stops it")
        shot(z, "window.png")

        # What went wrong is said where the answer would be, with what to do.
        z.eval('(claude-send "before signing in")')
        check(page(z, "ANTHROPIC_API_KEY was refused", "invalid x-api-key"), "a refused key is a page of its own")
        check(until(z, "(> (scene-scroll) %d)" % end, timeout=10), "and asking brings you back to the end")
        z.keys("SPC m l")
        check(page(z, "What Claude did", "eval", "edit"), "SPC m l is the log")
        z.keys("SPC m z")
        check(until(z, '(and (search "(load-theme \\"rose-pine\\") (+ 1 2)" (buffer-string)) (search "=> 3" (buffer-string)) t)', timeout=10),
              "which has every form that was evaluated, and its value")
        z.keys("SPC m z q")
        check(until(z, '(string= (buffer-name) *claude-buffer-name*)', timeout=10), "q goes back to the conversation")
        z.keys("SPC m n")
        check(page(z, "Ask Claude") and ask(z, "*claude-chat*") == "NIL", "SPC m n starts again")

        # AI reformat: a call of its own, with no tools and none of the conversation.
        z.eval('(progn (claude-new) (claude-window-close) (create-buffer "list") (insert (format nil " milk,~%    eggs~%")))')
        check(until(z, '(string= (buffer-name) "list")', timeout=10), "a list to tidy")
        z.keys("<esc> SPC a =")
        check(until(z, '(string= (buffer-string) (format nil "- milk~%- eggs~%"))', timeout=30), "SPC a = reformats the buffer")
        body = json.dumps(formats[0]["messages"]) if formats else ""
        check(" milk," in body and STALE not in body, "only the text is sent")
        check(formats and not formats[0].get("tools") and formats[0]["model"] == "claude-opus-5-5",
              "with no tools, to the model picked")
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

check(api.wrong == [], "the API found nothing wrong with any request: %s" % api.wrong)
check("every knob" in json.dumps(requests[0]["system"]),
      "the system prompt carries docs/config.org")

api.__exit__()
shutil.rmtree(TMP, ignore_errors=True)
print("%d failed" % len(failures) if failures else "all passed")
sys.exit(1 if failures else 0)
