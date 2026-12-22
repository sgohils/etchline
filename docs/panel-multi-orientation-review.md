# Multi-orientation production review

This synthetic exercise derives a two-up panel from one board revision. It gives each copy a stable identity, rotates the second assembly frame by 90 degrees, reviews one routed breakaway tab, and checks the manufacturing and assembly files in the published archive. It does not claim that the example dimensions are suitable for a real fabricator.

## Prepare the source board

Start from the project directory with Etchline installed. These edits create a 10 mm by 8 mm board, place one built-in 0805 resistor, and add a non-plated slot. The panel operations below only inspect and export; they do not append project revisions.

```sh
mkdir -p "Panel review/artifacts"
cat > "Panel review/source-edits.json" <<'JSON'
[
  {"op":"outline","min":[0,0],"max":[10,8]},
  {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[2,3],"rotation":0,"side":"top"},
  {"op":"board_slot","id":"fixture-slot","slot":{"center":[2,3],"length":1.5,"width":0.6,"rotation":0}}
]
JSON
etchline apply "Panel review/source.etch" 0 "Panel review/source-edits.json"
```

## Inspect the derived panel

The left instance stays at zero degrees and the right instance rotates 90 degrees. The tab is associated with `R01C01`; keep its source-edge relationship visible during review. Set the allowed orientations to make unsupported assembly rotations explicit in the response.

```sh
cat > "Panel review/panel.json" <<'JSON'
{
  "view":"panel",
  "panel":{
    "rows":1,
    "columns":2,
    "gap_mm":[2,0],
    "rail_mm":3,
    "route_width_mm":1,
    "allowed_assembly_rotations_deg":[0,90],
    "instance_rotations":{"R01C02":90},
    "tabs":[{"instance":"R01C01","edge":"top","center_mm":5,"width_mm":2}],
    "tooling_holes":[{"at_mm":[1.5,6],"diameter_mm":1}],
    "preview":true
  }
}
JSON
etchline --artifact-dir "Panel review/artifacts" inspect "Panel review/source.etch" --request "Panel review/panel.json" > "Panel review/inspect.json"
test -s "Panel review/artifacts/panel-r1.svg"
```

Review `inspect.json` before export. Confirm `copy_count` is 2, `instances` contains `R01C01` and `R01C02`, the second `assembly_frame.rotation_deg` is 90, and `channels.tabs` identifies `R01C01`. Check `assembly_orientation_findings`, `keepaway_findings`, and `adjacency_findings` even when they are empty. The SVG is a derived preview, not a fabrication approval.

## Publish and inspect archive boundaries

Export the same recipe and open the archive listing and manifest. The export request contains the `panel` object directly because `export --panel` selects the format; keep `view` and `preview` in the inspect request only. The panel export reads the saved source revision without changing it.

```sh
cat > "Panel review/panel-export.json" <<'JSON'
{
  "panel":{
    "rows":1,
    "columns":2,
    "gap_mm":[2,0],
    "rail_mm":3,
    "route_width_mm":1,
    "allowed_assembly_rotations_deg":[0,90],
    "instance_rotations":{"R01C02":90},
    "tabs":[{"instance":"R01C01","edge":"top","center_mm":5,"width_mm":2}],
    "tooling_holes":[{"at_mm":[1.5,6],"diameter_mm":1}]
  }
}
JSON
etchline --artifact-dir "Panel review/artifacts" export "Panel review/source.etch" --panel "Panel review/panel-export.json" > "Panel review/export.json"
test -s "Panel review/artifacts/panel-r1.zip"
unzip -l "Panel review/artifacts/panel-r1.zip"
unzip -p "Panel review/artifacts/panel-r1.zip" manifest.json > "Panel review/manifest.json"
unzip -p "Panel review/artifacts/panel-r1.zip" panel-placement.csv > "Panel review/panel-placement.csv"
unzip -p "Panel review/artifacts/panel-r1.zip" panel-disposition.csv > "Panel review/panel-disposition.csv"
```

The manifest is the boundary between the source revision and derived panel: verify its `kind` is `derived_panel`, its `source_revision` is 1, and its `instances` preserve both IDs and assembly frames. The placement table should contain the source reference under both instance-qualified references, with the second copy at 90 degrees. The package also keeps the unit BOM (`unit-bom.csv`) distinct from the repeated `panel-bom.csv`, and records per-instance dispositions separately. Confirm `outline.gbr`, copper and mask layers, `non-plated.drl`, the panel tables, and `manifest.json` appear in the archive listing.

Keep the source board's DFM status and findings in view while reviewing the derived files. A successful export proves the recipe passed Etchline's checks; it does not certify cutter dimensions, tab strength, fixture access, or the physical assembly process. In particular, routed channels and tabs remain tied to source-board edges when an instance rotates. Have the fabricator validate that relationship before using a rotated routed panel.
