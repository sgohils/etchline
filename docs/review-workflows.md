# Local review workflows

Run `etchline view board.etch` from the project directory to open the local viewer. Select a revision and copper layer from the keyboard-accessible controls. The viewer keeps the selected revision pinned until you select another revision.

## Review a board finding

Open **Board findings**, filter by severity or current layer, and use **Go to finding** to center the view on an issue. The finding table includes its rule code, coordinates in micrometers, and involved object IDs. The selected object status announces its role, ID, layer, and resolved net. Use **Measure distance** to select two points; the output records the revision, layer, and exact endpoints. Change the display unit among millimeters, inches, and mils without changing those stored coordinates.

Use **Assembly vs copper** to compare component reference and pad positions against the selected copper layer. Choose Top or Bottom to inspect either face. The assembly map identifies pads with the same physical IDs as the copper viewer and keeps bottom-side coordinates mirrored into the board frame.

## Queue and cross-probe review items

Inspect a physical pad, then choose **Add selected object to review queue**. Entries retain their revision, layer, target ID, and optional note. Move entries up or down to set review order. The queue is stored in browser-local storage under the viewer's project identity, separately from project history and bookmarks. Two project files with the same name still receive different queues.

When a queued entry identifies a mapped component pad, **Open symbol pin** opens the corresponding schematic sheet and pin. Opening a queued board entry selects its saved revision and layer. If the revision, layer, or object no longer exists, the viewer names the missing reference and keeps the other queue entries.

## Export evidence

Choose **Export offline review report** to download a standalone HTML report with ordered revisions, layer names, object IDs, notes, and schematic references. It opens without the viewer or a network connection. Choose **Export review image and metadata** to save the visible SVG view and a companion JSON file containing its revision, mode, orientation, selected object, overlay settings, and image filenames.

The high-contrast setting is saved separately from board preferences. Keyboard focus returns to the selected object status or layer control when a layer changes. The comparison divider supports left and right arrow keys in five-point increments; Home and End move it to either edge.
