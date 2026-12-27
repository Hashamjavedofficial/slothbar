#!/usr/bin/env python3
"""Collect the licence texts of every crate in a build, as their licences require.

    python3 packaging/licenses.py x86_64-unknown-linux-gnu licenses.txt
"""
import json
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
NAMES = ("license", "licence", "copying", "notice", "unlicense", "ofl", "copyright")


def crates(target):
    """The crates that the application and the command line tool link to on `target`."""
    metadata = json.loads(
        subprocess.run(
            ["cargo", "metadata", "--format-version=1", "--locked", "--filter-platform", target],
            cwd=ROOT, check=True, stdout=subprocess.PIPE,
        ).stdout
    )
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    waiting = [key for key, package in packages.items() if package["name"] in ("slothbar", "slothbar-cli")]
    seen = set()
    while waiting:
        key = waiting.pop()
        if key in seen:
            continue
        seen.add(key)
        for dependency in nodes[key]["deps"]:
            # Build scripts and tests do not end up in the program.
            if any(kind["kind"] is None for kind in dependency["dep_kinds"]):
                waiting.append(dependency["pkg"])
    return sorted(
        (packages[key] for key in seen if packages[key]["source"]),
        key=lambda package: (package["name"], package["version"]),
    )


def texts(package):
    folder = pathlib.Path(package["manifest_path"]).parent
    files = [
        path for path in sorted(folder.rglob("*"))
        if path.is_file()
        and path.name.lower().startswith(NAMES)
        and path.suffix.lower() not in (".rs", ".py", ".toml", ".json", ".html")
        and len(path.relative_to(folder).parts) <= 3
    ]
    return [path.read_text(encoding="utf-8", errors="replace").strip() for path in files]


def collect(target):
    # Crates often share a text, so print each text once with the crates that use it.
    users, missing = {}, []
    for package in crates(target):
        name = f"{package['name']} {package['version']}"
        found = texts(package)
        for text in found:
            users.setdefault(text, []).append(name)
        if not found:
            missing.append(f"{name}: {package['license']}, {package['repository']}")
    font = (ROOT / "assets/fonts/OFL.txt").read_text(encoding="utf-8").strip()
    users.setdefault(font, []).append("IBM Plex fonts")
    parts = ["SlothBar includes the software below. SlothBar's own licence is in the LICENSE file."]
    if missing:
        parts.append("These packages name a licence but do not include its text:\n\n" + "\n".join(missing))
    for text, names in sorted(users.items(), key=lambda entry: entry[1]):
        parts.append("Used by " + ", ".join(dict.fromkeys(names)) + "\n\n" + text)
    return ("\n\n" + "=" * 80 + "\n\n").join(parts) + "\n"


if __name__ == "__main__":
    pathlib.Path(sys.argv[2]).write_text(collect(sys.argv[1]), encoding="utf-8", newline="\n")
