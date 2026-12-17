#!/usr/bin/env python3
"""Collect and write the full licence texts of third-party crates used by the
`jsonata` and `jsonatad` binaries for one target triple."""

import hashlib
import json
import os
import subprocess
import sys
from collections import defaultdict

BINARY_PACKAGES = ("jsonata-cli", "jsonatad")
LICENCE_PREFIXES = ("license", "copying", "notice")

# Crates whose upstream package contains no LICENSE*/COPYING*/NOTICE* file.
# Each entry must give the reason; the script refuses to run otherwise.
MISSING_LICENCE_FILES = {
    # Populated after inspecting the package directories for the locked tree.
}


def load_metadata(target: str):
    raw = subprocess.check_output(
        [
            "cargo",
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--filter-platform",
            target,
        ]
    )
    return json.loads(raw)


def dependency_package_ids(metadata):
    workspace = set(metadata["workspace_members"])
    names = {p["id"]: p["name"] for p in metadata["packages"]}
    roots = [
        p["id"]
        for p in metadata["packages"]
        if p["id"] in workspace and p["name"] in BINARY_PACKAGES
    ]
    if len(roots) != len(BINARY_PACKAGES):
        missing = [n for n in BINARY_PACKAGES if n not in {names.get(r) for r in roots}]
        raise SystemExit(f"missing binary packages: {missing}")
    resolve = metadata.get("resolve") or {}
    nodes = {n["id"]: n for n in resolve.get("nodes", [])}
    seen = set()
    stack = list(roots)
    while stack:
        pkg_id = stack.pop()
        if pkg_id in seen:
            continue
        seen.add(pkg_id)
        node = nodes.get(pkg_id)
        if not node:
            continue
        for dep in node.get("deps", []):
            kinds = dep.get("dep_kinds", [])
            # Normal dependencies only: kind is null for a normal dependency.
            if any(k.get("kind") is None for k in kinds):
                stack.append(dep["pkg"])
    return seen, workspace


def licence_files(package):
    manifest_dir = os.path.dirname(os.path.abspath(package["manifest_path"]))
    files = []
    try:
        entries = sorted(os.listdir(manifest_dir))
    except OSError:
        entries = []
    for name in entries:
        lower = name.lower()
        if not lower.startswith(LICENCE_PREFIXES):
            continue
        path = os.path.join(manifest_dir, name)
        if os.path.isfile(path):
            files.append((name, path))
    return manifest_dir, files


def collect(target):
    metadata = load_metadata(target)
    used_ids, workspace = dependency_package_ids(metadata)
    packages = {p["id"]: p for p in metadata["packages"]}
    third_party = [
        packages[pkg_id]
        for pkg_id in used_ids
        if pkg_id in packages and pkg_id not in workspace
    ]
    third_party.sort(key=lambda p: (p["name"], p["version"]))
    missing = []
    package_files = {}
    for package in third_party:
        manifest_dir, files = licence_files(package)
        if not files:
            key = (package["name"], package["version"])
            reason = MISSING_LICENCE_FILES.get(key) or MISSING_LICENCE_FILES.get(package["name"])
            if reason is None:
                missing.append(
                    f"{package['name']} {package['version']} (license={package.get('license')!r}, dir={manifest_dir})"
                )
            package_files[package["id"]] = []
            continue
        package_files[package["id"]] = files
    if missing:
        print(
            "error: no LICENSE*/COPYING*/NOTICE* file found for: "
            + ", ".join(missing)
            + "\nadd an explicit reason to MISSING_LICENCE_FILES in packaging/third_party_licenses.py",
            file=sys.stderr,
        )
        raise SystemExit(1)
    return third_party, package_files


def write_notices(target, output):
    third_party, package_files = collect(target)
    groups = {}
    order = []
    package_summary = []
    for package in third_party:
        label = f"{package['name']} {package['version']}"
        files = package_files[package["id"]]
        names = ", ".join(name for name, _ in files)
        package_summary.append(
            f"{label}: {package.get('license') or 'UNKNOWN'} [{names}]"
        )
        for name, path in files:
            try:
                with open(path, "rb") as fh:
                    data = fh.read()
            except OSError as err:
                print(f"error: cannot read {path}: {err}", file=sys.stderr)
                raise SystemExit(1)
            digest = hashlib.sha256(data).hexdigest()
            if digest not in groups:
                groups[digest] = (data, [])
                order.append(digest)
            groups[digest][1].append(f"{label} ({name})")

    lines = []
    lines.append("Third-party dependency licence notices")
    lines.append("")
    lines.append(f"Target: {target}")
    lines.append(f"Third-party crates in dependency tree: {len(third_party)}")
    lines.append("")
    lines.append("Packages and declared licences:")
    lines.extend("  " + line for line in package_summary)
    lines.append("")
    lines.append("Full licence texts (identical texts grouped):")
    lines.append("")
    for index, digest in enumerate(order, 1):
        data, used_by = groups[digest]
        lines.append(f"=== Licence text {index} ===")
        lines.append("Used by: " + "; ".join(used_by))
        lines.append("-----")
        text = data.decode("utf-8", errors="replace")
        lines.append(text.rstrip("\n"))
        lines.append("")
    with open(output, "w", encoding="utf-8") as fh:
        fh.write("\n".join(lines) + "\n")
    print(
        f"wrote {output}: target={target} packages={len(third_party)} "
        f"files={sum(len(v) for v in package_files.values())} "
        f"unique_texts={len(order)}"
    )


def main():
    if len(sys.argv) != 3:
        print("usage: third_party_licenses.py TARGET OUTPUT", file=sys.stderr)
        return 2
    write_notices(sys.argv[1], sys.argv[2])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
