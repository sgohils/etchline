"""Read Etchline MCP envelopes using only Python's standard library."""

import json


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
