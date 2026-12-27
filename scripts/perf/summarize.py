#!/usr/bin/env python3
"""Parse Clippi frame-trace batches and frozen 1000x checklists."""

from __future__ import annotations

import argparse
import json
import re
from pathlib import Path

TRACE_LINE = re.compile(
    r"^n=(?P<n>\d+) avg=(?P<avg>[\d.]+) p95=(?P<p95>\d+) max=(?P<max>[\d.]+) "
    r"cards=(?P<cards>\d+) facts_hit=(?P<hit>\d+) facts_miss=(?P<miss>\d+) "
    r"set_us=(?P<set_us>\d+) set_rows=(?P<rows>\d+)$"
)


def parse_trace(path: Path) -> list[dict]:
    batches: list[dict] = []
    for raw in path.read_text(encoding="utf-8", errors="replace").splitlines():
        match = TRACE_LINE.match(raw.strip())
        if not match:
            continue
        values = {key: float(value) if key in ("avg", "max") else int(value)
                  for key, value in match.groupdict().items()}
        batches.append(values)
    return batches


def trace_summary(path: Path, scenario: str, rows: int,
                  wall_seconds: float | None, cpu_seconds: float | None) -> dict:
    batches = parse_trace(path)
    frames = sum(batch["n"] for batch in batches)
    cards = sum(batch["cards"] for batch in batches)
    facts_hit = sum(batch["hit"] for batch in batches)
    facts_miss = sum(batch["miss"] for batch in batches)
    summary = {
        "scenario": scenario,
        "rows": rows,
        "batches": len(batches),
        "frames": frames,
        "cards_rendered": cards,
        "cards_per_frame": round(cards / frames, 6) if frames else None,
        "facts_hit": facts_hit,
        "facts_miss": facts_miss,
        "frame_avg_ms": round(sum(b["avg"] * b["n"] for b in batches) / frames, 4) if frames else None,
        "frame_p95_ms": max((b["p95"] for b in batches), default=None),
        "frame_max_ms": max((b["max"] for b in batches), default=None),
        "set_items_us_max": max((b["set_us"] for b in batches), default=None),
        "set_items_rows_max": max((b["rows"] for b in batches), default=None),
        "wall_seconds": wall_seconds,
        "cpu_seconds": cpu_seconds,
        "cpu_single_core_pct": round(cpu_seconds / wall_seconds * 100.0, 3)
        if wall_seconds and cpu_seconds is not None else None,
    }
    return summary


def checklist_summary(path: Path) -> dict:
    data = json.loads(path.read_text(encoding="utf-8"))
    result: dict = {"frozen": data.get("frozen"), "dimensions": {}}
    for key in ("expressiveness", "coverage"):
        checks = data[key]
        failed = [item["id"] for item in checks if item["status"] != "pass"]
        result["dimensions"][key] = {
            "total": len(checks),
            "passed": len(checks) - len(failed),
            "failed": len(failed),
            "failed_ids": failed,
        }
    return result


def main() -> None:
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="command", required=True)

    trace = sub.add_parser("trace")
    trace.add_argument("--trace", required=True)
    trace.add_argument("--scenario", required=True)
    trace.add_argument("--rows", type=int, required=True)
    trace.add_argument("--wall-seconds", type=float)
    trace.add_argument("--cpu-seconds", type=float)
    trace.add_argument("--out")

    checks = sub.add_parser("checklists")
    checks.add_argument("--checklists", default="scripts/perf/checklists.json")
    checks.add_argument("--out")

    args = parser.parse_args()
    if args.command == "trace":
        result = trace_summary(Path(args.trace), args.scenario, args.rows,
                               args.wall_seconds, args.cpu_seconds)
    else:
        result = checklist_summary(Path(args.checklists))

    text = json.dumps(result, ensure_ascii=False, indent=2)
    print(text)
    if args.out:
        Path(args.out).parent.mkdir(parents=True, exist_ok=True)
        Path(args.out).write_text(text + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
