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

### Material records and profile review

Material records keep a name, source, optional source revision, and optional measurements at explicit reference frequencies. Assign a record to a dielectric with `material_id`; a free-text `material` label remains available for older projects. Measurements are facts supplied by the project or fabricator. Missing permittivity and loss tangent remain unset and appear in `missing_material_facts` in stackup inspection and the fabrication manifest.

The `prototype` fabrication profile is a synthetic example for validating review workflows. It is version 1, applies to exactly the `top` and `bottom` copper layers, defaults total-thickness tolerance to 5 µm, and records via drill and pad ranges of 200–500 µm and 400–1200 µm. It is not a fabricator recommendation. An explicit `thickness_tolerance_mm` takes precedence over its default. Project material records and dielectric assignments remain project data.

For a reproducible review, start with this two-layer sample (35 µm finished copper on each side, 1530 µm core):

```json
[
  {"op":"outline","min":[0,0],"max":[20,12]},
  {"op":"set_physical_stackup","inner":[],"thickness_mm":1.6,
   "fabrication_profile":"prototype",
   "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
   "materials":{"LOCAL":{"name":"Synthetic laminate","source":"Example project"}},
   "dielectrics":[{"id":"core","upper":"top","lower":"bottom","thickness_mm":1.53,"material_id":"LOCAL"}]}
]
```

Apply it as a normal project edit, then inspect the saved profile and a profile preview with read-only requests:

```json
{"view":"stackup","revision":1}
{"view":"stackup","revision":1,"alternative_profile":"prototype"}
```

`alternative_profile_preview` reports candidate version, tolerance, and via capability alongside the saved material and interval values. The preview does not change the project. After editing the stackup in revision 2, compare the two saved cross-sections with `{"view":"stackup","revision":2,"stackup_against":1}`. The result lists changed copper layers, dielectric intervals, and material records independently. A profile whose saved layer schema does not match the board is rejected.

KiCad board export writes a sibling `.etchline-stackup.json` sidecar when physical stackup data exists. Etchline validates and reloads that sidecar on KiCad board import; keep it alongside the `.kicad_pcb` file when exchanging a board. Fabrication ZIP manifests also include profile identity, material records, dielectric interval labels, and an explicit list of missing material facts.

### Electrical and fabrication estimates

- Set `trace_current_temperature_rise_c` in `dfm_rules` to enable trace-current estimates. An explicit `trace_current_copper_thickness_mm` overrides the copper thickness for every layer. The model omits cooling, nearby copper, vias, current waveform, and temperature-dependent resistance.
- Use `set_reference_planes` with a signal layer, a named copper pour, and its return net. For example, `{"op":"set_reference_planes","references":[{"signal_layer":"top","pour":"ground-pour","net":"GND"}]}` associates top traces with the existing ground pour. Derived microstrip requires a filled adjacent plane covering the projected uniform track and known dielectric permittivity. Derived stripline requires covered adjacent planes on both sides and equal dielectrics. The worked `signal` layer has unequal dielectric gaps and will receive an asymmetry diagnostic if both neighboring return pours are selected.
- Manual impedance parameters take precedence when supplied. The impedance estimates omit finite conductor thickness in the field model, solder mask, roughness, dispersion, nearby traces and plane discontinuities outside the tested projection. Verify controlled-impedance designs with the fabricator's stack and a field solver.
- Set `maximum_drill_aspect_ratio` to compare depth against tool diameter or slot width. A restricted via needs complete physical data for a drill-aspect estimate. The report does not validate a drilling or plating process.

### Split plane review drill

This synthetic board creates two return-copper islands on the bottom layer with a full-height copper keepout, then routes a signal across their gap. Save the following edits as `plane-review.json`:

```json
[
  {"op":"outline","min":[0,0],"max":[20,12]},
  {"op":"set_physical_stackup","inner":[],"thickness_mm":1.6,
   "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
   "dielectrics":[{"upper":"top","lower":"bottom","thickness_mm":1.53,"relative_permittivity":4.2}]},
  {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
  {"op":"place","id":"P2","part":"POWER-2","library_revision":1,"at":[16,4],"rotation":0,"side":"top"},
  {"op":"connect","net":"RETURN","pads":["P.POS","P2.POS"]},
  {"op":"connect","net":"SIGNAL","pads":["P.GND"]},
  {"op":"keepout","id":"split-channel","min":[9.5,0.5],"max":[10.5,11.5]},
  {"op":"copper_pour","id":"return-plane","net":"RETURN","layer":"bottom","min":[1,1],"max":[18,10],"connection":"solid"},
  {"op":"track","id":"TRACE","net":"SIGNAL","side":"top","from":[8,7],"to":[15,7],"width":0.25},
  {"op":"set_reference_planes","references":[{"signal_layer":"top","pour":"return-plane","net":"RETURN"}]}
]
```

Apply the fixture and inspect the finding and its layer overlay:

```sh
etchline apply plane-review.etch 0 plane-review.json
etchline inspect plane-review.etch 1 --dfm
etchline inspect plane-review.etch 1 --request reference-overlay-request.json
```

Use this request in `reference-overlay-request.json`:

```json
{"revision":1,"view":"reference_overlay"}
```

The overlay report identifies `TRACE`, its top signal layer, the bottom reference layer, named pour, island keys, and the unsupported interval. Repair the split by deleting `split-channel`, apply the repair at revision 1, and inspect DFM at revision 2. The trace should then report full reference coverage. The overlay is a local report artifact; the review does not alter the board.
