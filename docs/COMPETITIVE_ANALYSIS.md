# Competitive analysis

Research date: 27 December 2026. This was a time-boxed review of public documentation, repositories and issue trackers. Nothing here was measured by us, and no product was installed. Star, version and issue counts are snapshots from that date.

Competitor features listed here are **observed in their documentation**. They are not SlothBar features. SlothBar's own status is in [FEATURE_MATRIX.md](FEATURE_MATRIX.md).

## What we learned

1. **The gap is attribution.** Several Windows tools show numbers on the taskbar. In the documentation we read, none lets a user click a network rate on the taskbar and see which application is transferring the bytes. WinStats lists adapters in its network popup, and NetSpeedTray describes per-application *connections*. SlothBar's click-to-culprit flow and its shared application inspector are the real difference.
2. **Per-application network bytes on Windows need extra permission.** Microsoft documents that only administrators, members of Performance Log Users and certain services can control the event tracing sessions that supply this data ([StartTrace](https://learn.microsoft.com/windows/win32/api/evntrace/nf-evntrace-starttracew)). The network overlay must be useful without it and must offer it as an explained opt-in.
3. **The Windows 11 taskbar changed in September 2026.** It can now sit on any screen edge and has a small size. Assuming a bottom taskbar is no longer safe, even for a first version.
4. **Low-level sensor drivers are a trap.** Microsoft Defender flags the WinRing0 driver used by many monitoring tools. SlothBar should ship no kernel driver and should show a clear reason when a temperature is unavailable.
5. **Trust problems start at download.** Three of the Windows tools we reviewed have users reporting antivirus detections. Signing and transparent releases matter as much as features.
6. **Units confuse people.** Bits versus bytes and upload/download order generate repeated requests. Labels must be explicit and both must be configurable.

## Disk monitoring

The following comparison uses the official manuals reviewed on 2 January 2027. It covers advertised features, not measurement accuracy. Driver and device support vary.

| Area | What SlothBar does | What is still missing |
|---|---|---|
| Devices | Read-only Windows reports and cached Linux ATA and NVMe health | [CrystalDiskInfo](https://crystalmark.info/en/software/crystaldiskinfo/) documents selected USB and Intel RAID devices. [Hard Disk Sentinel](https://www.hdsentinel.com/hard_disk_sentinel.php?page=features) also lists SCSI, SAS and many USB bridges. SlothBar has no bridge-specific pass-through, RAID member discovery or macOS health reader |
| Interpretation | One Good, Caution or Bad verdict, or a reason for missing health. Show reported life separately | [CrystalDiskInfo's caution settings](https://crystalmark.info/en/software/crystaldiskinfo/crystaldiskinfo-health-status-setting/) allow adjusted limits for life and individual sector counts. SlothBar has fixed rules, limited vendor decoding and no Sentinel-style health or performance score or estimate of time until failure |
| History | Daily status and rated life, lifetime bytes, temperature, hours and changes in known error counts | [CrystalDiskInfo](https://crystalmark.info/en/software/crystaldiskinfo/crystaldiskinfo-key-features/) graphs individual SMART attributes. [Sentinel](https://www.hdsentinel.com/hard_disk_sentinel.php?page=features) tracks degradation across SMART parameters. SlothBar lacks per-attribute history, temperature extrema and per-drive temperature settings |
| Warnings | Local desktop warnings for health and temperature, with deduplication | CrystalDiskInfo offers mail and alarms. Sentinel also documents network messages, sounds, regular status mail and automated responses. No remote alerts, automatic backups or shutdown actions in SlothBar |
| Diagnostics and controls | Read-only reports, live activity and optional file totals by program | [Sentinel's tests](https://www.hdsentinel.com/screenshots.php) include hardware diagnostics and surface tools. CrystalDiskInfo has acoustic and power controls. Self-tests, surface scans, repairs and hardware controls are outside this read-only change |

Windows SATA thresholds, most USB pass-through and exact physical I/O per program would need additional privileges. No new privileged path is included.

## Products reviewed

| Product | Platforms | Licence | Version seen | Notes |
|---|---|---|---|---|
| [NetWorx](https://www.softperfect.com/products/networx/) | Windows, macOS, Linux | Proprietary, 30-day trial | 26.11 (23 Nov 2026) | Deepest network accounting and quota features |
| [iStat Menus](https://bjango.com/mac/istatmenus/) | macOS 13.5+ | Proprietary, 14-day trial | 7.5 | Broadest hardware and utility coverage |
| [Stats](https://github.com/exelban/stats) | macOS 12+ | MIT | v3.1.6 tag | 44.3k stars |
| [WinStats](https://github.com/mgvs/winstats) | Windows 7 to 11, x64/x86/ARM64 | MIT | v0.3.17 tag | Rust. Closest to SlothBar in form. 64 stars |
| [NetSpeedTray](https://github.com/erez-c137/NetSpeedTray) | Windows 10/11 x64 | GPL-3.0 | v2.3.0-alpha.2 tag | Python and PyQt6. 929 stars |
| [TrafficMonitor](https://github.com/zhongyang219/TrafficMonitor) | Windows | Anti-996 | V1.86 | C++. 47.5k stars, last push Sept 2026 |
| [bottom](https://github.com/ClementTsang/bottom) | Windows, macOS, Linux | MIT | 0.16.1 on the main branch | Rust terminal application |
| [Sniffnet](https://github.com/GyulyVGC/sniffnet) | Windows, macOS, Linux | MIT or Apache-2.0 | v1.6.0 tag | Rust and iced. Packet capture |
| [bandwhich](https://github.com/imsnif/bandwhich) | Windows, macOS, Linux | MIT | not recorded | Rust terminal application. Packet capture |
| [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) | Windows, some Linux | MPL-2.0 | v0.9.6 tag | C#. Sensor library and application |

TrafficMonitor, Sniffnet and bandwhich were added to the original reference list because they are widely used in the same space.

## Feature comparison

"Yes" means the product's own documentation describes the feature. "Not found" means we did not see it in the pages reviewed, which is weaker than proof that it is absent.

| Capability | NetWorx | iStat Menus | Stats | WinStats | NetSpeedTray | TrafficMonitor |
|---|---|---|---|---|---|---|
| Live rates in taskbar or menu bar | Yes | Yes | Yes | Yes | Yes | Yes |
| CPU, GPU, RAM in taskbar or menu bar | Not found | Yes | Yes | Yes | Yes | Yes |
| Click a metric for a detail popup | Partial (tray shows rate) | Yes | Yes | Yes | Hover card, double-click for window | Not found |
| Top processes by CPU and memory | Not found | Yes | Not confirmed | Yes | Yes | Not found |
| Per-application network usage | Yes | Yes | Not confirmed | Not found | Connections, not bytes | Not found |
| Same-application view across all metrics | Not found | Not found | Not found | Not found | Per-process resource view | Not found |
| Usage history | Yes | Yes | Charts | Session charts | Yes, SQLite | Yes |
| Quota with billing reset | Yes | Not found | Not found | Not found | Yes, 80% and 100% alerts | Not found |
| Speed test | Yes, schedulable | Not found | Not found | Not found | Not found | Not found |
| Outage and ping history | Yes | Connectivity indicator | Not confirmed | Not found | Yes, in 2.3 test build | Not found |
| Router totals over SNMP or UPnP | Yes | Not found | Not found | Not found | Not found | Not found |
| Multi-computer | Peer sync | Not found | Via account | LAN agent | Not found | Not found |
| Temperatures and fans | Not found | Yes | Yes | No local sensors | Partly without a helper | Moved to a plugin |
| Weather, calendar, astronomy | Not found | Yes | Clocks | Not found | Not found | Plugins |
| Rules and notifications | Yes | Yes | Not confirmed | Not found | Data caps, drops | Not found |

Sources: [NetWorx manual](https://www.softperfect.com/products/networx/manual/), [iStat Menus](https://bjango.com/mac/istatmenus/), and the README files of [Stats](https://github.com/exelban/stats), [WinStats](https://github.com/mgvs/winstats), [NetSpeedTray](https://github.com/erez-c137/NetSpeedTray) and [TrafficMonitor](https://github.com/zhongyang219/TrafficMonitor/blob/master/README_en-us.md).

## Findings by product

### NetWorx

- Two exclusive monitoring modes: an adapter or router interface with no per-application view, or per-application monitoring that ignores local traffic. The portable package lacks the per-application mode.
- Router monitoring covers all household traffic but gives no per-device breakdown.
- Speed tests can run as often as every five minutes, and the manual warns that they consume the data allowance.
- **Opportunity:** show adapter totals and per-application totals side by side, clearly labelled, instead of making the user choose one.

### iStat Menus

- Sets the standard for breadth: per-core CPU, GPU, memory pressure, S.M.A.R.T., Bluetooth batteries, rules, clocks, weather, astronomy and a combined menu item.
- **Opportunity:** no Windows or Linux version is offered on the page reviewed. Bring that depth to Windows at no cost, starting with the readings people use to diagnose a slowdown.

### Stats

- The README says Sensors and Bluetooth are its most expensive modules, and that disabling them can cut CPU and power use by up to 50% in some cases.
- Highly requested issues: missing M4 sensors ([#2249](https://github.com/exelban/stats/issues/2249)), one combined view ([#1084](https://github.com/exelban/stats/issues/1084)), desktop widgets ([#1626](https://github.com/exelban/stats/issues/1626)), history in a larger window ([#1194](https://github.com/exelban/stats/issues/1194)) and high memory use ([#2388](https://github.com/exelban/stats/issues/2388)).
- macOS 26 lets users hide an application's menu bar items in System Settings. The README names this as the usual cause of missing icons.
- Fan control is kept in an unmaintained legacy state.
- **Opportunity:** collect only what is visible, detect a hidden menu bar item and explain how to restore it, and treat fan control as a separate, late feature.

### WinStats

- A single Rust executable of the same general shape as SlothBar: strip, per-metric popups, top processes for CPU, memory and disk, and vertical taskbars.
- It makes its window a child of the taskbar window (`Shell_TrayWnd`) and offers a floating mode as an alternative. On Windows 11 the centred task list can run over the strip because it cannot be shrunk.
- It ships no kernel driver, so it has no local temperatures or fan speeds.
- Open issues include a Defender detection ([#6](https://github.com/mgvs/winstats/issues/6)), WinGet support ([#9](https://github.com/mgvs/winstats/issues/9)) and a VRAM widget ([#17](https://github.com/mgvs/winstats/issues/17)).
- **Opportunity:** per-application network and GPU rows, persistent history, a shared inspector, and keyboard and screen-reader access.

### NetSpeedTray

- Strong onboarding, privacy documentation, Microsoft Store and WinGet distribution, signed releases and 17 languages.
- Requests and bugs centre on trust in the display: bytes versus bits ([#59](https://github.com/erez-c137/NetSpeedTray/issues/59), [#56](https://github.com/erez-c137/NetSpeedTray/issues/56)), swapping upload and download ([#41](https://github.com/erez-c137/NetSpeedTray/issues/41)), and the widget disappearing from the taskbar ([#20](https://github.com/erez-c137/NetSpeedTray/issues/20), [#70](https://github.com/erez-c137/NetSpeedTray/issues/70)).
- NVIDIA, AMD and Intel Arc temperatures are read through vendor libraries without administrator rights. AMD CPU temperature realistically needs LibreHardwareMonitor.
- **Opportunity:** bytes per application rather than connection counts, and one overlay per metric.

### TrafficMonitor

- The most reacted-to issues are Windows 11 taskbar breakage across several releases ([#777](https://github.com/zhongyang219/TrafficMonitor/issues/777), [#1306](https://github.com/zhongyang219/TrafficMonitor/issues/1306), [#850](https://github.com/zhongyang219/TrafficMonitor/issues/850)).
- Its sensor driver was flagged by Windows Security ([#2156](https://github.com/zhongyang219/TrafficMonitor/issues/2156)), and temperature monitoring has moved out of the core into a plugin.
- **Opportunity:** treat Windows updates as an expected cause of taskbar failure. Detect it, fall back, and keep the application reachable.

### bottom, Sniffnet and bandwhich

- bottom's most requested feature was GPU and VRAM load ([#298](https://github.com/ClementTsang/bottom/issues/298)). A default process sort order ([#810](https://github.com/ClementTsang/bottom/issues/810)) and per-process charts ([#601](https://github.com/ClementTsang/bottom/issues/601)) were also popular.
- Sniffnet and bandwhich attribute traffic by capturing packets. bandwhich needs elevated capabilities on Linux and may need npcap on Windows.
- **Opportunity:** avoid packet capture entirely. It adds a driver, wider permissions and access to payloads that SlothBar promises never to store.

### LibreHardwareMonitor

- The best open sensor coverage on Windows, through kernel drivers. Current releases offer PawnIO or HAWK in place of WinRing0.
- Defender detections are among its most reacted-to issues ([#1844](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/1844), [#1660](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/1660)). Microsoft says the [WinRing0 detection](https://support.microsoft.com/en-us/windows/security/threat-malware-protection/microsoft-defender-antivirus-alert-vulnerabledriver-winnt-winring0) is valid (CVE-2020-14979).
- **Opportunity:** optionally read values from a copy the user already runs. Do not bundle it or its drivers.

## Libraries

| Library | Version | Licence | Minimum Rust | Finding |
|---|---|---|---|---|
| [sysinfo](https://crates.io/crates/sysinfo) | 0.40.5 | MIT | 1.95 | Keep one `System` instance and refresh only what is needed. Constructors now return `Result`. Version 0.40 added GPU use and memory, per device and per process, but no engine breakdown, shared memory, temperature or clock |
| [egui / eframe](https://crates.io/crates/eframe) | 0.38.1 | MIT or Apache-2.0 | 1.95 | Accessibility through AccessKit. Memory questions remain open ([#5245](https://github.com/emilk/egui/issues/5245), [#7325](https://github.com/emilk/egui/issues/7325)) |
| [egui_plot](https://crates.io/crates/egui_plot) | 0.39.0 | MIT or Apache-2.0 | 1.95 | Depends on egui 0.38 |
| [Tauri](https://crates.io/crates/tauri) | 2.13.1 | Apache-2.0 or MIT | 1.92 | Uses the system web view, which adds processes outside our direct control |
| [tray-icon](https://crates.io/crates/tray-icon) | 0.29.0 | MIT or Apache-2.0 | 1.92 | Uses GTK and libappindicator on Linux |
| [rusqlite](https://crates.io/crates/rusqlite) | 0.44.0 | MIT | 1.89 | Suitable for local history |
| [windows](https://crates.io/crates/windows) | 0.101.0 | MIT or Apache-2.0 | 1.85 | Official Windows API bindings |
| [nvml-wrapper](https://crates.io/crates/nvml-wrapper) | 0.13.0 | MIT or Apache-2.0 | 1.60 | NVIDIA readings without elevation |
| [ferrisetw](https://crates.io/crates/ferrisetw) | 1.2.1 | MIT or Apache-2.0 | not stated | Event tracing consumer for Windows |
| [aya](https://crates.io/crates/aya) | 0.16.0 | MIT or Apache-2.0 | 1.98 | eBPF on Linux. Needs a newer compiler than the rest |

The workspace needs Rust 1.95 or later because of sysinfo and egui. Enabling aya would raise that to 1.98, so it belongs behind an optional feature.

**Main UI risk.** The 35 MB background budget covers a visible strip with everything else closed. A GPU-backed egui window may not fit in that. The foundation prototype should measure an egui strip against a small natively drawn strip, with egui loaded only for overlays and the dashboard.

## Licence rules for contributors

This is engineering guidance, not legal advice.

- SlothBar code and assets are original. Do not copy source, icons, layouts or wording from any product above.
- MIT and Apache-2.0 code may be reused only with a recorded reason, preserved notices and an entry in the third-party notices.
- NetSpeedTray is GPL-3.0. Do not copy its code into a permissively licensed SlothBar.
- TrafficMonitor uses the Anti-996 licence, which adds labour-law conditions. Do not copy its code.
- LibreHardwareMonitor is MPL-2.0, which applies file by file. Exchange data with a running copy instead of embedding it.
- [SignPath Foundation](https://signpath.org/terms) offers free signing only when every component has an OSI-approved licence. A single unsuitable dependency would block that route.

## Opportunities, in priority order

| # | Opportunity | Evidence | Requirement |
|---|---|---|---|
| 1 | Click any metric, including network, and see the responsible application | No reviewed Windows taskbar tool documents this for network bytes | OVL-01, APP-01 |
| 2 | One inspector for an application across every metric | Not found in any reviewed product | INS-01 |
| 3 | A strip that survives Windows updates and always has a fallback | TrafficMonitor #777, #1306, NetSpeedTray #20, #70 | TSK-06, TSK-08 |
| 4 | Every missing reading explains itself | Sensor issues in Stats and LibreHardwareMonitor | ENG-02 |
| 5 | Unmistakable units and a choice of order | NetSpeedTray #41, #56, #59 | NET-05 |
| 6 | Useful without administrator rights or a driver | Defender detections across three projects | SEC-02, HW-08 |
| 7 | Look back at a spike and see what was running, including exited applications | Stats #1194, bottom #601 | INS-03 |
| 8 | Published, reproducible overhead | Stats #2388. No reviewed README reports measured overhead | PERF-01 |

## Additional backlog from this research

These came from reference products and are outside the original scope. Each is tracked as a `BKL` row in the feature matrix.

- NPU utilization, and a VRAM taskbar metric (WinStats)
- Translated interface (WinStats has 29 languages, NetSpeedTray has 17)
- WinGet and Microsoft Store distribution (NetSpeedTray)
- Silent installation and an administrator deployment guide (NetSpeedTray)
- Opt-in beta update channel (NetSpeedTray)
- Reading sensors from a running LibreHardwareMonitor (NetSpeedTray)
- Linux pressure stall information (bottom [#500](https://github.com/ClementTsang/bottom/issues/500))

## Limits of this review

- We read documentation and issue titles, not every issue thread. Reaction counts show interest, not how many people are affected.
- Prices were not visible on the NetWorx and iStat Menus pages we could read, so none are quoted.
- No competitor's CPU or memory use was measured. Do not publish comparative performance claims until we have done so under matched conditions.
