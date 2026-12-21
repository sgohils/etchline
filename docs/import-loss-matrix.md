# Import loss matrix

This matrix covers the Etchline 0.4 native importer and its legacy and modern KiCad board writers. Preview an unfamiliar source before applying it. A blocked preview can be inspected without creating a new project revision.

| Asset | Represented boundary | Preview or rejection | Runnable check |
| --- | --- | --- | --- |
| KiCad board | Explicit profile, copper nets, supported lands, vias, and per-layer zone contours | Unsafe geometry blocks import. Zone fills are recalculated from each copy. | `cargo test --locked --test imports edited_mixed_board_reimports_with_profile_connections_and_locks` |
| Modern KiCad board | Effective front and back via tenting | Explicit legacy output rejects tenting overrides and per-layer pad stacks. | `cargo test --locked --test imports newer_kicad_writer_reimports_explicit_via_tenting_and_preserves_legacy_mode` |
| KiCad footprint | Supported drilled and slotted lands, DRC-compatible courtyards, and stroke legend | Ambiguous pad identifiers require a mapping. The preview records source and native endpoints. | `cargo test --locked --test imports imports_rotated_plated_slots_and_mirrors_their_offsets` |
| Netlist | Existing native endpoints and persisted source pad-number mappings | Missing pin mappings block import. The KiCad alias map records source names. | `cargo test --locked --test imports` |
| SVG / DXF outline | Supported closed outline primitives in a defined coordinate frame | Malformed, unsupported, and incomplete geometry is reported before apply. | `cargo test --locked --test imports truncated_asset_formats_leave_project_and_catalog_bytes_untouched` |

For KiCad assets, `options.reject_loss` can block apply when the preview reports a selected connectivity, fabrication, or display consequence. The preview records the largest coordinate rounding error in micrometers and its source byte range. Set `options.maximum_rounding_error_um` to limit the allowed rounding.
