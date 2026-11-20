"""The columns of a benchmark table: what each is, and its value for a row.

Shared by the markdown tables, the per-run charts and the WaveDB history, so
that a chart can never show a number its table does not.
"""

import math
import re
from collections import namedtuple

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
DURABILITIES = ("relaxed", "durable")
# system, durability, code, row: the columns before the first metric.
TEXT_COLUMNS = 4

# kind is one of rate, written, read, peak, compacted; phase is "" for the
# last two.
Column = namedtuple("Column", "header kind phase")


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


def metric_columns(workload, rows):
    """The metric columns of one workload's table, in table order.

    A phase no row recorded (one added after the run) gets no column.
    """
    ran = {p["name"] for r in rows for p in r["phases"]}
    phases, written, read = (
        [p for p in names if p in ran] for names in WORKLOADS[workload]
    )
    columns = [Column(f"{p}/s", "rate", p) for p in phases]
    columns += [Column(f"KiB/{p}", "written", p) for p in written]
    columns += [Column(f"disk B/{p}", "read", p) for p in read]
    columns.append(Column("peak MB", "peak", ""))
    columns.append(Column("compacted MB", "compacted", ""))
    return columns


def value(column, row):
    """The number the table shows for `row` in `column`; `None` when not recorded."""
    by_phase = {p["name"]: p for p in row["phases"]}
    bytes_at = {f["point"]: f["allocated_bytes"] for f in row["footprints"]}
    phase = by_phase.get(column.phase)
    if column.kind == "rate":
        found = phase.get("ops_per_sec") if phase else None
        return None if found is None else math.floor(found * 10 + 0.5) / 10
    if column.kind == "written":
        found = per_op(phase, "bytes_written", 1024)
        return None if found is None else math.floor(found * 10 + 0.5) / 10
    if column.kind == "read":
        if row["key"]["variant"] in NO_DISK_READS:
            return None
        found = per_op(phase, "read_bytes")
        return None if found is None else round(found)
    if column.kind == "peak":
        peaks = [bytes_at[p] for p in ("hot", "settled") if p in bytes_at]
        return math.floor(max(peaks) / 1e6 + 0.5) if peaks else None
    compacted = bytes_at.get("compacted")
    return None if compacted is None else math.floor(compacted / 1e6 * 10 + 0.5) / 10


def show(column, found):
    """`found` as the table prints it."""
    if found is None:
        return "—"
    if column.kind in ("read", "peak"):
        return str(found)
    return number(found)


def higher_is_better(column):
    return column.kind == "rate"


def slug(column):
    """A file-name friendly spelling of a column header."""
    text = column.header.replace("/s", " per s").replace("/", " ")
    return re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")
