# Project status

Updated: 28 December 2026. Version in development: 0.2.0, the first usable preview. [What must pass before it is published](RELEASE_CHECKLIST.md).

**Current phases:** parts of phases 1 to 11 work, and none is complete. The main gaps are tests on real Windows and macOS computers. The [feature matrix](FEATURE_MATRIX.md) is the full plan.

## What works

"Real" means the code was run and gave live readings on that system. Test evidence is in [TEST_RESULTS.md](TEST_RESULTS.md), and [MEASUREMENTS.md](MEASUREMENTS.md) says what each number means.

| Capability | Linux x64 | Windows, macOS |
|---|---|---|
| Engine: scheduling, isolation, demand, pause, shutdown | Tested | Automated tests in CI |
| CPU use per core, frequency, load, uptime | Real, compared with the kernel's counters under load | CI sample only |
| CPU core types, temperature and power | Tested with fixtures. The test machine has none | Windows: power shown on one computer, not compared. No temperature there. macOS: missing |
| Memory, installed and cached memory, compression, pressure | Real, compared with system tools | Windows: partly run under Wine. macOS: used and total only |
| Adapter rates, automatic selection, VPN copies excluded | Real, no VPN present | CI sample only |
| Adapter types, addresses, gateway and link speed from the system | Real | Windows written and partly run under Wine, not run on Windows. macOS: addresses only |
| Connections with their process | Real | Windows as above, and Wine does not report owners. macOS: missing |
| Internet quality: latency, jitter, loss, name servers, outages | Tested with fixtures. Real pings only to nearby computers, because the test machine blocks others | Logic tested under Wine. Not run on Windows or macOS |
| Speed tests: Measurement Lab's protocol and LibreSpeed | Real, against both projects' own server programs on a line limited to known speeds. Not against the public servers, which the test machine cannot reach | Same tests passed under Wine without encryption. Not run on Windows or macOS |
| Public address and its changes | Real, against a stand-in service | Logic tested under Wine |
| Wi-Fi signal and name | Signal tested with fixtures. Name missing | Windows written, never run with Wi-Fi. macOS: missing |
| Process list with CPU, memory, threads, disk use and role in a browser or editor | Real | Windows: partly run under Wine. macOS: CPU and memory only |
| Application names and icons | Missing | Windows: run under Wine. macOS: missing |
| Disk rates, operations, activity and volumes | Real, not compared with system tools | Windows: rates agreed with its own counters on one computer. The rest was not compared |
| GPU use, engines, memory, temperature, clock, power and fan | AMD and NVIDIA: tested with fixtures only. Intel: clock only | Windows: total use was close to its own counters on one computer. The rest was not looked at there. macOS: total use only |
| Network speed per application | Missing | Windows: agreed with a known download and known UDP packets on one computer. macOS: missing |
| GPU use per application | Missing | Windows: agreed with its own counters for one program on one computer. macOS: missing |
| Temperatures, fans, voltages | Tested with fixtures. The test machine has none | Windows: thermal zones only, not run on Windows |
| Battery | Tested with fixtures. The test machine has none | Not run |
| Network totals per minute | Tested | Automated tests in CI |
| History levels, retention, backup and recovery | Tested, short real run | Automated tests in CI |
| Data plans, forecasts and alerts | Tested, real alert to a stand-in service | Windows alerts go through the tray icon: written, not run on Windows |
| CSV, JSON and PDF reports | Tested, real files | Automated tests in CI |
| Command line tool | Real | CI sample only |
| Main window, first launch, settings, profiles | Real, on a virtual display | Windows: the window and the layout settings were used on one computer. The rest and macOS: not opened yet |
| Export and import of settings | The file check is tested. The system's file dialogs were not opened | Not opened yet |
| Network, CPU, RAM and GPU overlays, and the application inspector | Real for CPU and RAM, sample data for the rest, on a virtual display | Windows: the CPU overlay was used on one computer. The rest and macOS: not opened yet |
| Floating widget | Real, on a virtual display with one screen | Windows: drawn by the strip, run under Wine. macOS: not opened yet |
| Taskbar strip | Missing | Windows: run on one Windows 11 computer with one and three displays, other situations only under Wine. macOS: missing |
| Tray or menu bar icon with menu, and staying in the background | Real on Xfce and Waybar, partly checked on LXQt. Not tried on GNOME or KDE Plasma | Windows: as the strip. macOS: written with the chosen metrics as text, never run |
| One running copy. A second start opens the first one's window | Real | Windows: works on one computer. macOS: the Linux code, not run |
| Showing a notification, used by data limit alerts | Real on Xfce | Windows: written, not run on Windows. macOS: written, never run |
| Keyboard shortcuts that work in every program, chosen in Settings | Real on X11 with one window manager (Openbox). Not offered on Wayland | Windows: used on one Windows 11 computer. The message about keys that another program uses was seen only under Wine. macOS: missing |
| Start at sign-in, with a switch in Settings | Tested | Windows: the switch and the command work on one Windows 11 computer, a real sign-in was not tried. macOS: written, not run |
| [Packages](PACKAGING.md), unsigned | DEB installed and started on Ubuntu 24.04, AppImage started, RPM installed on Fedora 43 without its dependencies | Windows installer: installed, and installed over a running copy, on one Windows 11 computer. Windows ZIP and macOS disk image: [built and tried by GitHub](TEST_RESULTS.md#28-december-2026-packages-built-by-github), not by a person |

## What does not exist yet

Email reports and releases.

## Next

1. Compare readings with Windows' own tools on a real Windows 11 computer.
2. Measure an egui strip against a native one ([decision 1](TECHNICAL_DECISIONS.md#1-egui-and-eframe-with-the-opengl-renderer-2026-12-27-provisional)).
3. Compare adapter types, connections and pings with Windows' own tools on that computer.
4. Compare processor, memory, disk and GPU readings with Task Manager on that computer.
5. On that computer, try other edges of the taskbar and mixed scales.
6. Run the [Packages workflow](PACKAGING.md#build-them), and check the menu bar on a Mac.

Work items are in the [detailed roadmap](ROADMAP.md).
