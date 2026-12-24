#!/usr/bin/env python3
"""Record Cargo's build timing and the sizes of its artifacts."""

import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path

SCHEMA = 3
KINDS = ("clippy", "docs", "release", "firmware")


def output(*command):
    return subprocess.check_output(command, text=True, timeout=10).strip()


def cargo_timing(path):
    # Stable Cargo exposes --timings as HTML. Use the summary's elapsed time,
    # not the sum of parallel compilation units or the rounded graph duration.
    report = path.read_text(encoding="utf-8")
    elapsed = re.search(r"<td>Total time:</td>\s*<td>([0-9]+(?:\.[0-9]+)?)s(?: \([^<]*\))?</td>", report)
    compiler = re.search(r"<td>rustc:</td>\s*<td>(rustc [^<]+)", report)
    if not elapsed and not compiler:
        raise ValueError(f"unrecognized Cargo timing report: {path}")
    # The compiler still identifies comparable artifacts if only the time is missing.
    return (round(float(elapsed[1]) * 1000) if elapsed else None,
            compiler[1].strip() if compiler else "")


def firmware_metrics(path):
    sections = {}
    ram = flash_end = 0
    # STM32F303RE memory regions from mavlink/examples/embedded/memory.x.
    flash_start = 0x08000000
    for line in output("readelf", "-W", "-S", "-l", path).splitlines():
        section = re.match(r"\s*\[\s*\d+\]\s+(\S+)\s+\S+\s+([\da-f]+)\s+\S+\s+([\da-f]+)\s+\S+\s+(\S+)", line)
        if section:
            name, address, size, flags = section.groups()
            if "A" in flags:
                address, size = int(address, 16), int(size, 16)
                sections[name] = size
                if 0x20000000 <= address < 0x20010000 or 0x10000000 <= address < 0x10004000:
                    ram += size
        fields = line.split()
        if fields and fields[0] == "LOAD":
            address, size = int(fields[3], 16), int(fields[4], 16)
            if size and flash_start <= address < 0x08080000:
                flash_end = max(flash_end, address + size)
    if not flash_end or ".text" not in sections:
        raise ValueError("unexpected embedded ELF layout")
    return {"text_bytes": sections[".text"], "rodata_bytes": sections.get(".rodata", 0),
            "flash_bytes": flash_end - flash_start, "ram_bytes": ram}


def generated_size(path):
    # Follow this rlib's dep-info, not stale OUT_DIRs. Cargo uses either
    # build/mavlink-<hash> or build/mavlink/<hash>; cross can remap the root.
    deps = path.with_suffix(".d").read_text(encoding="utf-8")
    match = re.search(r"/(build/mavlink[-/][0-9a-f]+/out)/common\.rs(?=\s|$)", deps)
    if not match:
        raise ValueError("missing generated common bindings in Cargo dep-info")
    out = path.parent / match[1]
    return sum((out / name).stat().st_size for name in ("common.rs", "mod.rs"))


def artifact_metrics(kind, path):
    if kind == "docs" and path.is_dir():
        return {"doc_bytes": sum(file.stat().st_size for file in path.rglob("*") if file.is_file())}
    if kind == "release" and path.is_file():
        metrics = {"rlib_bytes": path.stat().st_size}
        try:
            metrics["generated_bytes"] = generated_size(path)
        except (OSError, ValueError) as error:
            print(f"Generated code size unavailable: {error}", file=sys.stderr)
        return metrics
    if kind == "firmware":
        return firmware_metrics(path)
    raise ValueError(f"missing {kind} artifact: {path}")


def write_record(args):
    metrics = {}
    toolchain = ""
    try:
        elapsed, toolchain = cargo_timing(args.timings)
        if elapsed is not None:
            metrics["cargo_ms"] = elapsed
    except (OSError, ValueError) as error:
        print(f"Timing unavailable: {error}", file=sys.stderr)
    if args.path:
        try:
            metrics.update(artifact_metrics(args.kind, Path(args.path)))
        except (OSError, ValueError, subprocess.SubprocessError) as error:
            print(f"Artifact unavailable: {error}", file=sys.stderr)
    record = {
        "schema": SCHEMA,
        "revision": output("git", "rev-parse", "HEAD"),
        "attempt": int(os.getenv("GITHUB_RUN_ATTEMPT", "1")),
        "kind": args.kind,
        "variant": args.variant,
        "config": args.config,
        # Older runs fetched the definitions submodule during compilation. Only
        # timings, not output sizes, depend on this setup and runner parallelism.
        "timing_config": f"submodules-ready;cpus={os.cpu_count()}",
        "platform": [os.getenv("RUNNER_OS", sys.platform), os.getenv("RUNNER_ARCH", ""), os.getenv("ImageOS", "")],
        "toolchain": toolchain,
        "metrics": metrics,
    }
    args.output.write_text(json.dumps(record) + "\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kind", choices=KINDS)
    parser.add_argument("--variant", default="")
    parser.add_argument("--config", default="")
    parser.add_argument("--path", help="Optional artifact whose size to report")
    parser.add_argument("--timings", type=Path, default=Path("target/cargo-timings/cargo-timing.html"))
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    try:
        write_record(args)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"Could not record CI artifact: {error}", file=sys.stderr)


if __name__ == "__main__":
    main()
