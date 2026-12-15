#!/usr/bin/env python3
"""Create and Ed25519-sign the immutable nginiz-ed update manifest."""

import argparse
import hashlib
import json
import os
import subprocess
from pathlib import Path


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--output-dir", required=True)
    parser.add_argument("--channel", required=True, choices=["dev", "stable"])
    parser.add_argument("--version", required=True)
    parser.add_argument("--build-number", required=True, type=int)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--installer", required=True)
    parser.add_argument(
        "--signing-key",
        default=os.environ.get(
            "NGINIZ_SIGNING_KEY", os.path.expanduser("~/.config/nginiz-release/ed25519.key.pem")
        ),
    )
    args = parser.parse_args()

    installer = Path(args.installer)
    if not installer.is_file():
        raise SystemExit(f"installer not found: {installer}")
    if args.build_number <= 0:
        raise SystemExit("build number must be positive")

    digest = hashlib.sha256()
    with installer.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)

    manifest = {
        "schema": 1,
        "channel": args.channel,
        "version": args.version,
        "build_number": args.build_number,
        "tag": args.tag,
        "commit": args.commit,
        "asset": {
            "name": installer.name,
            "size": installer.stat().st_size,
            "sha256": digest.hexdigest(),
        },
    }
    output_dir = Path(args.output_dir)
    output_dir.mkdir(parents=True, exist_ok=True)
    manifest_path = output_dir / "nginiz-update.json"
    signature_path = output_dir / "nginiz-update.json.sig"
    encoded = (json.dumps(manifest, sort_keys=True, separators=(",", ":")) + "\n").encode("utf-8")
    manifest_path.write_bytes(encoded)
    subprocess.run(
        [
            "openssl",
            "pkeyutl",
            "-sign",
            "-rawin",
            "-inkey",
            args.signing_key,
            "-in",
            str(manifest_path),
            "-out",
            str(signature_path),
        ],
        check=True,
    )
    if signature_path.stat().st_size != 64:
        raise SystemExit("unexpected Ed25519 signature size")
    print(manifest_path)
    print(signature_path)


if __name__ == "__main__":
    main()
