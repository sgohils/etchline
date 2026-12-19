# Etchline roadmap expansion

This roadmap extends the original 150-step proposal with work found incomplete during implementation. Step numbers identify roadmap items, not a required commit count. Each commit must remain useful, reviewable, verified, and pushed before the next dependent item starts. Do not split work to reach a number.

## Phase 7 — Differential-pair routing

The current `route pair ID` workflow routes both legs sequentially in one atomic revision, applies the saved pair width and clearance, and checks the resulting spacing and lengths. It does not search for a shared corridor through bends, coordinate paired vias, or tune skew. Steps 152–155 describe those remaining improvements; the endpoint-mapping decision below is only a prerequisite for coupled search across multi-terminal nets.

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 151 | `fix(drc): diagnose ambiguous differential-pair lengths` | Existing pair length checks | Detect branches or ambiguous connected track graphs; report pair, net, and track IDs and skip unsupported exact length/skew values. Test straight paths, branches, vias, arcs, and CLI/MCP output. |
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
| 161 | `refactor(pads): separate land geometry from drill geometry` | Existing pad model | Introduce a resolved land representation without changing legacy project encoding or bore connectivity. Test old fixtures, malformed saved geometry, and rollback. |
| 162 | `feat(pads): add validated polygon lands` | 161 | Store normalized polygon contours with deterministic micrometer rounding and topology checks. Test winding, self-intersection, bounds, degenerate shapes, and serialization. |
| 163 | `feat(pads): use polygon lands across board consumers` | 162 | Carry polygon lands through placement, DRC, routing, pours, SVG/PNG, Gerber, meshes, and reports. Test geometry agreement and unchanged legacy exports. |
| 164 | `feat(kicad): import supported custom pad primitives` | 163 | Import a bounded supported subset of KiCad custom polygon primitives; reject unions, per-layer modifiers, and effects that cannot be represented with explicit diagnostics. Test malformed primitives and CLI/MCP preview/apply parity. |
| 165 | `feat(pads): support per-layer land geometry` | 161,163 | Represent land geometry per configured copper layer while keeping drill/plating semantics explicit. Test inner/outer land presence, connectivity, DRC, and all fabrication layers. |
| 166 | `feat(apertures): offset polygonal mask and paste openings` | 162,163 | Apply deterministic polygon offsets for solder mask and paste, replacing the trapezoid expansion limitation. Test convex/concave offsets, collapse, rounding, and Gerber/preview agreement. |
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
| 172 | `feat(schematic): connect typed ports across sheets` | Existing sheet ports and ownership | Resolve parent/child bindings into one deterministic board netlist; keep sheet-local names and route invalidation explicit. Test nested connectivity, name collisions, stale routes, undo, and atomic failure. |
| 173 | `feat(schematic): instantiate reusable hierarchical sheets` | 172 | Separate sheet definitions from instances and qualify repeated references and endpoints by stable instance paths. Test repeated blocks, cycles, malformed bindings, and legacy root-only output. |
| 174 | `feat(schematic): render hierarchical instance navigation` | 173 | Show instance boundaries and links in sheet SVG/viewer with stable selection and diagnostics. Test nested links, missing sheets, and deterministic output. |
| 175 | `docs(library): publish verified built-in part inventory` | Existing library catalog | Audit current symbols, pin electrical types, footprints, and mappings; document verified coverage and gaps before adding parts. Validate every listed entry with pack/library tests. |
| 176 | `feat(library): add verified common part families` | 175 | Add selected passive, protection, regulator, interface, and connector parts only when symbol pins and footprint mappings are verified. Test publication, pin mapping, placement, schematic ERC, and offline pack round trip. |

## Maintainer decision

The planned coupled-search improvement needs a terminal-matching rule. Current pair definitions name two nets but do not identify which positive and negative pads form corresponding route endpoints. Existing sequential `route pair` behavior does not need this mapping; a coupled search over multi-terminal nets does, because unrestricted access-point pairing could join unrelated terminals.

| Option | Behavior | Consequence |
| --- | --- | --- |
| Explicit endpoint pairs | Save matched positive/negative pad IDs with each pair or route request. | Precise and unambiguous; adds mapping fields and validation, and must define multi-terminal branch behavior. |
| Infer by minimum total distance | Match available access points by minimum geometric cost, bounded by a configured maximum mismatch. | Easier setup; may pair electrically unrelated terminals when geometry is misleading. |
| Restrict initial coupled routes | Support only two-terminal nets and use minimum total-distance matching with a documented tolerance. | Smaller supported subset; multi-terminal pairs remain diagnostic-only until explicitly mapped. |

Steps 152–155 stay blocked until endpoint matching and its tolerance are chosen. Inner-layer pours and other independent roadmap work can proceed.

Leave license and copyright unchanged. Do not add a license file without the maintainer's SPDX identifier and copyright line.

## Phase 12 — KiCad mechanical slot interchange

| Step | Commit subject | Depends on | Scope and verification |
| --- | --- | --- | --- |
| 177 | `feat(kicad): export revisioned board slots` | Existing native board slots and profile exporter | Map supported board-level routed slots to KiCad Edge.Cuts geometry with deterministic coordinates; preserve current board/profile outputs and diagnose slot shapes KiCad cannot represent. Test straight and rotated slots, deterministic export, and independent KiCad readback where available. |
| 178 | `feat(kicad): import board-level Edge.Cuts slots` | 177; existing profile and board-slot validation | Recognize closed supported capsule cutouts as revisioned board slots, preserve plating and tool dimensions where the source expresses them, and report ambiguous contours without partial writes. Test preview/apply, round trip, malformed paths, and rollback through CLI and MCP. |
