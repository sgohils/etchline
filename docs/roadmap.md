# Etchline roadmap expansion

This roadmap extends the original 150-step proposal with work found incomplete during implementation. Step numbers identify roadmap items, not a required commit count. Each commit must remain useful, reviewable, verified, and pushed before the next dependent item starts. Do not split work to reach a number.

Steps through 160 are complete on `main`. Step 161's land/drill separation already exists in the revisioned `Pad.shape`, `Pad.drill`, `Pad.drill_offset`, and `Pad.slot` fields; preserve that model and its compatibility while extending land shapes. Step 175's verified built-in inventory was completed by commit `docs(library): publish verified built-in inventory`; keep its tests and documentation current rather than repeating the work.

## Phase 7 — Differential-pair routing

The current `route pair ID` workflow routes both legs sequentially in one atomic revision, applies the saved pair width and clearance, and checks the resulting spacing and lengths. It does not search for a shared corridor through bends, coordinate paired vias, or tune skew. Steps 152–155 describe those remaining improvements; the endpoint-mapping decision below is only a prerequisite for coupled search across multi-terminal nets.

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 151 | `fix(drc): diagnose ambiguous differential-pair lengths` | Existing pair length checks | **Already implemented.** Branches report `differential_pair_route_ambiguous` with pair, net, and track IDs; exact length/skew checks are skipped. CLI/MCP parity and native arc length are covered. Follow-up ambiguity through vias is tracked in step 187. |
| 152 | `refactor(router): prepare paired-search primitives` | 151; endpoint-mapping decision below | Expose deterministic paired access candidates and per-net obstacle checks while preserving existing single-net routes. Test access ordering, partner-net clearances, obstacle handling, locks, and unchanged single-net outputs. |
| 153 | `feat(router): plan differential-pair paths together` | 152 | Search paired corridors on a common copper layer with bounded spacing error and deterministic turn handling. Test straight runs, bends, obstacles, node-budget exhaustion, CLI/MCP parity, and atomic failure. |
| 154 | `feat(router): add legal paired via transitions` | 153 | Plan both vias through compatible stackup spans and preserve existing copper locks. Test matching spans, blocked mates, invalid transitions, skew, and rollback. |
| 155 | `feat(router): tune differential-pair skew within a budget` | 153 | Add explicit bounded tuning length/node limits and report residual skew or infeasibility. Test success, exhausted budget, route locks, and unchanged failure state. |

## Phase 8 — Copper pours on every copper layer

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 156 | `refactor(pour): identify pours by copper layer` | Existing stackup and pour model | Move internal pour identity from board face to ordered copper layer while preserving legacy `top`/`bottom` serialization and output bytes. Test format compatibility and distinct same-coordinate fills on outer and inner layers. |
| 157 | `feat(pour): resolve fills and connectivity on inner layers` | 156 | Accept configured inner layer names and preserve identity by name when stackup order changes; resolve ordered `CopperLayer` for DRC, router connectivity, inspection, and fabrication. Version saved inner pours explicitly while keeping legacy projects and exports unchanged. Test same-net joins, SMD versus plated-through contacts, foreign clearance, reorder/reopen, older-format rejection, disconnected islands, and deterministic Gerber. |
| 158 | `feat(kicad): import and export inner-layer zones` | 157 | Map supported single-layer KiCad zones to named pours on configured layers; report unsupported multilayer or zone settings. Test preview/apply/export round trips on 4- and 6-layer boards. |
| 159 | `feat(pour): support polygonal pour cutouts` | 156,157 | Store validated outer and hole contours and use them in fill, DRC, routing, previews, and fabrication. Test concave boundaries, nested/invalid rings, deterministic outputs, and rollback. |
| 160 | `feat(kicad): preserve supported zone cutouts` | 159 | Map KiCad zone cutout rings into native pours where representable and diagnose remaining island/fill behavior. Test import/export geometry and explicit omissions. |

## Phase 9 — Polygonal and per-layer pad geometry

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 161 | `refactor(pads): separate land geometry from drill geometry` | Existing pad model | **Already satisfied by the existing model.** `Pad.shape` carries copper land geometry separately from `drill`, `drill_offset`, and `slot`; retain this separation and legacy encoding in later pad work. Existing slot and offset-drill tests cover the boundary. |
| 162 | `feat(pads): add validated polygon lands` | 161, 186, 192 | **Complete in `fb5ec59`.** `src/land.rs` accepts footprint-local polygon contours, normalizes winding/start point, stores native micrometers, derives dimensions, and rejects self-intersections, degeneracy, out-of-range coordinates, excessive vertex counts, and incompatible shape fields. Polygon cores now participate in general land collision checks, rendering contours, and paste-area estimates; nonzero mask/paste expansion is rejected pending offset support in step 166. CLI/MCP application parity, help discovery, malformed geometry, concave gap containment/notches, and explicit KiCad export rejection have tests. Verified with `cargo fmt --all -- --check`, all-target Clippy, and `cargo test --locked` (all passed; environment-gated tests ignored). |
| 163 | `feat(pads): use polygon lands across board consumers` | 162 | **Complete in this commit.** Router access candidates now include deterministic polygon edge midpoints, so concave lands whose center lies outside can still route. Regression coverage checks a foreign track in a concave notch, routing, pour connectivity, and matching polygon vertices in SVG/Gerber plus sampled PNG pixels and GLB bounds. Existing shape inspection and deterministic legacy export tests remain in place. Verified with focused router/consumer tests and the full repository checks. |
| 164 | `feat(kicad): import supported custom pad primitives` | 163 | **Complete in this commit.** Imports exactly one filled zero-width `gr_poly` custom pad with `(anchor none)` and size matching contour bounds. Validates contours through the native polygon model. Union primitives, pad stacks, other anchors/options, and malformed geometry return explicit diagnostics. Tests verify CLI/MCP preview and apply parity, malformed cases, and failure without project writes. |
| 165 | `feat(pads): support per-layer land geometry` | 161,163 | Represent land geometry per configured copper layer while keeping drill/plating semantics explicit. Test inner/outer land presence, connectivity, DRC, and all fabrication layers. |
| 166 | `feat(apertures): offset polygonal mask and paste openings` | 162,163 | **Complete in this commit.** Polygonal and trapezoid mask/paste openings use integer-micrometer bevel offsets. Geometry is validated at edit and load time; collapsed, split, or out-of-range results fail with a pad-specific error. Tests cover deterministic convex and concave offsets, notch preservation, collapse, SVG/PNG-independent mask/paste preview geometry, Gerber regions, and atomic rejection. |
| 167 | `feat(kicad): map per-layer pad shapes` | 165,166 | Import supported per-layer copper and aperture overrides and report unsupported pad functions or clearances. Test round trips and explicit loss diagnostics. |

## Phase 10 — Local 3D model assets

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 168 | `feat(import): configure local KiCad model roots` | Existing import options | Accept explicit local model roots only; canonicalize paths and reject root escapes, symlink escapes, malformed paths, and network lookup. Test allowed and denied paths through CLI/MCP. |
| 169 | `feat(library): store imported mesh assets portably` | 168 | Save supported Etchline mesh bytes with stable digest in project/library data, following existing pack asset integrity rules. Test archive reopen, deterministic digest, size limits, and corrupt/missing data. |
| 170 | `feat(kicad): resolve local Etchline mesh model references` | 168,169 | Parse supported KiCad model transforms and attach local Etchline mesh assets to imported components. Diagnose STEP/WRL and unsupported transforms without dropping other board data. Test transform, mirroring, missing asset, and asset identity. |
| 171 | `feat(export): render imported local mesh models` | 170 | Resolve portable assets in GLB and STEP assembly output with existing fallback behavior for unsupported models. Test dimensions, placement, deterministic export, and missing-asset reports. |

## Phase 11 — Schematic hierarchy and verified library coverage

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 172 | `feat(schematic): connect typed ports across sheets` | Existing sheet ports and ownership | **Complete in the resolved-binding implementation.** Explicit parent/child port bindings preserve local net names and resolve one deterministic electrical identity across routing, DRC, pours, ratsnest, ERC, and KiCad export. Project format 7 gates saved bindings. Tests cover nested connectivity, legacy unbound behavior, stale routes, undo, format compatibility, conflicting rules, and atomic failure. |
| 173 | `feat(schematic): instantiate reusable hierarchical sheets` | 172 | Separate sheet definitions from instances and qualify repeated references and endpoints by stable instance paths. Test repeated blocks, cycles, malformed bindings, and legacy root-only output. |
| 174 | `feat(schematic): render hierarchical instance navigation` | 173 | Show instance boundaries and links in sheet SVG/viewer with stable selection and diagnostics. Test nested links, missing sheets, and deterministic output. |
| 175 | `docs(library): publish verified built-in part inventory` | Existing library catalog | **Complete in commit `docs(library): publish verified built-in inventory`.** Maintain the verified inventory and its placement/pin-mapping integration test as built-in families change. |
| 176 | `feat(library): add verified common part families` | 175 | Add selected passive, protection, regulator, interface, and connector parts only when symbol pins and footprint mappings are verified. Test publication, pin mapping, placement, schematic ERC, and offline pack round trip. |

## Maintainer decision

The planned coupled-search improvement needs a terminal-matching rule. Current pair definitions name two nets but do not identify which positive and negative pads form corresponding route endpoints. Existing sequential `route pair` behavior does not need this mapping; a coupled search over multi-terminal nets does, because unrestricted access-point pairing could join unrelated terminals.

| Option | Behavior | Consequence |
| --- | --- | --- |
| Explicit endpoint pairs | Save matched positive/negative pad IDs with each pair or route request. | Precise and unambiguous; adds mapping fields and validation, and must define multi-terminal branch behavior. |
| Infer by minimum total distance | Match available access points by minimum geometric cost, bounded by a configured maximum mismatch. | Easier setup; may pair electrically unrelated terminals when geometry is misleading. |
| Restrict initial coupled routes | Support only two-terminal nets and use minimum total-distance matching with a documented tolerance. | Smaller supported subset; multi-terminal pairs remain diagnostic-only until explicitly mapped. |

Steps 152–155 stay blocked until endpoint matching and its tolerance are chosen. Inner-layer pours and other independent roadmap work can proceed.

### Cross-sheet net identity

Step 172 also needs a net-identity decision. Sheet ports currently point to board-global net names, so same-name parent and child ports already share connectivity. Supporting different local names requires a defined binding model before edits can change the netlist or invalidate routes.

| Option | Behavior | Consequence |
| --- | --- | --- |
| Merge board nets on binding | Map child-local net assignments into the parent net when a binding is created. | Reuses existing net strings, but requires deterministic conflict handling, revisioned reassignment, and route invalidation. |
| Add a resolved binding layer | Keep sheet-local names and resolve a shared electrical identity for routing, DRC, fabrication, and reports. | Preserves local names, but every net consumer must use the resolver and reports must distinguish local from resolved names. |
| Require identical global names | Keep current behavior and reject or diagnose mismatched parent/child names. | No model migration; does not provide distinct local net names across sheets. |

**Selected:** Add a resolved binding layer. Preserve sheet-local names while resolving parent/child ports to one electrical identity. Step 172 is complete; instance work in step 173 depends on its resolver and consumer integration.

Leave license and copyright unchanged. Do not add a license file without the maintainer's SPDX identifier and copyright line.

## Phase 12 — KiCad mechanical slot interchange

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 177 | `feat(kicad): export revisioned board slots` | Existing native board slots and profile exporter | **Complete in `b644bb3`.** Supported board-level non-plated slots export as deterministic Edge.Cuts lines and arcs. |
| 178 | `feat(kicad): import board-level Edge.Cuts slots` | 177; existing profile and board-slot validation | **Complete in `003674a`.** Import supported capsule contours as revisioned non-plated slots; malformed capsule-like contours fail without partial writes. KiCad Edge.Cuts has no plating metadata, so imported slots are assumed non-plated. |

## Phase 13 — KiCad keepout interchange

KiCad keepout zones are currently rejected because Etchline keepouts do not represent the full set of KiCad restrictions. Add only behavior represented by the model and emit diagnostics for each omitted restriction.

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 179 | `feat(model): add scoped keepout restrictions` | Existing polygonal keepouts | Decomposed into steps 188–190. Keepout data, copper DRC/routing, pour filling, and placement use separate code paths; expose no restriction until its consumer enforces it. |
| 180 | `feat(kicad): import supported keepout zones` | 188–190 | **Complete in `bd2299d`.** `src/import/kicad/board.rs` combines identical polygonal keepouts across every copper layer into one global Etchline keepout; compatible track, via, pad, pour, and footprint flags map to native restrictions. Layer-scoped zones, holes, and malformed outlines receive explicit preview diagnostics. `tests/imports.rs` covers preview/apply, reversed contour grouping, scope diagnostics, topology rejection, and rollback. `docs/kicad-interop.md` records the mapping boundary. Verified with `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, and the focused import regression (all passed). |
| 181 | `feat(kicad): export scoped keepout zones` | 188–190 | **Complete in `fd2bc5d`.** `src/kicad_export.rs` writes each global keepout as matching polygon zones on every configured copper layer, preserving restriction flags with deterministic layer-specific UUIDs. `tests/imports.rs` covers flag mappings, round-trip import, no keepout omission, and existing byte-repeatability. `docs/kicad-interop.md` documents the mapping. Verified with `cargo fmt --all -- --check`, all-target Clippy, and both focused import/export regressions (all passed). |
| 182 | `test(kicad): verify keepout interchange and diagnostics` | 180,181 | **Complete in `47f2b1b`.** `tests/imports.rs` exercises an imported keepout through routing, pour clipping, DRC, and matching CLI/MCP reports, including a forced DRC violation. Verified with the focused integration test, viewer regression rerun after one transient full-suite failure, `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, and a clean rerun of `cargo test --locked` (environment-gated tests ignored). |

## Phase 14 — Stencil manufacturability checks

Stencil generation already exports mask/paste openings. The opt-in minimum paste web check reports spacing between resolved apertures; configurable stencil-thickness checks remain absent. Keep checks opt-in and label all manufacturer-profile values as informational.

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 183 | `feat(dfm): check minimum paste aperture web` | Existing DFM profiles and resolved paste geometry | **Complete in `5f70b05`.** The opt-in check reports deterministic same-side aperture gaps and excludes disabled and DNP pads; project format 6 gates the new rule. |

## Phase 15 — Supported external CAD model boundaries

The KiCad board importer currently reports external 3D model references and assets as omitted. Phase 10 already covers configured local roots, portable mesh assets, KiCad mesh transforms, and rendering. This follow-up closes its diagnostic coverage and keeps STEP/WRL references explicitly unsupported until a deterministic local decoder or converter and its format-validation tests exist.

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 185 | `test(kicad): diagnose unresolved external model references` | Existing KiCad model preview diagnostics | **Complete in `a2c8f29`.** Missing, absolute, environment-relative, and network model paths are reported in engine, CLI, and MCP preview; normal board geometry still imports. No asset is resolved or fetched. |

## Phase 16 — Safe geometry and keepout prerequisites

These steps are prerequisites discovered while reviewing polygon-land and scoped-keepout consumers. Each preserves current behavior until its data is consumed consistently.

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 186 | `refactor(geometry): borrow copper land data` | 161 | **Complete in `5516901`.** Copper geometry APIs and consumers borrow values; existing serialized lands and geometry output remain unchanged. |
| 187 | `fix(drc): detect pair branches across via layers` | 151 | **Complete in `ee0fe79`.** Branch degree aggregates only across each same-net via's span; same-coordinate copper without a connecting via remains separate. CLI/MCP tests cover via branches, excluded layers, and disjoint blind spans. |
| 188 | `feat(model): store backward-compatible keepout restrictions` | Existing polygonal keepouts | **Complete in `c57dac3`.** `src/model.rs` adds strict default-compatible restriction fields, while `src/project.rs` gates non-default values at format 8 and selects compatible history formats. `tests/keepout.rs` covers legacy serialization, non-default round trips, and malformed values; project tests cover format gating, rollback, and historical selection. Verified the format/history and serialization regressions with targeted `cargo test --locked` runs. |
| 189 | `feat(keepout): apply scoped copper restrictions` | 188 | **Complete in this commit.** Exposed track, via, and pad restrictions in apply/MCP and enforced them in DRC, routing, route diagnostics, and via stitching. Pour/component restrictions reject until step 190. Tests cover class behavior, route pass-through/rollback, unsupported options, and CLI/MCP parity. |
| 190 | `feat(keepout): apply scoped pour and placement restrictions` | 188, 189 | **Complete in this commit.** Pour filling skips keepouts with `pours:false`; full-courtyard DRC, auto-placement, and manual placement honor `components:false`. Tests cover deterministic fills, placement rollback, and CLI/MCP parity. |
| 192 | `refactor(pads): remove Copy from land` | 186 | **Complete in this commit.** Removed `Copy` from `Land` and `Copper`; geometry APIs borrow land data and consumers clone only at owned-output boundaries. Serialization and geometry remain unchanged. An exact legacy JSON round-trip test and existing import/geometry tests cover compatibility. |

## Phase 17 — Differential-pair route completeness

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 193 | `fix(pairs): reject detached copper in length checks` | 151, 187 | **Complete in `493fb8c`.** `src/pairs.rs` verifies measured tracks share the connected pad-route component; detached same-net tracks report stable IDs and suppress length/skew values. `tests/placement_controls.rs` covers detached copper, resolved alias endpoints, unchanged spacing checks, and CLI/MCP parity; `docs/placement-and-routing-controls.md` documents the diagnostic. Verified with `cargo fmt --all -- --check`, both focused pair tests, `cargo clippy --locked --all-targets -- -D warnings`, and `cargo test --locked` (all passed; environment-gated tests ignored). |
| 194 | `fix(pairs): detect interior track junctions` | 151, 187 | **Complete in `b6cb27f`.** `src/pairs.rs` detects same-layer same-net endpoints meeting straight or native arc track interiors and reports the participating track IDs; `src/profile.rs` provides deterministic arc membership. `tests/placement_controls.rs` covers straight and arc junctions, nearby separated tracks, CLI/MCP parity, and suppressed length/skew. `docs/placement-and-routing-controls.md` describes the diagnostic. Verified with `cargo fmt --all -- --check`, focused junction regressions, `cargo clippy --locked --all-targets -- -D warnings`, and `cargo test --locked` (all passed; environment-gated tests ignored). |

Do not add steps solely to make the roadmap number equal a commit target. Add further steps only when repository inspection finds a concrete gap with a defined compatibility boundary and verification path.
