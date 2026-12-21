# Footprint authoring and pin remap review

Use this procedure to draft a package revision, check its identities and physical geometry, and publish a reviewed revision to an offline catalog. The commands below use MCP request objects; the same objects can be sent to the CLI batch interface.

## Author a draft

Create a new positive footprint revision. Keep physical contact IDs stable even when the printed terminal label changes. Use `logical_pins` for equivalent physical contacts, and mark mounting contacts in `mechanical_pads` so they stay out of electrical connectivity and paste coverage.

```json
{"revision":0,"edits":[
  {"op":"outline","min":[0,0],"max":[24,18]},
  {"op":"footprint","id":"LOCAL:CONN-4","revision":1,
   "description":"Four contact connector","source":"drawing C-104 rev D",
   "assembly":"through_hole",
   "pad_numbers":{"A":"1","B":"2","C":"3","SH1":"SHIELD"},
   "logical_pins":{"GND":["B","C"]},
   "mechanical_pads":["SH1"],
   "review_dimensions":{"pitch":{"from":[0,0],"to":[2.54,0],"label":"2.54 mm"}},
   "mechanical_datum":[0,0],
   "certificate_evidence":{"outline":"drawings/C-104-rev-D.pdf#page=2"},
   "pads":{"A":{"at":[0,0],"diameter":1.5,"drill":0.8},
           "B":{"at":[2.54,0],"diameter":1.5,"drill":0.8},
           "C":{"at":[5.08,0],"diameter":1.5,"drill":0.8},
           "SH1":{"at":[1.27,2.54],"diameter":1.5,"drill":0.8}}},
  {"op":"footprint","id":"LOCAL:CONN-4","revision":2,
   "description":"Four contact connector, revised land","source":"drawing C-104 rev E",
   "assembly":"through_hole","pad_numbers":{"A":"1","B":"2","C":"3","SH1":"SHIELD"},
   "logical_pins":{"GND":["B","C"]},"mechanical_pads":["SH1"],
   "pads":{"A":{"at":[0,0],"diameter":1.6,"drill":0.8},
           "B":{"at":[2.54,0],"diameter":1.5,"drill":0.8},
           "C":{"at":[5.08,0],"diameter":1.5,"drill":0.8},
           "SH1":{"at":[1.27,2.54],"diameter":1.5,"drill":0.8}}},
  {"op":"place","id":"J1","part":"LOCAL:CONN-4","library_revision":1,
   "at":[10,8],"rotation":0,"side":"top"}
]}
```

Certificate entries are identifiers and source references only. They do not copy third party drawings into the project or catalog. Avoid `data:` and `file:` references.

## Review geometry and electrical identity

Render the dimensioned package drawing from the saved source geometry:

```json
{"view":"footprint_drawing","footprint_drawing":{"part":"LOCAL:CONN-4","revision":1}}
```

The response includes SVG, named dimensions, mechanical datum, certificate references, and the exact footprint revision. Check that pad labels, drill centers, dimension endpoints, and datum all match the source drawing. Inspect `pads` and `assembly` after placement to review manufacturing apertures and effective assembly metadata.

For a later revision, compare paint by stable physical contact ID:

```json
{"view":"footprint_paint_compare","footprint_paint_comparison":{
  "part":"LOCAL:CONN-4","base_revision":1,"candidate_revision":2}}
```

Review copper, mask, paste, and legend changes before publishing. Then preview an upgrade against the placed instances:

```json
{"view":"footprint_upgrade","footprint_upgrade_preview":{
  "part":"LOCAL:CONN-4","candidate_revision":2}}
```

This reports each instance's side and rotation, changed contacts, clearance and courtyard review items, and assembly metadata. It is read only. Existing components continue using their saved revision until a reviewed board edit changes them.

If physical contacts are being renamed, state the mapping explicitly and preview it against the assigned nets:

```json
{"view":"pin_remap","pin_remap_preview":{
  "reference":"J1","candidate_revision":2,
  "pad_remap":{"A":"1","B":"2","SH1":"SHIELD"}}}
```

The preview rejects a mapping that puts distinct nets on one candidate contact. Confirm the logical mappings and mechanical contact set before moving to catalog publication.

## Verify and publish

Place the draft on a fixture board, connect the named nets, and inspect pad geometry, connectivity, DRC, assembly metadata, and the fabrication bundle. Use the footprint ID and revision in the publish request. The catalog's publication validator checks that every required logical pin has physical contacts and that electrical and mechanical mappings are consistent.

```json
{"action":"publish","catalog":0,"revision":1,"component":"J1",
 "key":{"namespace":"local-review","part":"CONN-4","revision":1},
 "metadata":{"package":"CONN-4","verification":"source_checked",
   "sources":[{"document":"drawings/C-104-rev-D.pdf","revision":"D"}]}}
```

Keep the source project revision and catalog revision distinct. Publish corrections as a new catalog revision, and record the cited source drawing revision. See [offline parts publication](offline-parts-library.md#publish-and-place-a-revision) for pack preview, export, and import.
