#!/usr/bin/env python3
"""Make the package that is uploaded to the Microsoft Store. It needs the Windows SDK.

    cargo build --release --locked
    python scripts/brand/build.py        # the icons
    python packaging/windows/store.py

The package goes to target/store/. The Store signs it, so it cannot be installed as it is.
See docs/PACKAGING.md.
"""
import argparse
import os
import pathlib
import re
import shutil
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import licenses  # noqa: E402
from package import ROOT, Build, copy, fail, fill, need, run, write  # noqa: E402

# From Partner Center, Product management > Product identity. They are public. Until the name is
# reserved there, these values make a package that is only for testing.
IDENTITY = {"name": "SlothBar.Test", "publisher": "CN=SlothBar Test", "owner": "SlothBar contributors"}


def store_version(numbers):
    """The Store wants four numbers. The first cannot be 0, and the last must be. So the first is
    one higher than SlothBar's own, which keeps every version above the one before it."""
    major, minor, patch = map(int, numbers.split("."))
    return f"{major + 1}.{minor}.{patch}.0"


def tool(name):
    """A program from the newest Windows SDK."""
    kits = pathlib.Path(os.environ.get("ProgramFiles(x86)", "/")) / "Windows Kits/10/bin"
    order = lambda path: tuple(map(int, re.findall(r"\d+", path.parent.parent.name)))
    found = sorted(kits.glob(f"10.*/x64/{name}.exe"), key=order)
    return found[-1] if found else fail(f"{name} is missing. Install the Windows SDK")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--icons", type=pathlib.Path, default=ROOT / "assets/brand", help="folder with the icons")
    parser.add_argument("--out", type=pathlib.Path, default=ROOT / "target/store", help="folder for the package")
    arguments = parser.parse_args()
    arguments.target = None
    build = Build(arguments)
    target = build.targets[0]
    if not target.startswith("x86_64-pc-windows"):
        fail("the Store package is made on Windows x64")
    icons = build.icons / "store"
    need(icons / "StoreLogo.scale-100.png", "Run python scripts/brand/build.py to create the icons.")

    with tempfile.TemporaryDirectory() as work:
        work = pathlib.Path(work).resolve()
        source = work / "source"
        # No slothbar-traffic-helper: the Store accepts no program that asks for administrator rights.
        for name in ("slothbar", "slothbar-cli"):
            copy(build.binary(name, target), source / f"{name}.exe", 0o755)
        copy(ROOT / "LICENSE", source / "LICENSE.txt")
        write(source / "THIRD-PARTY-LICENSES.txt", licenses.collect(target))
        shutil.copytree(icons, source / "icons")
        manifest = source / "AppxManifest.xml"
        write(manifest, fill("windows/AppxManifest.xml", version=store_version(build.numbers), **IDENTITY))

        # The index tells Windows which icon fits which size.
        index = work / "index.xml"
        run(tool("makepri"), "createconfig", "/cf", index, "/dq", "en-US", "/o")
        # Without this section, all sizes stay in one index. It would split them for separate downloads.
        write(index, re.sub(r"<packaging>.*?</packaging>", "", index.read_text(encoding="utf-8-sig"), flags=re.S))
        run(tool("makepri"), "new", "/pr", source, "/cf", index, "/mn", manifest,
            "/of", source / "resources.pri", "/o")
        if list(source.glob("resources.*.pri")):
            fail("the icons are spread over several indexes")
        package = build.package(f"SlothBar-{build.version}-windows-x64-store.msix")
        run(tool("makeappx"), "pack", "/d", source, "/p", package, "/o")
    print(package)


if __name__ == "__main__":
    main()
