#!/usr/bin/env bash
# Checks that the workspace is ready to release VERSION: every crate has
# that version, the crates depend on each other at that version, and
# CHANGELOG.md has an entry for it.
#
# Usage: scripts/release-check.sh 0.1.0

set -euo pipefail

VERSION="${1:?usage: $0 <version>}"
cd "$(dirname "$0")/.."

METADATA="$(cargo metadata --no-deps --format-version 1)" python3 - "$VERSION" <<'PY'
import json, os, sys

version = sys.argv[1]
packages = json.loads(os.environ["METADATA"])["packages"]
names = {package["name"] for package in packages}
problems = []
for package in packages:
    name = package["name"]
    if package["version"] != version:
        problems.append(f"{name} is {package['version']}")
    for dependency in package["dependencies"]:
        if dependency["name"] in names and dependency["req"] != f"^{version}":
            problems.append(f"{name} requires {dependency['name']} {dependency['req']}")
for problem in dict.fromkeys(problems):
    print(f"error: {problem}; expected {version}", file=sys.stderr)
sys.exit(1 if problems else 0)
PY

if ! tr -d '\r' < CHANGELOG.md | grep -qx "## \[$VERSION\]"; then
    echo "error: CHANGELOG.md has no \"## [$VERSION]\" entry" >&2
    exit 1
fi

echo "Ready to release $VERSION"
