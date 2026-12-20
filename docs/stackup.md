# Physical stackup

Use a physical stackup when you have the build-up from your fabricator. Etchline keeps copper layer names in routing order from top to bottom. Thickness inputs are in millimeters. Native dimensions and inspection elevations are in micrometers, referenced to the board midplane.

Save this array as `stackup.json` and apply it to an empty project. The six copper foils total 142 µm and the five dielectric intervals total 1458 µm.

```json
[
  {"op":"outline","min":[0,0],"max":[30,20]},
  {
    "op":"set_physical_stackup",
    "inner":["ground","signal","power","return"],
    "thickness_mm":1.6,
    "copper":[
      {"layer":"top","thickness_mm":0.035},
      {"layer":"ground","thickness_mm":0.018},
      {"layer":"signal","thickness_mm":0.018},
      {"layer":"power","thickness_mm":0.018},
      {"layer":"return","thickness_mm":0.018},
      {"layer":"bottom","thickness_mm":0.035}
    ],
    "dielectrics":[
      {"upper":"top","lower":"ground","thickness_mm":0.106,"material":"Prepreg","relative_permittivity":4.2},
      {"upper":"ground","lower":"signal","thickness_mm":0.22,"material":"Core","relative_permittivity":4.1},
      {"upper":"signal","lower":"power","thickness_mm":0.806,"material":"Core","relative_permittivity":4.1},
      {"upper":"power","lower":"return","thickness_mm":0.22,"material":"Core","relative_permittivity":4.1},
      {"upper":"return","lower":"bottom","thickness_mm":0.106,"material":"Prepreg","relative_permittivity":4.2}
    ]
  }
]
```

```sh
etchline apply six-layer.etch 0 stackup.json
etchline inspect six-layer.etch --stackup
etchline export six-layer.etch --stackup-svg
etchline export six-layer.etch --fab
```

The top foil starts at +800 µm. The ground foil starts at +659 µm and ends at +641 µm. A via from `top` to `ground` spans 159 µm, including both end foils. A through via spans 1600 µm. The fabrication ZIP includes `stackup.json` with an exact Gerber filename for each conductor.

Use `set_physical_stackup` to replace layer names or order together with the corresponding copper and dielectric, and `clear_physical_stackup` to return to a name-only stack. To populate material names or permittivity, use values for the fabricator's actual construction. Etchline stores the supplied values independently.

### Electrical and fabrication estimates

- Set `trace_current_temperature_rise_c` in `dfm_rules` to enable trace-current estimates. An explicit `trace_current_copper_thickness_mm` overrides the copper thickness for every layer. The model omits cooling, nearby copper, vias, current waveform, and temperature-dependent resistance.
- Use `set_reference_planes` with a signal layer, a named copper pour, and its return net. For example, `{"op":"set_reference_planes","references":[{"signal_layer":"top","pour":"ground-pour","net":"GND"}]}` associates top traces with the existing ground pour. Derived microstrip requires a filled adjacent plane covering the projected uniform track and known dielectric permittivity. Derived stripline requires covered adjacent planes on both sides and equal dielectrics. The worked `signal` layer has unequal dielectric gaps and will receive an asymmetry diagnostic if both neighboring return pours are selected.
- Manual impedance parameters take precedence when supplied. The impedance estimates omit finite conductor thickness in the field model, solder mask, roughness, dispersion, nearby traces and plane discontinuities outside the tested projection. Verify controlled-impedance designs with the fabricator's stack and a field solver.
- Set `maximum_drill_aspect_ratio` to compare depth against tool diameter or slot width. A restricted via needs complete physical data for a drill-aspect estimate. The report does not validate a drilling or plating process.
