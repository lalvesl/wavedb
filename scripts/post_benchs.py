"""Appends a lane's unrecorded benchmark runs to `benches/results/index.md`.

nix run .#post-benchs -- benches/results/rows/<lane> [--stdout]

One section per run stamp: a generated description, the tables and, per table
column, an SVG chart of vertical columns (relaxed left, durable right, each
panel on its own linear scale from zero) under
`benches/results/charts/<lane>/<stamp>/`. A stamp that already has a section
for the lane is left as it is (the index is append-only for run sections), so
running this twice changes nothing.

At the end of the index sits the WaveDB history, between
`<!-- wavedb-history:start -->` and `<!-- wavedb-history:end -->`: every
`wavedb` row of every lane, run by run, as SVGs under
`benches/results/charts/history/`. Each run deletes that block and those files
and rebuilds them, so new sections always land before it. Output is
deterministic: the same rows give the same bytes.

`--stdout` prints every run of the lane, recorded or not, and writes nothing
(no section, no SVG, no history).
"""

import argparse
import json
import re
import sys
import textwrap
from pathlib import Path

# `python3 -I` leaves the script's own directory off `sys.path`.
sys.path.insert(0, str(Path(__file__).resolve().parent))

import post_benchs_history as history  # noqa: E402
import post_benchs_svg as svg  # noqa: E402
import post_benchs_table as tbl  # noqa: E402

PEERS = {
    "sqlite": "SQLite",
    "postgres": "PostgreSQL",
    "mysql": "MySQL",
    "mongodb": "MongoDB",
    "valkey": "Valkey",
}


REOPEN_NOTE = (
    "`reopen ms`, `reopen disk MB` and `reopen disk IO` (micro): what it cost to\n"
    "bring the system back before `read_disk`, in total and not per operation.\n"
    "At that boundary each system is stopped, its files are dropped from the OS\n"
    "page cache and it is started again, outside every measured window; these\n"
    "columns are that start, from the moment it begins until the system answers\n"
    "reads with its data loaded (Valkey answers `-LOADING` while it replays its\n"
    "AOF, and the window ends at the first `+PONG`; the SQL servers and MongoDB\n"
    "when they accept a query; SQLite when the connection has read its header).\n"
    "The stop (its shutdown checkpoint) and the page-cache drop are not in it, nor\n"
    "the client's reconnect. Disk MB and IO are the reads the device served in\n"
    "the window (the same source as `disk B` and `disk IO`: the cgroup's `io.stat`\n"
    "or `/proc/diskstats`, as `io_source` says; a row without one shows the\n"
    "process counters' bytes and no IO). Valkey pays here what the others pay per\n"
    "read: its `read_disk` reads memory. WaveDB's `read_disk` does not restart the\n"
    "store (it empties its caches), so its columns are the timed open of the\n"
    "store's files as the workload left them, with the page cache dropped first,\n"
    "from its disk (`opens`, `written`, cold); `wavedb/object` includes its\n"
    "gateway's reads. A dash for a row recorded before this was measured."
)


def table_row(row, columns):
    key = row["key"]
    sha = key["wavedb_git_sha"]
    cells = [
        f"{key['system']}/{key['variant']}",
        key["durability"],
        f"`{sha}`" if sha else "—",
        row["digest"][:8],
    ]
    return cells + [tbl.show(c, tbl.value(c, row)) for c in columns]


def table(rows):
    """The columns, the header and the body of one workload's table."""
    columns = tbl.metric_columns(rows[0]["key"]["workload"], rows)
    header = ["system", "durability", "code", "row"] + [c.header for c in columns]
    order = ("system", "variant", "durability")
    rows = sorted(rows, key=lambda r: [r["key"][k] for k in order])
    return columns, header, [table_row(r, columns) for r in rows]


def markdown_table(header, body):
    numeric = len(header) - tbl.TEXT_COLUMNS
    lines = [
        "| " + " | ".join(header) + " |",
        "|" + "---|" * tbl.TEXT_COLUMNS + "---:|" * numeric,
    ]
    lines += ["| " + " | ".join(cells) + " |" for cells in body]
    return "\n".join(lines)


def chart(workload, tier, stamp, column, rows):
    """One column of one table as an SVG: the file name and the drawing."""
    panels = []
    for durability in tbl.DURABILITIES:
        cols = [
            (f"{r['key']['system']}/{r['key']['variant']}".removesuffix("/-"),
             tbl.value(column, r))
            for r in rows
            if r["key"]["durability"] == durability
        ]
        panels.append((durability, cols))
    if all(v is None for _, cols in panels for _, v in cols):
        return None
    shown = f"{workload} ({tier}) · {stamp}"
    drawing = svg.column_chart(column.header, shown, tbl.higher_is_better(column), panels)
    return f"{workload}-{tier}-{tbl.slug(column)}.svg", drawing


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
    """The section's markdown, and the SVG files it links: `{path: drawing}`.

    Paths are relative to the directory holding `index.md`.
    """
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
        tables.append((workload, tier, name, group, *table(group)))
    for _, _, name, _, _, header, body in tables:
        blocks += [f"### {name}", markdown_table(header, body)]
    note = (
        "`KiB/<phase>` and `disk B/<phase>`: the bytes the disk wrote and read per\n"
        "operation, from the same source as the IO columns beside them (so bytes and\n"
        "requests describe the same reads and writes, partial pages and readahead\n"
        "included): `wbytes`/`rbytes` of the cgroup's `io.stat`, or the sectors of\n"
        "`/proc/diskstats` x 512, as the row's `io_source` says. Rows recorded before\n"
        "2026-12-04 have no `io_source` and use the process counters instead\n"
        "(`write_bytes` and `read_bytes` of `/proc/<pid>/io`, a server's processes\n"
        "included)."
    )
    if any(
        r["key"]["variant"] in tbl.NO_DISK_READS and not r.get("io_source")
        for r in rows
    ):
        note += (
            " For those, `wavedb/object` shows a dash in `disk B`: its reads go to\n"
            "the object store's own process."
        )
    note += (
        "\n`write IO/<phase>` and `disk IO/<phase>`: the write and read requests the\n"
        "disk completed per operation (3 significant digits; often far below 1,\n"
        "because one request carries many operations), from the row's cage:\n"
        "`rios`/`wios` of the cgroup's `io.stat` for the device under the run\n"
        "directory (counted once, not again for the disk beneath an encryption\n"
        "layer), or, when the cage has no `io.stat`, the deltas of `/proc/diskstats`\n"
        "for that device (noisier: it is machine-wide). The row's `io_source` names\n"
        "which. The object store's process is in the cage, so `wavedb/object` is\n"
        "counted too. A dash for a row recorded before these existed."
    )
    blocks.append(note)
    if any(workload == "micro" for workload, *_ in tables):
        blocks.append(REOPEN_NOTE)
    blocks.append(
        "Charts: one per table column, relaxed on the left and durable on the right;\n"
        "each panel is scaled linearly from zero on its own, so heights compare\n"
        "within a panel only."
    )
    files = {}
    for workload, tier, name, group, columns, _, _ in tables:
        blocks.append(f"#### {name} charts")
        images = []
        for column in columns:
            made = chart(workload, tier, stamp, column, group)
            if made is None:
                continue
            file, drawing = made
            path = f"charts/{lane}/{stamp}/{file}"
            files[path] = drawing
            images.append(f"![{name}: {column.header}]({path})")
        blocks.append("\n\n".join(images))
    blocks.append(
        "Rows: every digest in the tables above (`row`), under\n"
        f"`benches/results/rows/{lane}/`."
    )
    return "\n\n".join(blocks) + "\n", files


def load_runs(lane_dir, files):
    runs = {}
    for path in files:
        row = json.loads(path.read_text(encoding="utf-8"))
        workload = row["key"]["workload"]
        if workload not in tbl.WORKLOADS:
            sys.exit(f"post-benchs: {path.name}: unknown workload `{workload}`")
        runs.setdefault(row["timestamp"], []).append(row)
    return runs


def main():
    parser = argparse.ArgumentParser(
        prog="post-benchs",
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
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

    runs = load_runs(lane_dir, files)
    text = history.strip_block(index.read_text(encoding="utf-8"))
    lane = lane_dir.name
    new, drawings = [], {}
    for stamp, rows in sorted(runs.items()):
        recorded = not args.stdout
        if recorded and f"## `{stamp}` · {lane}" in text:
            print(f"{stamp}: already in the index", file=sys.stderr)
            continue
        unlisted = [r for r in rows if r["digest"][:8] not in text]
        if recorded and not unlisted:
            print(f"{stamp}: rows already listed", file=sys.stderr)
            continue
        markdown, made = section(lane, stamp, rows)
        new.append(markdown)
        drawings.update(made)
        print(f"{stamp}: {len(rows)} rows", file=sys.stderr)

    added = "".join("\n" + s for s in new)
    if args.stdout:
        sys.stdout.write(added)
        return
    results = index.parent
    for path, drawing in sorted(drawings.items()):
        target = results / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(drawing, encoding="utf-8")
    block = history.build(results)
    index.write_text(
        text.rstrip("\n") + "\n" + added + "\n" + block, encoding="utf-8"
    )
    print(f"appended {len(new)} section(s) to {index}; history rebuilt", file=sys.stderr)


if __name__ == "__main__":
    main()
