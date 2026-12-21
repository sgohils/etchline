"""Read Etchline MCP envelopes using only Python's standard library."""

import argparse
from contextlib import ExitStack
import json
from pathlib import Path
import re
import subprocess


VERSION_KEY = "com.github.sgohils.etchline/version"
RECOVERY_KEY = "com.github.sgohils.etchline/recoveryAction"
OPERATION_KEY = "com.github.sgohils.etchline/operationId"
RESPONSE_VERSION = 1


class ProtocolError(RuntimeError):
    """A JSON-RPC exchange failed or returned an unsupported shape."""

    def __init__(self, message, code=None):
        super().__init__(message)
        self.code = code


class ToolError(RuntimeError):
    """Etchline rejected a tool call."""

    def __init__(self, message, code=None, recovery=None, operation_id=None):
        super().__init__(message)
        self.code = code
        self.recovery = recovery
        self.operation_id = operation_id


def read_result(envelope, request_id):
    """Check correlation and return a JSON-RPC result object."""
    if not isinstance(envelope, dict) or envelope.get("jsonrpc") != "2.0":
        raise ProtocolError("Expected a JSON-RPC 2.0 response.")
    returned_id = envelope.get("id")
    if type(returned_id) is not type(request_id) or returned_id != request_id:
        raise ProtocolError("Response ID does not match the request.")
    if "error" in envelope:
        error = envelope["error"]
        if not isinstance(error, dict):
            raise ProtocolError("Expected a JSON-RPC error object.")
        raise ProtocolError(error.get("message", "JSON-RPC request failed."), error.get("code"))
    result = envelope.get("result")
    if not isinstance(result, dict):
        raise ProtocolError("Expected a JSON-RPC result object.")
    return result


def read_tool_response(envelope, request_id, fields=None):
    """Read the tool payload, optionally projecting it onto named fields."""
    return read_tool_result(read_result(envelope, request_id), fields)


def read_tool_result(result, fields=None):
    """Decode the Etchline text payload within a JSON-RPC result."""
    metadata = result.get("_meta", {})
    if not isinstance(metadata, dict):
        raise ProtocolError("Expected object-valued MCP metadata.")
    version = metadata.get(VERSION_KEY, RESPONSE_VERSION)
    if type(version) is not int or version != RESPONSE_VERSION:
        raise ProtocolError(f"Unsupported Etchline tool response version {version!r}.")

    content = result.get("content")
    if not isinstance(content, list):
        raise ProtocolError("Expected a list of MCP content blocks.")
    text = next((block["text"] for block in content
                 if isinstance(block, dict) and block.get("type") == "text"
                 and isinstance(block.get("text"), str)), None)
    if text is None:
        raise ProtocolError("Etchline did not return text content.")

    try:
        payload = json.loads(text)
    except json.JSONDecodeError:
        payload = None
    if result.get("isError") is True:
        error = payload if isinstance(payload, dict) else {}
        raise ToolError(error.get("message", text), error.get("code"),
                        metadata.get(RECOVERY_KEY), metadata.get(OPERATION_KEY))
    if not isinstance(payload, dict):
        raise ProtocolError("Expected a JSON object in the Etchline tool response.")
    if fields is None:
        return payload
    selected = {}
    for field in fields:
        if field not in payload:
            raise ProtocolError(f"Etchline response did not contain {field!r}.")
        selected[field] = payload[field]
    return selected


PROTOCOL_VERSION = "2025-11-25"
SUPPORTED_PROTOCOLS = {"2025-03-26", "2025-06-18", PROTOCOL_VERSION}


class Client:
    """Run an Etchline stdio server with one request in flight."""

    def __init__(self, binary, project, artifacts, *, protocol_version=PROTOCOL_VERSION, trace=None):
        self.command = [binary, "mcp", project, artifacts]
        self.requested_protocol = protocol_version
        self.trace = trace
        self.protocol_version = None
        self.process = None
        self.next_id = 1

    def __enter__(self):
        self.process = subprocess.Popen(
            self.command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            encoding="utf-8", text=True,
        )
        try:
            initialized = self.request("initialize", {
                "protocolVersion": self.requested_protocol,
                "capabilities": {},
                "clientInfo": {"name": "etchline-reference", "version": "1"},
            })
            self.protocol_version = initialized.get("protocolVersion")
            if self.protocol_version not in SUPPORTED_PROTOCOLS:
                raise ProtocolError(f"Unsupported MCP protocol {self.protocol_version!r}.")
            self._send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        except BaseException:
            self.close()
            raise
        return self

    def __exit__(self, error, _value, _traceback):
        status = self.close()
        if error is None and status:
            raise ProtocolError(f"Etchline MCP exited with status {status}.")

    def close(self):
        if self.process is None:
            return 0
        process, self.process = self.process, None
        try:
            process.stdin.close()
        except BrokenPipeError:
            pass
        finally:
            process.stdout.close()
        return process.wait()

    def _send(self, record):
        if self.process is None:
            raise ProtocolError("Open the Etchline session before sending requests.")
        try:
            self.process.stdin.write(json.dumps(record) + "\n")
            self.process.stdin.flush()
        except BrokenPipeError as error:
            raise ProtocolError("Etchline closed its input stream.") from error

        self._trace_event("send", record)

    def _trace_event(self, direction, request, response=None):
        if self.trace is None:
            return
        event = {"direction": direction, "method": request["method"]}
        if "id" in request:
            event["request_id"] = request["id"]
        tool = request.get("params", {}).get("name")
        if isinstance(tool, str) and tool in {"apply", "export", "find", "import", "inspect",
                                             "library", "tx", "viewer"}:
            event["tool"] = tool
        if isinstance(response, dict):
            rpc_error = response.get("error")
            result = response.get("result")
            if isinstance(rpc_error, dict):
                event["outcome"] = "rpc_error"
                if type(rpc_error.get("code")) is int:
                    event["code"] = rpc_error["code"]
            elif isinstance(result, dict):
                metadata = result.get("_meta")
                if isinstance(metadata, dict):
                    version = metadata.get(VERSION_KEY)
                    if type(version) is int:
                        event["response_version"] = version
                    operation = metadata.get(OPERATION_KEY)
                    if isinstance(operation, str) and re.fullmatch(r"[0-9a-f-]{1,64}", operation):
                        event["operation_id"] = operation
                event["outcome"] = "success"
                if result.get("isError") is True:
                    event["outcome"] = "tool_error"
                    try:
                        read_tool_result(result)
                    except ToolError as error:
                        if isinstance(error.code, str) and re.fullmatch(r"[a-z_]{1,48}", error.code):
                            event["code"] = error.code
                    except ProtocolError:
                        pass
        self.trace.write(json.dumps(event, separators=(",", ":")) + "\n")
        self.trace.flush()

    def request(self, method, params=None):
        """Send a JSON-RPC request and return its result object."""
        request_id = self.next_id
        self.next_id += 1
        request = {"jsonrpc": "2.0", "id": request_id, "method": method, "params": params or {}}
        self._send(request)
        while True:
            line = self.process.stdout.readline()
            if not line:
                raise ProtocolError("Etchline closed its output before replying.")
            try:
                response = json.loads(line)
            except json.JSONDecodeError as error:
                raise ProtocolError("Etchline returned invalid JSON.") from error
            if isinstance(response, dict) and "method" in response and "id" not in response:
                continue
            self._trace_event("receive", request, response)
            return read_result(response, request_id)

    def call(self, tool, arguments=None, *, fields=None):
        """Call a tool and decode its Etchline payload."""
        result = self.request("tools/call", {"name": tool, "arguments": arguments or {}})
        return read_tool_result(result, fields)


def outline_demo(client):
    status = client.call("tx", {"action": "status"}, fields=["revision"])
    if status["revision"] != 0:
        raise ProtocolError("The outline example needs a new project at revision 0.")
    before = client.call("inspect", {"view": "board", "revision": 0}, fields=["revision", "ok"])
    edits = [{"op": "outline", "min": [0, 0], "max": [20, 15]}]
    preview = client.call("apply", {"revision": 0, "edits": edits, "dry_run": True})
    committed = client.call("apply", {"revision": 0, "edits": edits,
                                      "fingerprint": preview["fingerprint"]}, fields=["revision"])
    return {"before": before, "preview": {"revision": preview["revision"], "changed": preview["changed"]},
            "committed": committed}


def main():
    parser = argparse.ArgumentParser(description="Create a board through the Etchline MCP client.")
    parser.add_argument("binary", help="Etchline executable")
    parser.add_argument("project", type=Path, help="New Etchline project")
    parser.add_argument("artifacts", type=Path, help="Output directory")
    parser.add_argument("--trace", type=Path, help="Write local JSON-RPC event summaries to a new file")
    args = parser.parse_args()
    with ExitStack() as stack:
        trace = stack.enter_context(args.trace.open("x", encoding="utf-8")) if args.trace else None
        client = stack.enter_context(Client(args.binary, args.project, args.artifacts, trace=trace))
        print(json.dumps(outline_demo(client)))


if __name__ == "__main__":
    main()
