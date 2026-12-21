# Etchline client contract

Etchline serves newline-delimited JSON-RPC over a local subprocess. The [Python reference client](../examples/etchline_mcp.py) uses the standard library and the same public protocol available to other clients. See [MCP client setup](release-clients.md) for desktop and CLI integrations.

## Discovery and versions

- Send `initialize` with a supported MCP protocol version, read the negotiated `protocolVersion` and send `notifications/initialized`.
- Use `tools/list` for the session's configured tools. Ask `inspect` for `{"topic":"operations"}` to find canonical schemas, supported legacy spellings, and declared response shapes. The configured feature gates also appear in `{"topic":"capabilities"}`.
- The successful tool result and tool-diagnostic envelopes carry `com.github.sgohils.etchline/version` in `_meta`. Version 1 preserves established fields and their types and permits additional optional properties. A client can ignore unfamiliar properties and project a payload onto the fields it needs. The reference client supports the version 1 shape and the versionless release fixture.
- The project's saved format is independent. Use `tx` with `{"action":"format"}` to read the saved `format` and the minimum needed to represent its features.

```sh etchline-verify
repo=$(dirname "$ETCHLINE_FIXTURES")
export PYTHONPATH="$repo/examples"
python3 - <<'PYTHON'
from etchline_mcp import Client

with Client("etchline", "discovery.etch", "discovery-output",
            protocol_version="2025-06-18") as client:
    assert client.protocol_version == "2025-06-18"
    listed = client.request("tools/list")
    assert "apply" in [row["name"] for row in listed["tools"]]
    operations = client.call("inspect", {"topic": "operations"})["help"]
    assert operations["tool_response_version"] == 1
    assert operations["compatibility"]["unknown_optional_properties"] == "ignore"
    format_report = client.call("tx", {"action": "format"}, fields=["format"])
    assert isinstance(format_report["format"], int)
PYTHON
```

## Recovery

Tool diagnostics carry a stable `code` when a known validation failure occurs. Check `com.github.sgohils.etchline/recoveryAction` in `_meta`, or ask `inspect` for `{"topic":"errors"}`. Use the diagnostic JSON pointers to locate affected inputs. Treat continuation cursors as opaque. For `restart_inspection`, start the same inspection without the cursor. For `refresh_revision`, read `tx status`, reevaluate the edits on that revision, then preview before applying them.

```sh etchline-verify
repo=$(dirname "$ETCHLINE_FIXTURES")
export PYTHONPATH="$repo/examples"
python3 - <<'PYTHON'
from etchline_mcp import Client, ToolError

edits = [{"op": "outline", "min": [0, 0], "max": [20, 15]}]
with Client("etchline", "recovery.etch", "recovery-output") as client:
    try:
        client.call("apply", {"revision": 7, "edits": edits})
        raise AssertionError("stale apply should fail")
    except ToolError as error:
        assert error.code == "stale_revision"
        assert error.recovery == "refresh_revision"
    base = client.call("tx", {"action": "status"}, fields=["revision"])
    preview = client.call("apply", dict(base, edits=edits, dry_run=True))
    committed = client.call("apply", dict(base, edits=edits, fingerprint=preview["fingerprint"]))
    assert committed["revision"] == 1
PYTHON
```

## Local traces and operation history

Invoke `python3 examples/etchline_mcp.py etchline demo.etch demo-output --trace events.jsonl` to create a demo board and a new trace file. Each JSON line records event direction, request ID and outcome where applicable. Trace records omit tool arguments, project data, error messages and artifact paths.

Live `apply`, `import` and `export` responses include `com.github.sgohils.etchline/operationId`. Ask `inspect` for `{"view":"operations"}`, optionally with `operation_id`, to look up the latest 64 outcomes in that MCP session. A cancellation notification that references a queued JSON-RPC request can cancel it before dispatch. Active calls finish normally.
