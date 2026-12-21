import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from zipfile import ZipFile

from examples.etchline_mcp import Client, ProtocolError, ToolError, VERSION_KEY, read_tool_response


ROOT = Path(__file__).resolve().parents[1]
CAPTURE = ROOT / "fixtures/mcp-previous-client.json"


class ReferenceContractTests(unittest.TestCase):
    def test_unknown_fields_do_not_change_a_legacy_projection(self):
        capture = json.loads(CAPTURE.read_text(encoding="utf-8"))
        response = next(event for event in capture["responses"] if event["id"] == 5)
        original = read_tool_response(response, 5, ["revision"])
        response["new_envelope_property"] = False
        response["result"]["_meta"] = {VERSION_KEY: 1, "future/value": None}
        response["result"]["new_result_property"] = ["ignored"]
        response["result"]["content"].insert(0, {"type": "future"})
        text = response["result"]["content"][1]
        text["optional_annotations"] = []
        payload = json.loads(text["text"])
        payload["new_payload_property"] = {"enabled": True}
        text["text"] = json.dumps(payload)
        self.assertEqual(original, {"revision": 1})
        self.assertEqual(read_tool_response(response, 5, ["revision"]), original)
        self.assertEqual(read_tool_response(response, 5)["new_payload_property"], {"enabled": True})

    def test_adapter_catches_correlation_and_version_failures(self):
        response = {
            "jsonrpc": "2.0", "id": "request",
            "result": {"content": [{"type": "text", "text": "{}"}], "_meta": {VERSION_KEY: 2}},
        }
        with self.assertRaisesRegex(ProtocolError, "Response ID"):
            read_tool_response(response, "other")
        with self.assertRaisesRegex(ProtocolError, "response version"):
            read_tool_response(response, "request")

    def test_legacy_stale_revision_remains_a_structured_error(self):
        capture = json.loads(CAPTURE.read_text(encoding="utf-8"))
        response = next(event for event in capture["responses"] if event["id"] == 4)
        with self.assertRaises(ToolError) as error:
            read_tool_response(response, 4)
        self.assertEqual(error.exception.code, "stale_revision")


@unittest.skipUnless(os.environ.get("ETCHLINE_REFERENCE_BIN"), "requires a locally built Etchline")
class ReferenceWorkflowTests(unittest.TestCase):
    def test_reference_example_creates_inspects_previews_and_commits(self):
        binary = Path(os.environ["ETCHLINE_REFERENCE_BIN"]).resolve()
        with TemporaryDirectory(prefix="etchline-reference-") as directory:
            root = Path(directory)
            project = root / "board with spaces.etch"
            artifacts = root / "output with spaces"
            run = subprocess.run([sys.executable, ROOT / "examples/etchline_mcp.py",
                                  binary, project, artifacts], capture_output=True,
                                 text=True, check=True)
            report = json.loads(run.stdout)
            self.assertEqual(report["before"]["revision"], 0)
            self.assertEqual(report["preview"], {"revision": 0, "changed": True})
            self.assertEqual(report["committed"], {"revision": 1})
            self.assertTrue(project.is_file())
            with Client(binary, project, artifacts) as client:
                listed = client.request("tools/list")
                self.assertIn("inspect", [tool["name"] for tool in listed["tools"]])
                self.assertEqual(client.call("tx", {"action": "status"})["revision"], 1)

    def test_trace_records_correlated_outcomes_without_project_payloads(self):
        binary = Path(os.environ["ETCHLINE_REFERENCE_BIN"]).resolve()
        with TemporaryDirectory(prefix="etchline-reference-trace-") as directory:
            root = Path(directory)
            project = root / "private-board-marker.etch"
            with (root / "trace.jsonl").open("x+", encoding="utf-8") as trace:
                with Client(binary, project, root / "artifacts", trace=trace) as client:
                    client.call("find", {"query": "private-query-marker"})
                    with self.assertRaises(ToolError):
                        client.call("apply", {"revision": 3})
                    with self.assertRaises(ProtocolError):
                        client.request("unsupported/method")
                trace.seek(0)
                captured = trace.read()
                self.assertNotIn("private-board-marker", captured)
                self.assertNotIn("private-query-marker", captured)
                self.assertNotIn("arguments", captured)
                self.assertNotIn("content", captured)
                self.assertNotIn("Retry with the current revision", captured)
                records = [json.loads(line) for line in captured.splitlines()]
                sent = {record["request_id"]: record for record in records
                        if record["direction"] == "send" and "request_id" in record}
                received = [record for record in records if record["direction"] == "receive"]
                self.assertEqual({record["request_id"] for record in received}, set(sent))
                for record in received:
                    self.assertEqual(record["method"], sent[record["request_id"]]["method"])
                outcomes = {record["outcome"]: record for record in received}
                self.assertIn("success", outcomes)
                self.assertEqual(outcomes["rpc_error"]["code"], -32601)
                self.assertEqual(outcomes["tool_error"]["code"], "stale_revision")
                self.assertIn("operation_id", outcomes["tool_error"])

    def test_reference_client_and_native_cli_export_equal_manufacturing_payloads(self):
        binary = Path(os.environ["ETCHLINE_REFERENCE_BIN"]).resolve()
        fixture = ROOT / "fixtures/usb-uart.json"

        def canonical(path):
            with ZipFile(path) as archive:
                manifest = json.loads(archive.read("manifest.json"))
                self.assertCountEqual(archive.namelist(), manifest["files"])
                digests = {name: hashlib.sha256(archive.read(name)).hexdigest()
                           for name in manifest["files"] if name != "manifest.json"}
                self.assertEqual(digests, manifest["member_sha256"])
                self.assertGreater(len(digests), 6)
                return json.dumps(manifest, sort_keys=True, separators=(",", ":")), digests

        def native(*args):
            operation = subprocess.run([binary, *args], check=True, capture_output=True, text=True)
            return json.loads(operation.stdout)

        with TemporaryDirectory(prefix="etchline-reference-fab-") as directory:
            root = Path(directory)
            cli_project = root / "cli.etch"
            cli_artifacts = root / "cli output"
            self.assertEqual(native("apply", cli_project, "0", fixture)["revision"], 1)
            self.assertEqual(native("route", cli_project, "1")["revision"], 2)
            cli = native("export", cli_project, "2", cli_artifacts, "--fab", "--member-digests")

            edits = json.loads(fixture.read_text(encoding="utf-8"))
            with Client(binary, root / "mcp.etch", root / "mcp output") as client:
                self.assertEqual(client.call("apply", {"revision": 0, "edits": edits})["revision"], 1)
                self.assertEqual(client.call("apply", {"revision": 1, "route": "route"})["revision"], 2)
                mcp = client.call("export", {"revision": 2, "format": "fab", "member_digests": True})

            self.assertEqual(cli["check_status"], "pass")
            self.assertEqual(mcp["check_status"], "pass")
            self.assertEqual(canonical(cli["zip"]), canonical(mcp["zip"]))
