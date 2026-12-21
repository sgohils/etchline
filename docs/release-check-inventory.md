# Release check prerequisites and skips

| Check | Prerequisite | Skip or failure is reported as |
|---|---|---|
| Native packaged binary smoke | Executable can run on the host; archive and `.zip.sha256` sidecar exist | Target requires its matching CI runner |
| External CAD reader compatibility | KiCad or other reader installed and fixture available | `not_run: external reader unavailable` |
| Cross-target execution | Native host matches archive target or configured emulator exists | `not_run: target cannot execute on this host` |
| Offline locked build | Rust toolchain and all locked crates fetched before offline phase | Fetch failure blocks the offline build |
| Determinism comparison | Two exports from same source revision and target are available | Missing second export is a failure |
| Memory/size measurement | Runner exposes process and binary measurement tools | Tool absence is explicitly reported as skipped with reason |

Release jobs should publish the check inventory with outcomes and distinguish pass, fail, and not-run. A skip must name its missing prerequisite.

| Gated integration checks | Prerequisite | Skip reason |
| --- | --- | --- |
| KiCad board and stack readers | KiCad CLI 9 or the pinned KiCad 9.0.2 reader | Independent KiCad reader unavailable |
| Blender scene and Lib3MF package readers | Blender 3.3.21 or Lib3MF 2.5.0 and the retained USB-to-UART files | Reader or retained export unavailable |
| STEP solid verification | Open CASCADE Python bindings and the retained model for the full replay | Independent solid reader unavailable |
| Viewer DOM logic | Node.js | JavaScript runtime unavailable |
| Prior packaged clients and Codex CLI smoke | Retained stripped executables, matching project fixtures, and Codex CLI for that smoke | Historical package, fixture, or client unavailable |
| Retained sensor-board replays | Local editable sensor logger or eight-port project | Retained nonportable project unavailable |
