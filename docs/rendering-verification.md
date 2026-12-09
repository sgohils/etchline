# PCB studio rendering verification

The baseline is `2cf9ccbc71e8a6f9943fe9123a434ec31e231ea0`, the remote `main` revision at the start of this work. Before modifying the engine, we exported the six layouts below and rendered them in Blender using the baseline comparison script. We then reran the same revisions using the new Blender lighting and framing for both sides of the gallery. Those pairs used Blender 4.3.2, Cycles CPU, 1280 × 960, and 16 samples. Debian's Blender build reports no integrated Open Image Denoise support.

## Reference and fixture coverage

| Layout | Revision | Parametric components | Intentional bare lands | Appearance checked |
| --- | ---: | ---: | ---: | --- |
| [USB-to-UART](../fixtures/usb-uart.json) | 2 | 4 | 2 | FT232RL SSOP-28, three ceramic capacitors, plating |
| [Through-hole LED](../fixtures/led.json) | 2 | 2 | 1 | Red lens and reflector, terminals, back-side resistor |
| [Four-port layout](../fixtures/hub-render.json) | 1 | 12 | 0 | Five connector housings, mounting holes, IC and passives |
| [Dense sampler](../fixtures/dense-render.json) | 1 | 27 | 0 | Repeated packages, differing placements, both sides |
| [Double-sided](../fixtures/imports/visual-sides.json) | 1 | 2 | 0 | Opposing package heights, rotation, mirror and via |
| [Profile coupon](../fixtures/broader-render.json) | 1 | 1 | 1 | Concave profile, cutout, plated slots and non-plated mounting holes |

The through-hole LED geometry uses the 8.6 mm package length and 5.9 mm flange from the Kingbright package drawing. [WP7113ID datasheet](https://www.kingbrightusa.com/images/catalog/spec/wp7113id.pdf)

The editable original four-port I²C sensor hub was unavailable in the checkout. The replacement is a layout and rendering fixture. It has no claim to implement the sensor hub circuit. The USB-to-UART hero render uses a separate revision 3 copy with the existing [Rev A artwork](../fixtures/silkscreen/usb-uart.json).

Model reports on the six layouts had zero missing assets and zero unresolved bodies. The [package audit coupon](../fixtures/studio-package-audit.json) checks 36 distinct package keys with compatible pad layouts and one explicit missing body. These layouts use procedural geometry. The offline catalog tests exercise the asset priority and fallback paths. Local OBJ, STL, and GLB conversions produced valid V2 assets for catalog publication.

### Package keys

| Family | Built-in procedural keys and requirements |
| --- | --- |
| Chip resistors, capacitors and ferrite beads | `R-`, `C-`, and `FB-` with `0201`, `0402`, `0603`, `0805`, `1206`, `1210`, `2010`, or `2512` yield 24 nominal variants. Two suitable pads and compatible spacing are required. |
| Leaded ICs | `SOIC-N`, `SSOP-N`, `TSSOP-N`, `QFP-N`, `LQFP-N`, `DIP-N`, `SOT-23`, `SOT-23-5`, and `SOT-23-6`. The FT232RL uses its SSOP-28 pad pitch and body dimensions from the built-in part's cited datasheet. |
| Leadless and power ICs | `QFN-N`, `DFN-N`, `BGA-N`, `SOT-223`, `TO-220`, and `TO-252`. Geometry follows compatible pad positions and the nominal family dimensions. |
| Standard LED, diode and passive bodies | `LED-5MM`, `LED-0603`, `LED-0805`, `LED-1206`, `SOD-123`, `SOD-323`, `SMA`, `SMB`, `SMC`, `CRYSTAL-3225`, `OSCILLATOR-3225`. `CRYSTAL-HC49`, `INDUCTOR-SMD`, and `ELECTROLYTIC-RADIAL` require declared body dimensions. |
| Headers and sockets | `PIN-HEADER-RxC` and `PIN-SOCKET-RxC`. One or two rows, up to 40 positions per row, with suitable plated pads. |
| Dimensioned electromechanical footprints | `USB-C`, `MICRO-USB`, `JST-PH`, `JST-XH`, `SCREW-TERMINAL`, `BARREL-JACK`, `SD-SOCKET`, `MICRO-SD-SOCKET`, `TACTILE-SWITCH`, and `ROTARY-ENCODER`. A saved body and a compatible footprint are required. The USB and SD generators place the opening toward local −Y. |

The generator reads the catalog's package field or the selected local footprint ID. Body specifications for generic keys are nominal, and a known key alone does not verify a manufacturer part. Larger or unusually placed footprints can fall back to their saved body or report missing geometry. The exact revision-linked import should be used when connector internals, markings, or tight enclosure clearance matter.

## Geometry, artifacts, and checks

The independent `gltf` reader checks all index references, vertex and normal finiteness, face winding against corner normals, and orthographic frusta. SSOP leads are checked at all 28 native pad positions. The fixture tests locate the bottom-side legend, verify that plated slots have conductive walls and mounting holes have laminate walls, check stack thickness, and show that rotated capacitors share a mesh but occupy the correct native coordinates. Existing readers also compare the engineering GLB and mechanical export geometry.

The replay exports each GLB repeatedly from identical shared project snapshots. USB-to-UART and LED fabrication ZIPs matched byte for byte. Every replay checked the source project bytes before and after export. Local formatting, Clippy, and the locked release build passed. The standard suite passed with 102 tests and 12 opt-in tests skipped. Independent optional tests requiring other readers or earlier editable projects retain their existing prerequisites. The separately generated studio BLEND opened in Blender 4.3.2 with the selected camera, three lights, millimeter units, shared component meshes, and the 3840 × 2160 Showcase preset at 160 samples. The 4K USB-to-UART still used 48 Cycles CPU samples and standalone Open Image Denoise post-processing, preserving the rendered alpha channel. The README image is a downsample of that frame. The unmodified frame and close-up remain in the artifact set.

## Reproduce

With locked release builds of the baseline and review branch, run the replay from the review checkout. Use a fresh artifact directory. Supply `--hub sensor-hub.etch` if the editable original is available.

```sh
python tools/compare_render_exports.py PATH_TO_BASELINE PATH_TO_REVIEW .dev/studio-comparison --trials 17
blender -b --python-exit-code 1 --python tests/support/render_visual_scenes.py -- .dev/studio-comparison before after --device cpu --samples 16
python tests/support/capture_visual_pairs.py .dev/studio-comparison
```

The replay writes `timings.json`, six editable fixture projects, GLBs, model reports, and the two baseline-checked fabrication ZIPs for each build. Blender adds `assembled.png` and selected underside frames. The capture helper produces a portable `comparisons/index.html`. Pass a Chromium executable as the second argument to include normal and thumbnail screenshots.

## Release benchmark

Both release executables used Rust 1.100.1 with the locked dependency set on the same Intel Xeon Platinum 8573C Cloud worker. Each result is the median of 17 alternating CLI runs and includes process startup, revision loading, geometry generation, and artifact writes. Vertex and triangle counts measure stored GLB primitives. Shared package instances appear once in those counts.

| Layout | Baseline ms | Studio ms | Runtime ratio | GLB bytes, baseline → studio | Stored triangles | Stored vertices |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| USB-to-UART | 16.83 | 21.89 | 1.30× | 1,728,840 → 383,396 | 13,019 | 11,991 |
| LED | 7.21 | 8.77 | 1.22× | 398,620 → 162,608 | 5,504 | 4,683 |
| Double-sided | 5.05 | 5.62 | 1.11× | 124,532 → 58,756 | 1,480 | 1,464 |
| Profile coupon | 5.74 | 9.27 | 1.62× | 221,128 → 177,704 | 6,053 | 5,250 |
| Dense sampler | 14.86 | 25.89 | 1.74× | 1,453,968 → 706,760 | 24,016 | 22,192 |
| Four-port replacement | 12.39 | 20.07 | 1.62× | 1,275,532 → 562,632 | 18,615 | 17,659 |

The standard preset was within the 1.5× time target for USB-to-UART, LED, and the double-sided fixture. The profile coupon, dense sampler, and four-port replacement exceeded it. Their new exports include mask clipping, plated bores, solder, and package geometry where applicable. File sizes decreased on all six layouts. Unstripped Linux release size was 6,150,912 → 6,465,184 bytes (+5.1%). No runtime dependency was added.

## Visual quality gate

| Criterion | Weight | Observed evidence and remaining validation |
| --- | ---: | --- |
| Physical component fidelity | 25% | Close-ups show separate gull-wing leads, terminal plating, a pin-one mark, chip metallization, and a lens flange and reflector. Nominal family generators beyond the fixture set need comparison with individual manufactured parts. |
| Materials and solder realism | 20% | The marker, cap, terminals, solder, gold lands, and matte or glossy mask have distinct materials. SMD fillets lean toward the terminal. Connector-specific solder and thermal-pad morphology remain generic. |
| Lighting and composition | 15% | Matched comparison images use size-scaled area lights. The frustum test and full-size inspections cover the assembly views. The comparison build is CPU-only and its short draft renders retain noise. |
| Geometric accuracy | 15% | Independent geometry readers validate coordinates, indices, winding, clearance at openings, and placed terminals. The fabrication ZIPs for both routed fixtures are byte-identical. |
| PCB surface and silkscreen | 10% | The profile and bottom views show plated slots, mounting holes, and correctly oriented saved legend. The macro view shows copper relief under the mask. Mask height and finish remain visual approximations. |
| Performance and efficiency | 10% | The GLBs are smaller in every comparison. Three standard exports exceeded the time target. |
| Reliability and interoperability | 5% | The Rust suite checks unchanged legacy paths, and Blender reads the styled GLBs and the assisted BLEND. No compatibility expansion is claimed for the native BLEND and STEP writers. |

The 90/100 target remains unverified. The images compare exported geometry and studio presentation. A calibrated comparison with manufactured boards and independently measured parts across the wider package library would be needed to assign a score. Exploded views and electrical illumination are outside this pass.
