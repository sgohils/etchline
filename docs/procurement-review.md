# Procurement review

These local scenarios describe recorded job requirements and supplier
assumptions. Inspect each saved revision to review its planning results.


## Scenario demand

Scenario S12 includes job A at 80 units and job B at 120 units. An
inactive option retains its authored 50 units and contributes zero.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/procurement/procurement_01.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "procurement_demand",
    "procurement_demand": {"id": "procurement_01"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["scenario_id"] == "S12"
assert report["included_job_ids"] == ["A", "B"]
assert report["demand_units"] == 200
assert report["rows"]["option"]["authored_units"] == 50
assert report["rows"]["option"]["contributed_units"] == 0
PYTHON
```


## Usable stock

The scenario lists 100 units across two stock lots. Lot A has a
reservation for 15 units, and lot B has a quarantine for 5 units.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/procurement/procurement_02.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "procurement_stock",
    "procurement_stock": {"id": "procurement_02"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["on_hand_units"] == 100
assert report["reserved_units"] == 15
assert report["quarantined_units"] == 5
assert report["usable_units"] == 80
assert report["lots"]["lot-A"]["deductions"]["reserve-A"]["applied_units"] == 15
assert report["lots"]["lot-B"]["deductions"]["quarantine-B"]["applied_units"] == 5
PYTHON
```


## Lead-time coverage

For a job due on day 11, subtract the five-day supplier lead and one day
of receiving inspection to get the latest order-by day.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/procurement/procurement_03.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "procurement_lead_time",
    "procurement_lead_time": {"id": "procurement_03"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["input_source"] == {"job_id":"job-A","supplier_id":"supplier-A","due_day":11,
                                  "supplier_lead_days":5,"receiving_days":1}
assert report["latest_order_by_day"] == 5
PYTHON
```


## Supplier bid ranking

Both bids meet the requested quantity and delivery day in this example.
Etchline ranks the eligible quotes by the total in USD minor units.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/procurement/procurement_04.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "procurement_bid_ranking",
    "procurement_bid_ranking": {"id": "procurement_04"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["required_units"] == 100
assert report["comparison_currency"] == "USD"
assert report["ranked_bid_ids"] == ["S2", "S1"]
assert report["bids"]["S2"]["status"] == "eligible"
assert report["bids"]["S2"]["total_minor"] == 11900
PYTHON
```


## Pack and shortage reconciliation

Two jobs need 120 and 140 units of the same SKU. Plan whole packs
against the combined shortage, then allocate in due-day order.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/procurement/procurement_05.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "procurement_pack_plan",
    "procurement_pack_plan": {"id": "procurement_05"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["sku"] == "PACK-DEV"
assert report["shortage_units"] == 260
assert report["pack_quantity"] == 100
assert report["packs"] == 3
assert report["planned_order_units"] == 300
assert [row["job_id"] for row in report["allocations"]] == ["job-Z", "job-A"]
assert [row["allocated_units"] for row in report["allocations"]] == [120, 140]
assert report["retained_surplus_units"] == 40
PYTHON
```
