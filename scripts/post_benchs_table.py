"""The columns of a benchmark table: what each is, and its value for a row.

Shared by the markdown tables, the per-run charts and the WaveDB history, so
that a chart can never show a number its table does not.
"""

import math
import re
from collections import namedtuple

import post_benchs_svg as svg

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
# Variants whose reads reach a separate object-store process. With only the
# process counters (a row without an `io_source`) a read column would
# understate them; the cage's device bytes include that process.
NO_DISK_READS = {"object"}
DURABILITIES = ("relaxed", "durable")
# system, durability, code, row: the columns before the first metric.
TEXT_COLUMNS = 4

# kind is one of rate, written, write_io, read, read_io, reopen_time,
# reopen_bytes, reopen_io, peak, compacted;
# phase is "" for the reopen, peak and compacted kinds.
Column = namedtuple("Column", "header kind phase")


def number(value):
    """One decimal, without a trailing `.0`; a dash when not recorded."""
    if value is None:
        return "—"
    return f"{math.floor(value * 10 + 0.5) / 10:.1f}".removesuffix(".0")


def requests_per_op(row, phase, field):
    """Disk requests per operation, to three significant digits.

    `None` when the row did not measure them: a row recorded before request
    counts existed, or one whose `io_source` is empty. The object store's
    process sits in the cage with the row, so `wavedb/object` is counted like
    any other row.
    """
    if not row.get("io_source"):
        return None
    found = per_op(phase, field)
    return None if found is None else svg.sig3(found)


def per_op(phase, field, unit=1):
    """`field` of a phase per operation, in `unit` bytes; `None` when not recorded."""
    if not phase or not phase.get("count") or field not in phase:
        return None
    return phase[field] / phase["count"] / unit


def byte_field(row, phase, side):
    """The field the byte column of `row` reads, and whether it is the device's.

    A row with an `io_source` took its device bytes from the same sample as its
    requests: `device_<side>_bytes`. Any other row (recorded before 2026-12-04,
    or without a source) has only the process counters, `/proc/<pid>/io`:
    `bytes_written` and `read_bytes`.
    """
    device = f"device_{side}_bytes"
    if row.get("io_source") and phase and device in phase:
        return device, True
    return ("bytes_written" if side == "write" else "read_bytes"), False


def metric_columns(workload, rows):
    """The metric columns of one workload's table, in table order.

    A phase no row recorded (one added after the run) gets no column.
    """
    ran = {p["name"] for r in rows for p in r["phases"]}
    phases, written, read = (
        [p for p in names if p in ran] for names in WORKLOADS[workload]
    )
    columns = [Column(f"{p}/s", "rate", p) for p in phases]
    for p in written:
        columns.append(Column(f"KiB/{p}", "written", p))
        columns.append(Column(f"write IO/{p}", "write_io", p))
    for p in read:
        columns.append(Column(f"disk B/{p}", "read", p))
        columns.append(Column(f"disk IO/{p}", "read_io", p))
    if workload == "micro":
        columns.append(Column("reopen ms", "reopen_time", ""))
        columns.append(Column("reopen disk MB", "reopen_bytes", ""))
        columns.append(Column("reopen disk IO", "reopen_io", ""))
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
        field, _ = byte_field(row, phase, "write")
        found = per_op(phase, field, 1024)
        return None if found is None else math.floor(found * 10 + 0.5) / 10
    if column.kind == "write_io":
        return requests_per_op(row, phase, "write_ios")
    if column.kind == "read_io":
        return requests_per_op(row, phase, "read_ios")
    if column.kind == "read":
        field, measured = byte_field(row, phase, "read")
        if not measured and row["key"]["variant"] in NO_DISK_READS:
            return None
        found = per_op(phase, field)
        return None if found is None else round(found)
    if column.kind.startswith("reopen"):
        return reopen_value(column, row)
    if column.kind == "peak":
        peaks = [bytes_at[p] for p in ("hot", "settled") if p in bytes_at]
        return math.floor(max(peaks) / 1e6 + 0.5) if peaks else None
    compacted = bytes_at.get("compacted")
    return None if compacted is None else math.floor(compacted / 1e6 * 10 + 0.5) / 10


def reopen_value(column, row):
    """A `reopen` column of `row`: the whole window, not per operation.

    `None` for a row recorded before the reopen was measured. Bytes and
    requests are the reads (like the `disk B` and `disk IO` columns), from the
    cage's device sample when the row has an `io_source`; without one the bytes
    are the process counters', and the requests are not recorded.
    """
    reopen = row.get("reopen")
    if not reopen:
        return None
    if column.kind == "reopen_time":
        return svg.sig3(reopen["wall_ns"] / 1e6)
    measured = bool(row.get("io_source"))
    if column.kind == "reopen_io":
        return svg.sig3(reopen["read_ios"]) if measured else None
    if not measured and row["key"]["variant"] in NO_DISK_READS:
        return None
    field = "device_read_bytes" if measured else "read_bytes"
    return svg.sig3(reopen[field] / 1e6)


def show(column, found):
    """`found` as the table prints it."""
    if found is None:
        return "—"
    if column.kind in ("read", "peak"):
        return str(found)
    if column.kind in ("write_io", "read_io") or column.kind.startswith("reopen"):
        return svg.sig3_text(found)
    return number(found)


def higher_is_better(column):
    return column.kind == "rate"


def slug(column):
    """A file-name friendly spelling of a column header."""
    text = column.header.replace("/s", " per s").replace("/", " ")
    return re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")
