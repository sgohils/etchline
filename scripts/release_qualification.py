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

    outcomes = [
        {field: receipt.get(field) for field in (
            "gate", "host_id", "artifact_kind", "tested_revision", "status", "reason"
        )}
        for _, receipt in sorted(paired.items())
    ]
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
    try:
        order = gate_order(definitions.values())
    except DependencyCycle as error:
        return {"candidate": candidate, "gates": rows, "outcomes": outcomes, "order": [], "ready": False,
                "error": str(error), "dependency_cycle": error.members}
    return {"candidate": candidate, "gates": rows, "outcomes": outcomes, "order": order,
            "ready": all(row["paired"] for row in rows if row["required"])}

class DependencyCycle(ValueError):
    def __init__(self, members):
        self.members = sorted(members)
        super().__init__("dependency_cycle: " + ",".join(self.members))


def gate_order(gates):
    dependencies = {}
    for gate in gates:
        name = gate["name"]
        required = gate.get("depends_on", [])
        if not isinstance(required, list) or any(not _present(dep) for dep in required):
            raise ValueError(f"invalid dependencies for {name}")
        dependencies[name] = sorted(set(required))
    for name, required in dependencies.items():
        for dependency in required:
            if dependency not in dependencies:
                raise ValueError(f"undeclared dependency {dependency} for {name}")

    completed = set()
    ordered = []
    for name in dependencies:
        if name in completed:
            continue
        stack = [(name, iter(dependencies[name]))]
        visiting = {name: 0}
        while stack:
            node, required = stack[-1]
            dependency = next(required, None)
            if dependency is None:
                stack.pop()
                del visiting[node]
                completed.add(node)
                ordered.append(node)
            elif dependency in visiting:
                raise DependencyCycle([node for node, _ in stack[visiting[dependency]:]])
            elif dependency not in completed:
                visiting[dependency] = len(stack)
                stack.append((dependency, iter(dependencies[dependency])))
    return ordered

def _gate_outcome(gate, receipt, row, candidate):
    status = receipt.get("status", "unavailable")
    if status not in {"passed", "failed", "pending", "skipped", "unavailable"}:
        raise ValueError(f"invalid receipt status for {row['gate']}: {status}")
    reason = receipt.get("reason")
    tested = receipt.get("tested_revision")
    if receipt and tested != candidate:
        return "failed", f"revision_mismatch: receipt={tested} candidate={candidate}"
    if status == "skipped":
        return status, reason or "skip_not_pass"
    if status == "passed":
        for field in gate.get("required_receipt_fields", []):
            if not _present(receipt.get(field)):
                return "blocked", "missing_receipt_field: " + field
        if not row["paired"]:
            return "blocked", "missing_host_artifact_pair"
    return status, reason


def evaluate_gates(candidate, gates, receipts):
    gates = list(gates)
    receipts = list(receipts)
    result = gate_inventory(candidate, gates, receipts)
    rows = {row["gate"]: row for row in result["gates"]}
    if result.get("dependency_cycle"):
        for row in rows.values():
            row["status"] = "not-evaluated"
        return result
    definitions = {gate["name"]: gate for gate in gates}
    by_key = {(receipt["gate"], receipt["host_id"]): receipt for receipt in receipts}
    for name in result["order"]:
        row, gate = rows[name], definitions[name]
        receipt = by_key.get((name, row["host_id"]), {})
        status, reason = _gate_outcome(gate, receipt, row, candidate)
        care = sorted(dep for dep in gate.get("depends_on", []) if rows[dep]["status"] != "passed")
        if status == "passed" and care:
            status, reason = "blocked", "dependency_not_passed: " + ",".join(care)
        row.update(status=status, reason=reason)
    result["ready"] = all(row["status"] == "passed" for row in rows.values() if row["required"])
    result["counts"] = {
        status: sum(row["status"] == status for row in rows.values())
        for status in ("passed", "failed", "pending", "skipped", "unavailable", "blocked")
    }
    result["blockers"] = [row for row in rows.values() if row["required"] and row["status"] != "passed"]
    return result
