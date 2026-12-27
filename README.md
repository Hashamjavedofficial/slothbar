# SlothBar

**Everything at a glance.** A free, open-source desktop monitor for network, CPU, GPU and memory, written in Rust.

SlothBar is being built for one moment: your computer slows down, you click the busy metric on the taskbar, see which program is responsible, and get back to work.

> **Early development.** There is no release to download yet. The measurement engine, a command line tool, a window with settings and the overlays work today, and so does the Linux tray icon. The Windows taskbar strip has run on one Windows 11 computer so far, and the macOS menu bar has not run on a Mac. Speed tests and the public address appear in the network overlay, but can only be set up in the settings file so far. [Project status](docs/PROJECT_STATUS.md) lists exactly what works.

## What it will be

- **Taskbar first.** CPU, GPU and RAM on the left, download and upload beside the notification area. Click any of them for the programs behind it.
- **Honest readings.** A missing measurement says why. It is never shown as zero.
- **Quiet.** Collectors run only while something needs them.
- **Private.** Everything stays on your computer. No account, telemetry or advertising.
- **No administrator rights.** The one exception is optional: on Windows, speeds per application need a small helper, and Windows asks you each time it starts. [What the helper can do](SECURITY.md#network-speed-per-application-on-windows).

Windows 11 x64 comes first, followed by macOS and Linux. The [roadmap](ROADMAP.md) has the order of work, and [platform support](docs/PLATFORM_SUPPORT.md) explains what each system allows.

## Build it

Install [Rust](https://rustup.rs) and a C compiler (Visual Studio Build Tools on Windows, Xcode command line tools on macOS, `build-essential` on Debian and Ubuntu). The right Rust version is installed automatically.

```sh
cargo run --release -p slothbar            # the window
cargo run --release -p slothbar-cli -- capabilities
cargo run --release -p slothbar-cli -- sample cpu memory network
cargo run --release -p slothbar-cli -- stream network --count 5
cargo run --release -p slothbar-cli -- quality           # contacts other computers
cargo run --release -p slothbar-cli -- speed-test --help # needs a server that you choose
```

The command line tool prints JSON. It uses the same engine as the window. [Packages](docs/PACKAGING.md) explains how to build an installer.

These commands read the history that the window saved:

```sh
cargo run --release -p slothbar-cli -- usage
cargo run --release -p slothbar-cli -- report 2026-12-01 2026-12-31 --format pdf > december.pdf
cargo run --release -p slothbar-cli -- history
```

## Settings and data

| System | Folder |
|---|---|
| Windows | `%LOCALAPPDATA%\SlothBar` |
| macOS | `~/Library/Application Support/SlothBar` |
| Linux | `$XDG_DATA_HOME/slothbar`, or `~/.local/share/slothbar` |

SlothBar keeps your settings and profiles in `settings.toml` in that folder, and saves history in `history.db`. Set `SLOTHBAR_DATA_DIR` to use another folder. Delete the folder to remove everything.

### Data plans

A plan in `settings.toml` counts traffic against a limit and warns at 50, 75, 90 and 100 percent. Limits are in bytes. Leave a limit out for no limit.

```toml
application_history = false      # true saves which applications were busy

[usage]
time_zone = "Europe/Berlin"      # left out: the system's time zone

[usage.reports]
enabled = true
cycle = { every = "month", day = 1 }

[[usage.plans]]
id = "home"
name = "Home"
cycle = { every = "month", day = 31 }   # the last day in shorter months
limits = { combined = 200000000000 }    # also: download, upload
```

SlothBar makes no network connections unless you turn on internet quality checks, speed tests or the public address. [Security and privacy](SECURITY.md) has the details.

## Contributing

Bug reports, hardware results and code are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md) and the [architecture](docs/ARCHITECTURE.md). For help, see [SUPPORT.md](SUPPORT.md).

## License

[Apache License 2.0](LICENSE). Bundled fonts have [their own licence](assets/fonts/OFL.txt).

SlothBar is not affiliated with the Emacs package `slothbar`.
