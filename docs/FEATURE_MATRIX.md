# Feature matrix

Last updated 2 January 2027. **112 capabilities. None is verified yet.** On Windows, only the taskbar strip, the tray icon, the CPU overlay, NVMe health collection and parts of the main window have run on a real computer, on one laptop. On macOS nothing has. Nothing on either is above "Implemented" yet. [PROJECT_STATUS.md](PROJECT_STATUS.md) describes what works in detail, and [TEST_RESULTS.md](TEST_RESULTS.md) has the evidence.

Competitor features are kept in [COMPETITIVE_ANALYSIS.md](COMPETITIVE_ANALYSIS.md). Requirements and acceptance criteria are in [PRODUCT_REQUIREMENTS.md](PRODUCT_REQUIREMENTS.md).

## States

| State | Meaning |
|---|---|
| Planned | A documented or widely used approach exists. Work has not started |
| Researching | The approach, permission or accuracy must be proven by a prototype first |
| In progress | Part of it is merged, or someone is working on it in a linked issue |
| Implemented | Merged, but without the required test evidence |
| Tested | Automated tests pass for the current revision |
| Verified | Checked in the running application on that platform, with linked evidence |
| Partially supported | Works with a stated limitation, with evidence |
| Unsupported | The platform cannot do it, or it does not apply |
| Blocked | Waiting for a named dependency or decision |

A build proves only that the code compiles. A simulated test proves only the simulated logic. Neither is enough for Verified.

## Summary

| Platform | Planned | Researching | In progress | Implemented | Tested | Unsupported or not applicable | Blocked |
|---|---|---|---|---|---|---|---|
| Windows | 11 | 10 | 20 | 66 | 0 | 5 | 1 |
| macOS | 12 | 21 | 29 | 42 | 0 | 8 | 1 |
| Linux | 8 | 21 | 20 | 2 | 56 | 6 | 0 |

## Reading the tables

- **Architectures.** "All" means Windows x64, macOS on Intel and Apple Silicon, and Linux x86_64 and ARM64. Windows ARM64 is a later goal. Windows x64 comes first.
- **Release** is the first version expected to contain the feature. Later versions may extend it.
- **Evidence** links to the research behind the approach. Test evidence replaces it once it exists.
- **Issue** is filled in when the GitHub issue is created. "—" means that no open work is filed.

## Monitoring engine

| ID | Capability | Phase | Release | Windows | macOS | Linux | Architectures | Restrictions | Evidence | Issue |
|---|---|---|---|---|---|---|---|---|---|---|
| ENG-01 | Independent collectors with source identity, unit, timestamp and freshness | 3 | v0.1.0 | Implemented | Implemented | Tested | All | None known | — | — |
| ENG-02 | Distinct states for zero, missing, unsupported, denied, disconnected, stale and error | 3 | v0.1.0 | Implemented | Implemented | Tested | All | None known | — | — |
| ENG-03 | Headless CLI: list capabilities and adapters, sample once, stream, structured output | 3 | v0.1.0 | Implemented | Implemented | Tested | All | None known | — | — |
| ENG-04 | Per-collector schedules and four sampling modes | 3 | v0.1.0 | Implemented | Implemented | Tested | All | None known | — | — |
| ENG-05 | Sleep and resume, hot-plug, failure isolation and clean shutdown | 3 | v0.1.0 | Implemented | Implemented | Tested | All | Hosted runners cannot exercise real sleep | — | — |
| ENG-06 | Bounded in-memory history | 3 | v0.1.0 | Implemented | Implemented | Tested | All | None known | — | — |
| ENG-07 | Collectors start and stop with their consumers | 6 | v0.2.0 | Implemented | Implemented | Tested | All | None known | — | — |

## Network

| ID | Capability | Phase | Release | Windows | macOS | Linux | Architectures | Restrictions | Evidence | Issue |
|---|---|---|---|---|---|---|---|---|---|---|
| NET-01 | Live download and upload rate per interface | 3 | v0.1.0 | Implemented | Implemented | Tested | All | Local counters include LAN traffic | — | — |
| NET-02 | Adapter detection: Ethernet, Wi-Fi, mobile, VPN, virtual, Docker, VM | 3 | v0.1.0 | Implemented | In progress | Tested | All | Classification of virtual adapters is heuristic | — | [#12](https://github.com/Hashamjavedofficial/slothbar/issues/12) |
| NET-03 | Automatic, physical-only, custom and single-adapter selection with visible choice | 4 | v0.2.0 | In progress | In progress | In progress | All | None known | — | — |
| NET-04 | No double counting across VPN, bridge and physical adapters | 3 | v0.1.0 | Implemented | Implemented | Tested | All | Overlap shown separately when uncertain | — | — |
| NET-05 | Bit and byte units, decimal and binary, precision, upload or download first | 4 | v0.2.0 | In progress | In progress | In progress | All | None known | — | — |
| NET-06 | Local IPv4 and IPv6, gateway, DNS, link speed, connection type | 4 | v0.2.0 | Implemented | In progress | Tested | All | None known | — | [#12](https://github.com/Hashamjavedofficial/slothbar/issues/12) |
| NET-07 | Wi-Fi name and signal strength | 4 | v0.2.0 | Implemented | Researching | In progress | All | macOS requires location consent for Wi-Fi details. The Windows calls should not, which needs a check | [Wi-Fi](PLATFORM_SUPPORT.md#wi-fi-details) | [#11](https://github.com/Hashamjavedofficial/slothbar/issues/11), [#16](https://github.com/Hashamjavedofficial/slothbar/issues/16) |
| NET-08 | Optional public IP address and change alerts | 10 | v0.4.0 | In progress | In progress | In progress | All | Off by default. Contacts a chosen service. The network page shows the address and its last change. A notification is missing | — | — |
| NET-09 | Session, daily, weekly, monthly, yearly and custom totals with peaks and averages | 9 | v0.3.0 | In progress | In progress | In progress | All | The reports page shows days, weeks, months, years and chosen dates. The session total has no screen yet | [Test results](TEST_RESULTS.md#27-december-2026-history-quotas-and-reports) | — |

## Usage, quotas and reports

| ID | Capability | Phase | Release | Windows | macOS | Linux | Architectures | Restrictions | Evidence | Issue |
|---|---|---|---|---|---|---|---|---|---|---|
| QTA-01 | Daily, weekly, monthly and custom billing cycles with timezone and week start | 9 | v0.3.0 | Implemented | Implemented | Tested | All | None known | [Test results](TEST_RESULTS.md#27-december-2026-history-quotas-and-reports) | — |
| QTA-02 | Separate, combined and unlimited quotas | 9 | v0.3.0 | Implemented | Implemented | Tested | All | None known | [Test results](TEST_RESULTS.md#27-december-2026-history-quotas-and-reports) | — |
| QTA-03 | Alerts at 50, 75, 90 and 100 percent, once per period | 9 | v0.3.0 | Implemented | Implemented | Tested | All | Windows shows them through the tray icon | [Test results](TEST_RESULTS.md#27-december-2026-history-quotas-and-reports) | — |
| QTA-04 | Remaining data, recommended daily use and forecast with stated inputs | 9 | v0.3.0 | Implemented | Implemented | Tested | All | Hidden when coverage is low | [Test results](TEST_RESULTS.md#27-december-2026-history-quotas-and-reports) | — |
| QTA-05 | CSV, JSON and PDF export | 9 | v0.3.0 | Implemented | Implemented | Tested | All | PDF text is limited to Western European characters | [Test results](TEST_RESULTS.md#27-december-2026-history-quotas-and-reports) | [#30](https://github.com/Hashamjavedofficial/slothbar/issues/30) |
| QTA-06 | Scheduled local reports, optional email through a user-supplied service | 10 | v0.7.0 | In progress | In progress | In progress | All | Reports work. Email is not built and will be off by default | [Test results](TEST_RESULTS.md#27-december-2026-history-quotas-and-reports) | [#29](https://github.com/Hashamjavedofficial/slothbar/issues/29) |

## Per-application network

| ID | Capability | Phase | Release | Windows | macOS | Linux | Architectures | Restrictions | Evidence | Issue |
|---|---|---|---|---|---|---|---|---|---|---|
| APP-01 | Measured download and upload rate per application | 6 | v0.2.0 | In progress | Researching | Researching | All | Needs extra permission on every platform reviewed | [Per-app network](PLATFORM_SUPPORT.md#per-application-network-data) | [#15](https://github.com/Hashamjavedofficial/slothbar/issues/15) |
| APP-02 | Active connection count per application | 6 | v0.2.0 | Implemented | Researching | Tested | All | Other users' processes may be hidden | [Per-app network](PLATFORM_SUPPORT.md#per-application-network-data) | [#15](https://github.com/Hashamjavedofficial/slothbar/issues/15) |
| APP-03 | Connection list with endpoint, protocol and state | 10 | v0.6.0 | In progress | Researching | In progress | All | UDP has no connection state | [Per-app network](PLATFORM_SUPPORT.md#per-application-network-data) | — |
| APP-04 | Unattributed traffic and dropped events shown explicitly | 6 | v0.2.0 | In progress | Researching | Researching | All | None known | [Per-app network](PLATFORM_SUPPORT.md#per-application-network-data) | — |
| APP-05 | Historical usage per application | 10 | v0.6.0 | Researching | Researching | Researching | All | Opt-in | — | [#24](https://github.com/Hashamjavedofficial/slothbar/issues/24) |
| APP-06 | Optional permission flow with explanation, refusal and revocation | 6 | v0.2.0 | In progress | Researching | Researching | All | Any privileged helper needs owner review | [Per-app network](PLATFORM_SUPPORT.md#per-application-network-data) | — |

## Internet quality

| ID | Capability | Phase | Release | Windows | macOS | Linux | Architectures | Restrictions | Evidence | Issue |
|---|---|---|---|---|---|---|---|---|---|---|
| IQ-01 | Latency, jitter and packet loss to user-chosen targets | 10 | v0.4.0 | Implemented | Implemented | Tested | All | Active probes are optional | — | — |
| IQ-02 | Gateway, DNS and remote failure told apart | 10 | v0.4.0 | Implemented | In progress | Tested | All | Uncertain when evidence is thin | — | — |
| IQ-03 | Outage history and connection uptime | 10 | v0.4.0 | In progress | In progress | In progress | All | Sleep is not an outage. The reports page shows outages and uptime | — | — |
| IQ-04 | Manual and scheduled speed tests with data limits | 10 | v0.4.0 | Implemented | Implemented | Tested | All | The user chooses Measurement Lab or an own server | — | — |
| IQ-05 | Comparison with a user-entered internet plan | 10 | v0.4.0 | Implemented | Implemented | Tested | All | None known | — | — |

## Hardware

| ID | Capability | Phase | Release | Windows | macOS | Linux | Architectures | Restrictions | Evidence | Issue |
|---|---|---|---|---|---|---|---|---|---|---|
| HW-01 | CPU total and per-core use, model, core and logical counts, uptime | 3 | v0.1.0 | Implemented | Implemented | Tested | All | None known | — | — |
| HW-02 | Performance and efficiency core groups, and frequency | 5 | v0.2.0 | Implemented | Researching | Tested | All | Only on hybrid processors. Apple Silicon frequency needs research | [Sensors](PLATFORM_SUPPORT.md#sensors-and-gpu) | [#13](https://github.com/Hashamjavedofficial/slothbar/issues/13), [#27](https://github.com/Hashamjavedofficial/slothbar/issues/27) |
| HW-03 | RAM installed, used, available, cached, compressed and swap | 3 | v0.1.0 | Implemented | In progress | Tested | All | Definitions differ by OS | — | — |
| HW-04 | Memory pressure | 5 | v0.2.0 | Implemented | Researching | Tested | All | Windows has no direct equivalent of the macOS value | — | [#13](https://github.com/Hashamjavedofficial/slothbar/issues/13) |
| HW-05 | GPU use by engine, multiple GPUs, dedicated and shared memory | 3 | v0.1.0 | Implemented | In progress | In progress | All | sysinfo gives totals only, so engine detail needs native collectors. Apple Silicon has unified memory | [Sensors](PLATFORM_SUPPORT.md#sensors-and-gpu) | — |
| HW-06 | GPU use and memory per application | 6 | v0.2.0 | Implemented | Researching | Researching | All | A Windows per-process memory counter has a documented defect on Windows 10 | [Sensors](PLATFORM_SUPPORT.md#sensors-and-gpu) | [#13](https://github.com/Hashamjavedofficial/slothbar/issues/13) |
| HW-07 | GPU temperature, clock, power and fan | 5 | v0.2.0 | Implemented | Researching | Tested | All | Through vendor libraries | [Sensors](PLATFORM_SUPPORT.md#sensors-and-gpu) | — |
| HW-08 | CPU temperature and power | 10 | v0.5.0 | In progress | Researching | Tested | All | No kernel driver is shipped, so often unavailable on Windows | [Sensors](PLATFORM_SUPPORT.md#sensors-and-gpu) | [#27](https://github.com/Hashamjavedofficial/slothbar/issues/27) |
| HW-09 | Motherboard temperature, voltage, current and fan speed | 10 | v0.5.0 | Researching | In progress | Tested | All | Same limit as HW-08 | [Sensors](PLATFORM_SUPPORT.md#sensors-and-gpu) | — |
| HW-10 | Disk read and write rates, operations per second and activity, per device and per application | 6 | v0.2.0 | Implemented | In progress | Tested | All | Totals per program are opt-in. On Windows they count all files | [Disks](MEASUREMENTS.md#disks) | [#13](https://github.com/Hashamjavedofficial/slothbar/issues/13) |
| HW-11 | Storage capacity, drive model and file systems | 7 | v0.2.0 | In progress | In progress | In progress | All | None known | — | — |
| HW-12 | Drive health, temperature, TBW, daily history and alerts | 10 | v0.5.0 | Partially supported | Planned | In progress | All | Depends on driver and power state. Linux uses cached UDisks2 reports | [Disk checks](TEST_RESULTS.md#2-january-2027-disk-health) | [#25](https://github.com/Hashamjavedofficial/slothbar/issues/25) |
| HW-13 | Battery level, state, power draw, time left, health and charge cycles | 7 | v0.2.0 | Implemented | Implemented | Tested | All | Laptops only | — | [#27](https://github.com/Hashamjavedofficial/slothbar/issues/27) |
| HW-14 | Bluetooth device batteries | 10 | v0.5.0 | Researching | Researching | Researching | All | Depends on the device | — | [#26](https://github.com/Hashamjavedofficial/slothbar/issues/26) |
| HW-15 | Load averages | 5 | v0.2.0 | Unsupported | Implemented | Tested | All | Not a native Windows concept. Not emulated | — | — |
| HW-16 | Fan control | 10 | v0.7.0 | Researching | Researching | Researching | To be decided | Opt-in, verified devices only, needs owner review | [Sensors](PLATFORM_SUPPORT.md#sensors-and-gpu) | — |

## Taskbar, menu bar and tray

| ID | Capability | Phase | Release | Windows | macOS | Linux | Architectures | Restrictions | Evidence | Issue |
|---|---|---|---|---|---|---|---|---|---|---|
| TSK-01 | Tray or menu bar icon with activity indicator, Open, Settings and Quit | 4 | v0.2.0 | Implemented | Implemented | Tested | All | GNOME needs an extension | [Test results](TEST_RESULTS.md#27-december-2026-tray-menu-bar-and-packages) | [#17](https://github.com/Hashamjavedofficial/slothbar/issues/17), [#19](https://github.com/Hashamjavedofficial/slothbar/issues/19), [#32](https://github.com/Hashamjavedofficial/slothbar/issues/32) |
| TSK-02 | Separate live download and upload rates near the notification area | 4 | v0.2.0 | Implemented | Researching | Researching | All | No supported Windows 11 extension point | [Taskbar](PLATFORM_SUPPORT.md#windows-taskbar) | — |
| TSK-03 | CPU, GPU and RAM at the left of the taskbar | 5 | v0.2.0 | Implemented | Unsupported | Researching | All | macOS menu bar items sit at the right and macOS controls their order | [Taskbar](PLATFORM_SUPPORT.md#windows-taskbar) | — |
| TSK-04 | Each metric has its own click target, accessible name and keyboard action | 5 | v0.2.0 | Implemented | Implemented | Researching | All | None known | [Taskbar](PLATFORM_SUPPORT.md#windows-taskbar) | — |
| TSK-05 | Taskbar on any edge, small taskbar, auto-hide | 5 | v0.2.0 | Implemented | Unsupported | Researching | All | Windows only. Movable since September 2026 | [Taskbar](PLATFORM_SUPPORT.md#windows-taskbar) | [#10](https://github.com/Hashamjavedofficial/slothbar/issues/10), [#37](https://github.com/Hashamjavedofficial/slothbar/issues/37) |
| TSK-06 | Collision detection, reflow and automatic floating fallback | 5 | v0.2.0 | Implemented | Planned | Researching | All | None known | [Taskbar](PLATFORM_SUPPORT.md#windows-taskbar) | [#10](https://github.com/Hashamjavedofficial/slothbar/issues/10), [#36](https://github.com/Hashamjavedofficial/slothbar/issues/36) |
| TSK-07 | Secondary displays, mixed scaling and rotation | 8 | v0.2.0 | Implemented | Planned | Researching | All | None known | [Taskbar](PLATFORM_SUPPORT.md#windows-taskbar) | [#10](https://github.com/Hashamjavedofficial/slothbar/issues/10), [#28](https://github.com/Hashamjavedofficial/slothbar/issues/28), [#37](https://github.com/Hashamjavedofficial/slothbar/issues/37) |
| TSK-08 | Recovery after the shell restarts, with no duplicates | 4 | v0.2.0 | Implemented | Planned | Tested | All | None known | [Taskbar](PLATFORM_SUPPORT.md#windows-taskbar), [Test results](TEST_RESULTS.md#27-december-2026-tray-menu-bar-and-packages) | [#36](https://github.com/Hashamjavedofficial/slothbar/issues/36) |
| TSK-09 | Floating desktop widget and always-on-top overlay | 8 | v0.2.0 | Implemented | Implemented | Tested | All | GNOME on Wayland limits window placement | [Panels](PLATFORM_SUPPORT.md#linux-panels) | — |
| TSK-10 | Start at sign-in and global shortcuts | 8 | v0.2.0 | Implemented | In progress | Tested | All | Linux: only on X11. Wayland shortcuts depend on the desktop. macOS has no shortcuts yet | [Panels](PLATFORM_SUPPORT.md#linux-panels) | [#17](https://github.com/Hashamjavedofficial/slothbar/issues/17), [#20](https://github.com/Hashamjavedofficial/slothbar/issues/20) |
| TSK-11 | Detect a hidden macOS menu bar item and explain how to restore it | 11 | v0.8.0 | Unsupported | In progress | Unsupported | macOS only | macOS 26 and later | [Menu bar](PLATFORM_SUPPORT.md#macos-menu-bar) | [#14](https://github.com/Hashamjavedofficial/slothbar/issues/14) |

## Metric overlays

| ID | Capability | Phase | Release | Windows | macOS | Linux | Architectures | Restrictions | Evidence | Issue |
|---|---|---|---|---|---|---|---|---|---|---|
| OVL-01 | Overlay anchored to the clicked metric, opening inward and on the right display | 6 | v0.2.0 | Implemented | In progress | Researching | All | Exact anchoring is restricted on Wayland | [Panels](PLATFORM_SUPPORT.md#linux-panels) | [#7](https://github.com/Hashamjavedofficial/slothbar/issues/7), [#38](https://github.com/Hashamjavedofficial/slothbar/issues/38) |
| OVL-02 | Cached snapshot first, with its age, then live data | 6 | v0.2.0 | Implemented | Implemented | Tested | All | None known | — | — |
| OVL-03 | Search, sort, scroll, pin, resize, Escape and focus return | 6 | v0.2.0 | Implemented | Implemented | Tested | All | None known | — | [#38](https://github.com/Hashamjavedofficial/slothbar/issues/38) |
| OVL-04 | CPU overlay with application groups and 60 s to 24 h history | 6 | v0.2.0 | In progress | In progress | In progress | All | None known | — | — |
| OVL-05 | GPU overlay with engines, applications and device selection | 6 | v0.2.0 | Implemented | In progress | In progress | All | See HW-05 and HW-06 | [Sensors](PLATFORM_SUPPORT.md#sensors-and-gpu) | — |
| OVL-06 | RAM overlay with groups, private and shared memory, growth indicator | 6 | v0.2.0 | Implemented | In progress | Tested | All | Growth is not proof of a leak | — | — |
| OVL-07 | Network overlay sorted by download or upload | 6 | v0.2.0 | In progress | In progress | In progress | All | Application rates depend on APP-01 | [Per-app network](PLATFORM_SUPPORT.md#per-application-network-data) | — |
| OVL-08 | Privacy mode hides addresses | 6 | v0.2.0 | Implemented | Implemented | Tested | All | None known | — | — |
| OVL-09 | Disk overlay with health, total written and what each application reads and writes | 6 | v0.3.0 | Implemented | In progress | Tested | All | On Windows, application rates count all files. No rates per application on macOS | [Disks](MEASUREMENTS.md#disks) | — |

## Application inspector

| ID | Capability | Phase | Release | Windows | macOS | Linux | Architectures | Restrictions | Evidence | Issue |
|---|---|---|---|---|---|---|---|---|---|---|
| INS-01 | One view of an application across CPU, GPU, RAM, VRAM, disk and network | 7 | v0.2.0 | Implemented | In progress | Tested | All | Missing providers are explained | — | — |
| INS-02 | Child processes, uptime and safe handling of reused process IDs | 7 | v0.2.0 | Implemented | Implemented | Tested | All | None known | — | — |
| INS-03 | Select a past spike and see the applications active then, including exited ones | 9 | v0.3.0 | In progress | In progress | In progress | All | Only when history recording was on. The screen is missing | [Test results](TEST_RESULTS.md#27-december-2026-history-quotas-and-reports) | — |
| INS-04 | Synchronized graph cursors across metrics | 7 | v0.2.0 | Implemented | Implemented | Tested | All | None known | — | — |
| INS-05 | Confirmed process actions | 7 | v0.3.0 | Implemented | In progress | Tested | All | Never automatic. Programs of an administrator or another user are refused | [Decision 31](TECHNICAL_DECISIONS.md) | — |

## Personalization and dashboard

| ID | Capability | Phase | Release | Windows | macOS | Linux | Architectures | Restrictions | Evidence | Issue |
|---|---|---|---|---|---|---|---|---|---|---|
| WID-01 | Position, order, spacing, font, color, icon, label and graph per metric | 8 | v0.2.0 | In progress | In progress | In progress | All | The floating widget follows them. The taskbar strip follows in TSK-02 and TSK-03 | — | — |
| WID-02 | Six presets plus Custom | 8 | v0.2.0 | Implemented | Implemented | Tested | All | None known | — | [#28](https://github.com/Hashamjavedofficial/slothbar/issues/28) |
| WID-03 | Drag and drop with keyboard alternative, live preview, apply, cancel and reset | 8 | v0.2.0 | Implemented | Implemented | Tested | All | None known | — | [#32](https://github.com/Hashamjavedofficial/slothbar/issues/32) |
| WID-04 | Profiles, import and export without secrets | 8 | v0.2.0 | Implemented | Implemented | Tested | All | None known | — | — |
| WID-05 | Disk, temperature, battery, latency, quota and clock widgets | 10 | v0.7.0 | In progress | In progress | In progress | All | Quota waits for history | — | — |
| DSH-01 | Overview, compact dashboard and detail pages | 7 | v0.2.0 | Implemented | Implemented | Tested | All | None known | — | — |
| DSH-02 | First launch and onboarding | 8 | v0.2.0 | Implemented | Implemented | Tested | All | None known | — | — |
| DSH-03 | Historical comparison of two time ranges | 9 | v0.3.0 | Implemented | Implemented | Tested | All | Readings other than traffic compare only with the period before, up to 24 hours | [Test results](TEST_RESULTS.md#27-december-2026-reports-and-data-plans) | — |
| DSH-04 | Light, dark, system and high-contrast themes, two densities | 8 | v0.2.0 | Implemented | Implemented | Tested | All | None known | — | [#18](https://github.com/Hashamjavedofficial/slothbar/issues/18), [#31](https://github.com/Hashamjavedofficial/slothbar/issues/31) |

## History and storage

| ID | Capability | Phase | Release | Windows | macOS | Linux | Architectures | Restrictions | Evidence | Issue |
|---|---|---|---|---|---|---|---|---|---|---|
| HIS-01 | SQLite history with one-minute, one-hour and one-day levels | 9 | v0.3.0 | Implemented | Implemented | Tested | All | None known | [Test results](TEST_RESULTS.md#27-december-2026-history-quotas-and-reports) | — |
| HIS-02 | Byte totals conserved across aggregation and restart | 9 | v0.3.0 | Implemented | Implemented | Tested | All | None known | [Test results](TEST_RESULTS.md#27-december-2026-history-quotas-and-reports) | — |
| HIS-03 | Migrations, integrity checks, backup and restore | 9 | v0.3.0 | Implemented | Implemented | Tested | All | None known | [Test results](TEST_RESULTS.md#27-december-2026-history-quotas-and-reports) | — |
| HIS-04 | Storage size, retention and confirmed deletion | 9 | v0.3.0 | Implemented | Implemented | Tested | All | None known | [Test results](TEST_RESULTS.md#27-december-2026-history-quotas-and-reports) | — |
| HIS-05 | Opt-in per-process history | 9 | v0.3.0 | Implemented | Implemented | Tested | All | Privacy notice and storage limit | [Test results](TEST_RESULTS.md#27-december-2026-history-quotas-and-reports) | [#24](https://github.com/Hashamjavedofficial/slothbar/issues/24) |

## Advanced

| ID | Capability | Phase | Release | Windows | macOS | Linux | Architectures | Restrictions | Evidence | Issue |
|---|---|---|---|---|---|---|---|---|---|---|
| ADV-01 | Router totals over SNMP and UPnP | 10 | v0.7.0 | Planned | Planned | Planned | All | Router must support it. No per-device detail | — | — |
| ADV-02 | Paired multi-computer monitoring and history sync | 10 | v0.7.0 | Planned | Planned | Planned | All | Off by default. Needs security review | — | — |
| ADV-03 | Rules with duration, cooldown and recovery | 10 | v0.7.0 | Planned | Planned | Planned | All | Notifications only at first | — | — |
| ADV-04 | World clocks and calendar events | 10 | v0.7.0 | Researching | Researching | Researching | All | Calendar permission | — | — |
| ADV-05 | Weather and astronomy | 10 | v0.7.0 | Researching | Researching | Researching | All | Needs a free authorized provider. Opt-in | — | — |
| ADV-06 | Optional extensions | 10 | v0.7.0 | Researching | Researching | Researching | All | Evaluate only. Needs a trust model | — | — |

## Quality, security and distribution

| ID | Capability | Phase | Release | Windows | macOS | Linux | Architectures | Restrictions | Evidence | Issue |
|---|---|---|---|---|---|---|---|---|---|---|
| PERF-01 | Published measurements against the resource budgets | 3 | v0.1.0 | In progress | Planned | In progress | All | Hosted runners are too noisy for final figures | [Measurements](PERFORMANCE.md) | [#7](https://github.com/Hashamjavedofficial/slothbar/issues/7), [#8](https://github.com/Hashamjavedofficial/slothbar/issues/8) |
| PERF-02 | Regression checks and 30 min to 24 h trials | 12 | v0.9.0 | Planned | Planned | In progress | All | Needs controlled hardware | [Tool](PERFORMANCE.md#how-to-measure) | [#9](https://github.com/Hashamjavedofficial/slothbar/issues/9) |
| SEC-01 | No account, telemetry or unexpected connection, and a published connection list | 3 | v0.1.0 | Implemented | Implemented | Implemented | All | None known | — | — |
| SEC-02 | Core works without administrator rights | 3 | v0.1.0 | Implemented | Implemented | Implemented | All | Some detail is unavailable | [Per-app network](PLATFORM_SUPPORT.md#per-application-network-data) | [#23](https://github.com/Hashamjavedofficial/slothbar/issues/23) |
| SEC-03 | Secrets kept in the operating system credential store | 10 | v0.4.0 | Planned | Planned | Planned | All | Linux needs a Secret Service provider | — | [#29](https://github.com/Hashamjavedofficial/slothbar/issues/29) |
| A11-01 | Keyboard use, accessible names, contrast and reduced motion | 6 | v0.2.0 | In progress | In progress | In progress | All | Checked with a screen reader on each OS | — | [#21](https://github.com/Hashamjavedofficial/slothbar/issues/21), [#22](https://github.com/Hashamjavedofficial/slothbar/issues/22) |
| PKG-01 | Windows portable ZIP and installer | 8 | v0.2.0 | In progress | Unsupported | Unsupported | Windows only | Unsigned until PKG-04 | [Packages](PACKAGING.md) | [#35](https://github.com/Hashamjavedofficial/slothbar/issues/35) |
| PKG-02 | macOS application bundle and DMG | 11 | v0.8.0 | Unsupported | In progress | Unsupported | macOS only | Unsigned. Notarization needs a paid Apple account and owner approval | [Packages](PACKAGING.md) | [#14](https://github.com/Hashamjavedofficial/slothbar/issues/14), [#35](https://github.com/Hashamjavedofficial/slothbar/issues/35) |
| PKG-03 | AppImage, DEB and RPM | 11 | v0.8.0 | Unsupported | Unsupported | In progress | Linux only | None known | [Packages](PACKAGING.md) | [#35](https://github.com/Hashamjavedofficial/slothbar/issues/35) |
| PKG-04 | Signed releases | 13 | v0.9.0 | Blocked | Blocked | Researching | All | Needs owner action. See the roadmap | — | [#33](https://github.com/Hashamjavedofficial/slothbar/issues/33) |
| PKG-05 | Update check | 13 | v0.9.0 | Planned | Planned | Planned | All | User-controlled | — | [#34](https://github.com/Hashamjavedofficial/slothbar/issues/34) |

## Backlog from research

| ID | Capability | Phase | Release | Windows | macOS | Linux | Architectures | Restrictions | Evidence | Issue |
|---|---|---|---|---|---|---|---|---|---|---|
| BKL-01 | NPU utilization | — | Unscheduled | Researching | Researching | Researching | All | None known | — | — |
| BKL-02 | VRAM as a taskbar metric | — | Unscheduled | Planned | Researching | Researching | All | Depends on HW-05 | — | — |
| BKL-03 | Translated interface | — | Unscheduled | Planned | Planned | Planned | All | Keep text out of code from the start | — | — |
| BKL-04 | WinGet and Microsoft Store distribution | — | Unscheduled | Planned | Unsupported | Unsupported | Windows only | Store account needs owner approval | — | — |
| BKL-05 | Silent installation and deployment guide | — | Unscheduled | Planned | Unsupported | Unsupported | Windows only | None known | — | — |
| BKL-06 | Opt-in beta channel | — | Unscheduled | Planned | Planned | Planned | All | None known | — | — |
| BKL-07 | Read sensors from a running LibreHardwareMonitor | — | Unscheduled | Researching | Unsupported | Unsupported | Windows only | Local connection only, never bundled | [Sensors](PLATFORM_SUPPORT.md#sensors-and-gpu) | — |
| BKL-08 | Linux pressure stall information | — | Unscheduled | Unsupported | Unsupported | Planned | Linux only | None known | — | — |
