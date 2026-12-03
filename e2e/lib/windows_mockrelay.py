#!/usr/bin/env python3
"""Windows e2e relay with a complete Responses stream.

On top of the screenshot relay (crates/superba-gui/tools/screenshots/mockrelay.py):
- Every request's log line says how it authenticated (`auth_kind`: "account" with a
  `chatgpt-account-id` header, PAT mode; "bearer" otherwise). A Responses POST also
  logs its last user text (`last_user`, first 80 characters: the harness's own
  prompts), the E2E-... markers of all its user messages (`markers`: the thread's
  history), its number of input items (`n_input`), what the request ends with
  (`last_kind`), the names of the tools it offers (`tools`) and how it offers the
  built-in image tool (`image_tool`: "exec" in code mode, "function", or null).
- `POST .../images/generations` (the app's image tool in PAT mode,
  `<openai_base_url>/images/generations`) answers a generated 64x64 PNG in the
  Images API shape; its log line carries `mock: "image"`, never the prompt.
- A user message containing E2E-IMG, when the request offers the image tool, is
  answered with a call of Codex's `exec` tool running
  `tools.image_gen__imagegen(...)` and `generatedImage(...)` (code mode), or of the
  namespaced tool image_gen.imagegen; the request that carries the tool's output gets
  the usual "pong".
- A user message containing E2E-LONG is answered slowly: the stream starts, then
  pauses `long_secs` seconds (default 30) before the answer (a running turn).
- whoami and wham/accounts/check answer in the test relay's full shapes (a UUID
  account id, account_ordering, default_account_id, plan and structure).
- The fault file's key "__edge_open__" (a list of line ids) lifts --edge-block for
  those lines while it is there (PAT scenarios), "long_secs" sets the pause.
"""
import base64
import importlib.util
import json
import re
import struct
import sys
import threading
import time
import zlib
from pathlib import Path
from urllib.parse import urlsplit

source = Path(__file__).resolve().parents[2] / "crates/superba-gui/tools/screenshots/mockrelay.py"
spec = importlib.util.spec_from_file_location("screenshot_mockrelay", source)
relay = importlib.util.module_from_spec(spec)
spec.loader.exec_module(relay)
json_bytes = relay.json_bytes

# The event sequence of a one-message answer as the real Responses API streams it (and as the
# router's own fixtures model it, crates/superba-router/tests/common/responses.rs): the router's
# stats line waits for the final answer's output_text.done after its output_item.added.
RESPONSE_EVENTS = ("response.created", "response.in_progress", "response.output_item.added",
                   "response.content_part.added", "response.output_text.delta",
                   "response.output_text.done", "response.content_part.done",
                   "response.output_item.done", "response.completed")


def responses_stream(model, created_at):
    item_id, text = "msg_mock_pong", "pong"
    response = {"id": "resp_mock_pong", "object": "response", "created_at": created_at,
                "model": model, "status": "in_progress", "output": [], "error": None,
                "usage": None}
    part = {"type": "output_text", "text": text, "annotations": [], "logprobs": []}
    item = {"id": item_id, "type": "message", "role": "assistant", "status": "completed",
            "phase": "final_answer", "content": [part]}
    completed = {**response, "status": "completed", "output": [item],
                 "usage": {"input_tokens": 12, "output_tokens": 1, "total_tokens": 13,
                           "input_tokens_details": {"cached_tokens": 0},
                           "output_tokens_details": {"reasoning_tokens": 0}}}
    at = {"item_id": item_id, "output_index": 0, "content_index": 0}
    payloads = [
        {"response": response},
        {"response": response},
        {"output_index": 0, "item": {**item, "status": "in_progress", "content": []}},
        {**at, "part": {**part, "text": ""}},
        {**at, "delta": text, "logprobs": []},
        {**at, "text": text, "logprobs": []},
        {**at, "part": part},
        {"output_index": 0, "item": item},
        {"response": completed},
    ]
    events = [{"type": kind, "sequence_number": n, **payload}
              for n, (kind, payload) in enumerate(zip(RESPONSE_EVENTS, payloads))]
    return b"".join(b"event: " + e["type"].encode() + b"\ndata: " + json_bytes(e) + b"\n\n"
                    for e in events)

def sse(events):
    return b"".join(b"event: " + e["type"].encode() + b"\ndata: " + json_bytes(e) + b"\n\n" for e in events)


# ----------------------------------------------------------------------------- PAT additions
IMAGE_MARKER = "E2E-IMG"
LONG_MARKER = "E2E-LONG"
MARKER_RE = re.compile(r"E2E-[A-Z0-9][A-Z0-9-]*")
IMAGE_TOOL = "image_gen__imagegen"
IMAGE_EXEC = ('// @exec: {"yield_time_ms": 120000}\n'
              'const r = await tools.image_gen__imagegen({prompt: "A plain red square on a white background",'
              ' transparent_background: false});\n'
              'generatedImage(r);\n')
CONTROL_KEYS = ("__edge_open__", "long_secs")
# The token's account as a Krill line reports it (shapes of the test relay's answers,
# 2026-12): the desktop app 26.1123 shows "We couldn't load your account" for the
# screenshot relay's shorter accounts/check answer. The ids are made up; the account id
# is a UUID like the line's.
PAT_ACCOUNT_ID = "6f1c2a9e-1b7d-4c3e-9a55-0d6e2b7c4f10"
PAT_USER_ID = "user-MockDevUser0123456789"


def whoami_answer():
    return {"email": "dev@example.com", "chatgpt_user_id": PAT_USER_ID, "chatgpt_account_id": PAT_ACCOUNT_ID,
            "chatgpt_plan_type": "pro", "chatgpt_account_is_fedramp": False}


def accounts_answer():
    return {"accounts": [{"id": PAT_ACCOUNT_ID, "account_user_id": f"{PAT_USER_ID}__{PAT_ACCOUNT_ID}",
                          "account_user_role": "account-owner", "plan_type": "pro",
                          "workspace_backend_origin": "NO_CONSTRAINT", "account_routing_override": "NO_CONSTRAINT",
                          "structure": "personal", "is_zdr": False, "is_openai_internal": False}],
            "account_ordering": [PAT_ACCOUNT_ID], "default_account_id": PAT_ACCOUNT_ID}
_local = threading.local()
_calls = {"n": 0}
_calls_lock = threading.Lock()


def png(width=64, height=64, rgb=(220, 40, 40)):
    """A solid-colour RGB PNG (as e2e/lib/linefwd.py makes it)."""
    def chunk(kind, data):
        c = kind + data
        return struct.pack(">I", len(data)) + c + struct.pack(">I", zlib.crc32(c) & 0xFFFFFFFF)
    row = b"\x00" + bytes(rgb) * width
    raw = zlib.compress(row * height, 9)
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", raw) + chunk(b"IEND", b"")


def image_response(asked):
    return {"created": int(time.time()), "background": "opaque", "output_format": "png",
            "quality": "low", "size": "1024x1024",
            "data": [{"b64_json": base64.b64encode(png()).decode()}],
            "usage": {"input_tokens": 10, "output_tokens": 100, "total_tokens": 110,
                      "input_tokens_details": {"text_tokens": 10, "image_tokens": 0}}}


def _texts(content):
    if isinstance(content, str):
        return [content]
    if isinstance(content, list):
        return [c.get("text") for c in content if isinstance(c, dict) and isinstance(c.get("text"), str)]
    return []


def summarize(body):
    """What the harness needs of a Responses request (never the developer text)."""
    items = body.get("input")
    if isinstance(items, str):
        items = [{"type": "message", "role": "user", "content": items}]
    items = items if isinstance(items, list) else []
    users, last_kind, last_user = [], None, ""
    for it in items:
        if isinstance(it, dict) and it.get("type", "message") == "message" and it.get("role") == "user":
            users.append(" ".join(_texts(it.get("content"))))
    for it in reversed(items):
        if not isinstance(it, dict):
            continue
        kind = it.get("type", "message")
        if kind == "message" and it.get("role") in ("user", "assistant"):
            last_kind = it["role"]
            if last_kind == "user":
                last_user = " ".join(_texts(it.get("content")))
            break
        if kind in ("custom_tool_call_output", "function_call_output"):
            last_kind = "tool_output"
            break
    markers = []
    for text in users:
        for m in MARKER_RE.findall(text):
            if m not in markers:
                markers.append(m)
    last_user = " ".join(last_user.split())
    return {"n_input": len(items), "n_user": len(users), "last_kind": last_kind,
            "last_user": last_user[:80], "markers": markers,
            **tool_info(body.get("tools"), items)}


def tool_info(tools, items):
    """Which tools the request offers (names only) and how the image tool is offered:
    "exec" (inside Codex's code-mode `exec` tool, `tools.image_gen__imagegen`),
    "function" (a namespaced tool image_gen.imagegen) or None."""
    names, form = [], None

    def walk(ts, ns=None):
        nonlocal form
        for t in ts if isinstance(ts, list) else []:
            if not isinstance(t, dict):
                continue
            name = t.get("name") or t.get("type")
            if t.get("type") == "namespace":
                walk(t.get("tools"), name)
                continue
            full = f"{ns}.{name}" if ns else str(name)
            names.append(full)
            if name == "exec" and IMAGE_TOOL in (t.get("description") or ""):
                form = form or "exec"
            if (ns, name) == ("image_gen", "imagegen") or name in ("imagegen", IMAGE_TOOL):
                form = "function"
    walk(tools)
    for it in items:
        if isinstance(it, dict) and it.get("type") == "additional_tools":
            walk(it.get("tools"))
    return {"image_tool": form, "tools": names[:60]}


def tool_call_stream(model, created_at, call_id):
    """One call of Codex's code-mode `exec` tool that runs the built-in image tool."""
    item_id = "ctc_mock_" + call_id
    response = {"id": "resp_mock_" + call_id, "object": "response", "created_at": created_at,
                "model": model, "status": "in_progress", "output": [], "error": None, "usage": None}
    item = {"id": item_id, "type": "custom_tool_call", "status": "completed", "call_id": call_id,
            "name": "exec", "input": IMAGE_EXEC}
    completed = {**response, "status": "completed", "output": [item],
                 "usage": {"input_tokens": 12, "output_tokens": 30, "total_tokens": 42,
                           "input_tokens_details": {"cached_tokens": 0},
                           "output_tokens_details": {"reasoning_tokens": 0}}}
    kinds = ("response.created", "response.in_progress", "response.output_item.added",
             "response.custom_tool_call_input.delta", "response.custom_tool_call_input.done",
             "response.output_item.done", "response.completed")
    payloads = [{"response": response}, {"response": response},
                {"output_index": 0, "item": {**item, "status": "in_progress", "input": ""}},
                {"output_index": 0, "item_id": item_id, "call_id": call_id, "delta": IMAGE_EXEC},
                {"output_index": 0, "item_id": item_id, "call_id": call_id, "input": IMAGE_EXEC},
                {"output_index": 0, "item": item}, {"response": completed}]
    return sse([{"type": k, "sequence_number": n, **p} for n, (k, p) in enumerate(zip(kinds, payloads))])


def function_call_stream(model, created_at, call_id):
    """One call of the namespaced image tool image_gen.imagegen (when not in code mode)."""
    item_id = "fc_mock_" + call_id
    args = json.dumps({"prompt": "A plain red square on a white background", "transparent_background": False})
    response = {"id": "resp_mock_" + call_id, "object": "response", "created_at": created_at,
                "model": model, "status": "in_progress", "output": [], "error": None, "usage": None}
    item = {"id": item_id, "type": "function_call", "status": "completed", "call_id": call_id,
            "name": "imagegen", "namespace": "image_gen", "arguments": args}
    completed = {**response, "status": "completed", "output": [item],
                 "usage": {"input_tokens": 12, "output_tokens": 30, "total_tokens": 42,
                           "input_tokens_details": {"cached_tokens": 0},
                           "output_tokens_details": {"reasoning_tokens": 0}}}
    kinds = ("response.created", "response.in_progress", "response.output_item.added",
             "response.function_call_arguments.delta", "response.function_call_arguments.done",
             "response.output_item.done", "response.completed")
    payloads = [{"response": response}, {"response": response},
                {"output_index": 0, "item": {**item, "status": "in_progress", "arguments": ""}},
                {"output_index": 0, "item_id": item_id, "delta": args},
                {"output_index": 0, "item_id": item_id, "arguments": args},
                {"output_index": 0, "item": item}, {"response": completed}]
    return sse([{"type": k, "sequence_number": n, **p} for n, (k, p) in enumerate(zip(kinds, payloads))])


class Delayed(bytes):
    """A body written in two parts with a pause between them (a running turn)."""

    def __new__(cls, head, tail, pause):
        obj = super().__new__(cls, head + tail)
        obj.head, obj.pause = len(head), pause
        return obj


def control(path):
    """The harness's switches in the fault file (lifted edge blocks, the long pause)."""
    if not path:
        return {}
    try:
        data = json.loads(Path(path).read_text(encoding="utf-8") or "{}")
    except (OSError, ValueError):
        return {}
    return data if isinstance(data, dict) else {}


class EdgeBlock:
    """--edge-block lines, minus the ones the fault file's "__edge_open__" lists now."""

    def __init__(self, lines, fault_file):
        self.lines, self.fault_file = list(lines), fault_file

    def __contains__(self, line):
        opened = control(self.fault_file).get("__edge_open__") or []
        return line in self.lines and line not in opened

    def __iter__(self):
        return iter(self.lines)

    def __len__(self):
        return len(self.lines)


def windows_responses_stream(model, created_at):
    """The Responses answer for the request this thread is serving."""
    info = getattr(_local, "summary", None) or {}
    if info.get("last_kind") == "user" and IMAGE_MARKER in info.get("last_user", "") and info.get("image_tool"):
        with _calls_lock:
            _calls["n"] += 1
            call_id = f"call_img_{_calls['n']}"
        _local.answer = f"image_tool_call:{info['image_tool']}"
        if info["image_tool"] == "function":
            return function_call_stream(model, created_at, call_id)
        return tool_call_stream(model, created_at, call_id)
    body = responses_stream(model, created_at)
    if info.get("last_kind") == "user" and LONG_MARKER in info.get("last_user", ""):
        pause = control(getattr(_local, "fault_file", None)).get("long_secs", 30)
        _local.answer = f"long:{pause}"
        cut = body.index(b"event: response.output_item.added")
        return Delayed(body[:cut], body[cut:], float(pause))
    _local.answer = "pong"
    return body


def read_encoded_json(handler, encoding):
    """A compressed JSON body: Codex zstd-compresses Responses requests when it signs in
    to an account (PAT mode, `CodexAuth::uses_codex_backend`)."""
    BadRequest = _relay_module.BadRequest
    lengths = handler.headers.get_all("Content-Length", [])
    if len(lengths) != 1 or handler.headers.get("Transfer-Encoding"):
        raise BadRequest("A single Content-Length is required")
    size = _relay_module.integer(lengths[0], "Content-Length", 1, 8_388_608)
    raw = handler.rfile.read(size)
    if len(raw) != size:
        raise BadRequest("Incomplete request body")
    try:
        if encoding == "zstd":
            import zstandard
            body = zstandard.ZstdDecompressor().decompressobj().decompress(raw)
        elif encoding == "gzip":
            body = zlib.decompress(raw, 16 + zlib.MAX_WBITS)
        else:
            raise BadRequest("Unsupported Content-Encoding")
        value = json.loads(body)
    except BadRequest:
        raise
    except Exception:
        raise BadRequest("Request body must be compressed JSON") from None
    if not isinstance(value, dict):
        raise BadRequest("Request body must be a JSON object")
    _local.encoding = encoding
    return value


_relay_module = None


def install(relay):
    """Hook the PAT additions into the screenshot relay's handler."""
    global _relay_module
    _relay_module = relay
    handler = relay.Handler
    orig_route, orig_read_json, orig_reply = handler.route, handler.read_json, handler.reply
    orig_init = relay.Relay.__init__

    def relay_init(self, config, *a, **kw):
        orig_init(self, config, *a, **kw)
        if not isinstance(config.edge_block, EdgeBlock):
            config.edge_block = EdgeBlock(config.edge_block or [], getattr(config, "fault_file", None))

    def read_json(self):
        encoding = (self.headers.get("Content-Encoding") or "").strip().lower()
        if encoding in ("", "identity"):
            value = orig_read_json(self)
        else:
            value = read_encoded_json(self, encoding)
        _local.summary = summarize(value)
        return value

    def route(self):
        _local.summary = None
        _local.answer = None
        _local.encoding = None
        cfg = self.server.relay.config
        _local.fault_file = getattr(cfg, "fault_file", None)
        names = {k.lower() for k in self.headers.keys()}
        acct = self.headers.get("chatgpt-account-id")
        meta = {"auth_kind": "account" if acct else ("bearer" if "authorization" in names else "none")}
        if acct:
            meta["account_ok"] = acct == PAT_ACCOUNT_ID
        path = urlsplit(self.path).path
        if (self.command == "GET" and path in (relay.WHOAMI, relay.ACCOUNTS)
                and self.server.line not in cfg.edge_block
                and self.headers.get_all("Authorization", []) == ["Bearer " + cfg.api_key]):
            self.request_meta = meta
            return 200, (whoami_answer() if path == relay.WHOAMI else accounts_answer()), {}
        if self.command == "POST" and path.endswith("/images/generations"):
            self.request_meta = meta
            if self.headers.get_all("Authorization", []) != ["Bearer " + cfg.api_key]:
                return 401, relay.error("Invalid API key", "invalid_api_key"), {}
            asked = read_json(self)
            self.request_meta = {**meta, "mock": "image", "model": asked.get("model"),
                                 "size": asked.get("size"), "fields": sorted(asked)}
            return 200, image_response(asked), {}
        out = orig_route(self)
        extra = dict(meta)
        info = getattr(_local, "summary", None)
        if info and self.command == "POST" and "responses" in path:
            extra.update(info)
            if _local.answer:
                extra["answer"] = _local.answer
            if _local.encoding:
                extra["encoding"] = _local.encoding
        self.request_meta = {**(getattr(self, "request_meta", None) or {}), **extra}
        return out

    def reply(self, status, payload, headers=None):
        if not isinstance(payload, Delayed):
            return orig_reply(self, status, payload, headers)
        # As the original reply, with a pause after the stream's first events.
        headers = headers or {}
        path = urlsplit(getattr(self, "path", "")).path.replace(self.server.relay.config.api_key, "[redacted]")
        self.server.relay.log(self.server.line, self.command, path, status, getattr(self, "request_meta", None))
        self.close_connection = True
        try:
            self.send_response(status)
            self.send_header("Content-Type", headers.get("Content-Type", "application/json"))
            self.send_header("Content-Length", str(len(payload)))
            self.send_header("Connection", "close")
            self.send_header("Access-Control-Allow-Origin", "*")
            for name, value in headers.items():
                if name != "Content-Type":
                    self.send_header(name, value)
            self.end_headers()
            raw = bytes(payload)
            self.wfile.write(raw[:payload.head])
            self.wfile.flush()
            self.connection.settimeout(payload.pause + 30)
            time.sleep(payload.pause)
            self.wfile.write(raw[payload.head:])
        except (BrokenPipeError, ConnectionResetError, TimeoutError, OSError):
            pass

    relay.Relay.__init__ = relay_init
    handler.read_json, handler.route, handler.reply = read_json, route, reply
    relay.responses_stream = windows_responses_stream


def self_test():
    """The final-answer item and done events used by the router's stats line."""
    events = [json.loads(line[6:]) for line in responses_stream("test-model", 123).splitlines()
              if line.startswith(b"data: ")]
    assert [event["type"] for event in events] == list(RESPONSE_EVENTS)
    assert [event["sequence_number"] for event in events] == list(range(len(events)))
    by_type = {event["type"]: event for event in events}
    added = by_type["response.output_item.added"]["item"]
    done = by_type["response.output_item.done"]["item"]
    completed = events[-1]["response"]
    assert added["phase"] == "final_answer" and added["id"] == done["id"]
    assert done == completed["output"][0]
    text = done["content"][0]["text"]
    for kind, field in (("response.output_text.delta", "delta"), ("response.output_text.done", "text")):
        assert by_type[kind][field] == text
        assert by_type[kind]["item_id"] == added["id"]
    assert by_type["response.content_part.done"]["part"] == done["content"][0]
    assert completed["usage"]["total_tokens"] == 13
    # PAT additions: request summary, the image tool call, the PNG.
    body = {"input": [{"type": "additional_tools", "tools": [{"type": "namespace", "name": "functions", "tools": [
                          {"type": "custom", "name": "exec", "description": "tools." + IMAGE_TOOL}]}]},
                      {"type": "message", "role": "developer", "content": [{"type": "input_text", "text": "x"}]},
                      {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "E2E-T1: hi"}]},
                      {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "pong"}]},
                      {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "E2E-IMG: draw"}]},
                      {"type": "configuration_update"}]}
    info = summarize(body)
    assert info["last_kind"] == "user" and info["markers"] == ["E2E-T1", "E2E-IMG"] and info["image_tool"] == "exec", info
    fn = summarize({"input": body["input"][1:], "tools": [{"type": "namespace", "name": "image_gen", "tools": [
        {"type": "function", "name": "imagegen"}]}]})
    assert fn["image_tool"] == "function" and "image_gen.imagegen" in fn["tools"], fn
    _local.summary = fn
    events = [json.loads(line[6:]) for line in windows_responses_stream("m", 1).splitlines()
              if line.startswith(b"data: ")]
    done = [e for e in events if e["type"] == "response.output_item.done"][0]["item"]
    assert done["type"] == "function_call" and done["namespace"] == "image_gen" and done["name"] == "imagegen"
    _local.summary = info
    events = [json.loads(line[6:]) for line in windows_responses_stream("m", 1).splitlines()
              if line.startswith(b"data: ")]
    done = [e for e in events if e["type"] == "response.output_item.done"][0]["item"]
    assert done["type"] == "custom_tool_call" and done["name"] == "exec" and IMAGE_TOOL in done["input"]
    _local.summary = summarize({"input": body["input"] + [{"type": "custom_tool_call_output", "call_id": "c"}]})
    assert _local.summary["last_kind"] == "tool_output"
    assert b"pong" in windows_responses_stream("m", 1)
    _local.summary = summarize({"input": "E2E-LONG-1: wait"})
    long = windows_responses_stream("m", 1)
    assert isinstance(long, Delayed) and long.pause == 30 and bytes(long).startswith(b"event: response.created")
    p = png()
    assert p.startswith(b"\x89PNG") and struct.unpack(">II", p[16:24]) == (64, 64)
    assert image_response({})["data"][0]["b64_json"]
    print("Windows Responses stream self-test ok")


def main(argv=None):
    if relay.parse_args(argv).self_test:
        # Check the unchanged screenshot relay with its original stream contract,
        # then check the Windows stream contract separately.
        relay.self_test()
        self_test()
        return 0
    install(relay)
    return relay.main(argv)


if __name__ == "__main__":
    sys.exit(main())
