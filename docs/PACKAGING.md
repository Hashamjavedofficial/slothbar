# Packages

`packaging/package.py` turns release programs into packages. It publishes nothing. Every package is **unsigned** and has that in its name, because signing needs accounts and certificates that only the project owner can arrange.

| System | Files | Installs to |
|---|---|---|
| Windows 10 and 11, x64 | ZIP to run from any folder, and an installer | `%LOCALAPPDATA%\Programs\SlothBar`, for the current user, without administrator rights |
| macOS 11 or later | Disk image with an application for Apple silicon and Intel | Where the user drags it |
| Linux with glibc 2.35 or later, x86_64 | AppImage, DEB and RPM | The AppImage runs from any folder. The others use `/usr` |

Each run also writes `SHA256SUMS-<system>.txt`. The same commit gives the same Linux packages on the same system, because all dates come from the commit.

## Build them

The [Packages workflow](../.github/workflows/packages.yml) builds, installs, starts and removes the packages on hosted machines. Start it by hand under **Actions**, or change something in `packaging/`. Its files stay with the run for two weeks.

By hand, first draw the icons. They are not kept in the repository. This needs Python 3.11 and Node.js:

```sh
pip install -r scripts/brand/requirements.txt
npm ci --prefix scripts/brand
python3 scripts/brand/build.py
```

Then build and package on the system itself:

| System | Needs | Commands |
|---|---|---|
| Windows | [NSIS 3](https://nsis.sourceforge.io) | `cargo build --release --locked`, then `python packaging/package.py` |
| macOS | Both Rust targets from `rustup target add` | `cargo build --release --locked` and `python3 packaging/package.py`, each with `--target aarch64-apple-darwin --target x86_64-apple-darwin` |
| Linux | Docker | The command at the top of [`packaging/linux/build.sh`](../packaging/linux/build.sh) |

`packaging/package.py` also works directly on a Debian or Ubuntu computer with `rpm`, `patchelf` and `squashfs-tools`. The packages then need a C library at least as new as that computer's, and the script prints which.

## The Microsoft Store

The project owner chose the Microsoft Store as the way to install SlothBar on Windows without a warning. Microsoft signs what the Store installs, for free. Any certificate that we could use ourselves [still shows the warning](https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation) until enough people have installed a file.

`python packaging/windows/store.py` makes the package, in `target/store/`. It needs the Windows SDK, and the programs and icons from above. The Packages workflow makes it too, as `store-package`. For an upload, start that workflow from the tag of the release. It cannot be installed as it is, because the Store adds the signature. `packaging/windows/check_store_package.ps1` signs a copy with a test certificate, installs it, starts it and removes it. Run that only on a machine that is thrown away.

The Store version differs from the installer in five ways:

| | Store | Installer and ZIP |
|---|---|---|
| Windows | 11 | 10 and 11 |
| Speeds per application | Not offered, because the Store accepts [no program that asks for administrator rights](https://learn.microsoft.com/windows/msix/desktop/desktop-to-uwp-prepare) | On request, with the [helper](../SECURITY.md#network-speed-per-application-on-windows) |
| Settings and history | `%LOCALAPPDATA%\Packages\<package>\LocalState`. Windows deletes them with SlothBar | `%LOCALAPPDATA%\SlothBar`. They stay unless you choose otherwise |
| Starting at sign-in | A task that Windows lists under Settings > Apps > Startup. If you turn it off there, only Windows can turn it on again | An entry in the registry |
| Version | The first number is one higher, so 0.2.0 is 1.2.0.0. The Store does not allow a 0 there | As released |

The two versions do not share settings or history, and both can be installed at once.

Before the first upload, the values from **Product management > Product identity** in Partner Center go into `IDENTITY` in `store.py`. Until then the package is called `SlothBar.Test`. The Store also asks why the package needs `runFullTrust`: SlothBar is an ordinary desktop program that places its readings beside the taskbar and reads system counters, which a restricted app cannot do.

## What users see because nothing is signed

- **Windows** may show "Windows protected your PC". SmartScreen does not know the publisher.
- **Windows** names an unknown publisher when the [helper for speeds per application](../SECURITY.md#network-speed-per-application-on-windows) asks for administrator rights.
- **macOS** refuses to open the application at first. The user has to allow it under System Settings, Privacy & Security. The application has an ad-hoc signature, which Apple silicon requires and which names nobody.
- **Linux** package tools may mention a missing signature.

Do not tell users to turn these protections off. Give them the checksum.

## What stays after removal

Settings and history stay in the [data folder](../README.md#settings-and-data), also after an upgrade. The Windows uninstaller offers to delete them and the backups, and keeps them when it runs silently, unless it was started with `/S /DELETEDATA`. Saved reports always stay. It also removes SlothBar's own entry for starting at sign-in. On Linux and macOS that entry stays, so turn it off first. Linux desktops ignore it once the program is gone.

The Windows installer never closes a running copy. It asks the user to quit SlothBar. A silent run stops with exit code 2 instead.

## Check them

| Check | Command |
|---|---|
| Install, upgrade and remove on Windows | `python packaging/windows/check_installer.py <installer>` |
| Install, start and remove the Store package | `packaging/windows/check_store_package.ps1`, on a machine that is thrown away |
| Signature, processors and start on macOS | `bash packaging/macos/check_package.sh <disk image>` |
| Start on Linux | `bash scripts/smoke_window.sh <AppImage>` |

The first check refuses to run on a computer where SlothBar is installed or has data.
