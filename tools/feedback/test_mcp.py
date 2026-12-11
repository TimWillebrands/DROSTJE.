import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


def request(rid, method, **params):
    data = {"jsonrpc": "2.0", "method": method, "params": params}
    if rid is not None:
        data["id"] = rid
    return json.dumps(data)


HANDSHAKE = [
    request(0, "initialize", protocolVersion="2025-03-26", capabilities={},
            clientInfo={"name": "test", "version": "1"}),
    request(None, "notifications/initialized"),
]


class TransportTests(unittest.TestCase):
    def exchange(self, *lines):
        with tempfile.TemporaryDirectory() as tmp:
            server = Path(tmp, "mcp_server.py")
            shutil.copyfile(Path(__file__).with_name(server.name), server)
            server.with_name("evidence.py").write_text(
                "from pathlib import Path\n"
                "def query(tool, arguments):\n"
                "    if tool == 'run_metrics': raise ValueError('missing metrics')\n"
                "    return dict(tool=tool, arguments=arguments, scope=Path.cwd().name)\n"
            )
            scope = Path(tmp, "worktree")
            scope.mkdir()
            proc = subprocess.run([sys.executable, "-E", "-s", str(server)],
                                  cwd=scope, input="\n".join(lines) + "\n", text=True,
                                  capture_output=True, check=True, timeout=5)
            return [json.loads(line) for line in proc.stdout.splitlines()]

    def test_handshake_and_catalog(self):
        early, init, listing = self.exchange(request(9, "tools/list"), *HANDSHAKE,
                                             request("list", "tools/list"))
        self.assertIn("error", early)
        self.assertEqual(init["result"]["protocolVersion"], "2025-03-26")
        self.assertEqual(init["result"]["capabilities"], {"tools": {}})
        self.assertEqual(listing["id"], "list")
        self.assertEqual({t["name"] for t in listing["result"]["tools"]},
                         {"run_list", "run_summary", "run_metrics", "run_events"})

    def test_call_scope_defaults_and_recovery(self):
        run = "11b20efa-431e-4ab9-8e88-9a49fff1051d"
        _, parse, unknown, invalid, extra, missing, events = self.exchange(
            *HANDSHAKE, "{", request(1, "tools/call", name="execute"),
            request(2, "tools/call", name="run_summary", arguments={"run_id": "../other"}),
            request(3, "tools/call", name="run_list", arguments={"cwd": "/"}),
            request(4, "tools/call", name="run_metrics"),
            request(5, "tools/call", name="run_events", arguments={"run_id": run}))
        self.assertEqual(parse["error"]["code"], -32700)
        for reply in (unknown, invalid, extra):
            self.assertEqual(reply["error"]["code"], -32602)
        self.assertTrue(missing["result"]["isError"])
        self.assertEqual(json.loads(events["result"]["content"][0]["text"]), {
            "scope": "worktree", "tool": "run_events",
            "arguments": {"run_id": run, "after": 0, "limit": 32}})


if __name__ == "__main__":
    unittest.main()
