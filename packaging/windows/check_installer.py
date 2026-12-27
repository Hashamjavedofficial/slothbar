#!/usr/bin/env python3
"""Install, upgrade and remove SlothBar with its installer, and check what is left behind.

    python packaging/windows/check_installer.py dist/SlothBar-<version>-windows-x64-setup-unsigned.exe

It refuses to start if SlothBar is already installed or has data. With --wine it runs on another
system through Wine, where the environment variable LOCALAPPDATA must hold the matching folder.
"""
import argparse
import os
import pathlib
import subprocess
import sys
import time

EXPLORER = r"HKCU\Software\Microsoft\Windows\CurrentVersion"
RUN = EXPLORER + r"\Run"
APPROVED = EXPLORER + r"\Explorer\StartupApproved\Run"
UNINSTALL = EXPLORER + r"\Uninstall\SlothBar"
FILES = {
    "slothbar.exe", "slothbar-cli.exe", "slothbar-traffic-helper.exe",
    "LICENSE.txt", "THIRD-PARTY-LICENSES.txt", "uninstall.exe",
}


def check(what, passed):
    print("passed:" if passed else "FAILED:", what, flush=True)
    if not passed:
        sys.exit(1)


def wait_for(condition):
    """The uninstaller goes on in a copy of itself after the first process ends."""
    for _ in range(50):
        if condition():
            return True
        time.sleep(0.2)
    return False


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("installer", type=pathlib.Path)
    parser.add_argument("--wine", action="store_true")
    arguments = parser.parse_args()
    installer = arguments.installer.resolve()
    local = pathlib.Path(os.environ["LOCALAPPDATA"])
    program, data = local / "Programs/SlothBar", local / "SlothBar"

    def run(*command):
        prefix = ["wine"] if arguments.wine else []
        return subprocess.run([*prefix, *map(str, command)], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=120)

    def reg(*command):
        return run("reg", *command).returncode == 0

    def files():
        return {path.name for path in program.iterdir()} if program.is_dir() else set()

    if program.exists() or data.exists():
        sys.exit("error: SlothBar is installed or has data here, and this check would change it")

    check("installs without questions", run(installer, "/S").returncode == 0)
    check("puts exactly its own files in the folder", files() == FILES)
    check("is listed under installed applications", reg("query", UNINSTALL, "/v", "QuietUninstallString"))
    version = run(program / "slothbar-cli.exe", "--version")
    check("the command line tool runs", version.returncode == 0 and version.stdout.startswith(b"slothbar-cli "))

    size = (program / "slothbar-cli.exe").stat().st_size
    (program / "slothbar-cli.exe").write_text("an older version")
    check("installs over an existing copy", run(installer, "/S").returncode == 0)
    check("replaces the older files", (program / "slothbar-cli.exe").stat().st_size == size)

    data.mkdir()
    (data / "settings.toml").write_text("# kept\n")
    (program / "notes.txt").write_text("not from SlothBar")
    for key in (RUN, APPROVED):
        reg("add", key, "/v", "SlothBar", "/d", "test", "/f")
        reg("add", key, "/v", "SlothBarCheck", "/d", "test", "/f")
    check("removes itself without questions", run(program / "uninstall.exe", "/S").returncode == 0)
    check("removes only its own files", wait_for(lambda: files() == {"notes.txt"}))
    check("is no longer listed", wait_for(lambda: not reg("query", UNINSTALL)))
    for key in (RUN, APPROVED):
        check("no longer starts at sign-in", not reg("query", key, "/v", "SlothBar"))
        check("leaves other entries alone", reg("query", key, "/v", "SlothBarCheck"))
        reg("delete", key, "/v", "SlothBarCheck", "/f")
    check("keeps settings and history", (data / "settings.toml").is_file())
    (program / "notes.txt").unlink()

    run(installer, "/S")
    ours = ["settings.toml", "history.db", "history.db-shm", "history.db-wal", "history.db.new", "history.backup.db", "instance.lock"]
    for name in [*ours, "report.csv"]:
        (data / name).write_text("test")
    check("removes itself and the data when told to", run(program / "uninstall.exe", "/S", "/DELETEDATA").returncode == 0)
    check("removes its folder", wait_for(lambda: not program.exists()))
    check("deletes everything but reports", wait_for(lambda: {path.name for path in data.iterdir()} == {"report.csv"}))
    (data / "report.csv").unlink()
    data.rmdir()


if __name__ == "__main__":
    main()
