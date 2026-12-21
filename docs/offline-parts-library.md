# Offline parts library

Pass one or more `--catalog PATH.json` options before the Etchline subcommand or `mcp`. A path names a local catalog file. Its parent directory must exist, and the first successful write creates the file. Catalog indices start at zero in configuration order. Etchline uses built-in and project-local parts even when you configure no catalog.

```powershell
etchline --catalog libraries/lab.json find board.etch --batch find.json
etchline --catalog libraries/lab.json mcp board.etch artifacts
etchline inspect board.etch --help-topic library
```

The MCP `library` tool appears when a catalog is configured. With `--full-schema`, project dependency actions also appear when no catalogs are configured. Pass the same request object to that tool or save it in a JSON file for `etchline --catalog PATH.json library PROJECT REQUEST.json`. The MCP `inspect` tool returns the examples and request schema with `{"topic":"library"}`.

## Built-in inventory

Built-ins are revision 1. The inventory test creates and places every listed part through the shared engine, then checks that each placed footprint has nonempty pads with positive copper diameters. It also verifies that every electrical pad maps to exactly one schematic pin.

| Part ID | Footprint pad IDs | Mounting | Source or definition |
| --- | --- | --- | --- |
| `LED-5MM` | `A`, `K` | Through-hole | [Kingbright WP7113ID package drawing](https://www.kingbrightusa.com/images/catalog/spec/wp7113id.pdf) |
| `R-0805` | `1`, `2` | SMD | Generic Etchline 0805 land pattern |
| `C-0805` | `1`, `2` | SMD | Generic Etchline 0805 land pattern |
| `POWER-2` | `POS`, `GND` | Wire termination | Generic Etchline 2.54 mm pitch |
| `FT232RL` | `1`–`28` | SMD | [FTDI FT232R datasheet](https://www.ftdichip.com/Support/Documents/DataSheets/ICs/DS_FT232R_V212.pdf#page=7) and SSOP-28 land pattern |
| `USB-CABLE` | `VBUS`, `DM`, `DP`, `GND`, `SHIELD` | Bare land | Etchline wired termination; signal labels follow FT232R datasheet terminology |

Resistor, capacitor, two-terminal power, and cable entries are generic Etchline patterns. Only `LED-5MM` and `FT232RL` identify manufacturer-specific parts. See [the inventory coverage test](../tests/offline_library.rs).

## Publish and place a revision

Create or import a project-local footprint, then add or place a component that uses it. If the default symbol needs changes, apply `define_symbol` to that component. Publish from the selected project revision and component reference. [UART publish request](../fixtures/library/uart-publish.json)

```json
{
  "action": "publish",
  "catalog": 0,
  "revision": 1,
  "component": "J2",
  "key": {"namespace": "etchline-ref", "part": "UART-TEST-3", "revision": 1},
  "metadata": {
    "package": "UART-TEST-3",
    "electrical": {"signals": "uart", "pitch": "2.54 mm"},
    "verification": "source_checked",
    "sources": [{"document": "fixtures/usb-uart.json", "revision": "b6a268b"}]
  }
}
```

Use your own namespace when you publish a part. A name such as `etchline-ref:UART-TEST-3` and a positive library revision identify one immutable record. The revision inside `key` is independent of the source project revision. Publish a new library revision for a correction. Repeating identical content returns `added: 0`. An existing key with different content produces a revision-conflict error.

The footprint supplies the mounting classification. Supply the package identifier, manufacturer part number, electrical attributes, and source document or library revision where available. Etchline validates the symbol, pad mapping, and geometry when you publish or import. A `source_checked` label records the publisher's comparison to a cited source. Use `unverified` when that comparison is pending. The UART part is a wire termination with a fixture reference and no manufacturer part number.

| Symbol pin | Footprint pad | Local center (mm) | Reference-board net |
| --- | --- | --- | --- |
| TX | TX | (0, 0) | TXD |
| RX | RX | (0, 2.54) | RXD |
| GND | GND | (0, 5.08) | GND |

All three pads have 1.6 mm copper diameters and 0.9 mm plated drills. The TX and RX labels refer to the signals at the FT232RL. [Reference board](../fixtures/usb-uart.json)

Pass the qualified part and exact library revision to `use_part` before `place` or `add_component`. You can combine these edits in one project transaction. Omit `catalog` to resolve the key across configured catalogs, or provide the catalog index returned by search. Multiple matches for the same key require the index.

```json
{
  "revision": 0,
  "edits": [
    {"op": "outline", "min": [0, 0], "max": [38, 27]},
    {"op": "use_part", "part": "etchline-ref:UART-TEST-3", "library_revision": 1, "catalog": 0},
    {"op": "place", "id": "J2", "part": "etchline-ref:UART-TEST-3", "library_revision": 1,
     "at": [5, 8], "side": "top", "rotation": 0}
  ]
}
```

An embedded revision carries its footprint, symbol, pin mapping, and assembly metadata into the project. You can place that saved revision again after removing the catalog. Existing components keep their revision when you publish or bring in a newer one.

## Find parts

For the CLI batch example above, save `{"queries":["FT232RL","UART-TEST-3"],"limit":2}` as `find.json`. Use the resulting `part` and `library_revision` values when embedding or placing a part. Use the returned `catalog` if the same key appears in multiple catalogs.

Use `{"queries":["FT232RL","UART-TEST-3"],"limit":2}` for compact results. Each batch accepts up to eight queries and five results per query. Exact matches to an available manufacturer part number or part ID rank first. Ties sort by part ID, then newest revision within an ID, then catalog index. If an exact query matches several configured catalogs, the result reports `ambiguous` and `matching_catalogs` even when `limit` is one.

Add `exact: true` for exact matching. Use `package`, `electrical`, and `verification` to narrow results. Electrical filters match stored string values, such as `{"pitch":"2.54 mm"}`. Set `pins`, `source`, or `assets` to include pin mappings, provenance, or model availability. The single `query` request and positional CLI query still return the legacy detailed result.

## Review local qualification and stocking alternatives

Catalog records can carry a named drawing qualification, permitted package families, lifecycle, and explicit replacement candidates. Keep a reason and any known electrical differences on each candidate. `manufacturer_aliases` contains reviewed aliases only; exact search normalizes case and punctuation, and does not infer near matches. Catalog validation rejects an alias that collides with another part's canonical ordering code or alias, and names both keys and their source rows.

Rating values retain the supplied integer and unit. For example, the following record means 1 kΩ at 1% and a 16 V rating; it does not silently convert units:

```json
{
  "manufacturer": "Common Devices",
  "manufacturer_part_number": "CD-100",
  "manufacturer_aliases": ["CD100-LEGACY"],
  "package": "QFN-24",
  "ratings": {
    "resistance": {"value": 1000, "unit": "ohm", "tolerance_ppm": 10000},
    "voltage": {"value": 16, "unit": "V"}
  },
  "verification": "source_checked",
  "sources": [{"document": "drawings/CD-100-rev-B.pdf", "revision": "B"}]
}
```

Compare offline options with a read-only exact search. A minimum rating is applied only when the candidate has that rating in the requested unit:

```json
{
  "queries": ["CD-100"],
  "exact": true,
  "package": "QFN-24",
  "minimum_ratings": {"voltage": {"value": 12, "unit": "V"}},
  "source": true
}
```

The result contains the saved part metadata and qualification findings. Missing drawings are reported as missing evidence; a known pin incompatibility is a failed rule with a corrective action. When the same manufacturer code and package exist in more than one configured catalog, results stay separate and report the matching catalog indices in stable order. Search reads local project and catalog data; it does not contact suppliers or write a project revision.

To carry the review to another offline workspace, export the exact source and candidate keys in a library pack and import it into the destination catalog. Replacement metadata and source identities travel with each part. Preview a substitution before recording it. The preview returns an `input_digest` for the exact serialized source and target revisions. Store that digest with `record_substitution_decision`; a later preview sets `catalog_drift` when either catalog input has changed. An obsolete unpublished revision keeps its source and qualification evidence for existing designs and is rejected for new placement.

For a named assembly variant, fabrication ZIPs include `procurement-notes.csv`. It records each populated candidate, selected alternate, and component blocked by that variant's population rules. The file follows the requested variant and is absent from the default non-variant export.

Run the offline fixtures without touching a board or requiring a supplier connection:

```sh
cargo test --locked --offline --test offline_library overlapping_local_catalog_matches_remain_distinct_and_deterministic -- --exact
cargo test --locked --offline --test offline_library catalog_rejects_ambiguous_ordering_aliases_with_both_source_rows -- --exact
cargo test --locked --offline --test dfm an_approved_variant_alternate_keeps_the_installed_footprint_compatibility -- --exact
```

## Share a versioned pack

Export selected keys from one catalog. Set `preview: true` to validate the selection and calculate the pack size. Omit it or set it to false to write the ZIP.

```json
{"action":"export_pack","catalog":0,"path":"uart-library.zip","preview":true,
 "parts":[{"namespace":"etchline-ref","part":"UART-TEST-3","revision":1}]}
```

Configure a destination catalog and send the import request. Preview checks the complete ZIP and reports revisions to add, identical existing revisions, and all part and model conflicts. A commit checks again under the destination's file lock and publishes one atomic catalog snapshot.

```json
{"action":"import_pack","catalog":0,"path":"uart-library.zip","preview":true}
```

Pack version 1 uses a single-disk ZIP with stored entries. Its manifest records each part key and each member's byte length and SHA-256. Model member names use the model digest. Etchline reads the ZIP in memory and accepts only manifest-listed members. Version 6 stores identical land geometry once and reconstructs each complete part when you import it. Each catalog supports up to 4,096 revisions and each catalog or pack is limited to 64 MiB.

To carry an exact model, supply `model` with a local Etchline mesh JSON path when publishing. The mesh uses `"units":"um"` and triangles of integer `[x,y,height]` vertices relative to the footprint anchor. The file may hold up to 20,000 triangles or 2 MiB. The pack carries the original mesh bytes. Import the pack into a catalog and configure that catalog to render the exact model. If Etchline cannot load the saved model, the export identifies the affected component and renders its saved body envelope. [Example mesh](../fixtures/library/uart-wire-model.json)

Supplier lookup, pricing, and direct STEP, OBJ, or GLB **model import** are outside this checkpoint. Electrical filters compare saved attributes as text. Source verification remains a publisher declaration.

## Upgrade and restore a pinned revision

This example starts at project revision 7 with `J2` pinned to `etchline-ref:UART-TEST-3@1`. The configured catalog also contains revision 2 of that part. Save this library request as `preview.json`.

```json
{"action":"preview_upgrade","revision":7,"catalog":0,"reference":"J2",
 "target":{"namespace":"etchline-ref","part":"UART-TEST-3","revision":2}}
```

```sh
etchline tx board.etch checkpoint 7 before-uart-upgrade
etchline --catalog lab.json library board.etch preview.json
```

Read the preview's compatibility, affected pads, and attached copper. Save the following edits as `upgrade.json`. For an endpoint reassignment, supply `pin_map` with one `{"from":"OLD","to":"NEW"}` entry per source pin. Use `null` only to drop a pin or pad with no connection or annotation. The preview reports each pad's new position and whether affected copper is locked. Apply blocks conflicting copper and leaves the project revision intact if the upgrade fails.

```json
[
  {"op":"upgrade_part","reference":"J2","catalog":0,
   "from":{"namespace":"etchline-ref","part":"UART-TEST-3","revision":1},
   "target":{"namespace":"etchline-ref","part":"UART-TEST-3","revision":2}}
]
```

```sh
etchline --catalog lab.json apply board.etch 7 upgrade.json --dry-run
etchline --catalog lab.json apply board.etch 7 upgrade.json
etchline tx board.etch restore 8 before-uart-upgrade
```

Restore appends a project revision with the prior board and library pins. Run `{"action":"consumers","key":{"namespace":"etchline-ref","part":"UART-TEST-3","revision":1}}` to confirm that `J2` uses the original revision again. Run `dependency_manifest` before and after to compare the exact part and model digests. The catalog keeps both published revisions throughout.

Use `export_project_pack` with a ZIP destination to carry only the selected project revision's dependencies to another workspace. Use `unused_revisions` to identify unreferenced embedded parts and see which older revisions still use them. Use `write_reduced_catalog` with a new path to preserve the revisions used by retained project history in a separate catalog.

## Reproduce the UART verification

Run from the repository root with the Rust toolchain from `rust-toolchain.toml`. The replay uses a new directory each time and keeps both projects, the pack, and the exports.

```powershell
$env:CARGO_NET_OFFLINE = 'true'
New-Item -ItemType Directory -Force .dev | Out-Null
$env:ETCHLINE_LIBRARY_DEMO_DIR = Join-Path (Resolve-Path .dev).Path ("offline-library-" + [guid]::NewGuid())
cargo test --locked --test offline_library uart_reference_round_trip_through_mcp -- --nocapture
Join-Path $env:ETCHLINE_LIBRARY_DEMO_DIR 'uart-library.zip'
Remove-Item Env:ETCHLINE_LIBRARY_DEMO_DIR
cargo test --locked --test offline_library
cargo rustc --locked --release --bin etchline -- -C strip=symbols
(Get-Item target/release/etchline.exe).Length
```

The replay publishes J2 from the original UART fixture, previews and exports the pack, and imports it into a fresh catalog over MCP. A second blank project embeds the part, places it, and connects the schematic pins through MCP. A new process opens that project after the catalog is moved, routes it, and exports fabrication. Pad geometry, nets, tracks, vias, schematic pin connections and issues, and fabrication archive members matched the original. The BOM matches after normalizing the qualified part ID. Both fabrication checks passed.

| Measurement | Result |
| --- | ---: |
| Stripped Windows x86-64 GNU release executable | 5,483,520 bytes |
| One exact UART search, compact result JSON | 116 bytes |
| Same result over MCP, including JSON-RPC and newline | 206 bytes |
| Compact MCP tool discovery with no catalog configured | 2,843 bytes |
| UART library pack | 1,657 bytes |

The retained sample pack is at `.dev/offline-parts-library-final/uart-library.zip`. Its SHA-256 is `06d770e4cc5206aed82a230aabe93abbe26bffc998d828fac1c774304e4d1f3b`.

The Rust suite covers CLI/MCP search and preview parity, repeated imports, rollback on conflicts and malformed packs, concurrent writers, mapping and geometry validation, pinned revisions, and model integrity and fallback. The model fixture replay checks the exact packed bytes and transformed mesh coordinates.

### Multimaterial render models

`EtchlineMeshV2` adds source provenance, license, placement transform metadata, material slots, and optional corner normals. Coordinates remain integer micrometers in the footprint-local `[x, y, height]` frame. The origin is the mounting plane and height increases away from the board. The model producer bakes the origin and rotation into the coordinates and records that transform for audit. V1 models and packs continue to load.

```json
{
  "version": 2,
  "units": "um",
  "source": "Locally measured part, drawing revision A",
  "license": "CC0-1.0",
  "origin_um": [0, 0, 0],
  "rotation_deg": [0, 0, 0],
  "materials": [
    {"name": "Tin", "color": [0.6, 0.6, 0.6, 1], "metallic": 1, "roughness": 0.4}
  ],
  "faces": [
    {"points": [[0, 0, 0], [1000, 0, 0], [0, 1000, 0]], "material": 0,
     "normals": [[0, 0, 1], [0, 0, 1], [0, 0, 1]]}
  ]
}
```

Publish the V2 file through the same catalog `model` field as V1. The same SHA-256 and size checks apply when a pack or render reads a model. V2 validates 1–32 materials, unit-facing corner normals, and valid material indices. The asset limits are 2 MiB, 20,000 triangles, and placement coordinates within Etchline’s local micrometer bounds. Solid and engineering GLB exports consume positions. The product render also uses the V2 materials and normals.

The optional offline conversion helper accepts local GLB, OBJ, and STL via Blender. Use Blender's imported axes to determine the mounting-plane origin and rotation. Inspect the resulting model placement against its footprint before publishing.

```sh
blender -b --python-exit-code 1 --python tools/convert_render_model.py -- \
  model.glb part-model.json --units m --provenance 'source drawing and revision' \
  --license CC0-1.0 --origin-um 0 0 0 --rotation-deg 0 0 0
```

The helper carries constant material factors, triangle positions, and corner normals. Image textures, animation, and material graph effects are outside the V2 subset. A STEP or WRL asset can be triangulated in a local CAD tool to one of the input formats. Use the source's actual redistribution terms and keep the associated attribution with the catalog.
