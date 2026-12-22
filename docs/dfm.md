# Design-for-manufacturing profiles

Set a revisioned informational profile with dfm_preset:

```json
{"op":"dfm_preset","preset":"jlcpcb_standard"}
```

Override selected minimums in the same revisioned edit stream. Values use millimeters and 1 µm precision; omitted fields keep the selected preset value. An empty `rules` object clears all overrides.

```json
{"op":"dfm_rules","rules":{"minimum_trace_width_mm":0.2,"minimum_copper_edge_clearance_mm":0.3,"minimum_mask_web_mm":0.1,"minimum_copper_web_mm":0.2,"minimum_paste_web_mm":0.15,"stencil_thickness_mm":0.15,"minimum_paste_area_ratio":0.66,"trace_current_copper_thickness_mm":0.035,"trace_current_temperature_rise_c":10,"microstrip_reference_plane_distance_mm":0.18,"microstrip_relative_permittivity":4.2,"stripline_plane_separation_mm":0.8,"stripline_relative_permittivity":4.2,"maximum_drill_aspect_ratio":8.0}}
```

Read its supported minimum dimensions and findings with CLI inspect PROJECT REVISION --dfm or MCP inspect using {"view":"dfm"}. The report includes source links and units in micrometers. Current checks cover trace width, copper spacing, drill size, annular ring, copper-to-edge clearance, configured solder-mask webs, and narrow regions in resolved copper pours. Findings are separate from the existing DRC result.

The report's `rules_um` contains effective dimensions after overrides. `overrides_um` lists only explicitly configured fields. Override values must be positive and fit the project's native micrometer range. `minimum_mask_web_mm` enables a board-wide check between all generated top and bottom solder-mask openings. `minimum_copper_web_mm` erodes resolved pour regions with deterministic integer offsets and flags topology changes below the configured width. Region width is an estimate at micrometer resolution. Neither web check has a vendor default.

Set `minimum_paste_web_mm` to check spacing between enabled paste apertures on the same side. The report lists each pair, measured gap, side, and configured limit. Disabled apertures and unpopulated components are excluded. Openings on opposite board sides are not compared. This check is opt-in and has no vendor default.

Projects that save this rule use project format 6 so older Etchline readers reject it rather than silently ignoring the new rule. Existing projects without the rule retain their format and load as before.

Set `stencil_thickness_mm` and `minimum_paste_area_ratio` together to check eligible paste apertures using `area / (perimeter × thickness)`. The `stencil_area_ratio` report states the supplied thickness and threshold, and gives each opening's ratio in thousandths. Circle, capsule, rectangle, and rounded-rectangle apertures use their analytic area and perimeter formulas. This check is opt-in and has no vendor default. Saved projects validate overrides on read, and old projects without `dfm_rules` use no overrides.

Set `trace_current_copper_thickness_mm` and `trace_current_temperature_rise_c` together to estimate current for each track in the selected revision. The report applies the historical IPC-2221A curve fit `I = k × ΔT^0.44 × A^0.725`, with cross-section `A` in square mils, `ΔT` in °C, and `k` values 0.048 for outer and 0.024 for inner layers. The same explicitly supplied copper thickness is used for every layer. Results are rounded to milliamps and labeled estimates. This equation does not model board stack, thermal environment, nearby copper, vias, or waveform, and does not establish a safe current rating. See [IPC-2221A, section 6.2](https://www-eng.lbl.gov/~shuman/NEXT/CURRENT_DESIGN/TP/MATERIALS/IPC-2221A%28L%29.pdf#page=50); the newer IPC-2152 standard uses different evidence and methods.

Set `microstrip_reference_plane_distance_mm` and `microstrip_relative_permittivity` together to estimate characteristic impedance for outer-layer tracks using the Hammerstad zero-thickness quasi-static approximation. The plane is assumed continuous and directly beneath the track in one homogeneous dielectric. Track width to plane-distance ratios outside 0.01–100 are diagnosed; the supplied dielectric constant must be above 1 and at most 128. Inner-layer tracks are reported as unsupported for this microstrip model. The equation omits finite copper thickness, solder mask, frequency dispersion, roughness, losses and nearby copper; use a field solver or fabricator’s field analysis for controlled-impedance work. [Formula and applicability notes](https://eng.libretexts.org/Bookshelves/Electrical_Engineering/Electronics/Fundamentals_of_Microwave_and_RF_Design_(Steer)/04:_Planar_Transmission_Lines/4.04:_Microstrip_Transmission_Lines).

Set `stripline_plane_separation_mm` and `stripline_relative_permittivity` together for a symmetric stripline estimate on inner-layer tracks. It assumes a centered trace between continuous parallel planes in a homogeneous dielectric and uses a zero-thickness width correction. Outer-layer tracks receive an unsupported-geometry diagnostic. The report lists the equation and assumptions; real stackups are often asymmetric and require actual dielectric spacing, copper thickness, and field analysis. [IPC presentation of the approximation](https://www.electronics.org/system/files/technical_resource/E6%26S21_04.pdf#page=15).

Set `maximum_drill_aspect_ratio` to compare full-depth vias, plated component holes and non-plated mechanical holes against board-thickness-to-drill-diameter ratios. The report lists violators and uses the board's revisioned thickness (or the backward-compatible 1.6 mm default). Blind and buried via spans are diagnosed without guessing their depth because individual dielectric layer thicknesses are not modeled. This does not validate plating capability or drilling process limits.

| Preset | Trace width | Trace spacing | Drill | Annular ring | Copper to edge |
| --- | ---: | ---: | ---: | ---: | ---: |
| etchline | 150 µm | 250 µm | 250 µm | 125 µm | 250 µm |
| jlcpcb_standard | 127 µm | 127 µm | 150 µm | 180 µm | 200 µm |
| pcbway_standard | 100 µm | 100 µm | 150 µm | 150 µm | not listed |
| oshpark_two_layer | 153 µm | 153 µm | 254 µm | 127 µm | 381 µm |

Vendor values reflect the linked pages checked on 2026-12-19. JLCPCB values describe a conservative standard 1–2 layer, 1 oz FR-4 profile; 127 µm trace/space exceeds its 100 µm capability, while its published absolute minimum plated annular ring is 180 µm. The 150 µm drill capability can cost more. OSH Park's 152.4 µm dimensions are rounded up to 153 µm so the integer report does not lower the published minimum. PCBWay's page does not list a copper-to-edge value, so that field is absent.

These presets cover only listed dimensions. Process, layer count, copper weight, board thickness, finish, and order options can change capability. Confirm current requirements with the selected vendor. A preset is informational and does not certify manufacturability.

For a local measurement, exception, and re-review sequence, see the [manufacturing review and sign-off flow](dfm-review.md).

## Sources

- [JLCPCB PCB manufacturing capabilities](https://jlcpcb.com/capabilities/pcb-ca-)
- [PCBWay PCB capabilities](https://www.pcbway.com/capabilities.html)
- [OSH Park two-layer prototype service](https://docs.oshpark.com/services/two-layer/)
- [OSH Park drill specifications](https://docs.oshpark.com/submitting-orders/drill-specs/)
