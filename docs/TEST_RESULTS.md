# Test results

Only checks that were run are listed. A passing build proves that the code compiles, and a simulated test proves only the simulated logic.

## 27 December 2026, dashboard, settings and floating widget

**Linux x64** (virtual machine, virtual display with one screen, software drawing):

| Check | Result |
|---|---|
| `cargo clippy --workspace --all-targets -- -D warnings` | Passed. Also for `x86_64-pc-windows-gnu`, without the tests |
| `cargo test --workspace` | 283 passed, 0 failed, together with the taskbar strip |
| Every page with readings, before the first reading, with missing readings and paused | Drawn without an unnamed control or a missing character |
| Every page in light, dark and high contrast, wide and narrow | Looked at with sample data |
| First launch, then restart | Settings were saved and used |
| Close the main window with the floating widget open, and reopen it from the widget's menu | Worked in a window manager (Openbox) |
| Drag the widget four times in a row, restart | Its place was saved each time, and it came back there |
| Click a metric in the widget, with and without the main window | Its overlay opened beside the widget |
| `scripts/smoke_window.sh` with the release build | Passed |

**Found and fixed while running it:** the widget's place was not saved after a drag, its menu was cut off at the edge of the screen and did not open on a metric, every second drag did nothing, and sliders had no name for screen readers.

**Not tested:** Windows and macOS, the Windows strip with these settings, a real GPU, the file dialogs for export and import, start at sign-in, several displays, display scaling, and a screen reader.

## 27 December 2026, overlays and inspector

**Linux x64** (same virtual machine, virtual display, software drawing):

| Check | Result |
|---|---|
| `cargo clippy --workspace --all-targets -- -D warnings` | Passed. Also for `slothbar-ui` built for `x86_64-pc-windows-gnu` |
| `cargo test --workspace` | 175 passed, 0 failed |
| Opening and closing overlays 40 times | No topic stays requested |
| Overlay without the main window, pin, Escape | Worked in a window manager (Openbox) with live CPU and process readings |
| Pinned overlay after the main window closes | Stays open at the same place |
| Light, dark and high contrast, largest and smallest size, missing permissions | Looked at with sample data (`cargo run -p slothbar-ui --example overlays`) |

**Found and fixed while running it:** an open overlay redrew without a pause and used a whole processor core, and it could close itself while it was opening because the focus moved.

**Windows build under Wine 9, sample data only:** the CPU overlay opened, and clicking a program opened the inspector beside it. Wine drew a title bar over the overlays' own title row, so that row still has to be looked at on real Windows. The full application stops under Wine, because Wine lacks a performance counter function that SlothBar uses.

**Application names and icons:** tested with a stand-in catalog. The real lookup exists only on Windows and has not been seen in an overlay yet.

**Not tested:** real Windows, macOS, a real GPU, network use per application, display scaling, several displays, a screen reader, and touch.

## 27 December 2026, first baseline

**Linux x64** (Ubuntu 24.04 virtual machine, 4 logical processors, no GPU, sensors or battery), Rust 1.100.1:

| Check | Result |
|---|---|
| `cargo fmt`, `cargo clippy -D warnings`, `cargo deny check` | Passed, with the [accepted advisory](KNOWN_ISSUES.md#accepted-advisory) |
| `cargo test --workspace` | 54 passed, 0 failed |
| Memory total compared with `free` | Equal |
| Release window on a virtual display for 10 seconds | Stayed open and created its database |

**Found and fixed while running it:** the process list showed threads as separate processes on Linux. A regression test covers it.

**Windows and macOS:** Clippy passed for `x86_64-pc-windows-gnu`, and for `aarch64-apple-darwin` without the storage and application crates. Tests, a release build and one real CLI sample run on hosted Windows and macOS machines in [CI](https://github.com/Hashamjavedofficial/slothbar/actions/workflows/ci.yml).

**Not tested:** a physical Windows computer, any GPU, sensors, batteries, VPN reconnects, real sleep and resume, display scaling, screen readers, and runs longer than a minute.

## 27 December 2026, network and internet quality

**Linux x64** (same virtual machine, no IPv6, no Wi-Fi):

| Check | Expected | Result |
|---|---|---|
| `cargo test -p slothbar-network` | All pass | 45 passed, 0 failed |
| A 75 MB download, sum of the counted intervals against the system's counter | Equal | Equal to the byte, at up to 61 MB/s |
| Real bridge, virtual cable, VPN-style tunnel and virtual machine tunnel | Not counted as physical | Classified correctly. Only the real adapter was selected |
| A real local connection | Listed with this process as owner | Passed |
| Quality checks of this computer, a silent address and a closed port | Answer, no answer, answer | Correct. One silent address was reported as that address's failure and not as an outage |
| Quality checks on a network that blocks pings to the internet | Uncertain | Uncertain. The first version said "offline", which was wrong. A regression test covers it |

**Windows code under Wine 9** on the same machine. This is not a test on Windows:

| Check | Result |
|---|---|
| `slothbar-network` tests | 39 passed, 1 failed |
| Network tests of `slothbar-native` | Interface, address, route and ping tests passed. The socket test failed |

Both failures have the same cause: Wine reports process 0 as the owner of every socket. Addresses, ports and states were right. The tests stay strict, so that they check the owner on real Windows.

Clippy passed for Windows (`x86_64-pc-windows-gnu`) and, without the window, for macOS (`aarch64-apple-darwin`).

**Not tested:** anything on Windows or macOS itself, Wi-Fi, mobile, real VPN programs, IPv6, real sleep and resume, a real outage, and pings to the default targets, which the test machine's network blocks.

## 27 December 2026, hardware monitoring

**Linux x64** (virtual machine, 4 logical processors, no GPU, sensors or battery):

| Check | Expected | Result |
|---|---|---|
| `cargo test --workspace` | All pass | 166 passed, 0 failed |
| Processor use while idle, with one busy thread, with four, and with many short programs | The kernel's own count: 0.1%, 25.1%, 100% and 25.5% | 0.1%, 25.1%, 100% and 25.5% |
| Processor use of one busy program | 25% of the machine | 25.0%, and 25.0% each for four of them |
| Used memory against total minus available in `/proc/meminfo` | Equal, apart from the moment of reading | Within 19 MB of 16.9 GB while idle, under 2 MB in the other three runs |
| Installed memory against `lsmem` | Equal | Equal |
| AMD, Intel and NVIDIA graphics, sensors, batteries | Correct from files written for the test | Passed. No real device was read |

**Found and fixed:** a busy program showed 0% if it had used no processor time before the first sample. A regression test covers it.

**Windows code under Wine 9** on the same machine. This is not a test on Windows:

| Check | Result |
|---|---|
| `slothbar-hardware` tests | 16 passed, 0 failed |
| Tests of `slothbar-native`, without its network part | 9 passed, 2 failed |
| `slothbar-collectors` tests, one at a time | 13 passed, 1 failed, 1 stopped by Wine |

The failures come from what Wine lacks: performance counters with several instances, reading command lines, and private memory of processes. The tests stay strict, so that they check these on real Windows.

Clippy passed for Windows (`x86_64-pc-windows-gnu`), and for the `collectors` and `hardware` crates for macOS (`aarch64-apple-darwin`). `cargo deny check` passed with the new libraries.

**Not tested:** anything on Windows or macOS itself, any real GPU, sensor or battery, whether a laptop's second graphics processor falls asleep, and runs longer than a minute.

## 27 December 2026, first runs on real Windows 11

Release build of commit 07e680f on a Windows 11 Pro laptop (build 26200) with one display at 106 dpi, a centered taskbar at the bottom and 17 application buttons. A script started SlothBar in the background, read the taskbar through UI Automation, posted clicks to the strip and took pictures of the taskbar and SlothBar's windows.

| Check | Expected | Result |
|---|---|---|
| Strip at the start | CPU, GPU and RAM at the left end, rates beside the notification area | As expected, visible after 0.96 seconds |
| Overlap with buttons, icons and the clock | None | None. The rates had 24 pixels to the last button and 4 to the notification area |
| Background of the strip | Looks like the taskbar | No visible edge |
| Clicking the CPU metric | Its overlay opens above it and gets the focus | As expected, 9 pixels above the taskbar. The metric was marked |
| Clicking it again | The overlay closes and the focus returns | As expected |
| Windows that Alt+Tab would list | None | **Failed:** the overlay and its invisible parent. Fixed afterwards |
| Windows after the overlay has closed | Strip and tray only | Not checked in these runs. Under Wine, the invisible parent stayed. Fixed afterwards |
| Quitting | Within 6 seconds after the message that Windows sends at sign-out | As expected in all three runs |

The two fixes were tested under Wine: neither window can be in Alt+Tab, nothing is left after three rounds of opening and closing, and a message to every window on the system is answered within 0.11 seconds. They have not run on real Windows yet. Processor time and memory are in [PERFORMANCE.md](PERFORMANCE.md#27-december-2026-first-runs-on-real-windows).

**Not tested:** Escape on Windows, an Explorer restart, a taskbar that hides itself or sits on another edge, several displays, mixed scaling, high contrast, screen readers, notifications, starting at sign-in, and Windows 10.

## 27 December 2026, Windows taskbar strip and tray

| Check | Result |
|---|---|
| `cargo test --workspace` on Linux | 239 passed, 0 failed |
| Clippy for Linux and Windows (`x86_64-pc-windows-gnu`), `cargo deny check` | Passed |
| Random taskbars and layouts: nothing overlaps occupied space and no metric is lost | Passed |

**The Windows program under Wine 9** with a stand-in taskbar, a small program with the window classes, buttons and clock of a real one. This is not a test on Windows. Wine has no usable UI Automation, so a test build listed the stand-in's child windows instead.

| Situation | Result |
|---|---|
| Taskbar at the bottom, top and left, icons centered or at the left | CPU, GPU and RAM at the left, rates beside the clock, nothing covered |
| 14 and 22 application buttons | With 22, rates moved to the left end and the rest into the floating widget |
| The taskbar disappears for 7 seconds and comes back | The strip hid, the floating widget took over after 5 seconds, and the strip was back within 2.5 seconds without duplicates. The tray icon was added again |
| A window covers the whole display, then closes | The strip hid and came back |
| The taskbar slides out of the display and back | The strip hid and came back within 1.3 seconds |
| The floating widget is dragged | It stayed there, and the position was saved |
| A metric is clicked | Its overlay opened beside it, and the metric was marked |
| Display scaling of 150%, SlothBar started in the background | Strip, floating widget and overlay had the right size and place |

**Found in review and fixed, tested at 150% under Wine and not with different scales on several displays:** the thread that measures the taskbar got positions for a scale of 100% on every display, because the program had not told Windows that it handles scaling.

**Found and fixed:** the strip took the empty desktop for a full-screen program, the floating widget could cover a taskbar that hides itself, and SlothBar quit when it started in the background before the tray was ready.

**Not tested:** real Windows and the real taskbar, UI Automation, window events from Explorer, transparency, several displays, mixed scaling, rotation, high contrast, screen readers, returning the focus, notifications, starting at sign-in, and Windows 10.
