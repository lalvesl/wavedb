"""SVG drawing for post-benchs: one palette, one axis, two chart shapes.

Every file is deterministic (no timestamps, floats printed with one decimal)
and self-contained: an explicit white background and an explicit text colour,
so it reads the same on GitHub's light and dark themes.
"""

import math
import zlib
import xml.etree.ElementTree as ElementTree
from xml.sax.saxutils import escape

FONT = "Helvetica, Arial, sans-serif"
INK = "#222222"
MUTED = "#666666"
GRID = "#e0e0e0"
# Okabe-Ito, which stays distinguishable under the common colour blindnesses.
PALETTE = {
    "wavedb/single": "#0072B2",
    "wavedb/multi": "#56B4E9",
    "wavedb/object": "#009E73",
    "wavedb/sharded": "#CC79A7",
    "mongodb": "#E69F00",
    "mysql": "#D55E00",
    "postgres": "#F0E442",
    "sqlite": "#999999",
    "valkey": "#882255",
}
SPARE = ["#117733", "#AA4499", "#44AA99", "#DDCC77", "#332288", "#88CCEE"]
PANEL_MIN = 430
LEFT = 58


def color(label):
    """The same colour for a system in every chart."""
    return PALETTE.get(label) or SPARE[zlib.crc32(label.encode()) % len(SPARE)]


def order(label):
    """WaveDB variants first, then the peers, each alphabetically."""
    return (not label.startswith("wavedb"), label)


def fmt(x):
    """A coordinate: one decimal, never `-0.0`."""
    text = f"{x:.1f}"
    return "0.0" if text == "-0.0" else text


def sig3(value):
    """`value` rounded to three significant digits (whole units at the most),
    so 0.0312 stays 0.0312 instead of becoming 0."""
    if value == 0:
        return 0
    return round(value, max(0, 2 - math.floor(math.log10(abs(value)))))


def sig3_text(value):
    """`value` with three significant digits and no trailing zeros."""
    if value == 0:
        return "0"
    text = f"{value:.{max(0, 2 - math.floor(math.log10(abs(value))))}f}"
    return text.rstrip("0").rstrip(".") if "." in text else text


def amount(value):
    """A value as a label: thousands separated, no trailing `.0`; a value
    under 10 keeps three significant digits, so a small rate is not a zero."""
    if value != 0 and abs(value) < 10:
        return sig3_text(value)
    return f"{value:,.1f}".removesuffix(".0")


def nice_top(largest):
    """The axis top and its step: 1, 2 or 5 times a power of ten, about 5 steps."""
    if largest <= 0:
        return 1.0, 0.2
    raw = largest / 5
    power = 10 ** math.floor(math.log10(raw))
    step = next(m * power for m in (1, 2, 5, 10) if m * power >= raw)
    return math.ceil(largest / step - 1e-9) * step, step


def ticks(top, step):
    count = round(top / step)
    return [i * step for i in range(count + 1)]


class Canvas:
    def __init__(self, width, height):
        self.width, self.height = width, height
        self.parts = []

    def add(self, markup):
        self.parts.append(markup)

    def rect(self, x, y, w, h, fill, stroke=None):
        edge = f' stroke="{stroke}" stroke-width="0.6"' if stroke else ""
        self.add(
            f'<rect x="{fmt(x)}" y="{fmt(y)}" width="{fmt(w)}" height="{fmt(h)}"'
            f' fill="{fill}"{edge}/>'
        )

    def line(self, x1, y1, x2, y2, stroke=GRID, dash=None):
        extra = f' stroke-dasharray="{dash}"' if dash else ""
        self.add(
            f'<line x1="{fmt(x1)}" y1="{fmt(y1)}" x2="{fmt(x2)}" y2="{fmt(y2)}"'
            f' stroke="{stroke}" stroke-width="1"{extra}/>'
        )

    def text(self, x, y, body, size=11, anchor="start", fill=INK, bold=False, turn=None):
        weight = ' font-weight="bold"' if bold else ""
        rotate = f' transform="rotate({turn} {fmt(x)} {fmt(y)})"' if turn else ""
        self.add(
            f'<text x="{fmt(x)}" y="{fmt(y)}" font-size="{size}" fill="{fill}"'
            f' text-anchor="{anchor}"{weight}{rotate}>{escape(body)}</text>'
        )

    def render(self, title):
        head = (
            f'<svg xmlns="http://www.w3.org/2000/svg" width="{self.width}"'
            f' height="{self.height}" viewBox="0 0 {self.width} {self.height}"'
            f' font-family="{FONT}" role="img" aria-label="{escape(title)}">'
        )
        back = f'<rect width="{self.width}" height="{self.height}" fill="#ffffff"/>'
        svg = "\n".join([head, back, *self.parts, "</svg>"]) + "\n"
        ElementTree.fromstring(svg)  # well-formed, or the run stops here
        return svg


def axis(canvas, x, top_y, plot_w, plot_h, top, step):
    """Gridlines, tick labels and the zero baseline of one panel."""
    bottom = top_y + plot_h
    for tick in ticks(top, step):
        y = bottom - tick / top * plot_h
        canvas.line(x, y, x + plot_w, y, INK if tick == 0 else GRID)
        canvas.text(x - 6, y + 3.5, amount(tick), 10, "end", MUTED)


def column_chart(title, subtitle, higher, panels):
    """Two panels of vertical columns, one per system.

    `panels` is `[(name, [(label, value or None)])]`. A `None` value draws no
    column, only the label and a dash. Each panel is scaled on its own.
    """
    labels = sorted({l for _, cols in panels for l, _ in cols}, key=order)
    slot = 64
    panel_w = max(PANEL_MIN, LEFT + 12 + slot * len(labels))
    plot_w, plot_top, plot_h = panel_w - LEFT - 12, 86, 240
    bottom = plot_top + plot_h
    width = 2 * panel_w + 30
    height = bottom + 130
    canvas = Canvas(width, height)
    better = "higher" if higher else "lower"
    canvas.text(12, 26, f"{title} ({better} is better)", 16, bold=True)
    canvas.text(12, 44, subtitle, 11, fill=MUTED)
    for i, (name, cols) in enumerate(panels):
        left = 10 + i * (panel_w + 10) + LEFT
        found = dict(cols)
        values = [v for v in found.values() if v is not None]
        canvas.text(left, 72, name, 13, bold=True)
        top, step = nice_top(max(values, default=0))
        canvas.text(left + plot_w, 72, f"scale 0 to {amount(top)}", 10, "end", MUTED)
        axis(canvas, left, plot_top, plot_w, plot_h, top, step)
        if not values:
            canvas.text(left + plot_w / 2, plot_top + plot_h / 2, "no data", 12, "middle", MUTED)
        for j, label in enumerate(labels):
            cx = left + (j + 0.5) * plot_w / len(labels)
            got = found.get(label)
            if got is not None:
                bar_h = got / top * plot_h
                bar_w = min(plot_w / len(labels) * 0.62, 44)
                canvas.rect(cx - bar_w / 2, bottom - bar_h, bar_w, bar_h, color(label), "#333333")
                canvas.text(cx, bottom - bar_h - 5, amount(got), 10, "middle")
            else:
                canvas.text(cx, bottom - 6, "—", 12, "middle", MUTED)
            canvas.text(cx + 4, bottom + 16, label, 10, "end", turn=-35)
    canvas.text(
        12, height - 10, "Linear scale from zero; each panel has its own scale.", 10, fill=MUTED
    )
    return canvas.render(f"{title} ({better} is better)")
