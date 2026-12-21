import json
from pathlib import Path
import unittest

from examples.etchline_mcp import ProtocolError, ToolError, VERSION_KEY, read_tool_response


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
