#!/usr/bin/env python3
"""Validate roadmap receipts, known revisions, and Git ancestry."""
import argparse
import csv
from pathlib import Path
import re
import subprocess


def git(repo, *args):
    return subprocess.check_output(["git", "-C", str(repo), *args], text=True, stderr=subprocess.PIPE).strip()


def read_roadmap(path):
    subjects = {}
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        match = re.fullmatch(r"\| (\d+) \| `([^`]+)` \| (.+) \|", line)
        if match:
            item, subject, acceptance = match.groups()
            number = int(item)
            if number in subjects:
                raise ValueError(f"duplicate roadmap item {number}")
            if not acceptance.strip():
                raise ValueError(f"missing acceptance check for item {number}")
            subjects[number] = subject
    return subjects


def read_ledger(path):
    with Path(path).open(encoding="utf-8", newline="") as stream:
        reader = csv.DictReader(stream, delimiter="\t")
        required = {"item", "revision", "status", "checks", "subject"}
        if not required.issubset(reader.fieldnames or []):
            raise ValueError("receipt TSV is missing required columns")
        records = list(reader)
    seen = set()
    for row in records:
        item = (row["item"] or "").strip()
        if not item.isascii() or not item.isdecimal():
            raise ValueError(f"invalid receipt ID {item!r}")
        item = str(int(item))
        if item in seen:
            raise ValueError(f"duplicate receipt ID {item}")
        seen.add(item)
        if not (row["status"] or "").strip() or not (row["checks"] or "").strip():
            raise ValueError(f"missing result for item {row['item']}")
    return records


def audit(repo, roadmap, ledger, base):
    subjects = read_roadmap(roadmap)
    records = read_ledger(ledger)
    if not records:
        raise ValueError("receipt TSV has no results")
    previous = git(repo, "rev-parse", "--verify", base + "^{commit}")
    for row in records:
        item = int(row["item"])
        if item not in subjects or row["subject"] != subjects[item]:
            raise ValueError(f"receipt does not match roadmap item {item}")
        try:
            revision = git(repo, "rev-parse", "--verify", row["revision"] + "^{commit}")
        except subprocess.CalledProcessError as exc:
            raise ValueError(f"unknown revision for item {item}: {row['revision']}") from exc
        result = subprocess.run(["git", "-C", str(repo), "merge-base", "--is-ancestor", previous, revision], capture_output=True, text=True)
        if previous == revision or result.returncode != 0:
            raise ValueError(f"revision for item {item} is not after the previous receipt")
        previous = revision
    return records


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, default=Path("."))
    parser.add_argument("--roadmap", type=Path, default=Path("docs/roadmap-1001-2000.md"))
    parser.add_argument("--ledger", type=Path, required=True)
    parser.add_argument("--base", required=True, help="commit before the first receipt")
    args = parser.parse_args()
    try:
        result = audit(args.repo, args.roadmap, args.ledger, args.base)
    except (ValueError, OSError) as exc:
        parser.error(str(exc))
    print(f"Validated {len(result)} receipts through item {result[-1]['item']}.")


if __name__ == "__main__":
    main()
