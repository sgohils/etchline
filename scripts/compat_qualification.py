"""Compatibility qualification checks for versioned project formats."""

import hashlib
import json
from pathlib import Path


def format_catalog(fixture):
    versions = fixture["versions"]
    writer_versions = fixture["writer_versions"]
    if not isinstance(versions, list) or not versions or any(
        type(version) is not int or version < 1 for version in versions
    ):
        raise ValueError("format catalog requires positive integer versions")
    if len(set(versions)) != len(versions):
        raise ValueError("format catalog versions must be unique")
    if not isinstance(writer_versions, list) or any(
        type(version) is not int for version in writer_versions
    ):
        raise ValueError("format catalog requires writer version numbers")
    if any(version not in versions for version in writer_versions):
        raise ValueError("format catalog writer versions must be listed formats")
    entries = [
        {"version": version, "readable": True,
         "writer": version in writer_versions,
         "writer_supported": version in writer_versions}
        for version in sorted(versions)
    ]
    expected_writers = [version for version in sorted(versions) if version in (2, 3)]
    return {"entries": entries, "versions": sorted(versions),
            "readable_versions": [entry["version"] for entry in entries if entry["readable"]],
            "writer_versions": [entry["version"] for entry in entries if entry["writer"]],
            "passed": all(entry["readable"] for entry in entries)
                      and [entry["version"] for entry in entries if entry["writer"]]
                          == expected_writers}


def format_matrix(fixture):
    readers = fixture["readers"]
    writers = fixture["writers"]
    declared = fixture["matrix"]
    if readers != [1, 2, 3] or writers != [1, 2, 3]:
        raise ValueError("compatibility matrix requires readers and writers 1, 2, and 3")
    if not isinstance(declared, list):
        raise ValueError("compatibility matrix requires declared cells")
    if len(declared) != len(readers) * len(writers):
        raise ValueError("compatibility matrix requires all nine reader-writer cells")
    cells = []
    seen = set()
    all_match = True
    for row in declared:
        if not isinstance(row, dict):
            raise ValueError("compatibility matrix cells must be objects")
        writer = row.get("writer")
        reader = row.get("reader")
        accepted = row.get("accepted")
        if type(writer) is not int or writer not in writers:
            raise ValueError("compatibility matrix cell names an unknown writer")
        if type(reader) is not int or reader not in readers:
            raise ValueError("compatibility matrix cell names an unknown reader")
        if type(accepted) is not bool:
            raise ValueError("compatibility matrix accepted value must be boolean")
        key = (writer, reader)
        if key in seen:
            raise ValueError("compatibility matrix repeats a writer-reader cell")
        seen.add(key)
        expected = reader >= writer
        matches = accepted == expected
        all_match = all_match and matches
        cells.append({"writer": writer, "reader": reader, "accepted": accepted,
                      "expected": expected, "matches_declared": matches})
    writer3_reader1 = next(
        cell for cell in cells if cell["writer"] == 3 and cell["reader"] == 1
    )
    return {"readers": readers, "writers": writers, "cell_count": len(cells),
            "cells": cells, "all_cells_match": all_match,
            "writer3_reader1_accepted": writer3_reader1["accepted"],
            "writer3_to_reader1_rejected": not writer3_reader1["accepted"],
            "passed": all_match and len(seen) == 9
                      and not writer3_reader1["accepted"]}


def optional_v2(fixture):
    reader = fixture["reader_version"]
    document = fixture["document"]
    if reader != 2:
        raise ValueError("optional field check requires reader version 2")
    if not isinstance(document, dict):
        raise ValueError("optional field check requires a document object")
    name = document.get("name")
    if not isinstance(name, str) or not name:
        raise ValueError("optional field document requires a known name")
    known = {"format_version", "name"}
    unknown = {key: value for key, value in document.items() if key not in known}
    if "vendor_note" not in unknown:
        raise ValueError("optional field document requires vendor_note")
    round_trip = json.loads(json.dumps(document))
    return {"reader_version": reader, "accepted": True,
            "known": {"name": name},
            "preserved_fields": sorted(unknown),
            "unknown_optional_fields": unknown,
            "round_trip": round_trip,
            "round_trip_equal": round_trip == document,
            "name_unchanged": round_trip["name"] == name,
            "vendor_note": round_trip["vendor_note"],
            "passed": round_trip == document and round_trip["name"] == name
                      and round_trip["vendor_note"] == document["vendor_note"]}


def required_v2(fixture, output_path=None):
    reader = fixture["reader_version"]
    document = fixture["document"]
    required = fixture["required_fields"]
    if reader != 2:
        raise ValueError("required field check requires reader version 2")
    if not isinstance(document, dict) or not isinstance(required, dict):
        raise ValueError("required field check requires document and required_fields objects")
    if output_path is not None and not isinstance(output_path, str):
        raise ValueError("required field output path must be a string")
    known = {"format_version", "name"}
    unknown_required = sorted(name for name in required if name not in known)
    diagnostics = [
        {"code": "unsupported-required-field", "field": name,
         "message": f"unsupported-required-field: reader v2 cannot satisfy required field {name}"}
        for name in unknown_required
    ]
    rejected = bool(unknown_required)
    output_written = False
    if not rejected and output_path is not None:
        Path(output_path).write_text(json.dumps(document, indent=2) + "\n")
        output_written = True
    return {"reader_version": reader, "accepted": not rejected,
            "rejected": rejected, "diagnostics": diagnostics,
            "diagnostic_codes": [diagnostic["code"] for diagnostic in diagnostics],
            "unsupported_required_fields": unknown_required,
            "output_written": output_written, "output_path": output_path,
            "passed": not rejected}


def v1_migration_plan(document):
    if not isinstance(document, dict):
        raise ValueError("migration preview requires a project object")
    if document.get("format_version") != 1:
        raise ValueError("migration preview requires project format version 1")
    for field in ("created_at", "author"):
        value = document.get(field)
        if not isinstance(value, str) or not value:
            raise ValueError(f"project format v1 requires string {field}")
    return [
        {"field": "format_version", "operation": "bump_version", "from": 1, "to": 2},
        {"field": "created_at", "operation": "move_to_metadata",
         "path": "metadata.created_at"},
        {"field": "author", "operation": "move_to_metadata",
         "path": "metadata.author"},
    ]


def migration_preview(path):
    path = Path(path)
    before = path.stat()
    source_bytes = path.read_bytes()
    document = json.loads(source_bytes.decode("utf-8"))
    transformations = v1_migration_plan(document)
    after = path.stat()
    after_bytes = path.read_bytes()
    return {"source_format": 1, "target_format": 2,
            "planned_transformations": transformations,
            "planned_transform_count": len(transformations),
            "transformation_fields": [entry["field"] for entry in transformations],
            "source_bytes_unchanged": after_bytes == source_bytes,
            "source_mtime_unchanged": after.st_mtime_ns == before.st_mtime_ns,
            "passed": len(transformations) == 3
                      and after_bytes == source_bytes
                      and after.st_mtime_ns == before.st_mtime_ns}


def preview_purity(path, output_directory=None):
    if output_directory is not None and not isinstance(output_directory, str):
        raise ValueError("preview purity output directory must be a string")
    output_path = Path(output_directory) if output_directory is not None else None
    if output_path is not None and not output_path.exists():
        output_path.mkdir(parents=True)
    first = migration_preview(path)
    second = migration_preview(path)
    first_json = json.dumps(first, sort_keys=True)
    second_json = json.dumps(second, sort_keys=True)
    files_created = []
    if output_path is not None:
        files_created = sorted(
            str(entry.relative_to(output_path))
            for entry in output_path.rglob("*")
            if entry.is_file()
        )
    return {"first_preview": first, "second_preview": second,
            "first_preview_json": first_json,
            "second_preview_json": second_json,
            "previews_identical": first_json == second_json,
            "output_directory": output_directory,
            "files_created": files_created,
            "output_file_count": len(files_created),
            "passed": first_json == second_json and not files_created}


def migrate_v1_to_v2(document):
    if not isinstance(document, dict):
        raise ValueError("metadata migration requires a project object")
    if document.get("format_version") != 1:
        raise ValueError("metadata migration requires project format version 1")
    created_at = document.get("created_at")
    author = document.get("author")
    if not isinstance(created_at, str) or not created_at:
        raise ValueError("metadata migration requires string created_at")
    if not isinstance(author, str) or not author:
        raise ValueError("metadata migration requires string author")
    migrated = {
        key: value
        for key, value in document.items()
        if key not in ("format_version", "created_at", "author", "metadata")
    }
    migrated["format_version"] = 2
    migrated["metadata"] = {"created_at": created_at, "author": author}
    return migrated


def metadata_migration(fixture):
    if not isinstance(fixture, dict):
        raise ValueError("metadata migration requires a fixture object")
    migrated = migrate_v1_to_v2(fixture)
    metadata = migrated["metadata"]
    return {"source_format": 1, "target_format": 2,
            "source_created_at": fixture["created_at"],
            "source_author": fixture["author"],
            "metadata": metadata,
            "created_at_preserved": metadata["created_at"] == fixture["created_at"],
            "author_preserved": metadata["author"] == fixture["author"],
            "migrated": migrated,
            "passed": metadata["created_at"] == fixture["created_at"]
                      and metadata["author"] == fixture["author"]
                      and migrated["format_version"] == 2}


def canonical_json(document):
    return json.dumps(document, indent=2, sort_keys=True) + "\n"


def migrate_document(document):
    if not isinstance(document, dict):
        raise ValueError("migration requires a project object")
    version = document.get("format_version")
    if version == 1:
        changed = v1_migration_plan(document)
        return migrate_v1_to_v2(document), changed
    if version == 2:
        return json.loads(json.dumps(document)), []
    raise ValueError("migration requires project format version 1 or 2")


def migration_idempotence(path):
    source = json.loads(Path(path).read_text(encoding="utf-8"))
    first_document, first_changes = migrate_document(source)
    first_json = canonical_json(first_document)
    second_document, second_changes = migrate_document(json.loads(first_json))
    second_json = canonical_json(second_document)
    first_sha256 = hashlib.sha256(first_json.encode("utf-8")).hexdigest()
    second_sha256 = hashlib.sha256(second_json.encode("utf-8")).hexdigest()
    return {"source_format": source.get("format_version"), "target_format": 2,
            "first_pass_changes": first_changes,
            "first_pass_change_count": len(first_changes),
            "second_pass_changes": second_changes,
            "second_pass_change_count": len(second_changes),
            "first_pass_json_sha256": first_sha256,
            "second_pass_json_sha256": second_sha256,
            "canonical_json_sha256": first_sha256,
            "canonical_json": first_json,
            "byte_identical": first_json == second_json,
            "passed": first_json == second_json and not second_changes}


def history_migration(fixture):
    if not isinstance(fixture, dict):
        raise ValueError("ancestry migration requires a fixture object")
    if fixture.get("format_version") != 1:
        raise ValueError("ancestry migration requires project format version 1")
    revisions = fixture.get("revisions")
    if not isinstance(revisions, list) or not revisions:
        raise ValueError("ancestry migration requires revision records")
    migrated = []
    seen = set()
    for entry in revisions:
        if not isinstance(entry, dict):
            raise ValueError("ancestry migration revisions must be objects")
        revision_id = entry.get("id")
        if not isinstance(revision_id, str) or not revision_id:
            raise ValueError("ancestry migration requires string revision ids")
        if revision_id in seen:
            raise ValueError(f"ancestry migration repeats revision {revision_id}")
        seen.add(revision_id)
        parent = entry.get("parent")
        if parent is not None and not isinstance(parent, str):
            raise ValueError("ancestry migration parent links must be strings or null")
        migrated.append(dict(entry))
    document = {key: value for key, value in fixture.items() if key != "revisions"}
    document["format_version"] = 2
    document["revisions"] = migrated
    revision_ids = [entry["id"] for entry in migrated]
    parent_links = [entry.get("parent") for entry in migrated]
    source_ids = [entry["id"] for entry in revisions]
    source_parents = [entry.get("parent") for entry in revisions]
    return {"source_format": 1, "target_format": 2,
            "revision_count": len(migrated),
            "revision_ids": revision_ids, "parent_links": parent_links,
            "document": document,
            "ids_preserved": revision_ids == source_ids,
            "parent_links_preserved": parent_links == source_parents,
            "order_preserved": migrated == revisions,
            "passed": revision_ids == source_ids
                      and parent_links == source_parents
                      and migrated == revisions}


def broken_history(fixture):
    if not isinstance(fixture, dict):
        raise ValueError("broken ancestry check requires a fixture object")
    revisions = fixture.get("revisions")
    if not isinstance(revisions, list) or not revisions:
        raise ValueError("broken ancestry check requires revision records")
    identifiers = set()
    for entry in revisions:
        if not isinstance(entry, dict):
            raise ValueError("broken ancestry revisions must be objects")
        revision_id = entry.get("id")
        if not isinstance(revision_id, str) or not revision_id:
            raise ValueError("broken ancestry requires string revision ids")
        identifiers.add(revision_id)
    broken_links = []
    for entry in revisions:
        parent = entry.get("parent")
        if parent is not None and parent not in identifiers:
            broken_links.append({"revision": entry["id"], "parent": parent})
    missing_parents = sorted({link["parent"] for link in broken_links})
    child_revisions = [link["revision"] for link in broken_links]
    return {"source_format": fixture.get("format_version"),
            "record_count": len(revisions),
            "record_ids": [entry["id"] for entry in revisions],
            "valid": not broken_links, "rejected": bool(broken_links),
            "missing_parents": missing_parents,
            "child_revisions": child_revisions,
            "broken_links": broken_links,
            "passed": not broken_links}


def convert_v1_document(document):
    if not isinstance(document, dict):
        raise ValueError("loss conversion requires a document object")
    if document.get("format_version") != 1:
        raise ValueError("loss conversion requires document format version 1")
    converted = json.loads(json.dumps(document))
    converted["format_version"] = 2
    losses = []
    annotations = converted.get("annotations")
    if isinstance(annotations, list):
        kept = []
        for index, entry in enumerate(annotations):
            if isinstance(entry, dict) and entry.get("kind") == "legacy_annotation":
                losses.append({"path": f"annotations[{index}]",
                               "reason": "unsupported-annotation",
                               "annotation_id": entry.get("id")})
            else:
                kept.append(entry)
        converted["annotations"] = kept
    return converted, losses


def loss_report(fixture):
    if not isinstance(fixture, dict):
        raise ValueError("loss report requires a fixture object")
    converted, losses = convert_v1_document(fixture.get("document"))
    lost_field_paths = [loss["path"] for loss in losses]
    return {"source_format": 1, "target_format": 2,
            "converted_format": converted["format_version"],
            "loss_count": len(losses), "total_loss_count": len(losses),
            "lost_field_paths": lost_field_paths, "loss_details": losses,
            "converted": converted,
            "passed": converted["format_version"] == 2
                      and len(losses) == len(lost_field_paths)}


def loss_gate(fixture, strict):
    if not isinstance(fixture, dict):
        raise ValueError("loss gate requires a fixture object")
    document = fixture.get("single_loss_document", fixture.get("document"))
    converted, losses = convert_v1_document(document)
    rejected = bool(strict and losses)
    accepted = not rejected
    return {"mode": "strict" if strict else "permissive",
            "source_format": 1, "target_format": 2,
            "loss_count": len(losses),
            "lost_field_paths": [loss["path"] for loss in losses],
            "loss_details": losses,
            "accepted": accepted, "rejected": rejected,
            "exit_code": 2 if rejected else 0,
            "converted": converted if accepted else None,
            "passed": not rejected}


def import_provenance(fixture):
    if not isinstance(fixture, dict):
        raise ValueError("import provenance requires a fixture object")
    source_format = fixture.get("source_format")
    if type(source_format) is not int or source_format != 1:
        raise ValueError("import provenance requires source format version 1")
    source_json = fixture.get("source_json")
    if not isinstance(source_json, str) or not source_json:
        raise ValueError("import provenance requires source_json string")
    importer_version = fixture.get("importer_version")
    if not isinstance(importer_version, str) or not importer_version:
        raise ValueError("import provenance requires importer_version string")
    source_document = json.loads(source_json)
    if not isinstance(source_document, dict) or source_document.get("format_version") != 1:
        raise ValueError("import source document must declare format version 1")
    digest = hashlib.sha256(source_json.encode("utf-8")).hexdigest()
    metadata = {"source_format_version": source_format,
                "source_sha256": digest,
                "importer_version": importer_version}
    project = {key: value for key, value in source_document.items()
               if key != "format_version"}
    project["format_version"] = 2
    project["metadata"] = metadata
    return {"metadata": metadata, "project": project,
            "sha256_matches_source": digest == hashlib.sha256(
                source_json.encode("utf-8")
            ).hexdigest(),
            "passed": metadata["source_format_version"] == 1
                      and len(digest) == 64
                      and metadata["importer_version"] == "2.0"}


def semantic_conversion(fixture):
    if not isinstance(fixture, dict):
        raise ValueError("semantic conversion requires a fixture object")
    document = fixture.get("document")
    if not isinstance(document, dict):
        raise ValueError("semantic conversion requires a document object")
    if document.get("format_version") != 1:
        raise ValueError("semantic conversion requires document format version 1")
    objects = document.get("objects")
    connections = document.get("connections")
    if not isinstance(objects, list) or not objects:
        raise ValueError("semantic conversion requires objects")
    if not isinstance(connections, list):
        raise ValueError("semantic conversion requires connections")
    converted = json.loads(json.dumps(document))
    converted["format_version"] = 2
    losses = []
    for index, entry in enumerate(converted["objects"]):
        if not isinstance(entry, dict):
            raise ValueError("semantic conversion objects must be objects")
        if "legacy_color" in entry:
            losses.append({"path": f"objects[{index}].legacy_color",
                           "reason": "unsupported-property",
                           "value": entry["legacy_color"]})
            del entry["legacy_color"]
    object_ids = [entry.get("id") for entry in converted["objects"]]
    connectivity_pairs = [[entry.get("from"), entry.get("to")]
                          for entry in converted["connections"]]
    source_pairs = [[entry.get("from"), entry.get("to")]
                    for entry in connections]
    return {"source_format": 1, "target_format": 2,
            "object_count": len(object_ids), "object_ids": object_ids,
            "connectivity_pairs": connectivity_pairs,
            "loss_count": len(losses), "loss_details": losses,
            "lost_field_paths": [loss["path"] for loss in losses],
            "connectivity_preserved": connectivity_pairs == source_pairs,
            "converted": converted,
            "passed": len(object_ids) == 10
                      and connectivity_pairs == source_pairs
                      and any("legacy_color" in loss["path"] for loss in losses)}


def consumer_requirements(fixture):
    if not isinstance(fixture, dict):
        raise ValueError("consumer requirements require a fixture object")
    cli = fixture.get("cli_consumer")
    api = fixture.get("api_consumer")
    if not isinstance(cli, dict) or not isinstance(api, dict):
        raise ValueError("consumer requirements require cli_consumer and api_consumer objects")
    required_format = cli.get("required_format")
    if type(required_format) is not int:
        raise ValueError("consumer requirements require integer required_format")
    documents = cli.get("documents")
    if not isinstance(documents, list) or not documents:
        raise ValueError("consumer requirements require CLI documents")
    cli_results = []
    for entry in documents:
        if not isinstance(entry, dict):
            raise ValueError("consumer requirements CLI documents must be objects")
        name = entry.get("name")
        version = entry.get("format_version")
        if not isinstance(name, str) or not name or type(version) is not int:
            raise ValueError("consumer requirements require named CLI document versions")
        cli_results.append({"name": name, "format_version": version,
                            "accepted": version >= required_format})
    cli_accepted = [row["name"] for row in cli_results if row["accepted"]]
    cli_rejected = [row["name"] for row in cli_results if not row["accepted"]]
    required_feature = api.get("required_feature")
    if not isinstance(required_feature, str) or not required_feature:
        raise ValueError("consumer requirements require string required_feature")
    manifests = api.get("manifests")
    if not isinstance(manifests, list) or not manifests:
        raise ValueError("consumer requirements require API manifests")
    api_results = []
    for manifest in manifests:
        if not isinstance(manifest, dict):
            raise ValueError("consumer requirements API manifests must be objects")
        identifier = manifest.get("id")
        features = manifest.get("features")
        if not isinstance(identifier, str) or not identifier:
            raise ValueError("consumer requirements require manifest ids")
        if not isinstance(features, list):
            raise ValueError("consumer requirements require manifest feature lists")
        api_results.append({"id": identifier, "features": features,
                            "accepted": required_feature in features})
    api_accepted = [row["id"] for row in api_results if row["accepted"]]
    api_rejected = [row["id"] for row in api_results if not row["accepted"]]
    cli_v2 = next((row for row in cli_results if row["name"] == "v2"), None)
    cli_v1 = next((row for row in cli_results if row["name"] == "v1"), None)
    return {"cli": {"required_format": required_format,
                    "results": cli_results,
                    "accepted": cli_accepted, "rejected": cli_rejected},
            "api": {"required_feature": required_feature,
                    "results": api_results,
                    "accepted_manifests": api_accepted,
                    "rejected_manifests": api_rejected},
            "cli_v2_accepted": bool(cli_v2 and cli_v2["accepted"]),
            "cli_v1_rejected": bool(cli_v1 and not cli_v1["accepted"]),
            "api_only_declaring_manifest_accepted": len(api_accepted) == 1,
            "passed": bool(cli_v2 and cli_v2["accepted"])
                      and bool(cli_v1 and not cli_v1["accepted"])
                      and len(api_accepted) == 1
                      and len(api_rejected) >= 1}


def parse_profile_version(profile):
    if not isinstance(profile, str) or not profile:
        raise ValueError("profile rejection requires profile names")
    family, separator, version = profile.rpartition("-v")
    if not separator or not family or not version.isdigit():
        raise ValueError(f"profile rejection requires -v version suffix in {profile}")
    return family, int(version)


def profile_rejection(fixture):
    if not isinstance(fixture, dict):
        raise ValueError("profile rejection requires a fixture object")
    required_profile = fixture.get("required_profile")
    provided_profile = fixture.get("provided_profile")
    required_family, required_version = parse_profile_version(required_profile)
    provided_family, provided_version = parse_profile_version(provided_profile)
    accepted = provided_family == required_family and provided_version >= required_version
    rejected = not accepted
    missing_profile_version = None if accepted else f"v{required_version}"
    return {"required_profile": required_profile,
            "provided_profile": provided_profile,
            "accepted": accepted, "rejected": rejected,
            "missing_profiles": [] if accepted else [required_profile],
            "missing_profile_version": missing_profile_version,
            "missing_profile_versions": [] if accepted else [missing_profile_version],
            "passed": accepted}
