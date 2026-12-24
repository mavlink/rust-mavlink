#!/usr/bin/env python3
"""Fetch measurements from GitHub Actions and update a PR's CI report."""

import io
import json
import os
from pathlib import Path
import re
from urllib.error import HTTPError
from urllib.parse import urlencode
from urllib.request import Request, urlopen
from zipfile import BadZipFile, ZipFile

from ci_report import METRICS, SECTIONS, render
from collector import KINDS, SCHEMA


WORKFLOW = ".github/workflows/test.yml"
MARKER = "<!-- mavlink-performance-report:1 -->"
STAMP = re.compile(re.escape(MARKER) + r"\n<!-- run:(\d+) attempt:(\d+) -->")
RECORD_LIMIT = 32_768
ARTIFACTS = {
    f"ci-metrics-{kind}" + (f"-{variant}" if variant else ""): (kind, variant)
    for builds in SECTIONS.values() for kind, variant in builds
}
SHA = re.compile(r"[a-f0-9]{40}")


class GitHub:
    def __init__(self):
        self.root = f"{os.environ['GITHUB_API_URL']}/repos/{os.environ['GITHUB_REPOSITORY']}"
        self.token = os.environ["GITHUB_TOKEN"]

    def request(self, path, *, method="GET", body=None, limit=10_000_000):
        headers = {"Accept": "application/vnd.github+json", "Content-Type": "application/json"}
        request = Request(self.root + path, headers=headers, method=method,
                          data=json.dumps(body).encode() if body is not None else None)
        # Artifact downloads redirect to signed storage URLs. Don't forward the token.
        request.add_unredirected_header("Authorization", f"Bearer {self.token}")
        with urlopen(request, timeout=30) as response:
            data = response.read(limit + 1)
        if len(data) > limit:
            raise ValueError("GitHub response exceeded the download limit")
        return data

    def get(self, path, **params):
        query = "?" + urlencode(params) if params else ""
        return json.loads(self.request(path + query))

    def pages(self, path, key=None, **params):
        for page in range(1, 21):
            result = self.get(path, per_page=100, page=page, **params)
            items = result[key] if key else result
            yield from items
            if len(items) < 100:
                return
        raise ValueError(f"Too many pages for {path}")

    def record(self, artifact):
        if artifact["size_in_bytes"] > RECORD_LIMIT:
            print("Skipping oversized CI record")
            return None
        try:
            data = self.request(f"/actions/artifacts/{int(artifact['id'])}/zip", limit=RECORD_LIMIT)
            # Never extract PR archives onto the publisher's filesystem.
            with ZipFile(io.BytesIO(data)) as archive:
                entry, = archive.infolist()
                if entry.filename != "record.json" or entry.file_size > RECORD_LIMIT:
                    raise ValueError("unexpected metrics archive contents")
                return json.loads(archive.read(entry))
        except HTTPError as error:
            if error.code not in (404, 410):
                raise
        except (BadZipFile, ValueError, RuntimeError, RecursionError) as error:
            print(f"Skipping invalid CI record {artifact['id']}: {error}")
        return None


def valid_artifact(data, revision):
    if not isinstance(data, dict) or data.get("schema") != SCHEMA or data.get("revision") != revision:
        return False
    kind, variant = data.get("kind"), data.get("variant")
    if kind not in KINDS or not isinstance(variant, str):
        return False
    if (kind, variant) not in ARTIFACTS.values():
        return False
    if not isinstance(data.get("timing_config", ""), str):
        return False
    if not all(isinstance(data.get(key), str) for key in ("toolchain", "config")):
        return False
    platform = data.get("platform")
    if not isinstance(platform, list) or len(platform) != 3 or not all(isinstance(s, str) for s in platform):
        return False
    metrics = data.get("metrics")
    if not isinstance(metrics, dict) or not metrics.keys() <= METRICS[kind].keys():
        return False
    return all(type(v) is int and 0 <= v <= 10**15 for v in metrics.values())


def collect_run(api, run, revision):
    path = f"/actions/runs/{int(run['id'])}"
    records = {}
    artifacts = [a for a in api.pages(f"{path}/artifacts", "artifacts")
                 if a["name"] in ARTIFACTS and not a["expired"]]
    if len(artifacts) > 256:
        raise ValueError("too many CI records")
    for artifact in artifacts:
        row = api.record(artifact)
        if not valid_artifact(row, revision):
            continue
        attempt = row.get("attempt")
        if type(attempt) is not int or not 1 <= attempt <= run["run_attempt"]:
            continue
        key = row["kind"], row["variant"]
        if key != ARTIFACTS[artifact["name"]]:
            continue
        if key in records:
            raise ValueError(f"duplicate CI record: {key}")
        records[key] = row
    return list(records.values())


def matches_pr(run, pr):
    head = pr["head"]
    return (pr["state"] == "open" and (head["repo"] or {}).get("id") == run["head_repository"]["id"]
            and head["ref"] == run["head_branch"] and run["head_sha"] in (head["sha"], pr["merge_commit_sha"])
            and isinstance(pr["merge_commit_sha"], str) and SHA.fullmatch(pr["merge_commit_sha"]))


def find_pr(api, run):
    candidates = run["pull_requests"]
    if not candidates:
        # Fork workflow runs can omit pull_requests. Find the PR by the run's head repository/ref.
        owner = run["head_repository"]["owner"]["login"]
        candidates = api.pages("/pulls", state="open", head=f"{owner}:{run['head_branch']}")
    pulls = (api.get(f"/pulls/{int(candidate['number'])}") for candidate in candidates)
    matches = [pr for pr in pulls if matches_pr(run, pr)]
    return matches[0] if len(matches) == 1 else None


def base_records(api, run, revision):
    path = f"/actions/workflows/{int(run['workflow_id'])}/runs"
    matches = api.get(path, head_sha=revision, event="push", status="success", per_page=5)["workflow_runs"]
    for candidate in matches:
        if (candidate["head_sha"] == revision and candidate["event"] == "push"
                and candidate["conclusion"] == "success"):
            records = collect_run(api, candidate, revision)
            if records:
                return candidate["id"], records
    return None, []


def publish(api, run, pr, report):
    attempt = (run["id"], run["run_attempt"])
    number = int(pr["number"])
    comments = api.pages(f"/issues/{number}/comments")
    existing = next((comment for comment in comments
                     if comment["user"]["login"] == "github-actions[bot]"
                     and STAMP.match(comment["body"] or "")), None)
    if existing and tuple(map(int, STAMP.match(existing["body"]).groups())) > attempt:
        return
    current = api.get(f"/pulls/{number}")
    if (not matches_pr(run, current) or current["merge_commit_sha"] != pr["merge_commit_sha"]
            or current["base"]["sha"] != pr["base"]["sha"]):
        print("PR changed while assembling the report; skipping comment")
        return
    body = f"{MARKER}\n<!-- run:{attempt[0]} attempt:{attempt[1]} -->\n{report}"
    if len(body.encode()) > 60_000:
        summary = "\n".join(report.splitlines()[:3])
        body = f"{MARKER}\n<!-- run:{attempt[0]} attempt:{attempt[1]} -->\n{summary}\n\nSee the full report in the publishing workflow."
    if not existing:
        api.request(f"/issues/{number}/comments", method="POST", body={"body": body})
    elif existing["body"] != body:
        api.request(f"/issues/comments/{int(existing['id'])}", method="PATCH", body={"body": body})


def main():
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())["workflow_run"]
    api = GitHub()
    run = api.get(f"/actions/runs/{int(event['id'])}")
    if (run["path"].split("@")[0] != WORKFLOW or run["event"] != "pull_request"
            or run["conclusion"] != "success" or run["run_attempt"] != event["run_attempt"]):
        return
    pr = find_pr(api, run)
    if pr is None:
        print("Source run does not uniquely match a current PR")
        return
    revision, base_sha = pr["merge_commit_sha"], pr["base"]["sha"]
    current = collect_run(api, run, revision)
    if not current:
        print("No measurements found for the current PR merge commit")
        return
    base_run, base = base_records(api, run, base_sha)
    report_url = f"{os.environ['GITHUB_SERVER_URL']}/{os.environ['GITHUB_REPOSITORY']}/actions/runs/{os.environ['GITHUB_RUN_ID']}"
    report = render(base, current, base_sha=base_sha, revision=revision, url=run["html_url"], report_url=report_url)
    records = {"base_run": base_run, "pr_run": run["id"], "base": base, "pr": current}
    (Path(os.environ["RUNNER_TEMP"]) / "records.json").write_text(json.dumps(records, indent=2) + "\n", encoding="utf-8")
    with Path(os.environ["GITHUB_STEP_SUMMARY"]).open("a", encoding="utf-8") as summary:
        summary.write(report)
    publish(api, run, pr, report)


if __name__ == "__main__":
    main()
