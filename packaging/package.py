#!/usr/bin/env python3
"""Turn release binaries into packages for the system this runs on.

    cargo build --release --locked
    python3 scripts/brand/build.py        # the icons
    python3 packaging/package.py

The packages and their checksums go to dist/. See docs/PACKAGING.md for the tools it needs.
"""
import argparse
import datetime
import hashlib
import os
import pathlib
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
import urllib.request
import zipfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(HERE))
import licenses  # noqa: E402

MAINTAINER = "Hashamjavedofficial <29484440+Hashamjavedofficial@users.noreply.github.com>"
SUMMARY = "Desktop monitor for processor, memory and network"
HOMEPAGE = "https://github.com/Hashamjavedofficial/slothbar"
APP_ID = "io.github.hashamjavedofficial.SlothBar"
MACOS_MINIMUM = "11.0"

# The program loads these itself while it starts, so package tools cannot see that it needs them.
# Each entry gives the Debian packages and the library that RPM distributions look up.
RUNTIME_LIBRARIES = [
    ("libegl1", "libEGL.so.1"),
    ("libgl1", "libGL.so.1"),
    ("libwayland-client0", "libwayland-client.so.0"),
    ("libwayland-egl1", "libwayland-egl.so.1"),
    ("libx11-6", "libX11.so.6"),
    ("libx11-xcb1", "libX11-xcb.so.1"),
    ("libxcursor1", "libXcursor.so.1"),
    ("libxi6", "libXi.so.6"),
    ("libxkbcommon0", "libxkbcommon.so.0"),
    ("libxkbcommon-x11-0", "libxkbcommon-x11.so.0"),
]
# An AppImage brings these along, because a basic desktop may lack them. Graphics and window
# system libraries must match the computer, so they always come from there.
BUNDLED_LIBRARIES = ["libxkbcommon.so.0", "libxkbcommon-x11.so.0", "libxcb-xkb.so.1"]

# The part of an AppImage that mounts and starts it.
APPIMAGE_RUNTIME = "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-{arch}"
APPIMAGE_RUNTIME_SHA256 = {
    "x86_64": "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d",
    "aarch64": "00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444",
}

# Starts the program under its own name, which process lists show. A link to the AppImage that is
# called slothbar-cli runs the command line tool.
APP_RUN = """#!/bin/sh
here=${APPDIR:-$(dirname "$(readlink -f "$0")")}
case "${ARGV0##*/}" in
slothbar-cli) exec "$here/usr/bin/slothbar-cli" "$@" ;;
*) exec "$here/usr/bin/slothbar" "$@" ;;
esac
"""

UNSIGNED_WINDOWS = """SlothBar {version} for Windows

This copy is not signed. Windows may warn you that it does not know the publisher. Compare the
download's SHA-256 checksum with the one on the release page before you continue.

Start slothbar.exe. Nothing is installed. Settings and usage history are kept in
%LOCALAPPDATA%\\SlothBar, also when you delete this folder. slothbar-cli.exe is the command line
tool. If you turned on starting at sign-in, turn it off in the settings before you delete or move
this folder.

{homepage}
"""


def run(*command, **options):
    print("+", *command, flush=True)
    return subprocess.run([str(part) for part in command], check=True, **options)


def output(*command):
    return subprocess.run([str(part) for part in command], check=True, stdout=subprocess.PIPE, text=True).stdout


def fail(message):
    sys.exit(f"error: {message}")


def need(path, hint):
    if not path.is_file():
        fail(f"{path} is missing. {hint}")
    return path


def copy(source, target, mode=0o644):
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, target)
    target.chmod(mode)


def write(target, text, mode=0o644):
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(text, encoding="utf-8", newline="\n")
    target.chmod(mode)


def fill(template, **values):
    text = (HERE / template).read_text(encoding="utf-8")
    for name, value in values.items():
        text = text.replace(f"@{name.upper()}@", value)
    left = re.search(r"@[A-Z]+@", text)
    if left:
        fail(f"{template} has no value for {left[0]}")
    return text


class Build:
    """What is being packaged, and from where."""

    def __init__(self, arguments):
        # Python 3.10 on the oldest supported Ubuntu has no TOML reader.
        manifest = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
        self.version = re.search(r'^\[workspace\.package\]\n(?:[^\[].*\n)*?version = "([^"]+)"', manifest, re.M)[1]
        self.numbers = re.match(r"\d+\.\d+\.\d+", self.version)[0]
        self.targets = arguments.target or [re.search(r"host: (\S+)", output("rustc", "-vV"))[1]]
        self.icons = arguments.icons.resolve()
        self.out = arguments.out.resolve()
        self.out.mkdir(parents=True, exist_ok=True)
        # The commit's time, so that the same commit gives the same package.
        self.time = int(os.environ.get("SOURCE_DATE_EPOCH") or output("git", "-C", ROOT, "log", "-1", "--format=%ct"))
        os.environ["SOURCE_DATE_EPOCH"] = str(self.time)
        self.date = datetime.datetime.fromtimestamp(self.time, datetime.timezone.utc)
        self.made = []

    def binary(self, name, target):
        suffix = ".exe" if "windows" in target else ""
        candidates = [ROOT / "target" / target / "release" / (name + suffix), ROOT / "target/release" / (name + suffix)]
        found = next((path for path in candidates if path.is_file()), None)
        return found or fail(f"{name} for {target} is missing. Run cargo build --release --locked --target {target}")

    def icon(self, name):
        return need(self.icons / name, "Run python3 scripts/brand/build.py to create the icons.")

    def package(self, name):
        """The path for a finished package."""
        path = self.out / name
        path.unlink(missing_ok=True)
        self.made.append(path)
        return path

    def same_time(self, folder):
        for path in [folder, *folder.rglob("*")]:
            os.utime(path, (self.time, self.time), follow_symlinks=False)


# Linux


def linux(build, work):
    if len(build.targets) != 1:
        fail("package one Linux target at a time")
    target = build.targets[0]
    arch = target.split("-")[0]
    tree = work / "tree"
    app, cli = build.binary("slothbar", target), build.binary("slothbar-cli", target)
    copy(app, tree / "usr/bin/slothbar", 0o755)
    copy(cli, tree / "usr/bin/slothbar-cli", 0o755)
    copy(HERE / "linux/slothbar.desktop", tree / "usr/share/applications/slothbar.desktop")
    metainfo = f"linux/{APP_ID}.metainfo.xml"
    # AppStream knows development versions by a tilde.
    write(tree / f"usr/share/metainfo/{APP_ID}.metainfo.xml",
          fill(metainfo, version=build.version.replace("-", "~"), date=f"{build.date:%Y-%m-%d}"))
    copy(build.icon("linux.png"), tree / "usr/share/icons/hicolor/512x512/apps/slothbar.png")
    copy(build.icon("app-icon.svg"), tree / "usr/share/icons/hicolor/scalable/apps/slothbar.svg")
    third_party = work / "THIRD-PARTY-LICENSES.txt"
    write(third_party, licenses.collect(target))

    glibc = max(
        (tuple(map(int, found.split("."))) for path in (app, cli)
         for found in re.findall(r"GLIBC_(\d+\.\d+)", output("objdump", "-T", path))),
    )
    glibc = ".".join(map(str, glibc))
    print(f"The binaries need glibc {glibc} or later.")
    deb(build, work, tree, third_party, arch, glibc)
    rpm(build, work, tree, third_party, arch)
    appimage(build, work, tree, third_party, arch)


def deb(build, work, tree, third_party, arch, glibc):
    arch = {"x86_64": "amd64", "aarch64": "arm64"}[arch]
    version = build.version.replace("-", "~")
    root = work / "deb"
    shutil.copytree(tree, root)
    # Debian keeps the licence in a file with this name.
    copy(ROOT / "LICENSE", root / "usr/share/doc/slothbar/copyright")
    copy(third_party, root / "usr/share/doc/slothbar/THIRD-PARTY-LICENSES.txt")
    files = sorted(path for path in root.rglob("*") if path.is_file())
    size = sum(path.stat().st_size for path in files) // 1024
    sums = "".join(f"{hashlib.md5(path.read_bytes()).hexdigest()}  {path.relative_to(root)}\n" for path in files)
    depends = ", ".join([f"libc6 (>= {glibc})", "libgcc-s1", *(package for package, _ in RUNTIME_LIBRARIES)])
    write(root / "DEBIAN/md5sums", sums)
    write(root / "DEBIAN/control", f"""Package: slothbar
Version: {version}
Architecture: {arch}
Maintainer: {MAINTAINER}
Installed-Size: {size}
Depends: {depends}
Section: utils
Priority: optional
Homepage: {HOMEPAGE}
Description: {SUMMARY}
 SlothBar shows what the processor, memory and network are doing, and which
 applications are responsible. It keeps its data on the computer.
""")
    folders(root)
    build.same_time(root)
    run("dpkg-deb", "--root-owner-group", "-Zxz", "--build", root,
        build.package(f"slothbar_{version}_{arch}-unsigned.deb"))


def rpm(build, work, tree, third_party, arch):
    root, top = work / "rpm-tree", work / "rpm"
    shutil.copytree(tree, root)
    copy(ROOT / "LICENSE", root / "usr/share/licenses/slothbar/LICENSE")
    copy(third_party, root / "usr/share/licenses/slothbar/THIRD-PARTY-LICENSES.txt")
    folders(root)
    build.same_time(root)
    requires = "\n".join(f"Requires: {library}()(64bit)" for _, library in RUNTIME_LIBRARIES)
    version = build.version.replace("-", "~")
    spec = work / "slothbar.spec"
    write(spec, f"""%global debug_package %{{nil}}
%global _build_id_links none
%global __os_install_post %{{nil}}
Name: slothbar
Version: {version}
Release: 1
Summary: {SUMMARY}
License: Apache-2.0
URL: {HOMEPAGE}
{requires}

%description
SlothBar shows what the processor, memory and network are doing, and which
applications are responsible. It keeps its data on the computer.

%install
cp -a {root}/. %{{buildroot}}/

%files
%license /usr/share/licenses/slothbar
/usr/bin/slothbar
/usr/bin/slothbar-cli
/usr/share/applications/slothbar.desktop
/usr/share/icons/hicolor/512x512/apps/slothbar.png
/usr/share/icons/hicolor/scalable/apps/slothbar.svg
/usr/share/metainfo/{APP_ID}.metainfo.xml
""")
    run("rpmbuild", "-bb", "--quiet", "--target", f"{arch}-linux", "--define", f"_topdir {top}",
        "--define", "use_source_date_epoch_as_buildtime 1", "--define", "clamp_mtime_to_source_date_epoch 1",
        "--define", "_buildhost localhost", spec)
    made = next((top / "RPMS").rglob("*.rpm"))
    shutil.move(made, build.package(f"slothbar-{version}-1.{arch}-unsigned.rpm"))


def appimage(build, work, tree, third_party, arch):
    root = work / "SlothBar.AppDir"
    shutil.copytree(tree, root)
    copy(ROOT / "LICENSE", root / "usr/share/licenses/slothbar/LICENSE")
    copy(third_party, root / "usr/share/licenses/slothbar/THIRD-PARTY-LICENSES.txt")
    write(root / "AppRun", APP_RUN, 0o755)
    (root / "slothbar.desktop").symlink_to("usr/share/applications/slothbar.desktop")
    copy(build.icon("linux.png"), root / "slothbar.png")
    (root / ".DirIcon").symlink_to("slothbar.png")

    cache = output("/sbin/ldconfig", "-p")
    machine = {"x86_64": "x86-64", "aarch64": "AArch64"}[arch]
    for name in BUNDLED_LIBRARIES:
        found = re.search(rf"^\s*{re.escape(name)} \([^)]*{machine}[^)]*\) => (\S+)$", cache, re.M)
        if not found:
            fail(f"{name} is not installed, and the AppImage includes it")
        source = pathlib.Path(found[1]).resolve()
        copy(source, root / "usr/lib" / name)
        run("patchelf", "--set-rpath", "$ORIGIN", root / "usr/lib" / name)
        owner = output("dpkg", "-S", source).split(":")[0]
        copy(pathlib.Path("/usr/share/doc") / owner / "copyright", root / "usr/share/licenses" / owner / "copyright")
    # A search path in the program itself reaches no other program, unlike LD_LIBRARY_PATH.
    run("patchelf", "--set-rpath", "$ORIGIN/../lib", root / "usr/bin/slothbar")
    folders(root)

    image = work / "image.squashfs"
    run("mksquashfs", root, image, "-root-owned", "-noappend", "-comp", "zstd", "-quiet", "-no-progress")
    package = build.package(f"SlothBar-{build.version}-linux-{arch}-unsigned.AppImage")
    package.write_bytes(appimage_runtime(arch) + image.read_bytes())
    package.chmod(0o755)


def appimage_runtime(arch):
    cached = ROOT / "target" / f"appimage-runtime-{arch}"
    if not cached.is_file():
        with urllib.request.urlopen(APPIMAGE_RUNTIME.format(arch=arch), timeout=60) as reply:
            cached.write_bytes(reply.read())
    data = cached.read_bytes()
    if hashlib.sha256(data).hexdigest() != APPIMAGE_RUNTIME_SHA256[arch]:
        cached.unlink()
        fail("the AppImage runtime does not match its checksum")
    return data


def folders(root):
    """The builder's file mask must not reach the package."""
    for path in [root, *root.rglob("*")]:
        if path.is_dir() and not path.is_symlink():
            path.chmod(0o755)


# macOS


def macos(build, work):
    volume = work / "volume"
    contents = volume / "SlothBar.app/Contents"
    for name in ("slothbar", "slothbar-cli"):
        binaries = [build.binary(name, target) for target in build.targets]
        (contents / "MacOS").mkdir(parents=True, exist_ok=True)
        run("lipo", "-create", "-output", contents / "MacOS" / name, *binaries)
        (contents / "MacOS" / name).chmod(0o755)
    write(contents / "Info.plist", bundle_information(build))
    write(contents / "PkgInfo", "APPL????")
    copy(build.icon("macos.icns"), contents / "Resources/SlothBar.icns")
    copy(ROOT / "LICENSE", contents / "Resources/LICENSE.txt")
    write(contents / "Resources/THIRD-PARTY-LICENSES.txt", licenses.collect(build.targets[0]))
    # Apple silicon refuses to run a program without any signature. This one names nobody, so
    # macOS still treats the application as coming from an unknown developer.
    app = volume / "SlothBar.app"
    run("codesign", "--force", "--sign", "-", contents / "MacOS/slothbar-cli")
    run("codesign", "--force", "--sign", "-", app)
    run("codesign", "--verify", "--strict", "--deep", app)
    (volume / "Applications").symlink_to("/Applications")
    archs = {target.split("-")[0] for target in build.targets}
    label = "universal" if len(archs) > 1 else {"aarch64": "apple-silicon", "x86_64": "intel"}[archs.pop()]
    run("hdiutil", "create", "-volname", "SlothBar", "-srcfolder", volume, "-fs", "HFS+", "-format", "UDZO",
        build.package(f"SlothBar-{build.version}-macos-{label}-unsigned.dmg"))


def bundle_information(build):
    text = fill("macos/Info.plist", numbers=build.numbers, minimum=MACOS_MINIMUM)
    plistlib.loads(text.encode())
    return text


# Windows


def windows(build, work):
    if len(build.targets) != 1:
        fail("package one Windows target at a time")
    target = build.targets[0]
    source = work / "source"
    for name in ("slothbar", "slothbar-cli", "slothbar-traffic-helper"):
        binary = build.binary(name, target)
        # A clean computer has no Visual C++ runtime. .cargo/config.toml links it into the program.
        if re.search(rb"(?i)vcruntime\d+\.dll", binary.read_bytes()):
            fail(f"{binary} needs the Visual C++ runtime. Build it with this repository's .cargo/config.toml")
        copy(binary, source / f"{name}.exe", 0o755)
    copy(ROOT / "LICENSE", source / "LICENSE.txt")
    write(source / "THIRD-PARTY-LICENSES.txt", licenses.collect(target))

    arch = {"x86_64": "x64", "aarch64": "arm64"}[target.split("-")[0]]
    name = f"SlothBar-{build.version}-windows-{arch}"
    with zipfile.ZipFile(build.package(f"{name}-unsigned.zip"), "w", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        def add(path, data):
            entry = zipfile.ZipInfo(f"{name}/{path}", build.date.timetuple()[:6])
            entry.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(entry, data)

        for path in sorted(source.iterdir()):
            add(path.name, path.read_bytes())
        readme = UNSIGNED_WINDOWS.format(version=build.version, homepage=HOMEPAGE)
        add("README.txt", readme.replace("\n", "\r\n"))

    flag = "/D" if os.name == "nt" else "-D"
    defines = {
        "VERSION": build.version, "NUMBERS": build.numbers, "SOURCE": source,
        "ICON": build.icon("windows.ico"), "OUTPUT": build.package(f"{name}-setup-unsigned.exe"),
    }
    run(makensis(), *(f"{flag}{key}={value}" for key, value in defines.items()), HERE / "windows/slothbar.nsi")


def makensis():
    found = shutil.which("makensis")
    installed = pathlib.Path(os.environ.get("ProgramFiles(x86)", "/")) / "NSIS/makensis.exe"
    return found or (installed if installed.is_file() else fail("NSIS is not installed"))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--target", action="append", help="Rust target. Give it twice for a universal macOS package")
    parser.add_argument("--icons", type=pathlib.Path, default=ROOT / "assets/brand", help="folder with the icons")
    parser.add_argument("--out", type=pathlib.Path, default=ROOT / "dist", help="folder for the packages")
    build = Build(parser.parse_args())
    system = next((name for name in ("windows", "apple", "linux") if name in build.targets[0]), None)
    with tempfile.TemporaryDirectory() as work:
        {"windows": windows, "apple": macos, "linux": linux}[system](build, pathlib.Path(work).resolve())
    lines = [f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n" for path in build.made]
    write(build.out / f"SHA256SUMS-{system.replace('apple', 'macos')}.txt", "".join(lines))
    print("".join(lines), end="")


if __name__ == "__main__":
    main()
