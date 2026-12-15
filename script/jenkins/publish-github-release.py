#!/usr/bin/env python3
"""Publish immutable, signed Nginized assets to GitHub Releases.

The release is created as a draft, all assets are uploaded and verified, and
only then made public. A published release is never modified in place.
"""

import argparse
import http.client
import json
import os
import ssl
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("version")
    parser.add_argument("dist_dir", nargs="?", default="dist")
    args = parser.parse_args()

    channel = os.environ.get("NGINIZ_CHANNEL", "dev")
    if channel not in ("dev", "stable"):
        raise SystemExit("NGINIZ_CHANNEL must be dev or stable")
    repo = os.environ.get("GITHUB_REPOSITORY", "Ethan-Fung/nginiz-ed")
    default_tag = ("nginiz-dev-v" if channel == "dev" else "nginiz-stable-v") + args.version
    tag = os.environ.get("NGINIZ_TAG", default_tag)
    prerelease = channel == "dev"
    dist = Path(args.dist_dir)
    if not dist.is_dir():
        raise SystemExit(f"dist directory not found: {dist}")
    files = sorted(path for path in dist.iterdir() if path.is_file())
    required = {"nginiz-update.json", "nginiz-update.json.sig"}
    if not required.issubset({path.name for path in files}):
        raise SystemExit("dist is missing signed update metadata")
    if any(path.name == "SHA256SUMS" for path in files):
        raise SystemExit("unexpected generic SHA256SUMS in dist")

    if os.environ.get("DRY_RUN") == "1":
        print(f"[dry-run] publish release {tag} in {repo} as draft then {'prerelease' if prerelease else 'latest stable'}")
        for path in files:
            print(f"  {path.name} ({path.stat().st_size} bytes)")
        return

    token = os.environ.get("GITHUB_TOKEN")
    if not token:
        raise SystemExit("GITHUB_TOKEN is required")
    commit = os.environ.get("GITHUB_TARGET_COMMIT", "")
    if not commit:
        raise SystemExit("GITHUB_TARGET_COMMIT is required")
    api = f"https://api.github.com/repos/{repo}"
    headers = {
        "Authorization": f"Bearer {token}",
        "Accept": "application/vnd.github+json",
        "X-GitHub-Api-Version": "2022-11-28",
        "User-Agent": "nginiz-ed-jenkins-release",
    }

    def request(method: str, url: str, payload=None, raw=None):
        data = None
        req_headers = dict(headers)
        if payload is not None:
            data = json.dumps(payload).encode("utf-8")
            req_headers["Content-Type"] = "application/json"
        elif raw is not None:
            data = raw
            req_headers["Content-Type"] = "application/octet-stream"
        req = urllib.request.Request(url, data=data, headers=req_headers, method=method)
        with urllib.request.urlopen(req, timeout=300) as response:
            body = response.read()
            return json.loads(body) if body else None

    existing = None
    try:
        existing = request("GET", f"{api}/releases/tags/{urllib.parse.quote(tag)}")
    except urllib.error.HTTPError as error:
        if error.code != 404:
            raise
    if existing is not None:
        if not existing.get("draft"):
            raise SystemExit(f"release {tag} is already published; published releases are immutable")
        release = existing
    else:
        notes = (
            f"Automated {channel} build of Nginized from `nginiz-ed-dev` at `{commit}`."
            if channel == "dev"
            else f"Automated stable build of Nginized from `main` at `{commit}`."
        )
        if os.environ.get("BUILD_URL"):
            notes += f"\n\nJenkins: {os.environ['BUILD_URL']}"
        release = request(
            "POST",
            f"{api}/releases",
            {
                "tag_name": tag,
                "target_commitish": commit,
                "name": f"Nginized {args.version} ({'dev' if channel == 'dev' else 'stable'})",
                "body": notes,
                "draft": True,
                "prerelease": prerelease,
            },
        )
        print(f"Created draft release {tag}")

    release_id = release["id"]
    for asset in request("GET", f"{api}/releases/{release_id}").get("assets", []):
        request("DELETE", f"{api}/releases/assets/{asset['id']}")

    expected = {path.name: path.stat().st_size for path in files}
    upload_base = release.get("upload_url", "").split("{", 1)[0]
    if not upload_base:
        upload_base = f"{api}/releases/{release_id}/assets"
    for path in files:
        print(f"Uploading {path.name}")
        upload_url = f"{upload_base}?name={urllib.parse.quote(path.name)}"
        uploaded = request("POST", upload_url, raw=path.read_bytes())
        if uploaded.get("name") != path.name or uploaded.get("size") != expected[path.name]:
            raise SystemExit(f"uploaded asset verification failed for {path.name}")

    verified = request("GET", f"{api}/releases/{release_id}")
    actual = {asset["name"]: asset["size"] for asset in verified.get("assets", [])}
    if actual != expected:
        raise SystemExit(f"release asset verification mismatch: expected {expected}, got {actual}")

    published = request(
        "PATCH",
        f"{api}/releases/{release_id}",
        {
            "draft": False,
            "prerelease": prerelease,
            "make_latest": "true" if channel == "stable" else "false",
        },
    )
    print(f"Published: {published.get('html_url', tag)}")


if __name__ == "__main__":
    for attempt in range(4):
        try:
            main()
            break
        except (
            urllib.error.URLError,
            http.client.HTTPException,
            ConnectionError,
            TimeoutError,
            ssl.SSLError,
        ) as error:
            if attempt == 3:
                print(f"ERROR: {error}", file=sys.stderr)
                raise
            delay = 5 * (attempt + 1)
            print(f"Transient GitHub error: {error}; retrying in {delay}s", flush=True)
            time.sleep(delay)
        except Exception as error:
            print(f"ERROR: {error}", file=sys.stderr)
            raise
