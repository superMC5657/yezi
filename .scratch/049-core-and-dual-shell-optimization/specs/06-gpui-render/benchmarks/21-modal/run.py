"""Bounded, alternating warmed modal A/A and A/B on actual GPUI test ELFs."""
import argparse
import hashlib
import json
import math
import os
import re
import statistics
import subprocess
from pathlib import Path

argv=argparse.ArgumentParser(description=__doc__)
argv.add_argument("before", type=Path)
argv.add_argument("after", type=Path)
argv.add_argument("out", type=Path)
argv.add_argument("--blocks", type=int, default=3)
args=argv.parse_args()
assert args.blocks > 0
args.out.mkdir(parents=True, exist_ok=False)
modes={
    "a": (args.after.resolve(), "normal"),
    "a-control": (args.after.resolve(), "normal"),
    "b": (args.before.resolve(),
          "legacy-shell" if args.before.resolve() == args.after.resolve() else "normal"),
    "skip-settings": (args.after.resolve(), "skip-settings"),
    "modal-only": (args.after.resolve(), "modal-only"),
}
orders=[
    ("a", "b", "a-control", "skip-settings", "modal-only"),
    ("modal-only", "a-control", "a", "b", "skip-settings"),
    ("b", "skip-settings", "modal-only", "a", "a-control"),
    ("a-control", "b", "modal-only", "skip-settings", "a"),
    ("skip-settings", "modal-only", "a-control", "a", "b"),
]
records={}
for group in range(args.blocks):
    for label in orders[group%len(orders)]:
        executable, scenario=modes[label]
        home=(args.out/f"g{group+1}-{label}-home").resolve()
        home.mkdir()
        env=dict(os.environ, HOME=str(home), YEZI_FRAME_TRACE="1", YEZI21_DIAG=scenario)
        env.pop("CARGO_TARGET_DIR",None)
        run=subprocess.run([executable,"dot_049_warmed_modal_ab","--nocapture","--test-threads=1"],
                           env=env, capture_output=True, text=True, timeout=45)
        raw=run.stdout+"\n"+run.stderr+f"\nexit={run.returncode}\n"
        (args.out/f"g{group+1}-{label}.log").write_text(raw)
        if run.returncode != 0 or not re.search(r"test result: ok\. 1 passed;", raw):
            raise RuntimeError(f"failed {label} in group {group+1}")
        line=next(l for l in raw.splitlines() if "YEZI21_MODAL_DIAGNOSTIC " in l)
        record=json.loads(line.split("YEZI21_MODAL_DIAGNOSTIC ",1)[1])
        assert len(record["cycles"])==8, (label, record)
        empty_modal_renders=record["empty_wake"]["counts"][record["keys"].index("render.modal")]
        if label=="b":
            assert empty_modal_renders==0, (label, empty_modal_renders)
        else:
            assert empty_modal_renders>0, (label, empty_modal_renders)
        records[group,label]=record

report={"elfs":{},"data":{},"paired":{}, "b_mode":modes["b"][1]}
for binary in {path for path,_ in modes.values()}:
    with binary.open("rb") as f:
        report["elfs"][str(binary)]=hashlib.file_digest(f,"sha256").hexdigest()
def ns(record,phase): return statistics.median(cycle[phase]["ns"] for cycle in record["cycles"])
for label in modes:
    samples=[records[g,label] for g in range(args.blocks)]
    keys=samples[0]["keys"]
    phases={}
    for phase in ("open","tab","escape"):
        runs=[ns(record,phase)/1e6 for record in samples]
        counters={key:sorted(set(row[phase]["counts"][i] for record in samples for row in record["cycles"]))
                  for i,key in enumerate(keys)}
        pooled=sorted(row[phase]["ns"]/1e6 for record in samples for row in record["cycles"])
        phases[phase]={"median_ms":statistics.median(runs), "by_process_ms":runs,
                       "pooled_p95_ms":pooled[math.ceil(.95*len(pooled))-1],
                       "pooled_samples":len(pooled), "counter_values":counters}
    report["data"][label]={"phases":phases,
        "idle":samples[-1]["idle"]["counts"],"empty_wake":samples[-1]["empty_wake"]["counts"],
        "settings_change":samples[-1]["positive"]["counts"]}
for label in ("a-control","b","skip-settings","modal-only"):
    report["paired"][label]={}
    for phase in ("open","tab","escape"):
        diffs=[(ns(records[g,label],phase)-ns(records[g,"a"],phase))/1e6 for g in range(args.blocks)]
        report["paired"][label][phase]={"median_delta_ms":statistics.median(diffs),"deltas_ms":diffs}
(args.out/"result.json").write_text(json.dumps(report,indent=2)+"\n")
print(json.dumps(report,indent=2))
