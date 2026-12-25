#!/usr/bin/env python3
# Puppet Master: tests for pm-sbx-cdp-relay, the root program that gives the page tool a CDP endpoint and hands it to the host. Written for this repo.
# They run anywhere Python runs: the program is loaded as a module and a fake host sits on the other end of its pipe.
"""Run with: python -I -m unittest discover -s <this folder> -p "test_cdp*.py"
"""

import base64
import importlib.machinery
import importlib.util
import json
import os
import queue
import socket
import struct
import threading
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
FAKE_TOKEN = "fake-" + "token-" + "00112233445566778899aabbccddeeff"


def load():
    loader = importlib.machinery.SourceFileLoader("pm_sbx_cdp_relay", os.path.join(HERE, "pm-sbx-cdp-relay"))
    spec = importlib.util.spec_from_loader("pm_sbx_cdp_relay", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


MODULE = load()


class Lines:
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

    def next(self):
        return self.frames.get(timeout=10)


def ws_client_send(sock, text):
    payload = text.encode()
    mask = b"\x01\x02\x03\x04"
    n = len(payload)
    head = bytearray([0x81])
    if n < 126:
        head.append(0x80 | n)
    elif n < 65536:
        head += bytes([0x80 | 126]) + struct.pack("!H", n)
    else:
        head += bytes([0x80 | 127]) + struct.pack("!Q", n)
    sock.sendall(bytes(head) + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(payload)))


def ws_client_read(sock):
    h = MODULE.recv_exact(sock, 2)
    n = h[1] & 0x7F
    if n == 126:
        n = struct.unpack("!H", MODULE.recv_exact(sock, 2))[0]
    elif n == 127:
        n = struct.unpack("!Q", MODULE.recv_exact(sock, 8))[0]
    return MODULE.recv_exact(sock, n).decode()


def connect(port, token=FAKE_TOKEN, origin=None):
    sock = socket.create_connection(("127.0.0.1", port), timeout=10)
    extra = f"Origin: {origin}\r\n" if origin else ""
    sock.sendall((f"GET /devtools/browser/lend HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                  f"Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nX-Pm-Token: {token}\r\n{extra}\r\n").encode())
    head = b""
    while b"\r\n\r\n" not in head:
        piece = sock.recv(1)
        if not piece:
            break
        head += piece
    return sock, head


class CdpRelayTests(unittest.TestCase):
    def setUp(self):
        self.out = Lines()
        self.relay = MODULE.Relay(self.out, port=0)
        self.relay.bind()
        threading.Thread(target=self.relay.accept_loop, daemon=True).start()
        self.port = self.relay.port

    def tearDown(self):
        self.relay.server.close()

    def test_json_version_names_this_address(self):
        sock = socket.create_connection(("127.0.0.1", self.port), timeout=10)
        sock.sendall(b"GET /json/version HTTP/1.1\r\nHost: x\r\n\r\n")
        data = b""
        while True:
            piece = sock.recv(4096)
            if not piece:
                break
            data += piece
        body = json.loads(data.split(b"\r\n\r\n", 1)[1])
        self.assertEqual(body["webSocketDebuggerUrl"], f"ws://127.0.0.1:{self.port}/devtools/browser/lend")

    def test_other_paths_are_404(self):
        sock = socket.create_connection(("127.0.0.1", self.port), timeout=10)
        sock.sendall(b"GET /json/list HTTP/1.1\r\nHost: x\r\n\r\n")
        self.assertIn(b"404", sock.recv(4096))

    def test_open_carries_the_token_and_messages_go_both_ways(self):
        sock, head = connect(self.port)
        self.assertIn(b"101", head)
        opened = self.out.next()
        self.assertEqual((opened["t"], opened["token"]), ("open", FAKE_TOKEN))
        conn = opened["conn"]
        ws_client_send(sock, '{"id":1,"method":"X"}')
        self.assertEqual(self.out.next(), {"t": "msg", "conn": conn, "data": '{"id":1,"method":"X"}'})
        self.relay.feed(json.dumps({"t": "msg", "conn": conn, "data": '{"id":1,"result":{}}'}))
        self.assertEqual(ws_client_read(sock), '{"id":1,"result":{}}')

    def test_a_big_message_goes_through_and_a_too_big_one_ends_the_connection(self):
        sock, _ = connect(self.port)
        conn = self.out.next()["conn"]
        big = "a" * 200000
        ws_client_send(sock, big)
        self.assertEqual(self.out.next()["data"], big)
        ws_client_send(sock, "b" * (MODULE.MAX_MESSAGE + 1))
        closed = self.out.next()
        self.assertEqual(closed, {"t": "close", "conn": conn})

    def test_host_close_shuts_the_client_at_once(self):
        sock, _ = connect(self.port)
        conn = self.out.next()["conn"]
        self.relay.feed(json.dumps({"t": "close", "conn": conn, "why": "token"}))
        self.assertEqual(sock.recv(10), b"")
        if os.name != "nt":  # on Windows shutdown() does not wake a thread blocked in recv; the guest is Linux
            self.assertEqual(self.out.next(), {"t": "close", "conn": conn})

    def test_a_client_hanging_up_is_reported_once(self):
        sock, _ = connect(self.port)
        conn = self.out.next()["conn"]
        sock.close()
        self.assertEqual(self.out.next(), {"t": "close", "conn": conn})

    def test_a_web_page_with_an_origin_is_refused_and_nothing_reaches_the_host(self):
        sock, head = connect(self.port, origin="http://evil.example")
        self.assertIn(b"403", head)
        self.assertTrue(self.out.frames.empty())

    def test_garbage_from_the_host_is_ignored(self):
        self.relay.feed("not json")
        self.relay.feed(json.dumps({"t": "msg", "conn": 999, "data": "x"}))
        self.relay.feed(json.dumps({"t": "msg"}))

    def test_connections_get_their_own_numbers(self):
        a, _ = connect(self.port)
        b, _ = connect(self.port)
        self.assertNotEqual(self.out.next()["conn"], self.out.next()["conn"])

    def test_the_token_is_cut_to_256_bytes(self):
        sock, _ = connect(self.port, token="t" * 1000)
        self.assertEqual(len(self.out.next()["token"]), 256)

    def test_stdin_closing_ends_the_program(self):
        ended = []
        self.relay.read_loop(iter(['{"t":"close","conn":1}\n']), lambda: ended.append(True))
        self.assertEqual(ended, [True])

    def test_the_program_has_no_log_and_gives_up_root(self):
        source = open(os.path.join(HERE, "pm-sbx-cdp-relay")).read()
        self.assertNotIn("logging", source)
        self.assertIn("os.setuid(NOBODY)", source)
        self.assertIn('HOST = "127.0.0.1"', source)
        self.assertIn("PORT = 9330", source)


class PeerUidTests(unittest.TestCase):
    """Only the lend's own account may connect: the owner of the client socket is read from the kernel, and anything else is cut off."""

    def start(self, owner):
        self.out = Lines()
        self.relay = MODULE.Relay(self.out, port=0, allowed_uid=1234, owner_of=lambda sock: owner)
        self.relay.bind()
        threading.Thread(target=self.relay.accept_loop, daemon=True).start()
        return self.relay.port

    def tearDown(self):
        if hasattr(self, "relay"):
            self.relay.server.close()

    def test_the_lend_account_gets_in(self):
        sock, head = connect(self.start(1234))
        self.assertIn(b"101", head)
        self.assertEqual(self.out.next()["t"], "open")

    def test_another_account_is_cut_off_before_anything_reaches_the_host(self):
        for owner in (1000, 0, None):
            port = self.start(owner)
            sock = socket.create_connection(("127.0.0.1", port), timeout=10)
            try:
                sock.sendall(b"GET /json/version HTTP/1.1\r\nHost: x\r\n\r\n")
                self.assertEqual(sock.recv(4096), b"", owner)
            except ConnectionError:
                pass
            sock.close()
            self.assertTrue(self.out.frames.empty(), owner)
            self.relay.server.close()

    def test_the_kernel_table_names_the_owner_of_a_loopback_connection(self):
        import tempfile
        table = (
            "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n"
            "   0: 0100007F:9C40 0100007F:2472 01 00000000:00000000 00:00000000 00000000  1000        0 11111 1 0000 100 0 0 10 0\n"
            "   1: 0100007F:9C41 0100007F:2472 01 00000000:00000000 00:00000000 00000000  1234        0 22222 1 0000 100 0 0 10 0\n"
        )
        with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False) as f:
            f.write(table)
        try:
            self.assertEqual(MODULE.tcp_owner(0x9C41, 0x2472, f.name), 1234)
            self.assertEqual(MODULE.tcp_owner(0x9C40, 0x2472, f.name), 1000)
            self.assertIsNone(MODULE.tcp_owner(0x9C42, 0x2472, f.name))
            self.assertIsNone(MODULE.tcp_owner(0x9C41, 0x2473, f.name))
            self.assertIsNone(MODULE.tcp_owner(1, 2, f.name + ".missing"))
        finally:
            os.unlink(f.name)


if __name__ == "__main__":
    unittest.main()
