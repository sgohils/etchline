# Design-for-manufacturing profiles

Set a revisioned informational profile with dfm_preset:

```json
{"op":"dfm_preset","preset":"jlcpcb_standard"}
```

Override selected minimums in the same revisioned edit stream. Values use millimeters and 1 µm precision; omitted fields keep the selected preset value. An empty `rules` object clears all overrides.

```json
{"op":"dfm_rules","rules":{"minimum_trace_width_mm":0.2,"minimum_copper_edge_clearance_mm":0.3,"minimum_mask_web_mm":0.1,"minimum_copper_web_mm":0.2,"stencil_thickness_mm":0.15,"minimum_paste_area_ratio":0.66}}
```

Read its supported minimum dimensions and findings with CLI inspect PROJECT REVISION --dfm or MCP inspect using {"view":"dfm"}. The report includes source links and units in micrometers. Current checks cover trace width, copper spacing, drill size, annular ring, copper-to-edge clearance, configured solder-mask webs, and narrow regions in resolved copper pours. Findings are separate from the existing DRC result.

The report's `rules_um` contains effective dimensions after overrides. `overrides_um` lists only explicitly configured fields. Override values must be positive and fit the project's native micrometer range. `minimum_mask_web_mm` enables a board-wide check between all generated top and bottom solder-mask openings. `minimum_copper_web_mm` erodes resolved pour regions with deterministic integer offsets and flags topology changes below the configured width. Region width is an estimate at micrometer resolution. Neither web check has a vendor default.

Set `stencil_thickness_mm` and `minimum_paste_area_ratio` together to check eligible paste apertures using `area / (perimeter × thickness)`. The `stencil_area_ratio` report states the supplied thickness and threshold, and gives each opening's ratio in thousandths. Circle, capsule, rectangle, and rounded-rectangle apertures use their analytic area and perimeter formulas. This check is opt-in and has no vendor default. Saved projects validate overrides on read, and old projects without `dfm_rules` use no overrides.

| Preset | Trace width | Trace spacing | Drill | Annular ring | Copper to edge |
| --- | ---: | ---: | ---: | ---: | ---: |
| etchline | 150 µm | 250 µm | 250 µm | 125 µm | 250 µm |
| jlcpcb_standard | 127 µm | 127 µm | 150 µm | 130 µm | 200 µm |
| pcbway_standard | 100 µm | 100 µm | 150 µm | 150 µm | not listed |
| oshpark_two_layer | 153 µm | 153 µm | 254 µm | 127 µm | 381 µm |

Vendor values reflect the linked pages checked on 2026-12-19. JLCPCB values describe its standard 1–2 layer FR-4 capability; 150 µm drills can cost more. OSH Park's 152.4 µm dimensions are rounded up to 153 µm so the integer report does not lower the published minimum. PCBWay's page does not list a copper-to-edge value, so that field is absent.

These presets cover only listed dimensions. Process, layer count, copper weight, board thickness, finish, and order options can change capability. Confirm current requirements with the selected vendor. A preset is informational and does not certify manufacturability.

## Sources

- [JLCPCB PCB manufacturing capabilities](https://jlcpcb.com/capabilities/pcb-ca-)
- [PCBWay PCB capabilities](https://www.pcbway.com/capabilities.html)
- [OSH Park two-layer prototype service](https://docs.oshpark.com/services/two-layer/)
- [OSH Park drill specifications](https://docs.oshpark.com/submitting-orders/drill-specs/)
