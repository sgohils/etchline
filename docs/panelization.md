# Panel manufacturing boundaries

Panel export repeats one rectangular board revision and one assembly variant in a regular grid. Each copy is translated in fabrication coordinates. The panel manifest identifies the source revision, board content, and instance translations. Panel preview and export leave the project file as it was saved.

The panel can include perimeter rails, non-plated tooling holes, copper fiducials and routed separation channels. For a routed panel, configured breakaway tabs retain the board copies. Optional mouse-bite drills must fit within the retained tabs. Panel tooling belongs to the derived fabrication files.

Coordinates in the placement table include each instance's translation. A row-and-column prefix identifies the instance of every reference. Copper, solder mask, stencil and drill geometry use the same instance translations. The archive retains the source board's blocking findings and the fitted unit BOM.

This export supports translation of identical rectangular boards. Mixed designs, rotations, nonrectangular board perimeters, V-scoring, and automated tab placement are outside its scope. The fabricator determines cutter, rail, tab, and mouse-bite dimensions for the process used to fabricate and depanel the array.
