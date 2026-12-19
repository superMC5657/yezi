#!/usr/bin/env python3
"""Execute and summarize the pre-registered order. No unsupported flags are silently skipped."""
import argparse
import csv
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import time

CAT_CASE="github::catalog_service::search::s09_catalog_bench::s09_catalog_measure"
EV_CASE="events::s09_event_bench::s09_event_measure"
CAT_VARIANTS=("base","full-sort","fold","short","swap")
EV_VARIANTS=("base","fast","shared","atomic")


def percentile(items,p):
    vals=sorted(items)
    return vals[math.ceil(len(vals)*p)-1]


def stat(rows):
    return {key:[statistics.median([r[key] for r in rows]),min(r[key] for r in rows),max(r[key] for r in rows)]
            for key in rows[0]}


def command(test,path,env,stderr):
    env={**os.environ,**env}
    result=subprocess.run([str(path),"--exact",test,"--nocapture","--test-threads=1"],env=env,
                          text=True,capture_output=True,timeout=120)
    if result.stderr:
        print(result.stderr,file=stderr,flush=True)
    hits=[json.loads(line.split("S09=",1)[1]) for line in result.stdout.splitlines() if "S09=" in line]
    if result.returncode or len(hits)!=1:
        print(result.stdout,file=stderr,flush=True)
        raise RuntimeError(("Unexpected result",test,path,result.returncode,env.get("YEZI_S09_CATALOG_MODE"),env.get("YEZI_S09_EVENT_MODE")))
    return hits[0]


def cat_stats(row):
    assert len(row["rows"])==288
    stats={"rss_mib":row["rss_bytes"]/1024**2}
    for tag in ("search","similar","all"):
        values=[r for r in row["rows"] if r[0]==tag or tag=="all"]
        assert len(values)==(288 if tag=="all" else 144)
        for col,kind in ((1,"wall"),(2,"wait")):
            for pct in (50,95):
                stats[f"{tag}_{kind}_p{pct}_ms"]=percentile([r[col] for r in values],pct*.01)/1000
    for i,key in enumerate(("cut","sync")):
        stats[f"{key}_p95_ms"]=percentile([r[i] for r in row["publish"]],.95)/1000
    return stats


def event_stats(row):
    stats={"rss_mib":row["rss_bytes"]/1024**2}
    fac=row["n"]*row["subs"]*1000
    for flavor in ("ring","owned"):
        source=row[flavor]
        assert len(source)==128
        for col,kind,div in ((0,"wall",fac),(1,"cpu",1_000_000),(2,"send",fac),(3,"receive",fac)):
            for pct in (50,95):
                stats[f"{flavor}_{kind}_p{pct}"]=percentile([r[col] for r in source],pct*.01)/div
    if "lag_ns" in row:
        stats["lag_cut_p95_ms"]=percentile(row["lag_ns"],.95)/1_000_000
    return stats


def compare(base,new,key):
    pairs=[(p[key],q[key]) for p,q in zip(base,new)]
    a=statistics.median(x for x,_ in pairs)
    b=statistics.median(y for _,y in pairs)
    return {"base":a,"candidate":b,"delta":[x-y for x,y in pairs],
            "wins":sum(x>y for x,y in pairs),"percent":(a-b)*100/a if a else 0}


def evaluate(raw,part):
    if part=="catalog":
        groups=tuple(case for case in ("small","large") if any(r["catalog"]==case for r in raw))
        variants=CAT_VARIANTS
        stat_fn=cat_stats
        matches=lambda row, group: row["catalog"]==group
    else:
        groups=("ordinary-1","ordinary-4","busy-1","busy-4")
        variants=EV_VARIANTS
        stat_fn=event_stats
        matches=lambda row, group: f'{row["event"]}-{row["subs"]}'==group
    groups={group:{mode:[stat_fn(row) for row in sorted(raw,key=lambda r:r["round"]) if matches(row,group) and row["mode"]==mode]
                   for mode in variants} for group in groups}
    assert all(len(v)==7 for g in groups.values() for v in g.values())
    summary={case:{v:stat(trials) for v,trials in options.items()} for case,options in groups.items()}
    pair={}
    for group,rows in groups.items():
        candidates=(("full-sort","base"),("base","fold"),("fold","short"),("short","swap"),("fold","swap")) if part=="catalog" else tuple(("base",v) for v in variants[1:])
        if part=="catalog":
            keys=("search_wall_p95_ms","similar_wall_p95_ms","all_wall_p95_ms","sync_p95_ms","cut_p95_ms","rss_mib")
        else:
            keys=("ring_wall_p95","owned_wall_p95","ring_cpu_p95","owned_cpu_p95","ring_send_p95","ring_receive_p95","rss_mib")
        pair[group]={f"{a}→{b}":{key:compare(rows[a],rows[b],key) for key in keys} for a,b in candidates}
    return {"array_order":["median","min","max"],"summary":summary,"paired":pair}


def run(args):
    out=args.out.resolve()
    out.mkdir(parents=True,exist_ok=False)
    (out/"profiles").mkdir()
    root=args.fixtures.resolve()
    if args.part=="catalog":
        cases=[(args.case_only,)] if args.case_only else [("small",),("large",)]
        modes=CAT_VARIANTS
        check=[("correct",case) for case in cases]
        build=lambda case,mode: {"YEZI_S09_CATALOG_MODE":mode,"YEZI_S09_CATALOG_FIXTURE":str(root/f"catalog-{case[0]}.json"),"YEZI_S09_RUN_HOME":str(out/"profiles")}
        test=CAT_CASE
    else:
        if args.case_only:
            raise ValueError("--case-only is a catalog-stage option")
        cases=[(s,n) for s in ("ordinary","busy") for n in (1,4)]
        modes=EV_VARIANTS
        check=[(mode,case) for mode in modes for case in cases]
        build=lambda case,mode: {"YEZI_S09_EVENT_MODE":mode,"YEZI_S09_EVENT_SUBS":str(case[1]),"YEZI_S09_EVENT_FIXTURE":str(root/f"events-{case[0]}.json")}
        test=EV_CASE
    exe=args.binary.resolve()
    def wait_for_host():
        while args.pause_file and args.pause_file.exists():
            time.sleep(1)
    with (out/"stderr.log").open("w",buffering=1) as stderr:
        if args.part=="event":
            (out/"paced.jsonl").touch()
        with (out/"correctness.jsonl").open("w",buffering=1) as correct:
            for mode,case in check:
                record=command(test,exe,build(case,mode)|{"YEZI_S09_CORRECT":"1"},stderr)
                assert record["correct"]
                print(json.dumps(record,sort_keys=True),file=correct)
        if args.part=="event" and args.pace:
            with (out/"paced.jsonl").open("w",buffering=1) as paced:
                for case in cases:
                    for mode in modes:
                        wait_for_host()
                        record=command(test,exe,build(case,mode)|{"YEZI_S09_PACED":"1"},stderr)
                        print(json.dumps(record,sort_keys=True),file=paced)
        measured=[]
        with (out/"timed.jsonl").open("w",buffering=1) as runs:
            for round in range(-1,7):
                rotated=round%len(modes)
                order=modes[rotated:]+modes[:rotated]
                group=cases if round%2 else cases[::-1]
                for case in group:
                    if args.permit_file:
                        while not args.permit_file.exists() or int(args.permit_file.read_text().strip()) < round+1:
                            time.sleep(1)
                    for mode in order:
                        wait_for_host()
                        load_before=os.getloadavg()
                        record=command(test,exe,build(case,mode),stderr)
                        record.update(round=round,warmup=round==-1,load_before=load_before,load_after=os.getloadavg())
                        print(json.dumps(record,separators=(",",":")),file=runs)
                        print(args.part,case,round+1,mode,flush=True)
                        if round!=-1:
                            measured.append(record)
        export(measured,args.part,out)


def export(measured,part,out):
    summary=evaluate(measured,part)
    (out/"summary.json").write_text(json.dumps(summary,sort_keys=True,indent=2)+"\n")
    metric=cat_stats if part=="catalog" else event_stats
    keys=list(metric(measured[0]))
    with (out/"paired.tsv").open("w",newline="") as table:
        csv_out=csv.writer(table,delimiter="\t",lineterminator="\n")
        csv_out.writerow(["workload","subscribers","round","variant","load_1m_before","load_1m_after",*keys])
        for row in measured:
            values=metric(row)
            csv_out.writerow([row[part],row.get("subs",""),row["round"]+1,row["mode"],
                row["load_before"][0],row["load_after"][0],*[round(values[key],5) for key in keys]])



if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("part",choices=["catalog","event"])
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--fixtures",type=Path,required=True)
    parser.add_argument("--out",type=Path,required=True)
    parser.add_argument("--pace",action="store_true")
    parser.add_argument("--pause-file",type=Path,help="holds the next complete sample for an urgent shared-machine handoff")
    parser.add_argument("--case-only",choices=["small","large"],help="independent catalog case with all planned variants and rounds")
    parser.add_argument("--permit-file",type=Path,help="highest permitted complete paired group (0=warm-up only, 1..7=groups); replace atomically")
    run(parser.parse_args())
