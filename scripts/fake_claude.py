"""A Messages API that says what it is told to, for the tests of `SPC a c`.

An HTTP server in the test's own process, speaking the streaming API (SSE) to a
real `ant`. Each question has its replies scripted, one per request, and every
request is kept, so a test can check what the model was told.

It is as strict as the API is where the agent could get it wrong: a tool call
with no result, a message with nothing in it, a thought sent back unsigned, and
above all a conversation that was *edited*. A thinking block's signature here is a
hash of everything before it, as the real one stands for, so a history that is
not append-only is refused with the API's own 400.

    with FakeClaude({"hello": [[text("Hi.")]]}) as api:
        subprocess.Popen(..., env=api.env)

`env` is the point of care. It names this server, a dummy key and an empty
config directory, all three, so that whatever `ant` does it has no real token to
send here, and no way to reach the real API.
"""

import hashlib
import json
import os
import shutil
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ANT = shutil.which("ant") or os.path.expanduser("~/.local/bin/ant")
MODELS = [("claude-opus-5-6", True), ("claude-opus-5-5", True), ("claude-haiku-4-5", False)]


# --- what a reply is made of ------------------------------------------------

def text(words, delay=0.0, hang=0.0):
    """WORDS, a word at a time DELAY apart, then nothing for HANG seconds."""
    return {"type": "text", "text": words, "delay": delay, "hang": hang}


def tool(i, name, args=None, raw=None, hang=0.0):
    """A call of NAME. RAW is its input as text, for one that is not JSON."""
    return {"type": "tool_use", "id": "toolu_%d" % i, "name": name,
            "raw": json.dumps(args) if raw is None else raw, "hang": hang}


def thinking(note="", hang=0.0):
    return {"type": "thinking", "note": note, "hang": hang}


def compaction(summary):
    return {"type": "compaction", "content": summary}


def fallback(a, b):
    return {"type": "fallback", "from": {"model": a}, "to": {"model": b}}


def stops(reason, *blocks, **details):
    """A reply that ends for REASON and not because it was done."""
    return {"stop": reason, "details": details or None, "blocks": list(blocks)}


def fails(status, kind, message):
    return {"status": status, "kind": kind, "message": message}


def breaks(*blocks):
    """A reply whose connection goes after BLOCKS."""
    return {"breaks": True, "blocks": list(blocks)}


# --- the rules --------------------------------------------------------------

def bare(value):
    """VALUE without `cache_control`, which is no part of what was said."""
    if isinstance(value, dict):
        return {k: bare(v) for k, v in value.items() if k != "cache_control"}
    return [bare(v) for v in value] if isinstance(value, list) else value


def signature(body, upto):
    before = [body.get("system"), sorted(body.get("tools") or [], key=lambda t: t["name"]), body["messages"][:upto]]
    return hashlib.sha256(json.dumps(bare(before), sort_keys=True).encode()).hexdigest()


def refused(body):
    """What the API would say is wrong with BODY, or None."""
    messages = body["messages"]
    if messages[0]["role"] != "user" or messages[-1]["role"] != "user":
        return "messages: must begin and end with a user message"
    if "disabled" in json.dumps(body.get("thinking")):
        return '"thinking.type.disabled" is not supported for this model.'
    due = []
    for i, m in enumerate(messages):
        where = "messages.%d" % i
        content = m["content"]
        if i and m["role"] == messages[i - 1]["role"]:
            return where + ": two in a row by the same role"  # allowed by the API, and never meant here
        if not content:
            return where + ": user messages must have non-empty content"
        results = [b["tool_use_id"] for b in content if b["type"] == "tool_result"]
        if sorted(results) != sorted(due):
            return where + ": `tool_use` ids were found without `tool_result` blocks immediately after: %s / %s" % (due, results)
        if [b["type"] for b in content[:len(results)]] != ["tool_result"] * len(results):
            return where + ": `tool_result` blocks must come first"
        due = [b["id"] for b in content if b["type"] == "tool_use"]
        for b in content:
            if b["type"] == "text" and not b["text"].strip():
                return where + ": text content blocks must contain non-whitespace text"
            if b["type"] == "tool_use" and not isinstance(b["input"], dict):
                return where + ": tool_use.input: Input should be an object"
            if b["type"] == "thinking" and b["signature"] != signature(body, i):
                return where + (": Invalid `signature` in `thinking` block. The block is bound to a "
                                "different conversation.")
    return None


# --- the server -------------------------------------------------------------

def event(kind, data):
    return ("event: %s\ndata: %s\n\n" % (kind, json.dumps(dict(data, type=kind)))).encode()


def stream(reply, body):
    blocks = reply["blocks"] if isinstance(reply, dict) else reply
    reply = reply if isinstance(reply, dict) else {}

    def delta(i, **what):
        return event("content_block_delta", {"index": i, "delta": what})

    yield event("message_start", {"message": {
        "id": "msg_fake", "type": "message", "role": "assistant", "model": body.get("model"), "content": [],
        "stop_reason": None, "stop_sequence": None, "usage": {"input_tokens": 10, "output_tokens": 1}}})
    for i, b in enumerate(blocks):
        start = {"text": {"type": "text", "text": ""},
                 "thinking": {"type": "thinking", "thinking": "", "signature": ""},
                 "tool_use": {"type": "tool_use", "id": b.get("id"), "name": b.get("name"), "input": {}},
                 "compaction": {"type": "compaction", "content": None},
                 "fallback": b}[b["type"]]
        yield event("content_block_start", {"index": i, "content_block": start})
        if b["type"] == "text":
            for word in b["text"].split(" "):
                time.sleep(b["delay"])
                yield delta(i, type="text_delta", text=word + " ")
        elif b["type"] == "thinking":
            for part in (b["note"][:7], b["note"][7:]):
                yield delta(i, type="thinking_delta", thinking=part)
        elif b["type"] == "tool_use":
            for at in range(0, len(b["raw"]), 9):
                yield delta(i, type="input_json_delta", partial_json=b["raw"][at:at + 9])
        elif b["type"] == "compaction":
            yield delta(i, type="compaction_delta", content=b["content"], encrypted_content=None)
        time.sleep(b.get("hang", 0))
        if b["type"] == "thinking":
            yield delta(i, type="signature_delta", signature=signature(body, len(body["messages"])))
        yield event("content_block_stop", {"index": i})
    if reply.get("breaks"):
        return
    stop = reply.get("stop") or ("tool_use" if any(b["type"] == "tool_use" for b in blocks) else "end_turn")
    yield event("message_delta", {"delta": {"stop_reason": stop, "stop_sequence": None,
                                            "stop_details": reply.get("details")}, "usage": {"output_tokens": 20}})
    yield event("message_stop", {})


class FakeClaude:
    """TURNS is {question: [reply, ...]}, one reply a request."""

    def __init__(self, turns, formats=()):
        self.turns, self.formats = turns, list(formats)
        self.served = {q: 0 for q in turns}
        self.requests, self.reformats, self.wrong, self.headers = [], [], [], []
        api = self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.0"

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers.get("content-length", 0))) or b"{}")
                api.headers.append(dict(self.headers))
                self.answer(*api.reply(body))

            def do_GET(self):
                self.answer(200, "application/json", [json.dumps({
                    "data": [{"type": "model", "id": m, "display_name": m, "created_at": "2026-01-01T00:00:00Z",
                              "capabilities": {"thinking": {"supported": True, "types": {"adaptive": {"supported": ok}}}}}
                             for m, ok in MODELS],
                    "has_more": False, "first_id": MODELS[0][0], "last_id": MODELS[-1][0]}).encode()])

            def answer(self, code, kind, chunks):
                try:
                    self.send_response(code)
                    self.send_header("content-type", kind)
                    self.end_headers()
                    for chunk in chunks:
                        self.wfile.write(chunk)
                        self.wfile.flush()
                except (BrokenPipeError, ConnectionResetError):
                    pass  # the client hung up: an interrupt

            def log_message(self, *args):
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.server.daemon_threads = True
        self.config = tempfile.mkdtemp(prefix="zemacs-fake-claude-")
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("ANTHROPIC_", "ZEMACS_CLAUDE"))}
        self.env.update(ANTHROPIC_BASE_URL="http://127.0.0.1:%d" % self.server.server_port,
                        ANTHROPIC_API_KEY="dummy-key-for-a-fake-server", ANTHROPIC_CONFIG_DIR=self.config)

    def __enter__(self):
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        return self

    def __exit__(self, *_):
        self.server.shutdown()
        self.server.server_close()
        shutil.rmtree(self.config, ignore_errors=True)

    def reply(self, body):
        def error(code, kind, message):
            return code, "application/json", [json.dumps(
                {"type": "error", "error": {"type": kind, "message": message}, "request_id": "req_fake"}).encode()]
        if "You lay text out" in json.dumps(body.get("system")):
            self.reformats.append(body)
            reply = self.formats.pop(0) if self.formats else [text("<formatted>\n- mi")]
        else:
            wrong = refused(body)
            self.requests.append(body)
            if wrong:
                self.wrong.append(wrong)
                return error(400, "invalid_request_error", wrong)
            q = self.question(body)
            if q not in self.turns or self.served[q] >= len(self.turns[q]):
                self.wrong.append("nothing scripted for %r" % q)
                return error(400, "invalid_request_error", self.wrong[-1])
            reply = self.turns[q][self.served[q]]
            self.served[q] += 1
        if isinstance(reply, dict) and "status" in reply:
            return error(reply["status"], reply["kind"], reply["message"])
        return 200, "text/event-stream", stream(reply, body)

    @staticmethod
    def question(body):
        """The question this request is about: the last text with the editor's
        state before it. Last within a message too, because after an interrupt
        the next question shares a message with the one that was stopped."""
        for m in reversed(body.get("messages", [])):
            for b in reversed(m["content"]):
                if "</editor-state>" in b.get("text", ""):
                    return b["text"].split("</editor-state>")[-1].strip()
        return None

    def results(self, tool_id):
        """Every tool_result the model was sent for TOOL_ID, as (is_error, text)."""
        return [(bool(b.get("is_error")), b["content"]) for body in self.requests for m in body["messages"]
                for b in m["content"] if b["type"] == "tool_result" and b["tool_use_id"] == tool_id]
