# Test results

Only checks that were run are listed. A passing build proves that the code compiles, and a simulated test proves only the simulated logic.

## 27 December 2026, independent history check

**Linux x64** (virtual machine), commit b070e7e. The checks try to lose, double or misdate saved data.

| Check | Expected | Result |
|---|---|---|
| The recorder killed at 668 random moments while it writes, rolls up and backs up | Nothing lost after a confirmed write, nothing doubled, no damage | Passed |
| A real file system that fills up while recording, making a backup, upgrading from version 1 and saving settings | Error shown, old files intact, all bytes there after space is free | Passed |
| 107,640 periods in all 598 time zones, half of them close to a clock change, against a separate calculation in Python | Equal | Equal |
| 75 reports on random history at all three levels in 14 time zones, against sums from the database made in Python | Equal bytes, coverage and uncertain bytes in CSV, equal totals in JSON and PDF | Equal |
| A plan that renews on the 30th, through 29 February 2028. A clock that visits the next month and returns | Right totals, no repeated alert | Passed |
| Random rollups with late rows, and deletions against their preview | Equal to the byte | Equal |

The new tests cover the last two rows. Five faults put into the code on purpose were each caught.

**Found and not fixed yet:**

| Fault | Effect |
|---|---|
| Recovery that stops after it moved the damaged database away, or that finds the disk full | The next start begins an empty history without a message. If the last backup is over a day old, an empty one replaces it within seconds |
| A clock at least ten years ahead for over ten minutes | All history is deleted |
| Restoring a backup twice | The history that was replaced first is gone, although the application keeps a copy after one restore |
| A second damaged database | It replaces the first one that was set aside |
| Two copies of SlothBar on one folder, possible if `instance.sock` is missing | All traffic is counted twice |
| Starting with a full disk | Nothing is recorded until SlothBar starts again, also after space is free |
| A mistake in `settings.toml`, with minutes kept longer than the default of 35 days | After ten minutes with default settings, 33,777 of 40,938 saved minutes had become 3,941 hours for good. No bytes were lost |
| A clock that starts in the past and is then corrected | The years between count as "computer off", so gaps look known and forecasts are not held back |
| Restoring a backup from before an alert | The alert appears again |
| Two reports on different plans for the same period and folder | The second overwrites the first |
| More than 12 scheduled reports missed | Only the latest 12 are written, without a message |
| Deleting old history after the clock was once set back | The remaining time can look unmeasured. Traffic is not affected |
| The computer moves to another time zone while SlothBar runs | Days keep the old zone until SlothBar starts again |
| Linux ends the session with SIGTERM | Up to a minute of traffic is lost, as in a crash |

**Not tested:** Windows and macOS, a real loss of power, real sleep, and changing the clock of a real computer. The clock faults were shown with a simulated clock.

## 27 December 2026, independent accuracy check

**Linux x64** (virtual machine, 4 logical processors, no GPU, sensors, battery or Wi-Fi). A separate program read the kernel's counters every 20 to 50 ms while `slothbar-cli` ran.

| Check | Kernel or known value | SlothBar |
|---|---|---|
| Processor use: idle, one busy thread, four, many short programs | 0.54%, 25.32%, 100%, 27.95% | 0.54%, 25.30%, 100%, 27.92% |
| Use of single processors at uneven load | 0.7%, 40.1%, 0.2%, 89.8% | 0.7%, 40.1%, 0.1%, 89.7% |
| Used memory while a program holds 0, 1 and 3 GiB | 621, 1,674 and 3,812 MB | Equal to the megabyte |
| Direct disk writes and reads | 524.3 and 596.1 MB/s, 39.4% and 30.0% busy | 524.3 and 595.8 MB/s, 39.4% and 30.0% busy |
| Bytes received in 12 seconds, with idle and with busy processors | 57,590,594 and 57,497,254 | Equal to the byte. Each speed within 0.8% |
| An adapter replaced under the same name during a transfer | No spike above the 40 Mbps line | New baseline, or a visible gap if the hardware address is the same |
| Pings with a steady 40 ms, and alternating between 30 and 50 ms | 40 ms, 20 ms change within a target | 40.6 ms. Jitter 10.0 ms, the average of both targets |
| Evenly spread packet loss | 21.4% | 21.4% |
| `cargo test --workspace` | All pass | 250 passed, 0 failed |

Tests with random input cover adapter events, unit formatting and the traffic database. Six faults put into the code on purpose were each caught.

**Found and not fixed yet:**

| Fault | Expected | Shown |
|---|---|---|
| Loss of a target whose probes in a round are all lost while another target answers | 35.7%, and a dead target | 0% for both |
| Private memory of six processes that share pages after a fork (Linux) | 410 MB in use | 2,433 MB |
| Use of one busy thread of four when SlothBar may use only one processor (Linux) | 25% | 100% |
| Disk speed after a view was closed for 50 seconds (Linux) | No value yet | 102 MB/s from a copy that had ended |
| Connections per process after the clock was set by 3 seconds (Linux) | 2 of 2 processes matched | 0 of 2 |
| A second program that gets the same process ID within one second (Linux) | No value yet | 18%, mixed from both programs |
| Programs that end between two samples | 28% of the processor | 0.9% in the process list, without a note |

**Windows code under Wine 9:** core 54, hardware 16, network 39 of 40 and native 11 of 14 passed. The four failures are those listed below, which Wine causes. The collector tests stopped at the process test for the same reason.

**Not tested:** anything on Windows or macOS itself, any real GPU, sensor or battery, Wi-Fi, IPv6, and real sleep and resume.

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

## 27 December 2026, history, quotas and reports

Same Linux x64 virtual machine, Rust 1.100.1.

| Check | Result |
|---|---|
| Formatting, Clippy, `cargo deny check`, document links | Passed |
| `cargo test --workspace` | 306 passed, 0 failed |
| Clippy for `x86_64-pc-windows-gnu` with tests | Passed |
| Release window on a virtual display, with a 2 MB plan and 9.5 MB of real traffic | One alert reached a stand-in notification service. It did not repeat in 75 seconds after a restart |
| The same without a notification service | The alert stayed pending and was tried again |
| `slothbar-cli usage`, `report` and `history` on that data | CSV and JSON totals were equal. The PDF page was checked by eye |
| Network and CPU overlays over a day of made-up saved history with a two-hour gap | The 24 hour graph showed the curve and the gap, and today, plan and quota figures matched `slothbar-cli usage` |

The automated tests cover duplicate writes, a write interrupted at each step, a full disk, migration from version 1, a restart within a minute, a damaged database, backup and restore, pruning, totals across levels to the byte, cycles that end on the 31st, and daylight saving changes.

**Not tested:** Windows and macOS at run time, a real desktop's notifications, real sleep, a real full disk or power loss, and more than two minutes of recording at a time.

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

## 27 December 2026, tray, menu bar and packages

**Linux x64** (Ubuntu 24.04 virtual machine, virtual displays, software drawing):

| Check | Result |
|---|---|
| `cargo test --workspace`, Clippy, `cargo deny check` | 257 passed, 0 failed. Clippy and `cargo deny` passed |
| Xfce panel: icon, tooltip, menu, left click opens, close keeps measuring, second start opens the first copy, Quit | Passed by mouse and over D-Bus |
| The Xfce panel is killed and started again | The icon came back and worked |
| The Xfce panel is gone for good | The window opened again after 15 seconds |
| Waybar on Sway (Wayland): icon, close, reopen, quit | Passed |
| LXQt panel: registration, close, reopen, second start, quit | Passed over D-Bus. The icon was not confirmed in a picture |
| A notification on Xfce with `<`, `>` and `&` in its text | Shown as written |
| DEB on a clean Ubuntu 24.04: install with dependencies, start, install again, remove | Passed, and the data stayed. Built before the latest changes. The current one was built in a clean system and its program started |
| RPM on Fedora 43: verify, command line tool, replace, remove | Passed without checking dependencies. Built before the latest changes |
| AppImage | Its window opened. The bundled libraries were used |

**Found and fixed:** SlothBar quit at once when it started in the background, because the tray was not ready yet. `scripts/smoke_window.sh` now covers it.

**The Windows installer under Wine 9**, built with `x86_64-pc-windows-gnu`. This is not a test on Windows:

| Check | Result |
|---|---|
| `packaging/windows/check_installer.py`: install, list the application, run the command line tool, replace an older copy, remove, keep data and foreign files | All 14 checks passed |
| Install and uninstall while a copy is running | Both stopped with exit code 2 and changed nothing |

**macOS:** the code passes Clippy for `aarch64-apple-darwin`. Nothing was linked or run.

**Not tested:** anything on a Mac or on real Windows, the [Packages workflow](PACKAGING.md#build-them) and with it packages built on Ubuntu 22.04, GNOME, KDE Plasma, Cinnamon, MATE, several displays, scaling other than 100%, screen readers, a real sign-in, and ARM64.
