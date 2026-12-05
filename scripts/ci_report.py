"""Format CI measurements for the PR comment and Actions summary."""

import re

RUN_URL = re.compile(r"https://github\.com/[\w.-]+/[\w.-]+/actions/runs/\d+", re.ASCII)

METRICS = {
    "clippy": {"cargo_ms": "Clippy check time"},
    "docs": {"cargo_ms": "Documentation build time", "doc_bytes": "Documentation output size"},
    "release": {"cargo_ms": "Release build time", "rlib_bytes": "Library artifact size (.rlib)"},
    "tests": {"cargo_ms": "Test compilation time"},
    "firmware": {
        "cargo_ms": "Embedded example build time",
        "text_bytes": "Firmware code (.text)",
        "rodata_bytes": "Firmware constants (.rodata)",
        "flash_bytes": "Firmware flash image span",
        "ram_bytes": "Firmware static RAM",
    },
}


def comparable(base, pr):
    return bool(base.get("toolchain") and base.get("config") and base.get("platform")) and all(
        base.get(key) == pr.get(key) for key in ("platform", "toolchain", "config")
    )


def value_text(metric, value):
    if value is None:
        return "-"
    if metric == "cargo_ms":
        return f"{value / 1000:,.1f} s"
    if value < 1024:
        return f"{value:,} B"
    if value < 1024**2:
        return f"{value / 1024:,.2f} KiB"
    return f"{value / 1024**2:,.2f} MiB"


def metric_row(label, metric, base, pr):
    before, after = value_text(metric, base), value_text(metric, pr)
    if base is None or pr is None:
        return f"| {label} | {before} | {after} | - | - |"
    diff = pr - base
    sign = "+" if diff > 0 else "-" if diff < 0 else ""
    if base:
        percent = abs(diff) * 100 / base
        change = sign + ("<0.01%" if 0 < percent < 0.01 else f"{percent:.2f}%")
    else:
        change = "n/a" if diff else "0.00%"
    return f"| {label} | {before} | {after} | {sign}{value_text(metric, abs(diff))} | {change} |"


def render(base, pr, *, base_sha, revision, url, report_url):
    if not all(re.fullmatch(r"[a-f0-9]{40}", sha) for sha in (base_sha, revision)):
        raise ValueError("invalid report revision")
    if not all(RUN_URL.fullmatch(link) for link in (url, report_url)):
        raise ValueError("invalid report link")
    lines = ["## CI performance report", "",
             f"Base: `{base_sha[:12]}`, tested revision: `{revision[:12]}` | "
             f"[CI run]({url}) | [Full report and raw records]({report_url})", "",
             "Times are from Cargo's `--timings` report (rounded to 0.1 s). Dialect rows measure test "
             "compilation with CI's default features plus the selected dialect, excluding test execution. "
             "`-` means a measurement or matching baseline is unavailable.", ""]
    sections = {"Workspace checks": [], "Release builds": []}
    dialects = {}
    before = {(row["kind"], row["variant"]): row for row in base}
    after = {(row["kind"], row["variant"]): row for row in pr}
    for kind, variant in sorted(before.keys() | after.keys()):
        old, new = before.get((kind, variant), {}), after.get((kind, variant), {})
        section = sections["Workspace checks"]
        prefix = suffix = ""
        if kind == "release":
            section = sections["Release builds"]
            prefix = f"{variant}: "
        elif kind == "tests":
            dialect, signing = variant.split(".")
            section = dialects.setdefault(dialect, [])
            suffix = " (signing feature on)" if signing == "signed" else " (signing feature off)"
        elif kind == "firmware":
            section = dialects.setdefault("common", [])
        for metric, label in METRICS[kind].items():
            value = old.get("metrics", {}).get(metric)
            if old and new and not comparable(old, new):
                value = None
            section.append(metric_row(prefix + label + suffix, metric, value, new.get("metrics", {}).get(metric)))

    columns = ["| Metric | Base | PR | Difference | Change |", "|---|---:|---:|---:|---:|"]
    for heading, rows in sections.items():
        if rows:
            lines.extend([f"### {heading}", "", *columns, *rows, ""])
    if dialects:
        lines.extend(["### Dialects", ""])
    for dialect in sorted(dialects, key=lambda name: (name != "common", name)):
        lines.extend(["<details open>" if dialect == "common" else "<details>",
                      f"<summary><strong>{dialect}</strong></summary>", "",
                      *columns, *dialects[dialect], "", "</details>", ""])
    return "\n".join(lines)
