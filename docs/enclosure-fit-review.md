# Review a local enclosure fit

This offline MCP sequence creates a small fixture with a named `case` datum and an enclosure envelope. Two overlapping package bodies produce a mechanical finding. Moving `R2` clears the collision while the enclosure stays in the same frame.

Send each payload as the `arguments` for the named MCP tool. First create the board and named fixture:

```json
{
  "revision": 0,
  "edits": [
    {"op": "outline", "min": [0, 0], "max": [20, 12]},
    {"op": "set_assembly_datum", "name": "case", "at": [2, 3], "x_axis_deg": 90},
    {"op": "set_enclosure_envelope", "id": "shell", "datum": "case", "min": [0, 0, 0], "max": [20, 12, 8]},
    {"op": "place", "id": "R1", "part": "R-0805", "library_revision": 1, "at": [5, 5], "rotation": 0, "side": "top"},
    {"op": "place", "id": "R2", "part": "R-0805", "library_revision": 1, "at": [5, 5], "rotation": 0, "side": "top"}
  ]
}
```

Call `inspect` with `{"revision": 1, "view": "mechanical"}`. Confirm `assembly_datums` names `case` and `body_interferences` names both `R1` and `R2`. Call `inspect` with `{"revision": 1, "view": "assembly"}` to review the transformed `shell` bounds.

Move the second component in revision 1:

```json
{
  "revision": 1,
  "edits": [
    {"op": "move_component", "id": "R2", "at": [12, 5], "rotation": 0, "side": "top"}
  ]
}
```

Inspect revision 2 again. `body_interferences` should be empty, the datum should still be named `case`, and the `shell` board bounds should match revision 1. This review uses synthetic local geometry and does not claim that a manufactured enclosure will fit.
