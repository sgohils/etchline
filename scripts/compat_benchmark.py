#!/usr/bin/env python3
"""Run compatibility qualification checks for versioned project formats."""

import argparse
import json
from pathlib import Path

if __name__ == '__main__':
    from compat_qualification import format_catalog, format_matrix, optional_v2, required_v2, migration_preview, preview_purity, metadata_migration, migration_idempotence, history_migration, broken_history, loss_report, loss_gate, import_provenance, semantic_conversion, consumer_requirements, profile_rejection
else:
    from scripts.compat_qualification import format_catalog, format_matrix, optional_v2, required_v2, migration_preview, preview_purity, metadata_migration, migration_idempotence, history_migration, broken_history, loss_report, loss_gate, import_provenance, semantic_conversion, consumer_requirements, profile_rejection


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--compat-formats", type=Path, help="check readable and writer support in the format catalog")
    parser.add_argument("--compat-matrix", type=Path, help="check all reader and writer compatibility matrix cells")
    parser.add_argument("--compat-optional-v2", type=Path, help="check unknown optional field preservation in reader v2")
    parser.add_argument("--compat-required-v2", type=Path, help="check unknown required field rejection and output suppression in reader v2")
    parser.add_argument("--compat-migration-preview", type=Path, help="preview v1 to v2 migration transformations without modifying source")
    parser.add_argument("--compat-preview-purity", type=Path, help="check two previews return identical JSON and create no output files")
    parser.add_argument("--compat-metadata-migration", type=Path, help="check v1 created_at and author migration into v2 metadata")
    parser.add_argument("--compat-migration-idempotence", type=Path, help="check second migration pass yields byte-identical canonical JSON")
    parser.add_argument("--compat-history-migration", type=Path, help="check v1 history migration preserves revision ids and parent links")
    parser.add_argument("--compat-broken-history", type=Path, help="check broken ancestry rejection identifies missing parents and children")
    parser.add_argument("--compat-loss-report", type=Path, help="check conversion loss report field paths and total loss count")
    parser.add_argument("--compat-strict-conversion", type=Path, help="check strict conversion rejects any reported loss")
    parser.add_argument("--compat-permissive-conversion", type=Path, help="check permissive conversion reports losses and succeeds")
    parser.add_argument("--compat-import-provenance", type=Path, help="check imported project metadata records source version, hash, and importer version")
    parser.add_argument("--compat-semantic-conversion", type=Path, help="check semantic conversion preserves ids and connectivity while reporting unsupported properties")
    parser.add_argument("--compat-consumer-requirements", type=Path, help="check CLI format and API feature consumer requirements")
    parser.add_argument("--compat-profile-rejection", type=Path, help="check consumer profile rejection lists the missing profile version")
    args = parser.parse_args()
    if args.compat_profile_rejection:
        try:
            fixture = json.loads(args.compat_profile_rejection.read_text(encoding="utf-8"))
            result = profile_rejection(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.compat_consumer_requirements:
        try:
            fixture = json.loads(args.compat_consumer_requirements.read_text(encoding="utf-8"))
            result = consumer_requirements(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.compat_semantic_conversion:
        try:
            fixture = json.loads(args.compat_semantic_conversion.read_text(encoding="utf-8"))
            result = semantic_conversion(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.compat_import_provenance:
        try:
            fixture = json.loads(args.compat_import_provenance.read_text(encoding="utf-8"))
            result = import_provenance(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.compat_strict_conversion:
        try:
            fixture = json.loads(args.compat_strict_conversion.read_text(encoding="utf-8"))
            result = loss_gate(fixture, True) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.compat_permissive_conversion:
        try:
            fixture = json.loads(args.compat_permissive_conversion.read_text(encoding="utf-8"))
            result = loss_gate(fixture, False) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.compat_loss_report:
        try:
            fixture = json.loads(args.compat_loss_report.read_text(encoding="utf-8"))
            result = loss_report(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.compat_broken_history:
        try:
            fixture = json.loads(args.compat_broken_history.read_text(encoding="utf-8"))
            result = broken_history(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.compat_history_migration:
        try:
            fixture = json.loads(args.compat_history_migration.read_text(encoding="utf-8"))
            result = history_migration(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.compat_migration_idempotence:
        try:
            result = migration_idempotence(args.compat_migration_idempotence) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.compat_metadata_migration:
        try:
            fixture = json.loads(args.compat_metadata_migration.read_text(encoding="utf-8"))
            result = metadata_migration(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.compat_preview_purity:
        try:
            fixture = json.loads(args.compat_preview_purity.read_text(encoding="utf-8"))
            result = preview_purity(args.compat_preview_purity, fixture.get("output_directory")) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.compat_migration_preview:
        try:
            result = migration_preview(args.compat_migration_preview) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.compat_required_v2:
        try:
            fixture = json.loads(args.compat_required_v2.read_text(encoding="utf-8"))
            result = required_v2(fixture, fixture.get("output_path")) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.compat_optional_v2:
        try:
            fixture = json.loads(args.compat_optional_v2.read_text(encoding="utf-8"))
            result = optional_v2(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.compat_matrix:
        try:
            fixture = json.loads(args.compat_matrix.read_text(encoding="utf-8"))
            result = format_matrix(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.compat_formats:
        try:
            fixture = json.loads(args.compat_formats.read_text(encoding="utf-8"))
            result = format_catalog(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    parser.error("no compatibility qualification check selected")


if __name__ == "__main__":
    main()
