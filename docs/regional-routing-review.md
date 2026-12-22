# Regional routing and rule review

Use the LED fixture to compare a homogeneous route with a route that uses a named top-layer rule region. The rule applies a 0.35 mm minimum width and 0.4 mm clearance to net `LED`.

```sh
etchline apply base.etch 0 fixtures/led.json
cp base.etch regional.etch
etchline apply regional.etch 1 examples/regional-width-rule.json
etchline route base.etch 1 LED
etchline route regional.etch 2 LED
```

Routing appends a revision. The baseline route is revision 2 and the regional route is revision 3.

Inspect the effective rule at a point inside the polygon and inspect the routed copper in both projects:

```json
{"view":"rules","revision":3,"rule_point":[10,5],"rule_layer":"top","rule_net":"LED"}
```

```json
{"view":"copper","revision":3,"net":"LED"}
```

Send either request to MCP `inspect`, or save it to a JSON file and run `etchline inspect regional.etch --request rules.json` or `etchline inspect regional.etch --request copper.json`. The rules report names `led-neckdown`, resolves the 350 µm width and 400 µm clearance, and lists regional trace segments. The copper report lists each track's `diameter_um`; compare it with the baseline project's `objects` array to confirm the route uses the regional width. Open the local board viewer and select **Regional rules** to see the scoped polygon over the top copper layer. The overlay labels the width and clearance and hides the region on layers outside its scope.

If the route cannot satisfy the selected width and clearance, the route request reports the unresolved net. Keep the baseline and regional projects as separate copies so each inspection records the exact revision used for comparison.

## Congestion investigation

Use the same LED fixture to capture a pressure report and its physical-coordinate SVG overlay:

```sh
etchline apply congestion.etch 0 fixtures/led.json
etchline inspect congestion.etch 1 --request router-pressure.json
```

Save this request as `router-pressure.json`:

```json
{"view":"rules","revision":1,"router_grid":{"origin_mm":[0,0],"tile_mm":2,"columns":12,"rows":8}}
```

The response links to a JSON report and `router-pressure-r1.svg`. Open the overlay beside the board to see the ranked corridor rows at their board coordinates. A zero-pressure row is marked as a skipped corridor.

For a repeatable route comparison, send each of these requests to MCP `apply` at revision 1 with an empty edit list. Both use dry run, so the saved board stays at revision 1:

```json
{"revision":1,"edits":[],"route":"route LED --search-stats","dry_run":true}
```

```json
{"revision":1,"edits":[],"route":"route LED --search-stats --cleanup-window 1 1 23 15","dry_run":true}
```

Compare `ratsnest.after`, `copper.tracks`, `copper.vias`, and `search_stats.corridor_choices` in the two replies. The second request confines the local trial to the declared rectangle; compare the external copper before and after to confirm it remains unchanged. The pressure estimate and effective rule region identify why the router selected or skipped each corridor.
