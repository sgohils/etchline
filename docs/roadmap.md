# Etchline roadmap expansion

This roadmap extends the original 150-step proposal with work found incomplete during implementation. Step numbers identify roadmap items, not a required commit count. Each commit must remain useful, reviewable, verified, and pushed before the next dependent item starts. Do not split work to reach a number.

## Phase 7 — Differential-pair routing

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 151 | `fix(drc): diagnose ambiguous differential-pair lengths` | Existing pair length checks | Detect branches or ambiguous connected track graphs; report pair, net, and track IDs and skip unsupported exact length/skew values. Test straight paths, branches, vias, arcs, and CLI/MCP output. |
| 152 | `feat(router): plan differential-pair paths together` | 151 | Search paired corridors on a common copper layer with bounded spacing error and deterministic turn handling. Test straight runs, bends, obstacles, node-budget exhaustion, CLI/MCP parity, and atomic failure. |
| 153 | `feat(router): add legal paired via transitions` | 152 | Plan both vias through compatible stackup spans and preserve existing copper locks. Test matching spans, blocked mates, invalid transitions, skew, and rollback. |
| 154 | `feat(router): tune differential-pair skew within a budget` | 152 | Add explicit bounded tuning length/node limits and report residual skew or infeasibility. Test success, exhausted budget, route locks, and unchanged failure state. |

## Phase 8 — Copper pours on every copper layer

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 155 | `refactor(pour): identify pours by copper layer` | Existing stackup and pour model | Move internal pour identity from board face to ordered copper layer while preserving legacy `top`/`bottom` serialization and output bytes. Test format compatibility and distinct same-coordinate fills on outer and inner layers. |
| 156 | `feat(pour): resolve fills and connectivity on inner layers` | 155 | Reuse layer-aware DRC, router connectivity, inspection, and fabrication consumers for named inner pours. Test same-net joins, foreign clearance, disconnected islands, and deterministic Gerber. |
| 157 | `feat(kicad): import and export inner-layer zones` | 156 | Map supported single-layer KiCad zones to named pours on configured layers; report unsupported multilayer or zone settings. Test preview/apply/export round trips on 4- and 6-layer boards. |
| 158 | `feat(pour): support polygonal pour cutouts` | 155,156 | Store validated outer and hole contours and use them in fill, DRC, routing, previews, and fabrication. Test concave boundaries, nested/invalid rings, deterministic outputs, and rollback. |
| 159 | `feat(kicad): preserve supported zone cutouts` | 158 | Map KiCad zone cutout rings into native pours where representable and diagnose remaining island/fill behavior. Test import/export geometry and explicit omissions. |

## Phase 9 — Polygonal and per-layer pad geometry

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 160 | `refactor(pads): separate land geometry from drill geometry` | Existing pad model | Introduce a resolved land representation without changing legacy project encoding or bore connectivity. Test old fixtures, malformed saved geometry, and rollback. |
| 161 | `feat(pads): add validated polygon lands` | 160 | Store normalized polygon contours with deterministic micrometer rounding and topology checks. Test winding, self-intersection, bounds, degenerate shapes, and serialization. |
| 162 | `feat(pads): use polygon lands across board consumers` | 161 | Carry polygon lands through placement, DRC, routing, pours, SVG/PNG, Gerber, meshes, and reports. Test geometry agreement and unchanged legacy exports. |
| 163 | `feat(kicad): import supported custom pad primitives` | 162 | Import a bounded supported subset of KiCad custom polygon primitives; reject unions, per-layer modifiers, and effects that cannot be represented with explicit diagnostics. Test malformed primitives and CLI/MCP preview/apply parity. |
| 164 | `feat(pads): support per-layer land geometry` | 160,162 | Represent copper land geometry per configured copper layer while keeping drill/plating semantics explicit. Test inner/outer land presence, connectivity, DRC, and all fabrication layers. |
| 165 | `feat(apertures): offset polygonal mask and paste openings` | 161,162 | Apply deterministic polygon offsets for solder mask and paste, replacing the trapezoid expansion limitation. Test convex/concave offsets, collapse, rounding, and Gerber/preview agreement. |
| 166 | `feat(kicad): map per-layer pad shapes` | 164,165 | Import supported per-layer copper and aperture overrides and report unsupported pad functions or clearances. Test round trips and explicit loss diagnostics. |

## Phase 10 — Local 3D model assets

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 167 | `feat(import): configure local KiCad model roots` | Existing import options | Accept explicit local model roots only; canonicalize paths and reject root escapes, symlink escapes, malformed paths, and network lookup. Test allowed and denied paths through CLI/MCP. |
| 168 | `feat(library): store imported mesh assets portably` | 167 | Save supported Etchline mesh bytes with stable digest in project/library data, following existing pack asset integrity rules. Test archive reopen, deterministic digest, size limits, and corrupt/missing data. |
| 169 | `feat(kicad): resolve local Etchline mesh model references` | 167,168 | Parse supported KiCad model transforms and attach local Etchline mesh assets to imported components. Diagnose STEP/WRL and unsupported transforms without dropping other board data. Test transform, mirroring, missing asset, and asset identity. |
| 170 | `feat(export): render imported local mesh models` | 169 | Resolve portable assets in GLB and STEP assembly output with existing fallback behavior for unsupported models. Test dimensions, placement, deterministic export, and missing-asset reports. |

## Phase 11 — Schematic hierarchy and verified library coverage

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 171 | `feat(schematic): connect typed ports across sheets` | Existing sheet ports and ownership | Resolve parent/child bindings into one deterministic board netlist; keep sheet-local names and route invalidation explicit. Test nested connectivity, name collisions, stale routes, undo, and atomic failure. |
| 172 | `feat(schematic): instantiate reusable hierarchical sheets` | 171 | Separate sheet definitions from instances and qualify repeated references and endpoints by stable instance paths. Test repeated blocks, cycles, malformed bindings, and legacy root-only output. |
| 173 | `feat(schematic): render hierarchical instance navigation` | 172 | Show instance boundaries and links in sheet SVG/viewer with stable selection and diagnostics. Test nested links, missing sheets, and deterministic output. |
| 174 | `docs(library): publish verified built-in part inventory` | Existing library catalog | Audit current symbols, pin electrical types, footprints, and mappings; document verified coverage and gaps before adding parts. Validate every listed entry with pack/library tests. |
| 175 | `feat(library): add verified common part families` | 174 | Add selected passive, protection, regulator, interface, and connector parts only when symbol pins and footprint mappings are verified. Test publication, pin mapping, placement, schematic ERC, and offline pack round trip. |

## Maintainer decision

Leave license and copyright unchanged. Do not add a license file without the maintainer's SPDX identifier and copyright line.
