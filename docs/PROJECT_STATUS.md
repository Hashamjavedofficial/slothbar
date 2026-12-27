# Project status

Updated: 27 December 2026. Version in development: 0.1.0.

**Current phases:** 1 (identity and design) and 2 (public project, architecture and CI). Phase 3 has begun with a working baseline. The [feature matrix](FEATURE_MATRIX.md) is the full plan and was written before this code.

## What works

"Real" means the code was run and gave live readings on that system. Test evidence is in [TEST_RESULTS.md](TEST_RESULTS.md), and [MEASUREMENTS.md](MEASUREMENTS.md) says what each number means.

| Capability | Linux x64 | Windows, macOS |
|---|---|---|
| Engine: scheduling, isolation, demand, pause, shutdown | Tested | Automated tests in CI |
| CPU use per core, frequency, load, uptime | Real, compared with the kernel's counters under load | CI sample only |
| CPU core types, temperature and power | Tested with fixtures. The test machine has none | Windows: written, not run on Windows. No temperature there. macOS: missing |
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
| Disk rates, operations, activity and volumes | Real, not compared with system tools | Windows: written, not run on Windows |
| GPU use, engines, memory, temperature, clock, power and fan | AMD and NVIDIA: tested with fixtures only. Intel: clock only | Windows: the device list ran under Wine, the counters did not run anywhere. macOS: total use only |
| GPU use per application | Missing | Windows: written, not run on Windows. macOS: missing |
| Temperatures, fans, voltages | Tested with fixtures. The test machine has none | Windows: thermal zones only, not run on Windows |
| Battery | Tested with fixtures. The test machine has none | Not run |
| Network totals per minute | Tested | Automated tests in CI |
| Command line tool | Real | CI sample only |
| Basic window | Real, on a virtual display | Not opened yet |
| Network, CPU, RAM and GPU overlays, and the application inspector | Real for CPU and RAM, sample data for the rest, on a virtual display | Not opened yet |

| Taskbar strip, floating widget and tray icon | Missing | Windows: run under Wine with a stand-in taskbar, not run on Windows. macOS: missing |
| Showing a notification, starting at sign-in | Missing | Windows: written, not run on Windows, and nothing in the program uses them yet. macOS: missing |

## What does not exist yet

Settings screen, quotas, reports, speeds per application, packages and releases. The strip and tray icon do not exist on Linux and macOS.

## Next

1. Compare readings with Windows' own tools on a real Windows 11 computer.
2. Measure an egui strip against a native one ([decision 1](TECHNICAL_DECISIONS.md#1-egui-and-eframe-with-the-opengl-renderer-2026-12-27-provisional)).
3. Compare adapter types, connections and pings with Windows' own tools on that computer.
4. Compare processor, memory, disk and GPU readings with Task Manager on that computer.
5. Try the strip and tray icon on that computer, with several displays and scales.

Work items are in the [detailed roadmap](ROADMAP.md).
