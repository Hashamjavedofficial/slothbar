# Project status

Updated: 27 December 2026. Version in development: 0.1.0.

**Current phases:** 1 (identity and design) and 2 (public project, architecture and CI). Phase 3 has begun with a working baseline. The [feature matrix](FEATURE_MATRIX.md) is the full plan and was written before this code.

## What works

"Real" means the code was run and gave live readings on that system. Test evidence is in [TEST_RESULTS.md](TEST_RESULTS.md).

| Capability | Linux x64 | Windows, macOS |
|---|---|---|
| Engine: scheduling, isolation, demand, pause, shutdown | Tested | Automated tests in CI |
| CPU use per core, frequency, load, uptime | Real | CI sample only |
| Memory and swap | Real | CI sample only |
| Adapter rates, automatic selection, VPN copies excluded | Real, no VPN present | CI sample only |
| Adapter types, addresses, gateway and link speed from the system | Real | Windows written and partly run under Wine, not run on Windows. macOS: addresses only |
| Connections with their process | Real | Windows as above, and Wine does not report owners. macOS: missing |
| Internet quality: latency, jitter, loss, name servers, outages | Tested with fixtures. Real pings only to nearby computers, because the test machine blocks others | Logic tested under Wine. Not run on Windows or macOS |
| Process list with CPU and memory | Real | Automated test in CI |
| Disk rates and volumes | Runs, not compared with system tools | Not checked |
| Temperatures | No sensor on the test machine | Not checked |
| Network totals per minute | Tested | Automated tests in CI |
| Command line tool | Real | CI sample only |
| Basic window | Real, on a virtual display | Not opened yet |
| Network, CPU, RAM and GPU overlays, and the application inspector | Real for CPU and RAM, sample data for the rest, on a virtual display | Not opened yet |

## What does not exist yet

GPU readings, battery, taskbar strip, tray icon, settings screen, quotas, reports, speeds per application, speed tests, public IP address, notifications, start at login, packages and releases.

## Next

1. Compare readings with Windows' own tools on a real Windows 11 computer.
2. Measure an egui strip against a native one ([decision 1](TECHNICAL_DECISIONS.md#1-egui-and-eframe-with-the-opengl-renderer-2026-12-27-provisional)).
3. Compare adapter types, connections and pings with Windows' own tools on that computer.
4. Add a Windows GPU provider with engine use.
5. Build the network strip and tray icon.

Work items are in the [detailed roadmap](ROADMAP.md).
