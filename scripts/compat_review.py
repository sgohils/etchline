#!/usr/bin/env python3
"""Inspect consumer compatibility and migration evidence from local JSON inputs."""

import argparse
import json


def version(value):
    pieces = value.split(".")
    if len(pieces) != 2 or not all(piece.isascii() and piece.isdecimal() for piece in pieces):
        raise ValueError(f"expected major.minor version: {value!r}")
    return tuple(map(int,pieces))


def protocol_negotiation(document, source, output):
    client = document["client"]
    server = document["server"]
    common = set(client["protocols"]) & set(server["protocols"])
    if not common:
        return {"error":"protocol_mismatch"}, 1
    negotiated = max(common,key=version)
    extensions = sorted(name for name, enabled in client["extensions"].items()
                        if enabled is True and server["extensions"].get(name) is True)
    return {"protocol":negotiated,"client_version":client["version"],"server_version":server["version"],
            "extensions":extensions}, 0


def legacy_errors(document, source, output):
    stable = {1001: "invalid_input",1002: "not_found"}
    codes = document["legacy_codes"]
    if any(type(code) is not int for code in codes):
        raise ValueError("legacy error codes must be integers")
    return {"errors":[{"legacy_code":code,"stable_code":stable.get(code,"unknown_legacy_error")}
                      for code in codes]},0


def validate_protocol(operations):
    seen = set()
    duplicates = set()
    for operation in operations:
        name = operation["name"]
        if not isinstance(name,str) or not name:
            raise ValueError("protocol operation names are required")
        if name in seen:
            duplicates.add(name)
        seen.add(name)
        version(operation["request_schema"])
        version(operation["response_schema"])
    if duplicates:
        raise ValueError("duplicate protocol operations: " + ", ".join(sorted(duplicates)))


def protocol_inventory(document, source, output):
    operations = document["operations"]
    validate_protocol(operations)
    return {"operations":operations,"count":len(operations)},0


OPERATIONS = {
    "inventory": protocol_inventory,
    "legacy-errors": legacy_errors,
    "negotiate": protocol_negotiation,
}


def main():
    from pathlib import Path

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation",choices=OPERATIONS)
    parser.add_argument("input",type=Path)
    parser.add_argument("--output",type=Path)
    args = parser.parse_args()
    try:
        source = args.input.resolve()
        document = json.loads(source.read_text(encoding="utf-8"))
        result, status = OPERATIONS[args.operation](document,source,args.output)
    except (OSError,TypeError,KeyError,ValueError) as error:
        result, status = {"error":str(error)},1
    print(json.dumps(result,ensure_ascii=False,sort_keys=True))
    return status


if __name__ == "__main__":
    raise SystemExit(main())
