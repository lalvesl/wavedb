"""The WaveDB history: every `wavedb` row of every lane, run by run.

Rebuilt from scratch on each run of post-benchs: the block between the
markers at the end of `index.md`, and `charts/history/`.
"""

import json
import re
import shutil

import post_benchs_svg as svg
import post_benchs_table as tbl

START = "<!-- wavedb-history:start -->"
END = "<!-- wavedb-history:end -->"
HISTORY_DIR = "charts/history"
BAND_TINTS = ("#eef2f6", "#f7f1e6")
COLUMN = 6  # px of one column; a slot adds a gap


def strip_block(text):
    """`text` without the history block (and the blank line before it)."""
    start, end = text.find(START), text.find(END)
    if start < 0 or end < start:
        return text
    return text[:start].rstrip("\n") + "\n" + text[end + len(END):].lstrip("\n")


def lane_names(lane):
    """A lane's short label (the disk and filesystem) and its full one."""
    tail = re.search(r"-\d+m-(.+)$", lane)
    full = tail[1] if tail else lane
    short = re.sub(r"-[0-9a-f]{4}$", "", full)
    return short, full


def stamp_key(stamp):
    """Sort key for both stamp spellings (`…T08-54Z` and `…T01:31:15Z`)."""
    return stamp.replace(":", "-")


def wavedb_rows(rows_dir):
    """`{(workload, tier): {(stamp, lane): [rows]}}` over every lane."""
    found = {}
    for path in sorted(rows_dir.glob("*/*.json")):
        row = json.loads(path.read_text(encoding="utf-8"))
        key = row["key"]
        if key["system"] != "wavedb" or key["workload"] not in tbl.WORKLOADS:
            continue
        runs = found.setdefault((key["workload"], key["tier"]), {})
        runs.setdefault((row["timestamp"], path.parent.name), []).append(row)
    return found


def spans(runs):
    """Contiguous runs of one lane: `[[lane, first index, count]]`."""
    out = []
    for i, (_, lane) in enumerate(runs):
        if out and out[-1][0] == lane:
            out[-1][2] += 1
        else:
            out.append([lane, i, 1])
    return out


def draw_lanes(canvas, lanes, left, slot, plot_top, band_y):
    """The band naming each lane under the x axis, and a line where one changes."""
    for n, (lane, first, count) in enumerate(lanes):
        x = left + first * slot
        canvas.rect(x, band_y, count * slot, 22, BAND_TINTS[n % 2])
        short, _ = lane_names(lane)
        fits = len(short) * 5.4 + 6 <= count * slot
        canvas.text(
            x + count * slot / 2, band_y + 15, short if fits else chr(65 + n), 10, "middle"
        )
        if first:
            canvas.line(x, plot_top, x, band_y + 22, "#888888", "4,3")


def history_chart(title, column, runs, by_run, shas):
    """Two panels, relaxed and durable; runs along x, a column per variant.

    `by_run[(stamp, lane)][(durability, variant)]` is the value, if any, and
    `shas[(stamp, lane)]` the commit the run measured.
    """
    variants = sorted({v for cells in by_run.values() for _, v in cells})
    variants.sort(key=lambda v: svg.order(f"wavedb/{v}"))
    labels = [f"wavedb/{v}" for v in variants]
    slot = max(22, len(variants) * (COLUMN + 1) + 4)
    panel_w = max(svg.PANEL_MIN, svg.LEFT + 12 + slot * len(runs))
    plot_w, plot_top, plot_h = slot * len(runs), 112, 240
    bottom = plot_top + plot_h
    band_y = bottom + 104
    lanes = spans(runs)
    key_y = band_y + 22 + 16
    width = 2 * panel_w + 30
    height = key_y + 16 * len(lanes) + 30
    canvas = svg.Canvas(width, height)
    better = "higher" if tbl.higher_is_better(column) else "lower"
    canvas.text(12, 26, f"{title} ({better} is better)", 16, bold=True)
    sub = "wavedb, every run of every lane, oldest to newest"
    canvas.text(12, 44, sub, 11, fill=svg.MUTED)
    x = 12
    for label in labels:
        canvas.rect(x, 54, 10, 10, svg.color(label), "#333333")
        canvas.text(x + 15, 63, label, 11)
        x += 15 + 7 * len(label) + 14
    for i, durability in enumerate(tbl.DURABILITIES):
        left = 10 + i * (panel_w + 10) + svg.LEFT
        cells = {
            run: {v: got for (d, v), got in by_run[run].items() if d == durability}
            for run in runs
        }
        values = [g for c in cells.values() for g in c.values() if g is not None]
        canvas.text(left, 90, durability, 13, bold=True)
        top, step = svg.nice_top(max(values, default=0))
        scale = f"scale 0 to {svg.amount(top)}"
        canvas.text(left + plot_w, 90, scale, 10, "end", svg.MUTED)
        svg.axis(canvas, left, plot_top, plot_w, plot_h, top, step)
        group = len(variants) * (COLUMN + 1) - 1
        for j, run in enumerate(runs):
            cx = left + (j + 0.5) * slot
            for k, variant in enumerate(variants):
                got = cells[run].get(variant)
                if got is None:
                    continue
                bar_h = got / top * plot_h
                bx = cx - group / 2 + k * (COLUMN + 1)
                canvas.rect(bx, bottom - bar_h, COLUMN, bar_h, svg.color(labels[k]), "#333333")
            label = f"{shas[run]} {run[0][:10]}"
            canvas.text(cx + 3, bottom + 14, label, 10, "end", turn=-60)
        draw_lanes(canvas, lanes, left, slot, plot_top, band_y)
    for n, (lane, _, _) in enumerate(lanes):
        canvas.text(12, key_y + 16 * n, f"{chr(65 + n)}  {lane_names(lane)[1]}", 10, fill=svg.MUTED)
    note = (
        "Lanes differ in disk, filesystem and clock: read a jump at a dashed line"
        " as a different machine, not a regression."
    )
    canvas.text(12, height - 8, note, 10, fill=svg.MUTED)
    return canvas.render(f"{title} ({better} is better)")


def chart_for(workload, tier, column, runs, ordered, shas):
    """The history chart of one metric, or `None` when nothing recorded it."""
    by_run = {}
    for run in ordered:
        cells = {}
        for row in sorted(runs[run], key=lambda r: r["digest"]):
            key = row["key"]
            cells[(key["durability"], key["variant"])] = tbl.value(column, row)
        by_run[run] = cells
    if all(g is None for c in by_run.values() for g in c.values()):
        return None
    title = f"{workload} ({tier}) · {column.header}"
    return title, history_chart(title, column, ordered, by_run, shas)


def build(results_dir):
    """Write `charts/history/*.svg`; return the markdown block."""
    out = results_dir / HISTORY_DIR
    shutil.rmtree(out, ignore_errors=True)
    blocks = [
        START,
        "## WaveDB history",
        "Every `wavedb` row of every lane, oldest run first, rebuilt on each run of\n"
        "`post-benchs`. Each chart has a panel for relaxed and one for durable; a\n"
        "dashed line marks a change of lane (another disk, filesystem or clock).",
    ]
    for (workload, tier), runs in sorted(wavedb_rows(results_dir / "rows").items()):
        ordered = sorted(runs, key=lambda r: (stamp_key(r[0]), r[1]))
        every = [row for rows in runs.values() for row in rows]
        shas = {
            run: "+".join(sorted({r["key"]["wavedb_git_sha"] or "—" for r in rows}))
            for run, rows in runs.items()
        }
        images = []
        for column in tbl.metric_columns(workload, every):
            made = chart_for(workload, tier, column, runs, ordered, shas)
            if made is None:
                continue
            title, drawing = made
            name = f"{workload}-{tier}-{tbl.slug(column)}.svg"
            out.mkdir(parents=True, exist_ok=True)
            (out / name).write_text(drawing, encoding="utf-8")
            images.append(f"![{title}]({HISTORY_DIR}/{name})")
        if images:
            blocks += [f"### {workload} ({tier})", "\n\n".join(images)]
    blocks.append(END)
    return "\n\n".join(blocks) + "\n"
