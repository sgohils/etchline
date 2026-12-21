import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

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
