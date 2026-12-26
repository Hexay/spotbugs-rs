"""Draws the charts of the README from the results of tools/bench.py, and prints its table.

Usage: python3 tools/make-chart.py <results.json> <directory> [light|dark]
Writes speed.svg and cpu.svg. `dark` is a preview for programs that ignore the color scheme.
The style is that of datatrove-rs.
"""
import json
import sys
from html import escape
from pathlib import Path

W = 720
FONT = "system-ui,-apple-system,Segoe UI,Helvetica,Arial,sans-serif"
MONO = "ui-monospace,SFMono-Regular,Menlo,Consolas,monospace"
MONO_WIDTH = 0.6 * 13
BAR, PAIR_GAP, GROUP_GAP = 20, 4, 22
FONTS = {"t": f"600 15px {FONT}", "s": f"13px {FONT}", "g": f"600 13px {FONT}", "k": f"13px {FONT}",
         "v": f"13px {MONO}", "vo": f"600 13px {MONO}", "m": f"12px {FONT}"}
# In light and in dark.
COLORS = {"t": ("#0b0b0b", "#f0efec"), "g": ("#0b0b0b", "#f0efec"), "vo": ("#0b0b0b", "#f0efec"),
          "s": ("#52514e", "#c3c2b7"), "k": ("#52514e", "#c3c2b7"), "v": ("#52514e", "#c3c2b7"),
          "m": ("#6f6d67", "#98968f"), "ours": ("#2a78d6", "#3987e5"), "other": ("#898781", "#6e6d68"),
          "axis": ("#c3c2b7", "#383835")}


def style(base):
    def rules(index):
        return "\n".join(
            f".{name}{{{'stroke' if name == 'axis' else 'fill'}:{pair[index]}}}" for name, pair in COLORS.items())

    fonts = "\n".join(f".{name}{{font:{font}}}" for name, font in FONTS.items())
    if base == "dark":
        return f"<style>\n{fonts}\n{rules(1)}\n</style>"
    return f"<style>\n{fonts}\n{rules(0)}\n@media (prefers-color-scheme:dark){{\n{rules(1)}\n}}\n</style>"


def bar(name, x, y, width):
    r = min(4, width / 2)
    return (f'<path class="{name}" d="M{x},{y} h{width - r:.2f} a{r:.2f},{r:.2f} 0 0 1 {r:.2f},{r:.2f} '
            f'v{BAR - 2 * r:.2f} a{r:.2f},{r:.2f} 0 0 1 {-r:.2f},{r:.2f} h{-(width - r):.2f} z"/>')


def text(name, x, y, content):
    return f'<text class="{name}" x="{x:.2f}" y="{y}">{escape(content)}</text>'


# What is measured, title, subtitle and how the difference is called.
CHARTS = {
    "speed.svg": ("seconds", "The same SpotBugs analysis, in a fraction of the time",
                  "Seconds to analyze a jar", "faster"),
    "cpu.svg": ("cpu_seconds", "And about a tenth of the CPU time",
                "CPU seconds to analyze a jar", "less"),
}


def render(report, base, key, heading, what, comparison):
    def labels(java, port):
        return f"{java:.1f} s", f"{port:.1f} s  ({java / port:.1f}x {comparison})"

    groups = {
        name: (jar["median"]["java"][key], jar["median"]["port"][key])
        for name, jar in report["jars"].items()
    }
    x = 0.5
    scale = min(
        (W - x - 8 - len(label) * MONO_WIDTH) / value
        for pair in groups.values() for value, label in zip(pair, labels(*pair)))
    body = [text("t", 0, 20, heading),
            text("s", 0, 40, f"{what}, median of {report['runs']} runs. Lower is better.")]
    for name, title, offset in (("other", "SpotBugs", 0), ("ours", "spotbugs-rs", 98)):
        body += [f'<rect class="{name}" x="{offset}" y="58" width="12" height="12" rx="2"/>',
                 text("k", offset + 18, 69, title)]
    y, top, spoken = 94, 78, []
    for title, pair in groups.items():
        body.append(text("g", 0, y, title))
        y += 10
        for name, label_name, value, label in zip(("other", "ours"), ("v", "vo"), pair, labels(*pair)):
            body += [bar(name, x, y, value * scale), text(label_name, x + value * scale + 8, y + 14.5, label)]
            y += BAR + PAIR_GAP
        y += GROUP_GAP
        spoken.append("{}: SpotBugs {}, spotbugs-rs {}".format(title, *labels(*pair)))
    body.append(f'<line class="axis" x1="{x}" y1="{top}" x2="{x}" y2="{y - GROUP_GAP}"/>')
    # On the bars it would hide their left edge.
    body.insert(2, body.pop())
    body.append(text("m", 0, y + 2, f"Measured {report['date']}: SpotBugs 4.10.5 on Java {report['java']}, "
                                    f"{report['cpus']} CPUs ({report['processor']})."))
    label = escape(f"{what}, lower is better. " + "; ".join(spoken) + ".")
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{y + 10}" viewBox="0 0 {W} {y + 10}" '
            f'role="img" aria-label="{label}">\n<title>{label}</title>\n{style(base)}\n' + "\n".join(body) + "\n</svg>\n")


def table(report):
    rows = ["| Jar | Time | CPU time | Peak memory |", "|---|---:|---:|---:|"]
    for name, jar in report["jars"].items():
        java, port = jar["median"]["java"], jar["median"]["port"]
        cells = [f"{java[key]:.{digits}f} → {port[key]:.{digits}f} {unit}"
                 for key, digits, unit in (("seconds", 1, "s"), ("cpu_seconds", 1, "s"), ("peak_mb", 0, "MB"))]
        rows.append(f"| {name} | " + " | ".join(cells) + " |")
    return "\n".join(rows)


def main(source, target, base="light"):
    report = json.loads(Path(source).read_text())
    for name, chart in CHARTS.items():
        Path(target, name).write_text(render(report, base, *chart), encoding="utf-8", newline="\n")
    sys.stdout.reconfigure(encoding="utf-8")
    print(table(report))


main(*sys.argv[1:])
