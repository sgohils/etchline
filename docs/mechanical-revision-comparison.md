# Compare mechanical revisions

Save the mechanical inspection JSON for each project revision to separate files. Then compare their board constraints and component geometry without collapsing both into one generic changed result:

```sh
etchline inspect project.etch 12 --mechanical
cp path/from/inspect/report.json mechanical-r12.json
etchline inspect project.etch 13 --mechanical
cp path/from/inspect/report.json mechanical-r13.json
python3 scripts/compare-mechanical-reports.py mechanical-r12.json mechanical-r13.json comparison.json --before-revision 12 --after-revision 13
```

The output groups height regions, mating clearances, enclosure envelopes, mounting clearances, and cable approaches as `mechanical_constraint` changes. Component bounds, geometry evidence, and face heights appear independently as `component_geometry` changes. A moved enclosure envelope therefore remains distinguishable from a changed package model. Empty change lists mean the selected mechanical fields match across the two reports.

The comparison is local and read-only. It does not change either project revision or infer manufacturing capability from nominal geometry.
