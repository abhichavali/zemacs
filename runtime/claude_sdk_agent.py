#!/usr/bin/env python3
"""Claude, as a child of the editor — on the Claude Agent SDK.

The same job as `claude_agent.py` and the same pipe to the editor (JSON-RPC 2.0,
`Content-Length` framed, on this process's own stdin and stdout):

    editor -> here   ask {prompt, context}  -> {text}
                     interrupt              (notification: stop the turn)
    here -> editor   eval {code}            -> printed value, or "ERROR: ..."
                     load-config {}         -> "ok", or the error LOAD signalled
                     status {text}          (notification: one line of progress)

What differs is who runs the loop. `claude_agent.py` is the Messages API by
hand: its own tool loop, its own file tools, no streaming, no way to stop a turn
short of killing it. Here the SDK runs the loop, and that buys the four things
the hand-written one lists as ceilings — the answer streams, a turn can be
interrupted with its conversation intact, a long conversation is compacted
rather than overflowing, and reading and editing files are the SDK's own Read,
Grep, Glob and Edit instead of three reimplementations of them.

So this file is only what is particular to the editor:

  * one tool of its own, `eval_lisp`, which is a round trip to the image;
  * a fence (`fence`, a PreToolUse hook) around the built-in tools: they may
    read `docs/`, `runtime/` and the config file, and edit the config file, and
    nothing else — in particular not the rest of ~/.zemacs.d, where keys live;
  * the reload after an edit (`reloaded`, a PostToolUse hook), which puts the
    file back if it no longer loads and tells the model why.

The SDK is the one thing in `runtime/` that has to be installed, so it lives in
a venv of its own and `claude.lisp' uses this file only when that venv exists:

    uv venv ~/.zemacs.d/claude-venv
    uv pip install --python ~/.zemacs.d/claude-venv/bin/python claude-agent-sdk

The SDK drives a bundled Claude Code binary as *its* child, over pipes of its
own, which is why this process is free to keep its stdin and stdout for the
editor. That binary is pointed at a config directory of its own
(`CLAUDE_CONFIG_DIR`) with every settings source off, so none of your Claude
Code setup — CLAUDE.md, hooks, MCP servers, memory — leaks into the editor's
assistant, and it authenticates with the API key and nothing else.

Environment: ANTHROPIC_API_KEY (else the key file passed as argv[1]),
ZEMACS_CLAUDE_MODEL, ANTHROPIC_BASE_URL (the SDK's own; a test points it at a
fake).
"""

import asyncio
import json
import os
import shutil
import sys
import threading
import time

from claude_agent_sdk import (
    ClaudeAgentOptions,
    ClaudeSDKClient,
    HookMatcher,
    ResultMessage,
    StreamEvent,
    create_sdk_mcp_server,
    tool,
)

MODEL = os.environ.get("ZEMACS_CLAUDE_MODEL", "claude-opus-5-5")
MAX_RESULT = 20_000  # characters of one eval sent back to the model

KEY_FILE, CONFIG, RUNTIME = (sys.argv + [None] * 4)[1:4]
RUNTIME = os.path.realpath(RUNTIME or ".")
DOCS = os.path.realpath(os.path.join(RUNTIME, "..", "docs"))
CONFIG = os.path.realpath(CONFIG) if CONFIG else None
EVAL = "mcp__editor__eval_lisp"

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
in their config file, %(config)s, with Edit. Change the existing line that sets \
the thing rather than appending a second one; a setting stated twice is a bug \
the user finds months later. Match the file's commenting style — comments there \
explain why.
- Every Edit of the config is followed by a reload, and the file is put back if \
it no longer loads; you are told when that happens. New commands go above the \
final (refresh-commands).
- The configuration reference below is complete for everyday settings. For \
anything else, Read and Grep the full documentation in %(docs)s and the shipped \
Lisp in %(runtime)s. Those two directories and the config file are the only \
paths the file tools may touch, and the config file is the only one you may \
edit. Look a function up before calling one you are not sure exists: an unknown \
function is an error, and a wrong guess at a `%%do` verb fails silently.

What to know about the image:
- It runs one form at a time and nothing can interrupt it. Never evaluate \
something that loops, sleeps or waits for input.
- Commands that need the application (find-file, save-file, git, dired, \
terminals) take effect a frame later: a reader in the same form still sees the \
old state. Check in a second `eval_lisp` call.
- Buffer offsets are character indices from 0. `replace-region` is the atomic edit.
- Never read or print key files in ~/.zemacs.d.

When you are done, answer in one or two plain sentences: what changed, and \
whether it was saved to the config. The reply is shown in a status line, so no \
markdown and no lists.

# Configuration reference (docs/config.org)

"""


# --- the pipe to the editor -------------------------------------------------

def send(message):
    body = json.dumps(message).encode()
    out = sys.stdout.buffer
    out.write(b"Content-Length: %d\r\n\r\n" % len(body))
    out.write(body)
    out.flush()


def receive():
    """One framed message, or None when the editor has hung up. Blocking: this
    runs on the reader thread and nowhere else."""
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
    return None if length is None else json.loads(sys.stdin.buffer.read(length))


def reader(loop, inbox):
    """Stdin is a blocking pipe and the SDK is asyncio, so one thread does the
    reading and hands each message to the loop. `None` last, for hang-up."""
    while True:
        message = receive()
        loop.call_soon_threadsafe(inbox.put_nowait, message)
        if message is None:
            return


pending = {}  # our request id -> the future waiting on the editor's answer
_next_id = 0


async def editor(method, params):
    """Ask the editor to do something and wait for its answer."""
    global _next_id
    _next_id += 1
    mine = "a%d" % _next_id  # a string, so it can never collide with the editor's integers
    pending[mine] = asyncio.get_running_loop().create_future()
    send({"jsonrpc": "2.0", "id": mine, "method": method, "params": params})
    return await pending[mine]


def status(text):
    send({"jsonrpc": "2.0", "method": "status", "params": {"text": text}})


# --- the one tool, and the two hooks ----------------------------------------

@tool(
    "eval_lisp",
    "Evaluate Common Lisp forms in the running editor (package ZEMACS) and return what was "
    "printed followed by the last value, or `ERROR: ...`. Use it to change editor state live "
    "and to inspect it.",
    {"code": str},
)
async def eval_lisp(args):
    code = args.get("code", "")
    status("claude: eval %s" % " ".join(code.split())[:70])
    out = str(await editor("eval", {"code": code}))[:MAX_RESULT]
    return {"content": [{"type": "text", "text": out}], "is_error": out.startswith("ERROR:")}


def inside(path, *roots):
    path = os.path.realpath(path)
    return any(path == r or path.startswith(r + os.sep) for r in roots if r)


before_edit = {}  # tool_use_id -> the config as it was, for `reloaded` to put back
backed_up = False


def deny(reason):
    return {"hookSpecificOutput": {"hookEventName": "PreToolUse",
                                   "permissionDecision": "deny",
                                   "permissionDecisionReason": reason}}


async def fence(input_data, tool_use_id, context):
    """Which files the built-in tools may touch. A hook and not a permission
    rule, because a hook is asked about every call, allowed ones included."""
    global backed_up
    name, args = input_data.get("tool_name"), input_data.get("tool_input") or {}
    if name == EVAL:
        return {}
    if name == "Edit":
        if not CONFIG or os.path.realpath(args.get("file_path", "")) != CONFIG:
            return deny("Only the config file, %s, may be edited." % CONFIG)
        with open(CONFIG, encoding="utf-8") as f:
            before_edit[tool_use_id] = f.read()
        if not backed_up:  # once a session: the file before Claude first touched it
            shutil.copyfile(CONFIG, CONFIG + ".before-claude")
            backed_up = True
        status("claude: editing the config")
        return {}
    if name in ("Read", "Grep", "Glob"):
        path = args.get("file_path") or args.get("path") or DOCS
        if not os.path.isabs(path):
            path = os.path.join(DOCS, path)
        if inside(path, DOCS, RUNTIME, CONFIG):
            status("claude: %s %s" % (name.lower(), os.path.basename(path.rstrip("/"))))
            return {}
        return deny("Only %s, %s and %s are readable." % (DOCS, RUNTIME, CONFIG))
    return deny("%s is not available here." % name)


async def reloaded(input_data, tool_use_id, context):
    """After an Edit of the config: reload it, and undo the edit if it no longer
    loads. The model reads the outcome either way."""
    before = before_edit.pop(tool_use_id, None)
    if before is None:
        return {}
    result = await editor("load-config", {})
    if result == "ok":
        note = "The config was reloaded and loads cleanly."
    else:
        with open(CONFIG, "w", encoding="utf-8") as f:
            f.write(before)
        await editor("load-config", {})
        note = ("The edited config did not load, so the edit was UNDONE and the file is as it "
                "was before. %s" % result)
    return {"hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": note}}


# --- the agent --------------------------------------------------------------

def api_key():
    key = os.environ.get("ANTHROPIC_API_KEY", "").strip()
    if not key and KEY_FILE and os.path.isfile(KEY_FILE):
        with open(KEY_FILE, encoding="utf-8") as f:
            key = f.read().strip()
    return key


def options():
    try:
        with open(os.path.join(DOCS, "config.org"), encoding="utf-8") as f:
            reference = f.read()
    except OSError:
        reference = "(docs/config.org is missing; Grep the docs instead.)"
    home = os.path.join(os.path.dirname(KEY_FILE or os.path.expanduser("~/.zemacs.d/x")), "claude-agent")
    return ClaudeAgentOptions(
        model=MODEL,
        effort="medium",
        system_prompt=SYSTEM % {"config": CONFIG, "docs": DOCS, "runtime": RUNTIME} + reference,
        cwd=DOCS,
        tools=["Read", "Grep", "Glob", "Edit"],
        mcp_servers={"editor": create_sdk_mcp_server("editor", tools=[eval_lisp])},
        allowed_tools=["Read", "Grep", "Glob", "Edit", EVAL],
        permission_mode="dontAsk",  # nothing outside that list, and nobody to ask
        hooks={
            "PreToolUse": [HookMatcher(hooks=[fence])],
            "PostToolUse": [HookMatcher(matcher="Edit", hooks=[reloaded])],
        },
        include_partial_messages=True,
        # Nothing of the user's own Claude Code: no settings, no CLAUDE.md, no
        # memory, no connectors, and a config directory that is not ~/.claude.
        setting_sources=[],
        env={
            "ANTHROPIC_API_KEY": api_key(),
            "CLAUDE_CONFIG_DIR": home,
            "CLAUDE_CODE_DISABLE_AUTO_MEMORY": "1",
            "ENABLE_CLAUDEAI_MCP_SERVERS": "false",
        },
        stderr=lambda line: None,
    )


async def answer(client, prompt, context):
    """One question, start to finish. Answers the text for the status line."""
    await client.query("<editor-state>\n%s\n</editor-state>\n\n%s" % (context, prompt))
    said, shown, final = "", 0.0, None
    async for message in client.receive_response():
        if isinstance(message, StreamEvent):
            event = message.event
            if event.get("type") == "content_block_start":
                said = ""
            delta = event.get("delta") or {}
            if delta.get("type") == "text_delta":
                said += delta.get("text", "")
                # Every status is also a line in the message log, so a few a
                # second and not one per token.
                if time.monotonic() - shown > 0.3:
                    shown = time.monotonic()
                    status("claude: %s" % " ".join(said.split())[-160:])
        elif isinstance(message, ResultMessage):
            final = message
    if final is None:
        return "No answer came back."
    if final.subtype == "error_during_execution":
        return "Stopped."
    text = (final.result or "").strip()
    if final.is_error:
        hint = {401: " — check the key (M-x claude-set-key)", 429: " — rate limited, try again shortly"}
        return (text or "; ".join(final.errors or []) or "The request failed.") + hint.get(final.api_error_status, "")
    return text or "Done."


async def worker(asks, box):
    """Owns the SDK client for its whole life — connected, used and closed in
    one task, which is what the client asks for — and answers one question at a
    time from `asks`."""
    client = None
    try:
        while True:
            request = await asks.get()
            params = request.get("params") or {}
            try:
                if not api_key():
                    text = "No API key. Run M-x claude-set-key, or set ANTHROPIC_API_KEY."
                else:
                    if client is None:
                        status("claude: starting…")
                        client = ClaudeSDKClient(options=options())
                        await client.connect()
                        box["client"] = client
                    status("claude: thinking…")
                    text = await answer(client, params.get("prompt", ""), params.get("context", ""))
            except Exception as e:  # the SDK's errors are many; the user needs one line
                text = "claude: %s: %s" % (type(e).__name__, str(e)[:300])
            box["busy"] = False
            send({"jsonrpc": "2.0", "id": request["id"], "result": {"text": text}})
    finally:
        if client is not None:
            await client.disconnect()


async def main():
    loop = asyncio.get_running_loop()
    inbox, asks, box = asyncio.Queue(), asyncio.Queue(), {"client": None, "busy": False}
    threading.Thread(target=reader, args=(loop, inbox), daemon=True).start()
    work = asyncio.create_task(worker(asks, box))
    while True:
        message = await inbox.get()
        if message is None:
            break
        method = message.get("method")
        if method is None:  # the editor answering one of ours
            future = pending.pop(message.get("id"), None)
            if future and not future.done():
                error = message.get("error")
                future.set_result("ERROR: %s" % error.get("message", error) if error else message.get("result"))
        elif method == "ask" and "id" in message:
            box["busy"] = True
            asks.put_nowait(message)
        elif method == "interrupt":
            if box["client"] is not None and box["busy"]:
                await box["client"].interrupt()
        elif "id" in message:
            send({"jsonrpc": "2.0", "id": message["id"],
                  "error": {"code": -32601, "message": "%s is not implemented" % method}})
    work.cancel()
    try:
        await work
    except (asyncio.CancelledError, Exception):
        pass


if __name__ == "__main__":
    asyncio.run(main())
