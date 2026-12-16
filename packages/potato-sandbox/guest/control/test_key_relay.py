#!/usr/bin/env python3
# Puppet Master: tests for pm-sbx-key-relay, the root program that hands a program's provider requests to the host. Written for this repo.
# They run anywhere Python runs: the program is loaded as a module and a fake host sits on the other end of its pipe.
"""Run with: python -I -m unittest discover -s <this folder> -p "test_key*.py"
"""

import base64
import importlib.machinery
import importlib.util
import json
import os
import queue
import socket
import threading
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
FAKE_TOKEN = "fake-" + "token-" + "00112233445566778899aabbccddeeff"


def load():
    path = os.path.join(HERE, "pm-sbx-key-relay")
    loader = importlib.machinery.SourceFileLoader("pm_sbx_key_relay", path)
    spec = importlib.util.spec_from_loader("pm_sbx_key_relay", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


MODULE = load()


class Lines:
    """What the program writes to its stdout: every line goes to a queue the fake host reads."""

    def __init__(self):
        self.frames = queue.Queue()
        self.partial = ""

    def write(self, text):
        self.partial += text
        while "\n" in self.partial:
            line, self.partial = self.partial.split("\n", 1)
            self.frames.put(json.loads(line))

    def flush(self):
        pass


def raw_request(port, text, host="127.0.0.2"):
    sock = socket.create_connection((host, port), timeout=10)
    sock.sendall(text.encode())
    return sock


def read_all(sock):
    data = b""
    while True:
        piece = sock.recv(4096)
        if not piece:
            return data
        data += piece


class KeyRelayTest(unittest.TestCase):
    def setUp(self):
        self.out = Lines()
        self.relay = MODULE.Relay(self.out)
        self.server = MODULE.build_server(self.relay, "127.0.0.2", 0)
        self.port = self.server.server_address[1]
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()

    def host_frame(self):
        return self.out.frames.get(timeout=10)

    def test_it_binds_127_0_0_2_only(self):
        self.assertEqual(self.server.server_address[0], "127.0.0.2")
        with self.assertRaises(OSError):
            socket.create_connection(("127.0.0.1", self.port), timeout=2)

    def test_the_token_is_taken_out_of_the_headers_and_the_body_arrives_in_pieces(self):
        body = b"x" * (MODULE.PIECE + 10)
        head = "POST /chat/completions?stream=1 HTTP/1.0\r\nHost: 127.0.0.2\r\nAuthorization: Bearer %s\r\nContent-Type: application/json\r\nContent-Length: %d\r\n\r\n" % (FAKE_TOKEN, len(body))
        sock = raw_request(self.port, head)
        sock.sendall(body)
        request = self.host_frame()
        self.assertEqual((request["t"], request["method"], request["path"], request["token"], request["len"]), ("req", "POST", "/chat/completions?stream=1", FAKE_TOKEN, len(body)))
        names = [name for name, _ in request["headers"]]
        self.assertIn("content-type", names)
        self.assertNotIn("authorization", names)
        self.assertNotIn(FAKE_TOKEN, json.dumps(request["headers"]))
        got = b""
        while True:
            frame = self.host_frame()
            if frame["t"] == "bodyend":
                break
            self.assertEqual(frame["t"], "body")
            got += base64.b64decode(frame["data"])
        self.assertEqual(got, body)
        self.relay.feed(json.dumps({"t": "err", "id": request["id"], "status": 401, "body": "{}"}))
        self.assertTrue(read_all(sock).startswith(b"HTTP/1.0 401"))

    def test_x_api_key_is_the_token_too(self):
        sock = raw_request(self.port, "GET /v1/models HTTP/1.0\r\nx-api-key: %s\r\n\r\n" % FAKE_TOKEN)
        request = self.host_frame()
        self.assertEqual((request["token"], request["len"], request["method"]), (FAKE_TOKEN, 0, "GET"))
        self.assertEqual(self.host_frame()["t"], "bodyend")
        self.relay.feed(json.dumps({"t": "err", "id": request["id"], "status": 502, "body": "{}"}))
        read_all(sock)

    def test_the_answer_streams_in_order_before_it_ends(self):
        sock = raw_request(self.port, "GET /models HTTP/1.0\r\nAuthorization: Bearer %s\r\n\r\n" % FAKE_TOKEN)
        request = self.host_frame()
        self.host_frame()  # bodyend
        number = request["id"]
        send = lambda frame: self.relay.feed(json.dumps(dict(frame, id=number)))
        send({"t": "head", "status": 200, "headers": [["content-type", "text/event-stream"], ["set-cookie", "a=b"], ["content-length", "3"]]})
        send({"t": "chunk", "data": base64.b64encode(b"data: one\n\n").decode()})
        sock.settimeout(10)
        first = b""
        while b"data: one" not in first:
            first += sock.recv(4096)
        self.assertTrue(first.startswith(b"HTTP/1.0 200"))
        lowered = first.lower()
        self.assertIn(b"content-type: text/event-stream", lowered)
        self.assertNotIn(b"set-cookie", lowered)
        self.assertNotIn(b"content-length", lowered)
        # The first chunk was read while the answer was still open: it had not ended.
        send({"t": "chunk", "data": base64.b64encode(b"data: two\n\n").decode()})
        send({"t": "chunk", "data": base64.b64encode(b"data: three\n\n").decode()})
        send({"t": "end"})
        rest = first + read_all(sock)
        self.assertTrue(rest.index(b"data: one") < rest.index(b"data: two") < rest.index(b"data: three"))

    def test_an_error_answer_has_the_status_and_a_body(self):
        sock = raw_request(self.port, "GET /models HTTP/1.0\r\n\r\n")
        request = self.host_frame()
        self.host_frame()
        self.relay.feed(json.dumps({"t": "err", "id": request["id"], "status": 429, "body": '{"error":{"message":"Too many requests at once."}}'}))
        data = read_all(sock)
        self.assertTrue(data.startswith(b"HTTP/1.0 429"))
        self.assertTrue(data.endswith(b'{"error":{"message":"Too many requests at once."}}'))

    def test_a_chunked_or_huge_request_never_reaches_the_host(self):
        sock = raw_request(self.port, "POST /x HTTP/1.0\r\nTransfer-Encoding: chunked\r\n\r\n")
        self.assertTrue(read_all(sock).startswith(b"HTTP/1.0 411"))
        sock = raw_request(self.port, "POST /x HTTP/1.0\r\nContent-Length: %d\r\n\r\n" % (MODULE.MAX_BODY + 1))
        self.assertTrue(read_all(sock).startswith(b"HTTP/1.0 413"))
        sock = raw_request(self.port, "PUT /x HTTP/1.0\r\n\r\n")
        self.assertTrue(read_all(sock).startswith(b"HTTP/1.0 501"))
        self.assertTrue(self.out.frames.empty())

    def test_a_client_that_hangs_up_mid_answer_makes_the_program_tell_the_host_to_stop(self):
        sock = raw_request(self.port, "GET /models HTTP/1.0\r\nAuthorization: Bearer %s\r\n\r\n" % FAKE_TOKEN)
        request = self.host_frame()
        self.host_frame()  # bodyend
        number = request["id"]
        send = lambda frame: self.relay.feed(json.dumps(dict(frame, id=number)))
        send({"t": "head", "status": 200, "headers": []})
        send({"t": "chunk", "data": base64.b64encode(b"data: one\n\n").decode()})
        sock.settimeout(10)
        sock.recv(4096)
        sock.close()
        # Writes to a closed client fail on the second try at the latest.
        for _ in range(50):
            send({"t": "chunk", "data": base64.b64encode(b"x" * 60000).decode()})
        frame = self.host_frame()
        while frame["t"] != "cancel":
            frame = self.host_frame()
        self.assertEqual(frame["id"], number)

    def test_more_than_the_cap_of_connections_at_once_are_dropped_not_served(self):
        socks = [raw_request(self.port, "GET /models HTTP/1.0\r\n") for _ in range(MODULE.MAX_CONNECTIONS)]
        for _ in range(100):
            if self.server.slots._value == 0:
                break
            threading.Event().wait(0.05)
        self.assertEqual(self.server.slots._value, 0)
        extra = raw_request(self.port, "GET /models HTTP/1.0\r\n\r\n")
        extra.settimeout(5)
        try:
            self.assertEqual(extra.recv(4096), b"", "the extra connection is closed with no answer")
        except ConnectionError:
            pass  # Windows says so with an abort
        for sock in socks + [extra]:
            sock.close()

    def test_it_gives_up_root_after_it_binds(self):
        text = open(os.path.join(HERE, "pm-sbx-key-relay"), encoding="utf-8").read()
        self.assertLess(text.index("server = build_server(relay)"), text.index("give_up_root()\n    except"))
        self.assertLess(text.index("os.setgroups([])"), text.index("os.setgid(NOBODY)"))
        self.assertLess(text.index("os.setgid(NOBODY)"), text.index("os.setuid(NOBODY)"))
        self.assertLess(text.index("give_up_root()\n    except"), text.index('relay.send({"t": "ready"})'))

    def test_it_exits_when_the_hosts_end_of_the_pipe_closes(self):
        done = threading.Event()
        lines = iter(['{"t":"head","id":999}\n', "not json\n"])
        thread = threading.Thread(target=self.relay.read_loop, args=(lines, done.set), daemon=True)
        thread.start()
        self.assertTrue(done.wait(5), "the end of stdin ends the program")

    def test_it_holds_no_key_and_opens_no_file(self):
        text = open(os.path.join(HERE, "pm-sbx-key-relay"), encoding="utf-8").read()
        for word in ["open(", "sk-", "api_key", "logging", "print("]:
            if word == "print(":
                self.assertEqual(text.count("print("), 2, "the two lines that say it must run as root and could not give it up")
            else:
                self.assertNotIn(word, text)


if __name__ == "__main__":
    unittest.main()
