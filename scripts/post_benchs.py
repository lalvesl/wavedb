"""Appends a lane's unrecorded benchmark runs to `benches/results/index.md`.

nix run .#post-benchs -- benches/results/rows/<lane> [--stdout]

One section per run stamp: a generated description, the tables and text bar
charts. A stamp that already has a section for the lane is left as it is (the
index is append-only), so running this twice changes nothing. `--stdout`
prints every run of the lane, recorded or not, and writes nothing.
"""

import argparse
import json
import math
import re
import sys
import textwrap
from pathlib import Path

# workload -> (phases shown as rates, phases shown as KiB written per
# operation, phases shown as KiB the disk served per operation)
WORKLOADS = {
    "micro": (
        ["insert", "read_hot", "read_cold", "read_disk", "update"],
        ["insert", "update"],
        ["read_hot", "read_cold", "read_disk", "update"],
    ),
    "shop": (
        ["signup", "checkout", "profile", "order_page", "order_detail"],
        ["checkout"],
        ["profile", "order_page", "order_detail"],
    ),
}
# Variants whose reads reach a separate object-store process: the row's IO
# counters see the local disk alone, so a read column would understate them.
NO_DISK_READS = {"object"}
PEERS = {
    "sqlite": "SQLite",
    "postgres": "PostgreSQL",
    "mysql": "MySQL",
    "mongodb": "MongoDB",
    "valkey": "Valkey",
}
DURABILITIES = ("durable", "relaxed")
TEXT_COLUMNS = 4
BAR_WIDTH = 40


def number(value):
    """One decimal, without a trailing `.0`; a dash when not recorded."""
    if value is None:
        return "—"
    return f"{math.floor(value * 10 + 0.5) / 10:.1f}".removesuffix(".0")


def per_op(phase, field, unit=1):
    """`field` of a phase per operation, in `unit` bytes; `None` when not recorded."""
    if not phase or not phase.get("count") or field not in phase:
        return None
    return phase[field] / phase["count"] / unit


def table_row(row, phases, written, read):
    key = row["key"]
    by_phase = {p["name"]: p for p in row["phases"]}
    bytes_at = {f["point"]: f["allocated_bytes"] for f in row["footprints"]}
    peaks = [bytes_at[p] for p in ("hot", "settled") if p in bytes_at]
    sha = key["wavedb_git_sha"]
    cells = [
        f"{key['system']}/{key['variant']}",
        key["durability"],
        f"`{sha}`" if sha else "—",
        row["digest"][:8],
    ]
    cells += [number(by_phase.get(p, {}).get("ops_per_sec")) for p in phases]
    cells += [number(per_op(by_phase.get(p), "bytes_written", 1024)) for p in written]
    no_reads = key["variant"] in NO_DISK_READS
    for name in read:
        served = None if no_reads else per_op(by_phase.get(name), "read_bytes")
        cells.append("—" if served is None else str(round(served)))
    compacted = bytes_at.get("compacted")
    cells.append(str(math.floor(max(peaks) / 1e6 + 0.5)) if peaks else "—")
    cells.append(number(None if compacted is None else compacted / 1e6))
    return cells


def table(rows):
    """The header and the body of one workload's table."""
    phases, written, read = WORKLOADS[rows[0]["key"]["workload"]]
    # A phase no row of the run recorded (one added after it) gets no column.
    ran = {p["name"] for r in rows for p in r["phases"]}
    phases, written, read = ([p for p in ps if p in ran] for ps in (phases, written, read))
    header = ["system", "durability", "code", "row"]
    header += [f"{p}/s" for p in phases] + [f"KiB/{p}" for p in written]
    header += [f"disk B/{p}" for p in read]
    header += ["peak MB", "compacted MB"]
    order = ("system", "variant", "durability")
    rows = sorted(rows, key=lambda r: [r["key"][k] for k in order])
    return header, [table_row(r, phases, written, read) for r in rows]


def markdown_table(header, body):
    numeric = len(header) - TEXT_COLUMNS
    lines = [
        "| " + " | ".join(header) + " |",
        "|" + "---|" * TEXT_COLUMNS + "---:|" * numeric,
    ]
    lines += ["| " + " | ".join(cells) + " |" for cells in body]
    return "\n".join(lines)


def bar(value, largest):
    """A linear bar in eighths of a cell; any non-zero value shows."""
    eighths = round(value / largest * BAR_WIDTH * 8) if largest else 0
    if value > 0:
        eighths = max(eighths, 1)
    return "█" * (eighths // 8) + ("▏▎▍▌▋▊▉"[eighths % 8 - 1] if eighths % 8 else "")


def chart(header, body, column):
    """One metric, best first, a block per durability."""
    higher = header[column].endswith("/s")
    lines = []
    for durability in DURABILITIES:
        picked = [
            (cells[0].removesuffix("/-"), float(cells[column]))
            for cells in body
            if cells[1] == durability and cells[column] != "—"
        ]
        if not picked:
            continue
        largest = max(value for _, value in picked)
        if lines:
            lines.append("")
        lines.append(durability)
        for system, value in sorted(picked, key=lambda p: p[1], reverse=higher):
            shown = f"{value:,.1f}".removesuffix(".0").replace(",", " ")
            lines.append(
                f"  {system:<14} {bar(value, largest):<{BAR_WIDTH}} {shown:>11}"
            )
    if not lines:
        return None
    better = "higher" if higher else "lower"
    title = f"**{header[column]}** ({better} is better)"
    return "\n".join([title, "", "```text", *lines, "```"])


def joined(items):
    items = list(items)
    if len(items) < 2:
        return "".join(items)
    return ", ".join(items[:-1]) + " and " + items[-1]


def missing_rows(rows):
    """System and durability pairs one workload of a tier has and another lacks."""
    seen = {}
    for row in rows:
        key = row["key"]
        pairs = seen.setdefault(key["tier"], {})
        pairs.setdefault(key["workload"], set()).add(
            (key["system"], key["durability"])
        )
    for by_workload in seen.values():
        every = set().union(*by_workload.values())
        for workload, present in sorted(by_workload.items()):
            for system, durability in sorted(every - present):
                yield f"`{system} {durability}` `{workload}`"


def description(lane, rows):
    keys = [r["key"] for r in rows]
    workloads = joined(f"`{w}`" for w in sorted({k["workload"] for k in keys}))
    tiers = joined(f"`{t}`" for t in sorted({k["tier"] for k in keys}))
    sizes = joined(
        f"{records:,} live records / {logical / 1e6:.1f} MB logical".replace(",", " ")
        for records, logical in sorted(
            {(r["live_records"], r["logical_bytes"]) for r in rows}
        )
    )
    facts = [f"{workloads}, {tiers} tier ({sizes})"]
    provenance = [r["provenance"] for r in rows]
    budget = re.search(r"-(\d+)c-(?:\d+mhz-)?(\d+)m-", lane)
    if all(p["caged"] for p in provenance):
        cage = f" ({budget[2]} MB, {budget[1]} CPUs)" if budget else ""
        facts.append(f"caged{cage}")
    clock = re.search(r"-(\d+)mhz-", lane)
    if clock:
        facts.append(f"clock pinned at {int(clock[1]) / 1000:g} GHz")
    if any(p["forced"] for p in provenance):
        facts.append("`forced`")
    if any(p["dirty"] for p in provenance):
        facts.append("dirty tree")
    systems = joined(sorted({f"`{k['system']}`" for k in keys}))
    facts.append(f"{systems} ({len(rows)} rows)")
    text = ", ".join(facts) + "."
    missing = list(missing_rows(rows))
    if missing:
        text += f" No record for: {', '.join(missing)}."
    versions = sorted(
        {(k["system"], k["system_version"]) for k in keys if k["system"] in PEERS}
    )
    if versions:
        listed = ", ".join(f"{PEERS[s]} `{v}`" for s, v in versions)
        text += f" Peer versions: {listed}."
    return textwrap.fill(text, 80, break_long_words=False, break_on_hyphens=False)


def section(lane, stamp, rows):
    shas = sorted({r["key"]["wavedb_git_sha"] for r in rows} - {"", None})
    heading = f"## `{stamp}` · {lane}"
    if shas:
        heading += " · " + joined(f"`{s}`" for s in shas)
    if any(r["provenance"]["dirty"] for r in rows):
        heading += " **(dirty tree)**"
    blocks = [heading, description(lane, rows)]
    groups = {}
    for row in rows:
        key = row["key"]
        groups.setdefault((key["workload"], key["tier"]), []).append(row)
    tiers = {tier for _, tier in groups}
    tables = []
    for (workload, tier), group in sorted(groups.items()):
        name = workload if len(tiers) == 1 else f"{workload} ({tier})"
        tables.append((name, *table(group)))
    for name, header, body in tables:
        blocks += [f"### {name}", markdown_table(header, body)]
    note = (
        "`disk B/<phase>`: what the block layer served per operation (`read_bytes`\n"
        "of `/proc/<pid>/io`, a server's processes included)."
    )
    if any(r["key"]["variant"] in NO_DISK_READS for r in rows):
        note += (
            " A dash for\n`wavedb/object`, whose reads go to the object store's"
            " own process."
        )
    blocks.append(note)
    blocks.append(
        "Bars are linear and scaled to the largest value of their durability group,\n"
        "so lengths compare within a group only."
    )
    for name, header, body in tables:
        blocks.append(f"#### {name} charts")
        charts = (chart(header, body, i) for i in range(TEXT_COLUMNS, len(header)))
        blocks += [c for c in charts if c]
    blocks.append(
        "Rows: every digest in the tables above (`row`), under\n"
        f"`benches/results/rows/{lane}/`."
    )
    return "\n\n".join(blocks) + "\n"


def main():
    parser = argparse.ArgumentParser(prog="post-benchs", description=__doc__)
    parser.add_argument("lane", type=Path, help="benches/results/rows/<lane>")
    parser.add_argument(
        "--stdout", action="store_true", help="print every run's section, write nothing"
    )
    args = parser.parse_args()

    lane_dir = args.lane.resolve()
    files = sorted(lane_dir.glob("*.json"))
    if not files:
        sys.exit(f"post-benchs: no rows in {args.lane}")
    index = lane_dir.parent.parent / "index.md"
    if not index.is_file():
        sys.exit(f"post-benchs: {index} not found")

    runs = {}
    for path in files:
        row = json.loads(path.read_text(encoding="utf-8"))
        workload = row["key"]["workload"]
        if workload not in WORKLOADS:
            sys.exit(f"post-benchs: {path.name}: unknown workload `{workload}`")
        runs.setdefault(row["timestamp"], []).append(row)

    text = index.read_text(encoding="utf-8")
    lane = lane_dir.name
    new = []
    for stamp, rows in sorted(runs.items()):
        recorded = not args.stdout
        if recorded and f"## `{stamp}` · {lane}" in text:
            print(f"{stamp}: already in the index", file=sys.stderr)
            continue
        unlisted = [r for r in rows if r["digest"][:8] not in text]
        if recorded and not unlisted:
            print(f"{stamp}: rows already listed", file=sys.stderr)
            continue
        new.append(section(lane, stamp, rows))
        print(f"{stamp}: {len(rows)} rows", file=sys.stderr)

    if not new:
        return
    added = "".join("\n" + s for s in new)
    if args.stdout:
        sys.stdout.write(added)
    else:
        index.write_text(text.rstrip("\n") + "\n" + added, encoding="utf-8")
        print(f"appended {len(new)} section(s) to {index}", file=sys.stderr)


if __name__ == "__main__":
    main()
