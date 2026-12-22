# Curved board profiles and routed slots

Use `board_profile` with ordered line and arc segments when a board edge or routed contour needs native curves. Coordinates are millimeters in the selected project revision. Arc midpoints select the sweep direction; each segment endpoint must meet the next segment start, and the final endpoint must meet the first start.

```json
{
  "op": "board_profile",
  "outer_segments": [
    {"type":"line","start":[2,0],"end":[8,0]},
    {"type":"arc","start":[8,0],"mid":[9.2,0.4],"end":[10,2]},
    {"type":"line","start":[10,2],"end":[10,6]},
    {"type":"arc","start":[10,6],"mid":[9.2,7.6],"end":[8,8]},
    {"type":"line","start":[8,8],"end":[2,8]},
    {"type":"arc","start":[2,8],"mid":[0.8,7.6],"end":[0,6]},
    {"type":"line","start":[0,6],"end":[0,2]},
    {"type":"arc","start":[0,2],"mid":[0.8,0.4],"end":[2,0]}
  ]
}
```

An interior `cutout_segments` contour uses the same segment format. It is a routed profile feature; it does not become a conventional plated or non-plated drill hit. Use a `hole` edit for a round drilled hole, or a mechanical hole with a slot for a drillable capsule slot. Keep the roles distinct when reviewing fabrication and assembly drawings.

Inspect the saved native segments with `etchline inspect PROJECT REVISION --profile`. SVG and compatible KiCad exports preserve supported arcs. Gerber output emits circular interpolation when its center can be represented exactly at the selected coordinate precision. Solid exports tessellate the curves to the documented 10 µm profile tolerance. A curved board may also have an offset drill:

```json
{"op":"hole","id":"mount-slot","at":[5,4],"diameter":1,"drill_offset":[0.5,0]}
```

The drill center in this example is `[5.5, 4]` mm. Verify the output preview, `outline.gbr`, and the non-plated drill member in the fabrication archive. For independent reader setup and a deliberately modified archive check, follow the [manufacturing artwork preflight](fabrication-verification.md).
