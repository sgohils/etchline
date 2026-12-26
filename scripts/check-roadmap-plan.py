"""Check the ordered item and acknowledgment contract of a roadmap Markdown file."""

import argparse
import re
from pathlib import Path

ROW = re.compile(r"\| (\d+) \| `([^`]+)` \| (.*?) \|")
SUBJECT = re.compile(r"[a-z]+\([a-z0-9_-]+\): .+")


def read_items(plan):
    items = []
    subjects = set()
    for line_no, line in enumerate(plan.read_text(encoding="utf-8").splitlines(), 1):
        if not re.match(r"\| \d+ \|", line):
            continue
        row = ROW.fullmatch(line)
        if row is None:
            raise ValueError(f"invalid item row on line {line_no}")
        number, subject, acceptance = row.groups()
        if SUBJECT.fullmatch(subject) is None or subject in subjects:
            raise ValueError(f"invalid or duplicate commit subject for item {number}: {subject!r}")
        if not acceptance.strip():
            raise ValueError(f"missing acceptance check for item {number}")
        items.append(int(number))
        subjects.add(subject)
    return items


def validate(plan, first, last):
    if first < 1 or last < first:
        raise ValueError(f"invalid item range {first}–{last}")
    items = read_items(plan)
    for found, required in zip(items, range(first, last + 1)):
        if found != required:
            raise ValueError(f"expected item {required} but found {found}")
    expected = last - first + 1
    if len(items) != expected:
        raise ValueError(f"expected {expected} items from {first} through {last}, found {len(items)}")
    return expected


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plan", type=Path)
    parser.add_argument("--first", type=int, required=True)
    parser.add_argument("--last", type=int, required=True)
    args = parser.parse_args()
    try:
        count = validate(args.plan, args.first, args.last)
    except (ValueError, OSError) as error:
        parser.error(str(error))
    print(f"Validated {count} consecutive roadmap items from {args.first} through {args.last}.")


if __name__ == "__main__":
    main()
