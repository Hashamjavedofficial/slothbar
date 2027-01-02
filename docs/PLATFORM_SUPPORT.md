# Platform support

Last updated: 27 December 2026. This page records planned support, documented platform limits and, [at the end](#actual-test-coverage), what was tested.

Each finding is marked by its basis:

- **Documented**: stated by the platform vendor or project, with a link.
- **Observed**: described in another product's documentation.
- **To prove**: expected from general knowledge. A prototype must confirm it before we rely on it.

## Planned versions

| Platform | Architectures | Minimum version | Priority |
|---|---|---|---|
| Windows 11 | x64 | 24H2 | First |
| Windows 10 | x64 | 22H2 | Second, best effort |
| Windows 11 | ARM64 | 24H2 | Later |
| macOS | Intel and Apple Silicon | 11, from the Rust toolchain. Not tested | Refined in phase 11 |
| Linux | x86_64 and ARM64 | glibc 2.35, as in Ubuntu 22.04 | Refined in phase 11 |

Regular support for Windows 10 [ended on 14 October 2025](https://learn.microsoft.com/windows/release-health/release-information). Windows 10 remains in scope but should not hold back Windows 11 work.

All three systems are built and tested from the first implementation.

## Permissions at a glance

| Detail | Windows | macOS | Linux |
|---|---|---|---|
| CPU, RAM, disk and interface totals | None | None | None |
| Disk health and lifetime writes | No elevation requested. Driver and power state determine availability | Not available yet | sysfs and an existing UDisks2 service, subject to policy |
| Total GPU use | None | To prove | Depends on the driver |
| Process list for the current user | None | None | None |
| Other users' or protected processes | Limited | Limited | Limited |
| Per-application network rates | Administrator rights for a helper, on request | To prove | Capabilities such as `CAP_BPF`, or root |
| Wi-Fi name and signal details | Location consent on 24H2 and later | Location Services | None expected, to prove |
| CPU package power | None, where the computer has the counters. To prove | To prove | Root on patched systems |
| CPU temperature | Often unavailable without a driver | To prove | Usually through hwmon, to prove |

## Windows taskbar

| Finding | Basis |
|---|---|
| Windows 11 removed custom taskbar toolbars, so the older toolbar extension route is gone | [Microsoft Q&A](https://learn.microsoft.com/answers/a/12719231) |
| Since KB5124008 (8 September 2026) for 24H2 and 25H2, the taskbar can sit at the top, left or right as well as the bottom. The small taskbar works only at the top and bottom | [Press report](https://betanews.com/article/windows-11-movable-taskbar-kb5124008/), [Release Preview notes](https://learn.microsoft.com/windows-insider/release-notes/release-preview-24h2-25h2/build-26100-9267-26200-9267) |
| Insider notes from July and August 2026 said auto-hide was not supported in the other positions. Check current behavior | [Documented](https://learn.microsoft.com/windows-insider/release-notes/beta/preview-build-26220-9022) |
| When the taskbar is recreated, Windows sends `TaskbarCreated` to **top-level** windows. Windows 10 also sends it when the primary display's scaling changes | [Documented](https://learn.microsoft.com/windows/win32/shell/taskbar) |
| Making our window a child of another process's window with a different scaling mode forces a reset of our process's scaling mode | [Documented](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setparent) |
| WinStats places its window inside the taskbar window. The centred Windows 11 task list can still run over it | [Observed](https://github.com/mgvs/winstats) |
| New tray icons may start in the overflow area, and only the user can promote them | [Documented](https://learn.microsoft.com/windows/win32/shell/notification-area) |

### Options for the strip

| Option | Advantages | Risks |
|---|---|---|
| A. Our own top-level window placed over free taskbar space | Changes nothing in Explorer. Receives `TaskbarCreated` directly. A failure stays in our process | Can fall behind the taskbar or stay visible over full-screen applications. Must track position |
| B. A child window inside the taskbar (`SetParent`) | Moves and hides with the taskbar. Used by existing products | Depends on undocumented window structure. Destroyed with Explorer. Needs a separate top-level window for `TaskbarCreated`. Shared input handling could affect Explorer, to prove |
| C. Floating widget beside the taskbar | Works everywhere | Uses desktop space |

**Recommendation.** Prototype A and B in phase 4 and compare them on every edge, with mixed scaling, full-screen entry and exit, an Explorer restart and a deliberately hung strip. Start from A, because its failures cannot reach the shell. Choose B only if A cannot stay reliably visible and B passes the hung-strip test. C is the required fallback for both.

**Current state.** Option A with the fallback C is implemented. Since 29 December 2026 the taskbar owns the window, or it would be covered while Start is open. It works on one real Windows 11 computer, and most situations were tested only with a stand-in taskbar. See [decision 15](TECHNICAL_DECISIONS.md) and [the results](TEST_RESULTS.md). Option B was not built.

Whichever is chosen, re-test on each Windows feature update. TrafficMonitor's most reacted-to issues are taskbar breakage after Windows 11 updates.

## Per-application network data

| Platform | Finding | Basis |
|---|---|---|
| Windows | Only administrators, members of Performance Log Users, and services running as LocalSystem, LocalService or NetworkService can control event tracing sessions. The NT Kernel Logger needs administrator rights | [Documented](https://learn.microsoft.com/windows/win32/api/evntrace/nf-evntrace-starttracew) |
| Windows | Use the process ID inside the network event, not the one in the event header, because some events are logged by other threads | [Documented](https://learn.microsoft.com/windows/win32/etw/tcpip) |
| Windows | Extended TCP statistics must be switched on per connection, which needs administrator rights. Without that, the values returned are meaningless | [Documented](https://learn.microsoft.com/windows/win32/api/iphlpapi/nf-iphlpapi-getpertcpconnectionestats) |
| Windows | `GetExtendedTcpTable` lists connections with their owning process, which gives counts but not bytes | [Documented](https://learn.microsoft.com/windows/win32/api/iphlpapi/nf-iphlpapi-getextendedtcptable) |
| Windows | At most eight sessions can use one modern provider, and there is a system-wide session limit | [Documented](https://learn.microsoft.com/windows/win32/api/evntrace/nf-evntrace-enabletraceex2) |
| macOS | An Apple engineer points to `nettop` for this and notes interface statistics as the API route, which is not per process | [Apple forum](https://developer.apple.com/forums/thread/757294) |
| macOS | A content filter outside the App Store must be a system extension with its own entitlement | [Apple forum](https://developer.apple.com/forums/thread/835776) |
| Linux | `CAP_BPF` and `CAP_PERFMON` separate monitoring from full administrator rights since kernel 5.8 | [Documented](https://man7.org/linux/man-pages/man7/capabilities.7.html) |

**Windows options for decision D2**

| Option | User experience | Concern |
|---|---|---|
| Run a small helper elevated only while needed | A system prompt each time it starts | Repeated prompts |
| Add the user to Performance Log Users once | One prompt, then sign out and in | Gives that account wider tracing access, not only SlothBar |
| Install a small background service | One prompt at installation | Always present, larger attack surface |

**Decided:** the project owner chose the first option on 27 December 2026. It leaves nothing privileged behind. Since 1 January 2027 one permission lasts until SlothBar quits, because a prompt for each opening of the overlay hid the speeds in practice. [Decision 28](TECHNICAL_DECISIONS.md#28-a-helper-that-runs-only-while-it-is-needed-2026-12-27) describes how it works, and [SECURITY.md](../SECURITY.md#network-speed-per-application-on-windows) what it can do. Without it, SlothBar shows connection counts and explains the missing speeds.

**What the numbers mean**

- They are the bytes that programs send and receive. Adapter totals are usually higher, because they include the headers of the network protocols and repeated packets.
- Traffic inside the computer is left out.
- With a VPN, a program's traffic counts for that program, and the encrypted copy can count again for the VPN program or for Windows. The sum of all programs is then too high.
- Traffic of a program that started and ended between two samples is shown as unattributed.

## Wi-Fi details

- On Windows 11 24H2 and later, asking for the current Wi-Fi connection through `WlanQueryInterface` returns access denied without precise location consent, and the first call triggers a system prompt ([documented](https://learn.microsoft.com/windows/win32/nativewifi/wi-fi-access-location-changes)). Microsoft also asks applications to limit calls so that the location icon does not appear often.
- Microsoft names `WlanConnectionProfileDetails.GetConnectedSsid` as a route for the network name alone.
- On macOS, reading the network name needs Location Services ([observed](https://github.com/exelban/stats)).
- The same page lists `WlanQueryInterface` as restricted only for `wlan_intf_opcode_current_connection`. SlothBar reads the signal with `wlan_intf_opcode_rssi`.
- SlothBar therefore never makes a call that is documented to ask for location access. The name stays off until the user turns it on, because it can reveal a place. Both need a check on a real computer.
- `wlanapi.dll` is missing on Windows Server without its Wi-Fi feature, so it is loaded only when needed.

## Sensors and GPU

| Finding | Basis |
|---|---|
| Microsoft Defender flags the WinRing0 driver and calls the detection valid (CVE-2020-14979) | [Documented](https://support.microsoft.com/en-us/windows/security/threat-malware-protection/microsoft-defender-antivirus-alert-vulnerabledriver-winnt-winring0) |
| LibreHardwareMonitor now uses PawnIO or HAWK drivers, and some sensors need administrator rights | [Observed](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) |
| GPU temperature and power are available without elevation through NVIDIA NVML, AMD ADL and Intel Level Zero, with gaps on older cards | [Observed](https://erez-c137.github.io/NetSpeedTray/hardware/) |
| AMD CPU temperature on Windows realistically needs a driver-based tool | [Observed](https://github.com/erez-c137/NetSpeedTray) |
| Windows GPU use can be read from the `GPU Engine` performance counters from Windows 10 | [Observed](https://github.com/mgvs/winstats) |
| The Windows per-process GPU memory counter can report values that only grow on Windows 10 1709 and later | [Documented](https://learn.microsoft.com/troubleshoot/windows-client/performance/gpu-process-memory-counters-report-wrong-value) |
| sysinfo 0.40 reads GPU use and dedicated memory per device on all three systems, with gaps on Linux beyond NVIDIA and AMD. On macOS it reports no GPU memory, because memory is shared | [Documented](https://github.com/GuillaumeGomez/sysinfo/blob/master/src/common/gpu.rs) |
| sysinfo gives one combined GPU figure per process across all GPUs. The GPU overlay needs figures per engine and per device, so Windows needs its own collector | [Documented](https://github.com/GuillaumeGomez/sysinfo/blob/master/src/common/system.rs) |
| On Linux, Intel package energy is restricted to root on patched systems (CVE-2020-8694) | [Documented](https://access.redhat.com/security/cve/cve-2020-8694) |
| Apple Silicon sensor names change between chips, and new chips take time to support | [Observed](https://github.com/exelban/stats) |

SlothBar ships no kernel driver. Where a reading needs one, SlothBar says so. It may read values from a LibreHardwareMonitor copy the user already runs.

## macOS menu bar

- macOS decides the order of menu bar items, and the user can rearrange them ([observed](https://github.com/exelban/stats)). A fixed left and right split like the Windows layout is not available.
- From macOS 26, System Settings can hide an application's menu bar items. SlothBar treats an item that is on no screen as hidden and then keeps its window reachable. To prove.
- The icon and each chosen metric are separate items, so each has its own click target and accessible name. The user chooses the metrics, because space is short.
- Distribution outside the App Store without warnings needs a paid Apple Developer account, which is an owner decision.

## Linux panels

- GNOME does not support tray icons (StatusNotifierItem) by default. Users need the AppIndicator extension, which some distributions package ([Fedora discussion](https://pagure.io/fedora-workstation/issue/246)).
- SlothBar talks to the panel directly over D-Bus and needs no GTK ([decision 23](TECHNICAL_DECISIONS.md#23-our-own-tray-and-menu-bar-code-on-linux-and-macos-2026-12-27)).
- Panels show an icon, a tooltip and a menu. Text beside the icon is an extension of the protocol that few panels support, so the rates are in the tooltip and menu as well.
- Which edge a panel is on and how much space it takes is known on X11 only.
- Wayland does not let ordinary windows choose their own screen position. Panels need the layer-shell protocol, which GNOME does not offer. To prove for each desktop.
- The normal window must always be available, because a tray may not exist. Closing it quits when no panel shows the icon. If the panel disappears later, the window opens again after 15 seconds.

| Panel | Icon | Menu, close to tray, reopen, quit | Panel restarts |
|---|---|---|---|
| Xfce 4 (X11) | Seen | Work by mouse | The icon returns |
| Waybar on Sway (Wayland) | Seen | Work | Not tried |
| LXQt (X11) | Registered, not confirmed in a picture | Work over D-Bus | Not tried |
| GNOME with AppIndicator, KDE Plasma, Cinnamon, MATE | Not tried | Not tried | Not tried |

## When something is unavailable

| Situation | What the user sees |
|---|---|
| Hardware has no such sensor | "Not available on this device" |
| Permission needed | The reason, and a button that starts the explained permission flow |
| Permission refused | The basic view, with a way to change the choice later |
| Provider failed | Last value marked as old, then "Not responding", with other metrics unaffected |
| Taskbar has no room | Compact strip, then a floating widget, with a note in Settings |
| No tray | The normal window opens at start |

## Actual test coverage

| Platform | Build | Automated tests | Real desktop | Real GPU and sensors |
|---|---|---|---|---|
| Windows 11 x64 | Cross-compiled only | Partly, under Wine | Not run | Not run |
| Windows 10 x64 | Not run | Not run | Not run | Not run |
| Windows 11 ARM64 | Not run | Not run | Not run | Not run |
| macOS Apple Silicon | Type check only | Not run | Not run | Not run |
| macOS Intel | Not run | Not run | Not run | Not run |
| Linux x86_64 | Passes | Pass | Virtual displays only, [see above](#linux-panels) | Not run |
| Linux ARM64 | Not run | Not run | Not run | Not run |

Hosted build machines can cover the first two columns. Taskbar, display scaling, GPU, battery and sensor checks need physical computers.
