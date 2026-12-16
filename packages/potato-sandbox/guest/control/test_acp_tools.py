#!/usr/bin/env python3
# Puppet Master: tests for pm-sbx-acp-tools (the host bridge) and pm-sbx-bot-tools (the bot's MCP stdio server). Written for this repo.
# The pure-logic tests run everywhere. The tests that use a real unix socket are skipped where socket.AF_UNIX is missing.
"""Run with: python -m unittest packages/potato-sandbox/guest/control/test_acp_tools.py -v
"""

import importlib.machinery
import importlib.util
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import unittest.mock

HERE = os.path.dirname(os.path.abspath(__file__))
TOKEN = "ab" * 16
OTHER_TOKEN = "cd" * 16
UNIX = hasattr(socket, "AF_UNIX")
TOOLS = [
    {"name": "echo_text", "description": "Echo a text.", "parameters": {"type": "object", "properties": {"text": {"type": "string"}}}},
]


def _load(module_name, filename):
    loader = importlib.machinery.SourceFileLoader(module_name, os.path.join(HERE, filename))
    spec = importlib.util.spec_from_loader(module_name, loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


ACP = _load("pm_sbx_acp_tools", "pm-sbx-acp-tools")
BOT = _load("pm_sbx_bot_tools", "pm-sbx-bot-tools")


def line_of(obj):
    return (json.dumps(obj) + "\n").encode("utf-8")


def start_line(**changes):
    spec = {"bot": "alpha", "token": TOKEN, "tools": TOOLS}
    spec.update(changes)
    return line_of({"start": spec})


def wait_until(predicate, seconds=10.0):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return True
        time.sleep(0.01)
    return False


class FakeOut:
    """Stands in for the host's stdout: keeps every line the bridge writes, decoded."""

    def __init__(self):
        self.lines = []
        self.lock = threading.Lock()

    def write(self, data):
        with self.lock:
            self.lines.append(json.loads(data))

    def flush(self):
        pass

    def calls(self):
        with self.lock:
            return [line["call"] for line in self.lines if "call" in line]


class FakeAsk:
    """Stands in for the bridge as the MCP side sees it."""

    def __init__(self, reply=None, error=None):
        self.reply, self.error, self.requests = reply, error, []

    def __call__(self, request):
        self.requests.append(request)
        if self.error is not None:
            raise self.error
        return self.reply


def start_call_thread(target, *args):
    """Runs target(*args) in a thread; returns (thread, holder) where holder["value"] gets the return value."""
    holder = {}

    def runner():
        holder["value"] = target(*args)

    thread = threading.Thread(target=runner, daemon=True)
    thread.start()
    return thread, holder


class StartTests(unittest.TestCase):
    def test_good_start_is_accepted(self):
        start = ACP.parse_start(start_line())
        self.assertEqual(start, {"bot": "alpha", "token": TOKEN, "tools": TOOLS})

    def test_bad_bot_name_is_refused(self):
        for bot in ("Bad Bot", "../up", "", "x" * 65):
            with self.subTest(bot=bot), self.assertRaises(ValueError):
                ACP.parse_start(start_line(bot=bot))

    def test_bad_token_is_refused(self):
        for token in ("zz" * 16, "ab" * 15, "ab" * 65, "AB" * 16):
            with self.subTest(token=token), self.assertRaises(ValueError):
                ACP.parse_start(start_line(token=token))

    def test_too_many_tools_is_refused(self):
        tools = [{"name": "t%d" % i} for i in range(65)]
        with self.assertRaises(ValueError):
            ACP.parse_start(start_line(tools=tools))
        self.assertEqual(len(ACP.parse_start(start_line(tools=tools[:64]))["tools"]), 64)

    def test_bad_tool_name_is_refused(self):
        for name in ("Bad-Name", "x" * 65, ""):
            with self.subTest(name=name), self.assertRaises(ValueError):
                ACP.parse_start(start_line(tools=[{"name": name}]))

    def test_oversized_or_non_json_start_is_refused(self):
        with self.assertRaises(ValueError):
            ACP.parse_start(b"x" * (262144 + 1))
        with self.assertRaises(ValueError):
            ACP.parse_start(b"not json\n")
        with self.assertRaises(ValueError):
            ACP.parse_start(line_of({"ready": True}))


class BridgeLogicTests(unittest.TestCase):
    """The request handling with no sockets: the bridge's methods called directly, the host as a FakeOut."""

    def setUp(self):
        self.out = FakeOut()
        self.bridge = ACP.Bridge({"bot": "alpha", "token": TOKEN, "tools": TOOLS}, self.out)

    def test_list_returns_the_start_tools(self):
        self.assertEqual(self.bridge.handle_request(line_of({"op": "list"})), {"tools": TOOLS})

    def test_tool_outside_the_start_list_is_refused_without_asking_the_host(self):
        reply = self.bridge.handle_request(line_of({"op": "call", "id": "c1", "tool": "rm_all", "args": {}}))
        self.assertFalse(reply["ok"])
        self.assertEqual(reply["id"], "c1")
        self.assertEqual(reply["error"]["code"], "TOOL_NOT_ALLOWED")
        self.assertEqual(self.out.calls(), [])

    def test_args_over_24k_are_refused(self):
        reply = self.bridge.handle_request(
            line_of({"op": "call", "id": "c2", "tool": "echo_text", "args": {"text": "x" * 24576}})
        )
        self.assertEqual(reply["error"]["code"], "ARGS_TOO_BIG")
        self.assertEqual(self.out.calls(), [])

    def test_call_reaches_the_host_and_the_answer_comes_back(self):
        thread, holder = start_call_thread(
            self.bridge.handle_request, line_of({"op": "call", "id": "c1", "tool": "echo_text", "args": {"text": "hi"}})
        )
        self.assertTrue(wait_until(lambda: len(self.out.calls()) == 1))
        call = self.out.calls()[0]
        self.assertEqual(call["tool"], "echo_text")
        self.assertEqual(call["args"], {"text": "hi"})
        self.assertRegex(call["id"], r"^[0-9a-f]{8}n[0-9]+$")
        self.bridge.deliver(line_of({"result": {"id": call["id"], "ok": True, "result": {"echoed": "hi"}}}))
        thread.join(10)
        self.assertEqual(holder["value"], {"id": "c1", "ok": True, "result": {"echoed": "hi"}})

    def test_too_many_waiting_calls_are_refused_without_asking_the_host(self):
        for i in range(8):
            start_call_thread(self.bridge.handle_request, line_of({"op": "call", "id": "w%d" % i, "tool": "echo_text", "args": {}}))
        self.assertTrue(wait_until(lambda: len(self.out.calls()) == 8))
        reply = self.bridge.handle_request(line_of({"op": "call", "id": "x", "tool": "echo_text", "args": {}}))
        self.assertEqual(reply["error"]["code"], "SANDBOX_BUSY")
        self.assertEqual(len(self.out.calls()), 8)
        for call in self.out.calls():
            self.bridge.deliver(line_of({"result": {"id": call["id"], "ok": True, "result": 1}}))

    def test_host_error_is_passed_to_the_client(self):
        thread, holder = start_call_thread(
            self.bridge.handle_request, line_of({"op": "call", "id": "c3", "tool": "echo_text", "args": {}})
        )
        self.assertTrue(wait_until(lambda: len(self.out.calls()) == 1))
        call_id = self.out.calls()[0]["id"]
        self.bridge.deliver(line_of({"result": {"id": call_id, "ok": False, "error": {"code": "DENIED", "message": "No."}}}))
        thread.join(10)
        self.assertEqual(holder["value"], {"id": "c3", "ok": False, "error": {"code": "DENIED", "message": "No."}})

    def test_concurrent_calls_each_get_their_own_answer_even_in_reverse_order(self):
        threads = {}
        for who in ("a", "b"):
            request = line_of({"op": "call", "id": "client-" + who, "tool": "echo_text", "args": {"who": who}})
            threads[who] = start_call_thread(self.bridge.handle_request, request)
        self.assertTrue(wait_until(lambda: len(self.out.calls()) == 2))
        ids = {call["args"]["who"]: call["id"] for call in self.out.calls()}
        self.assertNotEqual(ids["a"], ids["b"])
        for who in ("b", "a"):
            self.bridge.deliver(line_of({"result": {"id": ids[who], "ok": True, "result": {"who": who}}}))
        for who, (thread, holder) in threads.items():
            thread.join(10)
            self.assertEqual(holder["value"], {"id": "client-" + who, "ok": True, "result": {"who": who}})

    def test_no_answer_in_time_is_a_timeout_and_nothing_is_left_waiting(self):
        with unittest.mock.patch.object(ACP, "CALL_TIMEOUT", 0.2):
            reply = self.bridge.handle_request(line_of({"op": "call", "id": "c4", "tool": "echo_text", "args": {}}))
        self.assertEqual(reply["error"]["code"], "TIMEOUT")
        self.assertEqual(self.bridge.waiting, {})

    def test_unknown_and_malformed_host_lines_are_ignored(self):
        self.bridge.deliver(line_of({"result": {"id": "n999", "ok": True, "result": 1}}))
        self.bridge.deliver(line_of({"result": {"id": {"not": "a string"}, "ok": True}}))
        self.bridge.deliver(b"this is not json\n")
        self.assertEqual(self.bridge.waiting, {})

    def test_token_check(self):
        self.assertTrue(self.bridge.is_authorized(line_of({"token": TOKEN})))
        self.assertFalse(self.bridge.is_authorized(line_of({"token": OTHER_TOKEN})))
        self.assertFalse(self.bridge.is_authorized(line_of({"token": 5})))
        self.assertFalse(self.bridge.is_authorized(b"garbage\n"))


@unittest.skipUnless(UNIX, "needs unix sockets")
class SocketTests(unittest.TestCase):
    """The whole bridge through run(), over real pipes and a real unix socket. The host is the test."""

    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="acp-")
        self.path = os.path.join(self.dir, "alpha.sock")
        to_bridge_r, to_bridge_w = os.pipe()
        from_bridge_r, from_bridge_w = os.pipe()
        self.host_in = os.fdopen(to_bridge_w, "wb")
        self.bridge_in = os.fdopen(to_bridge_r, "rb")
        self.bridge_out = os.fdopen(from_bridge_w, "wb")
        self.host_out = os.fdopen(from_bridge_r, "rb")
        self.exit_code = None
        self.thread = None

    def tearDown(self):
        for handle in (self.host_in, self.host_out):
            handle.close()
        if self.thread is not None:
            self.thread.join(10)
        self.bridge_in.close()
        self.bridge_out.close()
        shutil.rmtree(self.dir, ignore_errors=True)

    def start(self, raw=None):
        def runner():
            self.exit_code = ACP.run(self.bridge_in, self.bridge_out, sock_dir=self.dir)

        self.thread = threading.Thread(target=runner, daemon=True)
        self.thread.start()
        self.host_in.write(raw if raw is not None else start_line())
        self.host_in.flush()

    def host_read(self):
        return json.loads(self.host_out.readline())

    def host_write(self, obj):
        self.host_in.write(line_of(obj))
        self.host_in.flush()

    def start_ready(self):
        self.start()
        self.assertEqual(self.host_read(), {"ready": True})

    def client(self, token=TOKEN):
        sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        sock.settimeout(20)
        sock.connect(self.path)
        sock.sendall(line_of({"token": token}))
        return sock

    def ask(self, sock, request):
        sock.sendall(line_of(request))
        return json.loads(sock.makefile("rb").readline())

    def test_bad_start_gets_bad_start_and_exit_2(self):
        self.start(start_line(bot="Bad Bot"))
        self.assertEqual(self.host_read(), {"error": "bad_start"})
        self.thread.join(10)
        self.assertEqual(self.exit_code, 2)

    def test_stale_socket_file_is_replaced(self):
        with open(self.path, "w", encoding="utf-8") as handle:
            handle.write("stale")
        self.start_ready()
        sock = self.client()
        self.assertEqual(self.ask(sock, {"op": "list"}), {"tools": TOOLS})
        sock.close()

    def test_list_over_the_socket(self):
        self.start_ready()
        sock = self.client()
        self.assertEqual(self.ask(sock, {"op": "list"}), {"tools": TOOLS})
        sock.close()

    def test_bad_token_closes_without_a_reply(self):
        self.start_ready()
        sock = self.client(OTHER_TOKEN)
        try:
            data = sock.recv(100)
        except ConnectionResetError:
            data = b""
        sock.close()
        self.assertEqual(data, b"")

    def test_refused_tool_over_the_socket_never_reaches_the_host(self):
        self.start_ready()
        sock = self.client()
        reply = self.ask(sock, {"op": "call", "id": "x1", "tool": "rm_all", "args": {}})
        sock.close()
        self.assertEqual(reply["error"]["code"], "TOOL_NOT_ALLOWED")

    def test_call_round_trip(self):
        self.start_ready()
        sock = self.client()
        thread, holder = start_call_thread(self.ask, sock, {"op": "call", "id": "c1", "tool": "echo_text", "args": {"text": "hi"}})
        call = self.host_read()["call"]
        self.assertEqual(call["tool"], "echo_text")
        self.host_write({"result": {"id": call["id"], "ok": True, "result": {"echoed": "hi"}}})
        thread.join(10)
        sock.close()
        self.assertEqual(holder["value"], {"id": "c1", "ok": True, "result": {"echoed": "hi"}})

    def test_two_clients_get_their_own_answers_in_reverse_order(self):
        self.start_ready()
        socks = {who: self.client() for who in ("a", "b")}
        threads = {
            who: start_call_thread(self.ask, sock, {"op": "call", "id": "c-" + who, "tool": "echo_text", "args": {"who": who}})
            for who, sock in socks.items()
        }
        calls = {}
        for _ in range(2):
            call = self.host_read()["call"]
            calls[call["args"]["who"]] = call["id"]
        for who in ("b", "a"):
            self.host_write({"result": {"id": calls[who], "ok": True, "result": {"who": who}}})
        for who, (thread, holder) in threads.items():
            thread.join(10)
            socks[who].close()
            self.assertEqual(holder["value"], {"id": "c-" + who, "ok": True, "result": {"who": who}})

    def test_no_host_answer_is_a_timeout_over_the_socket(self):
        self.start_ready()
        sock = self.client()
        with unittest.mock.patch.object(ACP, "CALL_TIMEOUT", 0.3):
            thread, holder = start_call_thread(self.ask, sock, {"op": "call", "id": "t1", "tool": "echo_text", "args": {}})
            self.host_read()
            thread.join(10)
        sock.close()
        self.assertEqual(holder["value"]["error"]["code"], "TIMEOUT")

    def test_stdin_eof_removes_the_socket_and_exits_0(self):
        self.start_ready()
        self.assertTrue(os.path.exists(self.path))
        self.host_in.close()
        self.thread.join(10)
        self.assertEqual(self.exit_code, 0)
        self.assertFalse(os.path.exists(self.path))

    def test_mcp_side_call_over_the_real_socket(self):
        self.start_ready()
        ask_fn = lambda request: BOT.ask(self.path, TOKEN, request)
        request = {"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "echo_text", "arguments": {"text": "hi"}}}
        thread, holder = start_call_thread(BOT.handle, request, ask_fn)
        call = self.host_read()["call"]
        self.host_write({"result": {"id": call["id"], "ok": True, "result": {"echoed": "hi"}}})
        thread.join(10)
        self.assertEqual(holder["value"]["result"]["content"][0]["text"], json.dumps({"echoed": "hi"}))
        self.assertNotIn("isError", holder["value"]["result"])


class McpTests(unittest.TestCase):
    """pm-sbx-bot-tools: the JSON-RPC handling with a fake bridge, so it runs on any platform."""

    def test_initialize_echoes_the_protocol_version(self):
        reply = BOT.handle({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}, FakeAsk())
        self.assertEqual(reply["id"], 1)
        self.assertEqual(reply["result"], {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "pm-bot-tools", "version": "1"}})

    def test_initialize_without_a_version_uses_the_default(self):
        reply = BOT.handle({"jsonrpc": "2.0", "id": 2, "method": "initialize"}, FakeAsk())
        self.assertEqual(reply["result"]["protocolVersion"], "2024-11-05")

    def test_notifications_get_no_reply(self):
        self.assertIsNone(BOT.handle({"jsonrpc": "2.0", "method": "notifications/initialized"}, FakeAsk()))

    def test_tools_list_maps_the_spec_to_mcp_tools(self):
        ask = FakeAsk(reply={"tools": TOOLS})
        reply = BOT.handle({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}, ask)
        self.assertEqual(
            reply["result"]["tools"],
            [{"name": "echo_text", "description": "Echo a text.", "inputSchema": TOOLS[0]["parameters"]}],
        )
        self.assertEqual(ask.requests, [{"op": "list"}])

    def test_tools_list_with_no_channel_is_empty(self):
        reply = BOT.handle({"jsonrpc": "2.0", "id": 4, "method": "tools/list"}, FakeAsk(error=BOT.ChannelError("x")))
        self.assertEqual(reply["result"], {"tools": []})

    def test_tools_call_success_returns_the_result_as_text(self):
        ask = FakeAsk(reply={"id": "1", "ok": True, "result": {"echoed": "hi"}})
        reply = BOT.handle({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "echo_text", "arguments": {"text": "hi"}}}, ask)
        self.assertEqual(reply["result"], {"content": [{"type": "text", "text": json.dumps({"echoed": "hi"})}]})
        self.assertEqual(ask.requests, [{"op": "call", "id": "1", "tool": "echo_text", "args": {"text": "hi"}}])

    def test_tools_call_result_text_is_cut_to_60000_characters(self):
        ask = FakeAsk(reply={"id": "1", "ok": True, "result": "x" * 100000})
        reply = BOT.handle({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": "t", "arguments": {}}}, ask)
        self.assertEqual(len(reply["result"]["content"][0]["text"]), 60000)

    def test_tools_call_refusal_is_a_tool_error(self):
        ask = FakeAsk(reply={"id": "1", "ok": False, "error": {"code": "TOOL_NOT_ALLOWED", "message": "No."}})
        reply = BOT.handle({"jsonrpc": "2.0", "id": 8, "method": "tools/call", "params": {"name": "rm_all"}}, ask)
        self.assertEqual(reply["result"], {"content": [{"type": "text", "text": "TOOL_NOT_ALLOWED: No."}], "isError": True})

    def test_tools_call_with_no_channel_says_so_and_does_not_raise(self):
        ask = FakeAsk(error=BOT.ChannelError("x"))
        reply = BOT.handle({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": "echo_text"}}, ask)
        self.assertEqual(reply["result"], {"content": [{"type": "text", "text": "The computer's tool channel is not available."}], "isError": True})

    def test_unknown_method_is_32601(self):
        reply = BOT.handle({"jsonrpc": "2.0", "id": 10, "method": "resources/list"}, FakeAsk())
        self.assertEqual(reply, {"jsonrpc": "2.0", "id": 10, "error": {"code": -32601, "message": "method not found"}})

    def test_missing_socket_is_a_channel_error_not_a_crash(self):
        with self.assertRaises(BOT.ChannelError):
            BOT.ask(os.path.join(HERE, "no-such-dir", "none.sock"), TOKEN, {"op": "list"})

    def test_stdio_server_answers_and_keeps_going_when_the_channel_is_down(self):
        messages = [
            {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}},
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "echo_text", "arguments": {}}},
        ]
        env = dict(os.environ, PM_TOOLS_SOCK=os.path.join(HERE, "no-such-dir", "none.sock"), PM_TOOLS_TOKEN=TOKEN)
        done = subprocess.run(
            [sys.executable, os.path.join(HERE, "pm-sbx-bot-tools")],
            input=b"".join(line_of(m) for m in messages),
            capture_output=True,
            env=env,
            timeout=60,
        )
        self.assertEqual(done.returncode, 0)
        self.assertEqual(done.stderr, b"")
        replies = [json.loads(line) for line in done.stdout.splitlines()]
        self.assertEqual(len(replies), 2)
        self.assertEqual(replies[0]["id"], 1)
        self.assertTrue(replies[1]["result"]["isError"])


class SourceTests(unittest.TestCase):
    """Both programs keep to protocol lines on stdout: no logging, no error stream."""

    def test_neither_script_logs_or_writes_to_the_error_stream(self):
        for name in ("pm-sbx-acp-tools", "pm-sbx-bot-tools"):
            with open(os.path.join(HERE, name), encoding="utf-8") as handle:
                text = handle.read()
            for banned in ("logging", "sys.stderr", "stderr", "print("):
                with self.subTest(script=name, banned=banned):
                    self.assertNotIn(banned, text)


if __name__ == "__main__":
    unittest.main()
