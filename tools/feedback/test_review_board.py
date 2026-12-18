from base64 import b64encode
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from threading import Thread
import unittest


class Service(BaseHTTPRequestHandler):
    def do_POST(self):
        if self.path != "/v1/mcp" or self.headers.get("Authorization") != "Bearer test-key":
            self.send_error(401)
            return
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.calls.append(payload)
        if payload["method"] == "tools/list":
            result = {"tools": [{"name": name, "description": name} for name in (
                "review_board_guide", "validate_review_board", "publish_review_board", "run_command")]}
        else:
            result = {"content": [{"type": "text", "text": json.dumps({"status": "pending"})}]}
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps({"jsonrpc": "2.0", "id": 1, "result": result}).encode())


class BoardTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.server = HTTPServer(("127.0.0.1", 0), Service)
        self.server.calls = []
        Thread(target=self.server.serve_forever, args=(.01,), daemon=True).start()
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)

    def exchange(self, method, params):
        endpoint = f"http://127.0.0.1:{self.server.server_port}/v1/mcp"
        sequence = [{"id": 1, "method": "initialize"}, {"method": "notifications/initialized"},
                    {"id": 2, "method": method, "params": params}]
        process = subprocess.run(
            [sys.executable, "-E", "-s", str(Path(__file__).with_name("mcp_server.py")),
             "--review-board", str(self.root)],
            input="".join(json.dumps({"jsonrpc": "2.0", **call}) + "\n" for call in sequence),
            env={**os.environ, "SEINTJE_MCP_URL": endpoint, "SEINTJE_MCP_TOKEN": "test-key"},
            text=True, capture_output=True, check=True, timeout=5)
        return json.loads(process.stdout.splitlines()[-1])["result"]

    def call(self, name, args):
        return self.exchange("tools/call", {"name": name, "arguments": args})

    def test_only_selected_captures_cross_the_network_across_restarts(self):
        tools = self.exchange("tools/list", {})["tools"]
        self.assertNotIn("run_command", {tool["name"] for tool in tools})
        self.assertTrue(self.call("run_command", {})["isError"])
        selected = []
        for kind, filename, data in [("recording", "return.webm", b"\x1aE\xdf\xa3scene"),
                                     ("screenshot", "empty.png", b"\x89PNG\r\n\x1a\nempty")]:
            (self.root / filename).write_bytes(data)
            item = self.call("capture_review_evidence", {
                "kind": kind, "source": filename, "text": "Return to review", "revision": "aabbcc"})
            selected.append(json.loads(item["content"][0]["text"]))
        self.call("capture_review_evidence", {"kind": "decision", "text": "not selected", "source": "local"})
        self.assertEqual(len(self.server.calls), 1)
        result = self.call("publish_review_board", {"board": {"pages": [{"evidence": selected}]}})
        self.assertIn("pending", result["content"][0]["text"])
        self.assertNotIn("not selected", json.dumps(self.server.calls))
        board = self.server.calls[-1]["params"]["arguments"]["board"]
        movie, photo = board["pages"][0]["evidence"]
        self.assertEqual(movie["source"], "data:video/webm;base64," + b64encode(b"\x1aE\xdf\xa3scene").decode())
        self.assertTrue(photo["source"].startswith("data:image/png;base64,"))
        self.assertEqual(photo["revision"], "aabbcc")

    def test_changed_files_and_redirected_reads_do_not_upload(self):
        path = self.root / "file.jpg"
        path.write_bytes(b"\xff\xd8\xffselected")
        (self.root / "link.jpg").symlink_to(path)
        for source in [str(path), "../file.jpg", "link.jpg"]:
            result = self.call("capture_review_evidence", {"kind": "screenshot", "text": "selected", "source": source})
            self.assertTrue(result["isError"])
        item = self.call("capture_review_evidence", {"kind": "screenshot", "text": "selected", "source": path.name})
        path.write_bytes(b"\xff\xd8\xffreplaced")
        selected = json.loads(item["content"][0]["text"])
        draft = {"board": {"pages": [{"evidence": [selected]}]}}
        self.assertTrue(self.call("validate_review_board", draft)["isError"])
        self.assertTrue(self.call("publish_review_board", draft)["isError"])
        self.assertEqual(self.server.calls, [])


if __name__ == "__main__":
    unittest.main()
