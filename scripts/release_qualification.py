"""Evaluate release qualification against revision-bound local evidence."""

def _present(value):
    return isinstance(value, str) and bool(value.strip())


def gate_inventory(candidate, gates, receipts):
    if not _present(candidate):
        raise ValueError("candidate revision is required")
    definitions = {}
    for gate in gates:
        name = gate.get("name")
        if not _present(name) or name in definitions:
            raise ValueError(f"duplicate or invalid release gate: {name}")
        if type(gate.get("required")) is not bool:
            raise ValueError(f"gate {name} requires a boolean required field")
        definitions[name] = gate

    paired = {}
    for receipt in receipts:
        key = receipt.get("gate"), receipt.get("host_id")
        if key[0] not in definitions or not _present(key[1]):
            raise ValueError(f"receipt must identify a declared gate and host: {key}")
        if key in paired:
            raise ValueError(f"duplicate gate receipt: {key[0]} on {key[1]}")
        paired[key] = receipt

    rows = []
    for name, gate in definitions.items():
        host = gate.get("host_id")
        receipt = paired.get((name, host), {})
        kind = receipt.get("artifact_kind")
        verified_pair = _present(host) and _present(kind) and kind != "none"
        if gate.get("artifact_kind") is not None:
            verified_pair = verified_pair and kind == gate["artifact_kind"]
        rows.append({"gate": name, "required": gate["required"], "host_id": host,
                     "artifact_kind": kind, "paired": verified_pair})
    return {"candidate": candidate, "gates": rows,
            "ready": all(row["paired"] for row in rows if row["required"])}
