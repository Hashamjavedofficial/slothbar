<p align="center">
  <img src="docs/images/banner.png" alt="SlothBar. Everything at a glance." width="100%">
</p>

<p align="center">
  <b>See what your computer is doing, right on the taskbar.</b><br>
  CPU, GPU, memory and internet speed. Click a number to see which program is behind it.
</p>

<p align="center">
  Free and open source · Windows 11 first · Linux and macOS for testers
</p>

<p align="center">
  <a href="https://github.com/Hashamjavedofficial/slothbar/actions/workflows/ci.yml"><img src="https://github.com/Hashamjavedofficial/slothbar/actions/workflows/ci.yml/badge.svg?branch=main" alt="Automated checks"></a>
</p>

<p align="center">
  <a href="https://github.com/Hashamjavedofficial/slothbar/releases"><b>Download</b></a> ·
  <a href="#install">Install</a> ·
  <a href="#how-to-use-it">How to use it</a> ·
  <a href="docs/USER_GUIDE.md">User guide</a> ·
  <a href="#questions">Questions</a>
</p>

<p align="center">
  <img src="docs/images/taskbar-numbers.png" alt="CPU, GPU, RAM and disk use on the Windows taskbar" height="53">
  <img src="docs/images/taskbar-speeds.png" alt="Download and upload speed on the Windows taskbar" height="53">
</p>

<p align="center">
  <img src="docs/images/taskbar-cpu.png" alt="The CPU overlay open above the numbers on the Windows taskbar, with a graph and the busiest programs" width="49%">
  <img src="docs/images/taskbar-gpu.png" alt="The GPU overlay open above the numbers on the Windows taskbar, with a graph and the programs that use the graphics processor" width="49%">
</p>

<p align="center"><sub>SlothBar on a Windows 11 taskbar. Click CPU or GPU, and its overlay opens right above.</sub></p>

SlothBar is a free, open-source monitor for one moment: your computer slows down, you click the busy number, see the program responsible, and get back to work.

> [!NOTE]
> **Version 0.2.0 is a first preview.** It was tested on one Windows 11 laptop. Linux and macOS versions are included for testers, and nobody has used SlothBar on a real Mac yet. [Known issues](docs/KNOWN_ISSUES.md) has the full list.

## What you get

| | |
|---|---|
| **Live numbers on the taskbar** | CPU, GPU and RAM on the left, download and upload beside the clock. On Linux there is a tray icon, on macOS menu bar items, and on every system a floating widget. |
| **The program behind the number** | Each number opens an overlay with a graph and a list of programs you can search and sort. |
| **One program, every resource** | Follow a single program through processor, memory, disk, graphics and network on one time axis. |
| **Up to 24 hours back** | See what happened earlier and compare it with the time before. |
| **Data use under control** | Set a data plan, get a warning before you reach it, and save reports as PDF, CSV or JSON. |
| **Internet checks** | Latency, packet loss, outages and speed tests. All off until you turn them on. |
| **Your layout** | Six presets, your own order, colors and sizes, light, dark and high contrast themes, and keyboard shortcuts. |

**Private by design.** No account, no advertising, no telemetry. Your readings stay on your computer, and SlothBar contacts nobody until you turn on a feature that needs it. [What each feature sends](SECURITY.md#connections).

**Honest readings.** If something can't be measured on your computer, SlothBar says why. It never shows a made-up zero.

## Screenshots

**An overlay for every number.** Network, CPU and GPU in the light theme. RAM has one too.

![Three SlothBar overlays side by side: network, CPU and GPU, each with a graph and a list of programs](docs/images/overlays-light.png)

<sub>Shown with sample data.</sub>

**The main window.** Every graph shares one time axis, so a spike in one line is easy to compare with the others.

![The SlothBar main window with graphs for CPU, RAM, download, upload and disk, and a list of the busiest programs](docs/images/timeline.png)

<table>
  <tr>
    <td width="50%"><img src="docs/images/inspector-dark.png" alt="The application inspector in the dark theme, with eight graphs for one program and its processes"></td>
    <td width="50%"><img src="docs/images/network-dark.png" alt="The network overlay in the dark theme, with download and upload speeds for each program"></td>
  </tr>
  <tr>
    <td>One program in detail, dark theme. <i>Sample data.</i></td>
    <td>Internet use of each program, dark theme. <i>Sample data.</i></td>
  </tr>
</table>

**Make it yours.** Choose a preset or arrange every number yourself, with a live preview.

![The layout settings with six presets, a list of metrics and a live preview](docs/images/layout.png)

<sub>The main window and the settings were captured on a Linux test computer without a graphics processor, which is why GPU has no reading there. Speeds for each program are available on Windows only.</sub>

## Install

Get the file for your system from the **[Releases page](https://github.com/Hashamjavedofficial/slothbar/releases)**:

| System | File |
|---|---|
| Windows 11 (x64) | The file ending in `windows-x64-setup-unsigned.exe`, or the ZIP to run it without installing |
| Linux (x64) | AppImage, DEB or RPM. Needs glibc 2.35 or later, as in Ubuntu 22.04 |
| macOS 11 or later | The file ending in `macos-universal-unsigned.dmg` |

### Windows

1. Download the setup file and open it.
2. Windows shows **"Windows protected your PC"**, because SlothBar is not signed yet. If you trust the file, choose **More info**, then **Run anyway**.
3. Follow the installer. It needs no administrator rights.
4. Start SlothBar and choose **Start monitoring**. The numbers appear on your taskbar.

### Linux

Install the DEB or RPM with your package manager, or make the AppImage executable and start it. GNOME shows the tray icon only with its AppIndicator extension.

### macOS

Open the disk image and drag SlothBar to Applications. macOS refuses to open it at first. You can allow it under **System Settings > Privacy & Security**.

<details>
<summary><b>Check that your download is genuine</b></summary>

<br>

Each release has a `SHA256SUMS` file. Compare its line for your file with what your computer calculates:

```powershell
# Windows, in PowerShell. Put in the name of your file
Get-FileHash .\SlothBar-0.2.0-windows-x64-setup-unsigned.exe
```

```sh
# Linux
sha256sum --check --ignore-missing SHA256SUMS

# macOS
shasum -a 256 SlothBar-0.2.0-macos-universal-unsigned.dmg
```

</details>

## How to use it

| To do this | Do that |
|---|---|
| See what is slowing you down | Click **CPU**, **GPU** or **RAM** on the taskbar |
| See what is using your internet | Click the **download** or **upload** speed, then **Show speeds**. Windows asks for permission once after each start of SlothBar |
| Look at one program closely | Click it in the list |
| Keep an overlay open | Click the pin at its top |
| Open the main window | Click the sloth beside the clock |
| Move, hide or restyle the numbers | **Settings > Taskbar and widget** |
| Get a warning before your data runs out | **Settings > Data plans and reports** |
| Pause or quit | Right-click the sloth beside the clock |

Can't see the sloth? Windows may have put it behind the small arrow beside the clock. Drag it out to keep it in view.

The [user guide](docs/USER_GUIDE.md) explains every part, including data plans, reports and the [command line tool](docs/USER_GUIDE.md#command-line-tool).

## Questions

<details>
<summary><b>Is it really free?</b></summary>
<br>
Yes. SlothBar is open source under the Apache License 2.0. There is no paid version, account or advertising.
</details>

<details>
<summary><b>Why does Windows warn me about the installer?</b></summary>
<br>
Windows warns about programs without a signature from a publisher it knows. SlothBar is not signed yet (<a href="https://github.com/Hashamjavedofficial/slothbar/issues/33">#33</a>). Download it only from this page, and compare the checksum if you want to be sure.
</details>

<details>
<summary><b>Does it slow my computer down?</b></summary>
<br>
Hardly. On the Windows 11 test laptop it used 0.10% to 0.13% of the processor in the background, and 27 to 36 MB of memory of its own. SlothBar measures only what something needs. <a href="docs/PERFORMANCE.md">All measurements</a>.
</details>

<details>
<summary><b>Does it need administrator rights?</b></summary>
<br>
No. The one exception is optional: internet speeds for each program on Windows need a small helper, and Windows asks you before it starts. It ends when you quit SlothBar. <a href="SECURITY.md#network-speed-per-application-on-windows">What the helper can do</a>.
</details>

<details>
<summary><b>Why is there no CPU temperature on Windows?</b></summary>
<br>
Reading it needs a driver deep inside Windows, and SlothBar does not install one.
</details>

<details>
<summary><b>The numbers disappeared from the taskbar</b></summary>
<br>
If the taskbar has no room left, SlothBar moves them to a floating widget. If you just started SlothBar from Start, they appear once Start has closed. For anything else, please <a href="https://github.com/Hashamjavedofficial/slothbar/issues/new/choose">tell us</a>.
</details>

## Settings and data

SlothBar keeps your settings in `settings.toml` and your history in `history.db`, in one folder:

| System | Folder |
|---|---|
| Windows | `%LOCALAPPDATA%\SlothBar` |
| macOS | `~/Library/Application Support/SlothBar` |
| Linux | `$XDG_DATA_HOME/slothbar`, or `~/.local/share/slothbar` |

Removing SlothBar keeps this folder unless you choose to delete it. Delete the folder to remove everything. To use another folder, set `SLOTHBAR_DATA_DIR`.

## Help and feedback

- **Something is wrong, or you have an idea:** [open an issue](https://github.com/Hashamjavedofficial/slothbar/issues/new/choose).
- **A question:** ask in [Discussions](https://github.com/Hashamjavedofficial/slothbar/discussions).
- **A security problem:** [report it privately](SECURITY.md#report-a-vulnerability).

If SlothBar helps you, a star on this page helps others find it.

## For developers

SlothBar is written in Rust. Install [Rust](https://rustup.rs) and a C compiler (Visual Studio Build Tools on Windows, Xcode command line tools on macOS, `build-essential` on Debian and Ubuntu). Then:

```sh
git clone https://github.com/Hashamjavedofficial/slothbar
cd slothbar
cargo run --release -p slothbar
```

[Contributing](CONTRIBUTING.md) · [Architecture](docs/ARCHITECTURE.md) · [Packages](docs/PACKAGING.md) · [Project status](docs/PROJECT_STATUS.md) · [Roadmap](ROADMAP.md) · [Changelog](CHANGELOG.md)

## License

[Apache License 2.0](LICENSE). The bundled fonts have [their own license](assets/fonts/OFL.txt). SlothBar is not affiliated with the Emacs package `slothbar`.
