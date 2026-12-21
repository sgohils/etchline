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
