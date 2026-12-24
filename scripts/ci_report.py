"""Format CI measurements for the PR comment and Actions summary."""

import re

RUN_URL = re.compile(r"https://github\.com/[\w.-]+/[\w.-]+/actions/runs/\d+", re.ASCII)

SECTIONS = {
    "Workspace checks (all features, all dialects)": (("clippy", ""), ("docs", "")),
    "Release builds (all compatible features, `common` dialect only)": (("release", "std"), ("release", "embedded")),
    "Embedded example (all compatible features, `common` dialect only)": (("firmware", ""),),
}

METRICS = {
    "clippy": {"cargo_ms": "Clippy check time"},
    "docs": {"cargo_ms": "Documentation build time", "doc_bytes": "Documentation output size"},
    "release": {
        "cargo_ms": "Build time",
        "rlib_bytes": "Library size",
        "generated_bytes": "Generated code size",
    },
    "firmware": {
        "cargo_ms": "Build time",
        "text_bytes": "Firmware code (`.text`)",
        "rodata_bytes": "Firmware constants (`.rodata`)",
        "flash_bytes": "Firmware flash image span",
        "ram_bytes": "Firmware static RAM",
    },
}


def comparable(base, pr, metric):
    if metric == "cargo_ms" and base.get("timing_config") != pr.get("timing_config"):
        return False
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


def metric_row(label, metric, base, pr, *, compare=True):
    before, after = value_text(metric, base), value_text(metric, pr)
    if base is None or pr is None:
        return f"| {label} | {before} | {after} | - | - |"
    if not compare:
        return f"| {label} | {before} | {after} | n/c | n/c |"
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
             "Times are from Cargo's `--timings` report (rounded to 0.1 s) and may vary with runner load. "
             "`-` means missing data; `n/c` means the measurements aren't comparable.", ""]
    before = {(row["kind"], row["variant"]): row for row in base}
    after = {(row["kind"], row["variant"]): row for row in pr}
    columns = ["| Metric | Base | PR | Difference | Change |", "|---|---:|---:|---:|---:|"]
    for heading, builds in SECTIONS.items():
        lines.extend([f"### {heading}", "", *columns])
        for kind, variant in builds:
            old, new = before.get((kind, variant), {}), after.get((kind, variant), {})
            suffix = f" (`{variant}`)" if variant else ""
            for metric, label in METRICS[kind].items():
                previous = old.get("metrics", {}).get(metric)
                current = new.get("metrics", {}).get(metric)
                lines.append(metric_row(label + suffix, metric, previous, current,
                                        compare=comparable(old, new, metric)))
        lines.append("")
    return "\n".join(lines)
