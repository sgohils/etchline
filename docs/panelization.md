# Panel manufacturing boundaries

Panel export derives a production array from one rectangular board revision and one assembly variant. Each instance has an explicit assembly frame, stable ID, and optional allowed rotation. The manifest identifies the source revision, board content, instance frames, panel recipe, and source profile. Preview and export leave the saved project unchanged.

The panel can include perimeter rails, non-plated tooling holes, copper fiducials and routed separation channels. For a routed panel, configured breakaway tabs retain the board copies. Optional mouse-bite drills must fit within the retained tabs. Panel tooling belongs to the derived fabrication files.

Coordinates in the placement table include each instance's translation and rotation. A row-and-column prefix identifies the instance of every reference. Copper, solder mask, stencil and drill geometry use the corresponding instance frame. The archive contains `panel-placement.csv`, `panel-disposition.csv`, unit and panel BOMs, manufacturing layers, drill files, and a manifest that lists the archive members. It retains the source board's blocking findings and the fitted unit BOM.

The source design is repeated as one rectangular board; instances can have different assembly orientations. Inspect the derived recipe before publishing and review its frames, tabs, keepaways, tooling, and orientation findings alongside the exported archive. Routed channel and tab geometry is still interpreted against source-board edges, so validate it with the fabricator when combining routed separation with rotated instances. V-scoring and automatic tab placement are outside this workflow. The fabricator determines cutter, rail, tab, and mouse-bite dimensions for the process used to fabricate and depanel the array.

For a complete local review example, see [Multi-orientation production review](panel-multi-orientation-review.md).
