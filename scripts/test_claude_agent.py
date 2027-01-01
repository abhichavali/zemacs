#!/usr/bin/env python3
"""`runtime/claude_agent.py` by itself: a real `ant`, a fake API, no editor.

What the child owes the API and the editor, and what it must never do: the
escaping `ant` needs, a conversation that stays valid whatever ends a turn, the
tools and the fence round them, an edit of the config undone when it does not
load. `scripts/test_claude.py` is the same assistant from the editor's side.

    python3 scripts/test_claude_agent.py [substring of a test's name]

Skips without `ant`. Takes about five seconds: the tests run side by side.
"""

import concurrent.futures
import importlib.util
import json
import os
import queue
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import traceback

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from fake_claude import (ANT, FakeClaude, breaks, compaction, fails, fallback, stops, text, thinking, tool)  # noqa: E402

AGENT = os.path.join(HERE, "..", "runtime", "claude_agent.py")
MODEL = "claude-opus-5-6"


class Child:
    """The agent, with this test standing where the editor does."""

    def __init__(self, api, ant=ANT, env=None, **answers):
        self.root = os.path.realpath(tempfile.mkdtemp(prefix="zemacs-agent-"))
        for d in ("docs", "runtime", "home"):
            os.mkdir(os.path.join(self.root, d))
        self.config = self.file("home/init.lisp", '(set-tab-width 8)\n(message "hi")\n')
        self.file("docs/config.org", "* Settings\nset-tab-width sets it.\n")
        self.file("runtime/library.lisp", "(defun one () 1)\n(defun two () 2)\n")
        self.answers = dict({"load-config": "ok", "confirm-edit": "yes"}, **answers)
        self.asked, self.status, self.said, self.waiting = [], [], [], {}
        self.parts, self.states = {}, []  # the page of the answer, as an editor keeps it
        self.heard = queue.Queue()
        self.next = 0
        self.process = subprocess.Popen(
            [sys.executable, AGENT, ant, self.config, os.path.join(self.root, "runtime")],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env or api.env)
        threading.Thread(target=self.read, daemon=True).start()

    def file(self, name, words):
        path = os.path.join(self.root, name)
        with open(path, "w") as f:
            f.write(words)
        return path

    def __enter__(self):
        return self

    def __exit__(self, *_):
        try:
            self.process.stdin.close()
        except BrokenPipeError:
            pass
        try:
            self.process.wait(5)
        except subprocess.TimeoutExpired:
            self.process.kill()
        shutil.rmtree(self.root, ignore_errors=True)

    def send(self, **message):
        body = json.dumps(dict(message, jsonrpc="2.0")).encode()
        self.process.stdin.write(b"Content-Length: %d\r\n\r\n%s" % (len(body), body))
        self.process.stdin.flush()

    def read(self):
        out = self.process.stdout
        while True:
            line = out.readline()
            if not line:
                break
            length = int(line.split(b":")[1])
            out.readline()
            m = json.loads(out.read(length))
            method = m.get("method")
            if method is None:
                self.waiting.pop(m["id"]).set_result(m)
            elif method == "status":
                self.status.append(m["params"]["text"])
            elif method == "say":
                self.said.append(m["params"]["text"])
                self.parts[m["params"]["part"]] = m["params"]
            elif method == "tool":
                self.states.append((m["params"]["part"], m["params"]["name"], m["params"]["state"]))
                self.parts[m["params"]["part"]] = m["params"]
            else:
                self.asked.append((method, m["params"]))
                answer = self.answers.get(method, "ERROR: no such thing")
                if callable(answer):
                    answer = answer(m["params"])
                if answer is not None:
                    self.send(id=m["id"], result=answer)

    def start(self, method, **params):
        self.next += 1
        answer = self.waiting[self.next] = concurrent.futures.Future()
        self.send(id=self.next, method=method, params=params)
        return answer

    def ask(self, prompt, wait=True, model=MODEL):
        answer = self.start("ask", prompt=prompt, context="buffer: x", model=model)
        return answer.result(20)["result"]["text"] if wait else answer

    def page(self):
        """What a page of the last answer has on it, in order."""
        return [(p["name"], p["state"]) if "name" in p else p["text"] for _, p in sorted(self.parts.items())]

    def until(self, there, what):
        end = time.time() + 15
        while time.time() < end:
            if there():
                return
            time.sleep(0.02)
        raise AssertionError("never happened: %s" % what)


def same(got, want):
    assert got == want, "got  %r\nwant %r" % (got, want)


def among(part, whole):
    assert part in whole, "%r is not in %r" % (part, whole)


def ants(c):
    """The process ids of C's `ant`s."""
    return [int(p) for p in subprocess.run(["pgrep", "-P", str(c.process.pid)], stdout=subprocess.PIPE).stdout.split()]


def there(pid):
    return bool(subprocess.run(["ps", "-o", "pid=", "-p", str(pid)], stdout=subprocess.PIPE).stdout.strip())


# --- the request ------------------------------------------------------------

def test_every_string_reaches_the_api_as_it_is():
    spec = importlib.util.spec_from_file_location("claude_agent", AGENT)
    agent = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(agent)
    awkward = ["@", "@@", "@decorator\ndef f(): pass", "@/etc/hosts", "@file:///etc/hosts", "@data://x", "\\@",
               "\\@/etc/hosts", "\\@file:///etc/hosts", "\\\\@x", " @x", "\n@x", "\ufeff@x", "x@y", "", "-", "$(id)",
               "{{x}}", "null", "true", "1", "\x00\x01", "\u2028", "naïve ☃ 🦀", "'\"\\", "a: b", "- x", "!!int 3", "---\n",
               "half \ud83d", "@\ud83d"]
    want = [s.encode("utf-8", "replace").decode() if s.isascii() else re.sub("[\ud800-\udfff]", "\ufffd", s) for s in awkward]
    seen = []
    with FakeClaude({}) as api:
        api.reply = lambda body: seen.append(body) or (200, "text/event-stream", [])
        os.environ.update({k: v for k, v in api.env.items() if k.startswith("ANTHROPIC_")})
        agent.ANT = ANT
        body = {"model": "m", "max_tokens": 1, "messages": [{"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "@id", "content": s} for s in awkward]}],
            "metadata": {"@key": {"deep": ["@one", {"\\@two": "\\@three"}]}}}
        agent.ant(agent.Turn(), ["beta:messages", "create", "--stream", "--format", "jsonl"], lambda e: None, body)
    same([b["content"] for b in seen[0]["messages"][0]["content"]], want)
    same(seen[0]["metadata"], {"@key": {"deep": ["@one", {"\\@two": "\\@three"}]}})
    same(seen[0]["messages"][0]["content"][0]["tool_use_id"], "@id")


def test_a_request_says_what_it_should():
    with FakeClaude({"hello": [[thinking(), text("Hi there.")]]}) as api, Child(api) as c:
        same(c.ask("hello"), "Hi there.")
        body = api.requests[0]
        same(body["model"], MODEL)
        same(body["thinking"]["type"], "adaptive")
        same(body["output_config"], {"effort": "low"})
        same(body["fallbacks"], "default")
        same(body["context_management"], {"edits": [{"type": "compact_20260112"}]})
        same(body["cache_control"], {"type": "ephemeral"})
        same(body["system"][-1]["cache_control"], {"type": "ephemeral", "ttl": "1h"})
        among("set-tab-width sets it.", body["system"][0]["text"])
        assert body["max_tokens"] >= 32000 and body["stream"]
        same({t["name"] for t in body["tools"]},
             {"eval_lisp", "read_source", "edit_source", "read_file", "grep", "glob", "edit_config"})
        assert all(t["eager_input_streaming"] and t["input_schema"]["additionalProperties"] is False for t in body["tools"])
        sent = api.headers[0]
        among("compact-2026-01-12", sent["Anthropic-Beta"])
        among("server-side-fallback-2026-07-01", sent["Anthropic-Beta"])
        among("dummy", sent.get("Authorization", "") + sent.get("X-Api-Key", ""))
        among("thinking…", c.status)


def test_the_model_is_the_editors_to_name():
    with FakeClaude({"a": [[text("A.")]], "b": [[text("B.")]]}) as api, Child(api) as c:
        c.ask("a", model="claude-one")
        c.ask("b", model="claude-two")
        same([r["model"] for r in api.requests], ["claude-one", "claude-two"])


def test_models_are_the_ones_that_can_be_asked():
    with FakeClaude({}) as api, Child(api) as c:
        same(c.start("models").result(20)["result"], {"models": ["claude-opus-5-6", "claude-opus-5-5"]})


# --- the loop ---------------------------------------------------------------

def test_tools_run_and_their_results_go_back():
    turns = {"look": [[thinking(), tool(1, "eval_lisp", {"code": "(+ 1 2)"}), tool(2, "read_source", {"offset": 0})],
                      [thinking("Now I will change it."), text("Next. "), tool(3, "edit_source", {"old": "", "new": "@x"})],
                      [text("Done it.")]],
             "again": [[text("Still here.")]]}
    with FakeClaude(turns) as api, Child(api, **{"eval": "@3", "read-source": "\\@page", "edit-source": "edited"}) as c:
        same(c.ask("look"), "Done it.")
        same(api.results("toolu_1")[0], (False, "@3"))
        same(api.results("toolu_2")[0], (False, "\\@page"))
        same(api.results("toolu_3")[0], (False, "edited"))
        same(c.asked, [("eval", {"code": "(+ 1 2)"}), ("read-source", {"offset": 0}),
                       ("edit-source", {"old": "", "new": "@x"})])
        among("eval (+ 1 2)", c.status)
        among("Now I will change it.", c.said)
        same(c.ask("again"), "Still here.")
        same(api.wrong, [])  # the fake checks that the history only grew, thoughts and all


def test_a_turn_is_parts_in_order():
    """What a page of the conversation is made of: each part told by its number, so that
    the same one again is the same one further on."""
    turns = {"do it": [[thinking("First I look."), text("Looking."), tool(1, "eval_lisp", {"code": "(x)"}),
                        tool(2, "grep", {"pattern": "no such words"})],
                       [text("It is done. All of it.")]],
             "too long": [stops("max_tokens", text("Once upon"))]}
    with FakeClaude(turns) as api, Child(api, eval="ERROR: no x") as c:
        answer = c.ask("do it", wait=False).result(20)["result"]
        same(answer, {"text": "It is done. All of it.", "trouble": None})
        same(c.page(), ["First I look.", "Looking.", ("eval_lisp", "error"), ("grep", "ok"), "It is done. All of it."])
        same([c.parts[0]["note"], c.parts[1]["note"]], [True, False])
        same(c.parts[2]["input"], {"code": "(x)"})
        same(c.parts[2]["answer"], "ERROR: no x")
        same([s for p, _, s in c.states if p == 3], ["writing", "running", "ok"])
        c.parts.clear()
        said = c.ask("too long")
        among("Cut off", said)
        same(c.page(), [said])  # with what was added to it


def test_what_it_would_ask_with():
    with FakeClaude({}) as api, Child(api) as c:
        about = c.start("about").result(20)["result"]
        among("ant version", about["version"])
        same([about["signed_in"], about["by_key"]], [True, True])
    with FakeClaude({}) as api:
        env = {k: v for k, v in api.env.items() if k != "ANTHROPIC_API_KEY"}
        with Child(api, env=env) as c:
            about = c.start("about").result(20)["result"]
            same([about["signed_in"], about["by_key"]], [False, False])


def test_trouble_has_a_kind():
    """Which a page needs to say what to do about it."""
    def kind(answer):
        return answer.result(60)["result"]["trouble"]
    turns = {"q": [fails(401, "authentication_error", "invalid x-api-key")],
             "r": [fails(404, "not_found_error", "no such model")],
             "slow": [[text("Once", hang=60)]]}
    with FakeClaude(turns) as api, Child(api) as c:
        same(kind(c.ask("q", wait=False)), "key")
        same(kind(c.ask("r", wait=False)), "model")
        slow = c.ask("slow", wait=False)
        c.until(lambda: c.said, "text")
        c.send(method="interrupt")
        same(kind(slow), "stopped")
    with FakeClaude({}) as api, Child(api, env=dict(api.env, ANTHROPIC_BASE_URL="http://127.0.0.1:9")) as c:
        same(kind(c.ask("anyone", wait=False)), "network")
    with FakeClaude({}) as api, Child(api, ant="/bin/echo") as c:
        same(kind(c.ask("anyone", wait=False)), "ant")


def test_a_call_that_is_wrong_is_not_run():
    turns = {"wrong": [[tool(1, "eval_lisp", raw='{"code": "(quit'), tool(2, "eval_lisp", {}),
                        tool(3, "eval_lisp", {"code": 5}), tool(4, "eval_lisp", {"code": "1", "force": "yes"}),
                        tool(5, "Bash", {"command": "id"}), tool(6, "read_source", raw='{"offset": NaN}'),
                        tool(7, "read_source", {"offset": True}), tool(8, "eval_lisp", raw="[1]"),
                        tool(9, "eval_lisp", raw="")],
                       [text("Sorry.")]]}
    with FakeClaude(turns) as api, Child(api) as c:
        same(c.ask("wrong"), "Sorry.")
        same(c.asked, [])
        for i, said in enumerate(["INVALID_JSON", "missing", "string", "no `force`", "not available", "INVALID_JSON",
                                  "integer", "INVALID_JSON", "missing"], 1):
            (failed, words), = api.results("toolu_%d" % i)
            assert failed, i
            among(said, words)
        same(api.wrong, [])


def test_a_call_cut_off_by_the_limit_is_not_run():
    # It parses, and is not what was meant.
    turns = {"long": [stops("max_tokens", tool(1, "eval_lisp", {"code": "(delete-everything)"})), [text("Smaller.")]]}
    with FakeClaude(turns) as api, Child(api, eval="ran") as c:
        same(c.ask("long"), "Smaller.")
        same(c.asked, [])
        assert api.results("toolu_1")[0][0]


def test_calls_cut_off_again_and_again_end_the_turn():
    cut = stops("max_tokens", text("Writing."), tool(1, "eval_lisp", {"code": "(half)"}))
    with FakeClaude({"long": [cut] * 9, "next": [[text("Yes.")]]}) as api, Child(api, eval="ran") as c:
        among("Writing.\n\n(Cut off", c.ask("long"))
        same(len(api.requests), 3)
        same(c.asked, [])
        same(c.ask("next"), "Yes.")
        same(api.wrong, [])


def test_an_answer_cut_off_by_the_limit_says_so():
    with FakeClaude({"long": [stops("max_tokens", text("So the"))], "go on": [[text("end.")]]}) as api, Child(api) as c:
        among("So the\n\n(Cut off", c.ask("long"))
        same(c.ask("go on"), "end.")
        same(api.wrong, [])


def test_a_paused_turn_goes_on():
    turns = {"p": [stops("pause_turn", text("One.")), [text("Two.")]]}
    with FakeClaude(turns) as api, Child(api) as c:
        c.ask("p")
        # The API takes a history that ends with the paused reply; this fake says
        # no to it, which is how the test knows it was sent.
        same([m["role"] for m in api.requests[1]["messages"]], ["user", "assistant"])


def test_a_refusal_is_said_and_forgotten():
    turns = {"bad": [stops("refusal", text("Well, fir"), type="refusal", category="cyber", explanation="It is about X.")],
             "good": [[text("Fine.")]]}
    with FakeClaude(turns) as api, Child(api) as c:
        said = c.ask("bad")
        among("declined", said)
        among("It is about X", said)
        assert "fir" not in said
        same(c.ask("good"), "Fine.")
        same(len(api.requests[-1]["messages"]), 1)
        same(api.wrong, [])


def test_a_model_that_takes_over_is_echoed_as_the_api_wants():
    turns = {"q": [[thinking(), text("The first half,"), tool(1, "eval_lisp", {"code": "1"}), fallback("a", "b"),
                    text("the second."), tool(2, "eval_lisp", {"code": "2"})], [text("End.")]]}
    with FakeClaude(turns) as api, Child(api, eval="ok") as c:
        same(c.ask("q"), "End.")
        same([b["type"] for b in api.requests[1]["messages"][1]["content"]], ["text", "fallback", "text", "tool_use"])
        same(c.asked, [("eval", {"code": "2"})])
        among("a passed this on to b", c.status)


def test_a_summary_goes_back_and_is_never_shown():
    turns = {"q": [[compaction("SECRET NOTES"), text("Answer.")]], "r": [[text("More.")]]}
    with FakeClaude(turns) as api, Child(api) as c:
        same(c.ask("q"), "Answer.")
        c.ask("r")
        same(api.requests[1]["messages"][1]["content"][0]["content"], "SECRET NOTES")
        assert "SECRET" not in repr(c.said + c.status)
        same(api.wrong, [])


# --- what ends a turn early -------------------------------------------------

def test_a_stop_while_it_writes():
    turns = {"story": [[thinking(), text("Once upon a time " * 60, delay=0.05)]], "next": [[text("Yes.")]]}
    with FakeClaude(turns) as api, Child(api) as c:
        answer = c.ask("story", wait=False)
        c.until(lambda: c.said and "Once upon" in c.said[-1], "text")
        pid, = ants(c)
        c.send(method="interrupt")
        said = answer.result(5)["result"]["text"]
        among("Once upon", said)
        assert said.endswith("\n\nStopped."), said
        c.until(lambda: not there(pid), "ant gone")
        same(c.ask("next"), "Yes.")
        among("The user stopped you", json.dumps(api.requests[-1]))
        same(api.wrong, [])


def test_a_stop_while_it_thinks_or_writes_a_call():
    for block in (thinking("Hmm, let me", hang=10), tool(1, "eval_lisp", {"code": "(x)"}, hang=10)):
        with FakeClaude({"q": [[block]], "next": [[text("Yes.")]]}) as api, Child(api) as c:
            answer = c.ask("q", wait=False)
            c.until(lambda: api.requests, "a request")
            time.sleep(0.3)
            c.send(method="interrupt")
            same(answer.result(5)["result"]["text"], "Stopped.")
            same(c.ask("next"), "Yes.")
            same(c.asked, [])
            same(api.wrong, [])


def test_a_stop_while_a_tool_runs():
    turns = {"q": [[thinking(), text("Looking."), tool(1, "eval_lisp", {"code": "(slow)"}), tool(2, "eval_lisp", {"code": "(never)"})]],
             "next": [[text("Yes.")]]}
    with FakeClaude(turns) as api, Child(api, eval=lambda p: None) as c:  # the editor never answers
        answer = c.ask("q", wait=False)
        c.until(lambda: c.asked, "the eval")
        c.send(method="interrupt")
        same(answer.result(5)["result"]["text"], "Looking.\n\nStopped.")
        among("Looking.", c.said)
        same(len(c.asked), 1)
        same(c.ask("next"), "Yes.")
        assert api.results("toolu_1")[0][0] and api.results("toolu_2")[0][0]
        same(api.wrong, [])


def test_a_stop_with_nothing_under_way_stops_nothing():
    with FakeClaude({"a": [[text("A.")]], "b": [[text("B.")]]}) as api, Child(api) as c:
        c.send(method="interrupt")
        same(c.ask("a"), "A.")
        c.send(method="interrupt")
        same(c.ask("b"), "B.")


def test_the_editor_going_away_takes_ant_with_it():
    with FakeClaude({"q": [[text("word " * 200, delay=0.1)]]}) as api, Child(api) as c:
        c.ask("q", wait=False)
        c.until(lambda: c.said, "text")
        pid, = ants(c)
        c.process.stdin.close()
        same(c.process.wait(5), 0)
        c.until(lambda: not there(pid), "ant gone")


def test_an_agent_killed_in_the_middle_leaves_no_ant():
    # What `claude-new` does: `rpc-stop` gives the agent no time to tidy up.
    with FakeClaude({"q": [[text("word " * 200, delay=0.1)]]}) as api, Child(api) as c:
        c.ask("q", wait=False)
        c.until(lambda: c.said, "text")
        pid, = ants(c)
        c.process.kill()
        c.until(lambda: not there(pid), "ant gone")


def test_errors_are_a_line_and_the_next_question_works():
    turns = {"key": [fails(401, "authentication_error", "invalid x-api-key")],
             "busy": [fails(429, "rate_limit_error", "Slow down.")] * 3,
             "lost": [breaks(text("Half an"))],
             "later": [[tool(1, "eval_lisp", {"code": "1"})], fails(400, "invalid_request_error", "No.")],
             "fine": [[text("Fine.")]]}
    with FakeClaude(turns) as api, Child(api, eval="ok") as c:
        said = c.ask("key")
        among("claude: invalid x-api-key", said)
        among("ANTHROPIC_API_KEY is set", said)
        among("rate limited", c.ask("busy"))
        among("connection was lost", c.ask("lost"))
        same(len(api.requests[-1]["messages"]), 1)  # nothing of the ones that failed
        among("No.", c.ask("later"))
        same(c.ask("fine"), "Fine.")
        same(api.wrong, [])


def test_a_missing_sign_in_says_which_command_to_run():
    with FakeClaude({"q": [fails(401, "authentication_error", "Missing credentials")]}) as api:
        env = {k: v for k, v in api.env.items() if k != "ANTHROPIC_API_KEY"}  # the config directory is still the empty one
        with Child(api, env=env) as c:
            among("M-x claude-login", c.ask("q"))


def test_an_ant_that_is_not_anthropics():
    with FakeClaude({}) as api:
        apache = os.path.join(api.config, "ant")
        with open(apache, "w") as f:
            f.write("#!/bin/sh\necho 'Apache Ant(TM) version 1.10.14'\n")
        os.chmod(apache, 0o755)
        with Child(api, ant=apache) as c:
            among("not Anthropic's", c.ask("q"))
        with Child(api, ant="/no/such/ant") as c:
            among("could not run ant", c.ask("q"))


# --- the fence, and the config ----------------------------------------------

def test_the_files_it_may_read_and_the_ones_it_may_not():
    with FakeClaude({"q": [[text("x")]]}) as api, Child(api) as c:
        key = c.file("home/anthropic-key", "sk-secret")
        beside = c.file("docs-private", "sk-secret")
        os.symlink(key, os.path.join(c.root, "docs", "link.org"))
        os.symlink(os.path.join(c.root, "home"), os.path.join(c.root, "runtime", "home"))
        no = [key, beside, "docs/../home/anthropic-key", "docs/link.org", "runtime/home/anthropic-key",
              "~/.ssh/id_rsa", "/etc/passwd", "."]
        yes = ["docs/config.org", c.config, "runtime/library.lisp"]
        api.turns["q"] = [[tool(i, "read_file", {"path": p}) for i, p in enumerate(no + yes)]
                          + [tool(100, "grep", {"pattern": "sk-secret"}), tool(101, "grep", {"pattern": "x", "path": key}),
                             tool(102, "glob", {"pattern": "*"}), tool(103, "grep", {"pattern": "defun .w"}),
                             tool(104, "read_file", {"path": "runtime/library.lisp", "line": 2}),
                             tool(105, "read_file", {"path": "docs/none.org"}),
                             tool(106, "grep", {"pattern": "("}), tool(107, "grep", {"pattern": "tab", "include": "*.org"}),
                             tool(108, "glob", {"pattern": "runtime/*.lisp"})],
                         [text("Read.")]]
        same(c.ask("q"), "Read.")
        for i, p in enumerate(no):
            (failed, words), = api.results("toolu_%d" % i)
            assert failed and "sk-secret" not in words, p
            among("readable", words)
        for i, p in enumerate(yes, len(no)):
            same((p, api.results("toolu_%d" % i)[0][0]), (p, False))
        # The one mention of it is the grep that asked for it.
        assert "sk-secret" not in json.dumps(api.requests).replace('"pattern": "sk-secret"', "")
        same(api.results("toolu_100")[0], (False, "Nothing matches."))
        assert api.results("toolu_101")[0][0]
        among("docs/config.org", api.results("toolu_102")[0][1])
        assert "anthropic-key" not in api.results("toolu_102")[0][1]
        same(api.results("toolu_103")[0][1], "runtime/library.lisp:2:(defun two () 2)")
        among("Lines 2 to 3 of 3\n(defun two", api.results("toolu_104")[0][1])
        assert api.results("toolu_105")[0][0] and api.results("toolu_106")[0][0]
        same(api.results("toolu_107")[0][1], "docs/config.org:2:set-tab-width sets it.")
        same(api.results("toolu_108")[0][1], "runtime/library.lisp")


def test_an_edit_of_the_config():
    one, two = "(set-tab-width 8)", "(set-tab-width 2)"
    turns = {"edit": [[tool(1, "edit_config", {"old": "nowhere", "new": "x"}), tool(2, "edit_config", {"old": "", "new": "x"}),
                       tool(3, "edit_config", {"old": one, "new": two}), tool(4, "edit_config", {"old": two, "new": "(broken"}),
                       tool(5, "edit_config", {"old": two, "new": "@refused"})], [text("Edited.")]]}
    loads, asks = iter(["ok", "ERROR: end of file", "ok"]), iter(["yes", "yes", "no"])
    with FakeClaude(turns) as api, Child(api, **{"load-config": lambda p: next(loads),
                                                 "confirm-edit": lambda p: next(asks)}) as c:
        same(c.ask("edit"), "Edited.")
        for i in (1, 2):
            among("exactly once", api.results("toolu_%d" % i)[0][1])
        same(api.results("toolu_3")[0], (False, "Edited. The config was reloaded and loads cleanly."))
        among("UNDONE", api.results("toolu_4")[0][1])
        among("end of file", api.results("toolu_4")[0][1])
        among("declined", api.results("toolu_5")[0][1])
        same([m for m, _ in c.asked], ["confirm-edit", "load-config", "confirm-edit", "load-config", "load-config", "confirm-edit"])
        same(c.asked[0][1], {"file": c.config, "old": one, "new": two})
        with open(c.config) as f:
            same(f.read(), two + '\n(message "hi")\n')
        with open(c.config + ".before-claude") as f:
            same(f.read(), one + '\n(message "hi")\n')


def test_an_edit_that_cannot_be_written_leaves_the_config_as_it_was():
    raw = '{"old": "(set-tab-width 8)", "new": "\\ud83d"}'  # half a character: no such text in UTF-8
    with FakeClaude({"edit": [[tool(1, "edit_config", raw=raw)], [text("Ok.")]]}) as api, Child(api) as c:
        same(c.ask("edit"), "Ok.")
        assert api.results("toolu_1")[0][0]
        with open(c.config) as f:
            among("(set-tab-width 8)", f.read())


def test_a_config_changed_while_you_were_asked_is_not_overwritten():
    turns = {"edit": [[tool(1, "edit_config", {"old": "(set-tab-width 8)", "new": "(set-tab-width 2)"})], [text("Ok.")]]}
    with FakeClaude(turns) as api, Child(api) as c:
        c.answers["confirm-edit"] = lambda p: c.file("home/init.lisp", "(mine)\n") and "yes"
        c.ask("edit")
        assert api.results("toolu_1")[0][0]
        with open(c.config) as f:
            same(f.read(), "(mine)\n")


# --- reformat ---------------------------------------------------------------

def test_reformat_is_a_call_of_its_own():
    formats = [[text("<formatted>\n@a\n- b\n</formatted>")], [text("<formatted>\n- a")],
               [text("<formatted></formatted>")], stops("refusal", type="refusal", category=None)]
    with FakeClaude({"hi": [[text("Hi. " * 30, delay=0.03)]]}, formats) as api, Child(api) as c:
        chat = c.ask("hi", wait=False)
        ask = dict(text="@a - b\n\n", mode="org", width=70, model=MODEL)
        same(c.start("reformat", **ask).result(10)["result"], {"text": "@a\n- b\n\n"})
        assert not chat.done()  # beside the conversation, not after it
        same(api.reformats[0]["messages"][0]["content"][0]["text"],
             "Major mode: org\nWidth: 70\n\n<text>\n@a - b\n\n\n</text>")
        assert "tools" not in api.reformats[0]
        for said in ("whole text", "whole text", "declined"):
            among(said, c.start("reformat", **ask).result(10)["error"]["message"])
        among("Hi.", chat.result(20)["result"]["text"])


def main():
    if not os.access(ANT, os.X_OK):
        print("skipped: no ant (see M-x claude-setup)")
        return 0
    only = sys.argv[1] if len(sys.argv) > 1 else ""
    tests = {k: f for k, f in globals().items() if k.startswith("test_") and only in k}
    bad = 0
    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        for name, done in {k: pool.submit(f) for k, f in tests.items()}.items():
            try:
                done.result(60)
                print("ok    " + name[5:].replace("_", " "))
            except Exception as e:
                bad += 1
                line = [f.lineno for f in traceback.extract_tb(e.__traceback__) if f.filename == __file__][-1]
                print("FAIL  %s (line %d)\n%s: %s" % (name[5:].replace("_", " "), line, type(e).__name__, e))
    print("%d of %d passed" % (len(tests) - bad, len(tests)))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
