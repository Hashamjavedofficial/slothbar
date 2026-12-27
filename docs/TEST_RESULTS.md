# Test results

Only checks that were run are listed. A passing build proves that the code compiles, and a simulated test proves only the simulated logic.

## 27 December 2026, internet quality against known delay and loss

**Linux x64**, addresses on a tunnel that answers after a fixed delay and drops a known share of the probes. The dropped probes were counted on the tunnel:

| Case | Loss on the tunnel | Loss shown |
|---|---|---|
| Steady 40 ms, and 30 and 50 ms in turn | 0% | 0% |
| Random loss, one address alone | 25.0% | 25.0% |
| Loss in bursts next to a healthy address | 35.7% | 35.7% for that address, 0% for the connection |
| An address that dies next to a healthy one | 45.5% | 45.5% for that address, 0% for the connection |
| Answers after 700 and 950 ms | 0% | 0%, with the right latency |

**Found and fixed by this test:** rounds in which only one address was silent were left out of that address's loss, and an answer after more than 900 ms counted as lost. `cargo test -p slothbar-network` then passed 69 of 69, with 1 ignored. A second round found that a slow name lookup left too little time for the check, which then counted as lost. Such a check is now skipped with a reason.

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

## 27 December 2026, speed tests and public address

**Linux x64**, with the server programs of [Measurement Lab](https://github.com/m-lab/ndt-server) and [LibreSpeed](https://github.com/librespeed/speedtest-go) in a separate network namespace. The kernel limited the line to 100 Mbit/s down and 20 Mbit/s up. These limits include packet headers, so about 95 and 19 Mbit/s of data are the most that can arrive.

| Check | Download | Upload |
|---|---|---|
| Measurement Lab's protocol, encrypted | 95.6 Mbit/s | 19.2 Mbit/s |
| Measurement Lab's protocol, not encrypted | 95.7 Mbit/s | 19.2 Mbit/s |
| LibreSpeed, encrypted | 95.5 Mbit/s | 19.7 Mbit/s |
| Measurement Lab's protocol with a 20 MB limit | 96.3 Mbit/s, 10.5 MB used | 19.2 Mbit/s, 10.5 MB used |
| LibreSpeed with a 20 MB limit | 89.0 Mbit/s, 10.1 MB used | 32.0 Mbit/s, 10.0 MB used |

The last upload is wrong because the test ended while buffers were still filling. Results that hit the limit are marked and left out of the comparison with the plan.

| Check | Expected | Result |
|---|---|---|
| A server with an unknown certificate, for speed tests and the public address | Refused | Refused |
| A web server that is not LibreSpeed | A clear message | Correct |
| The public address from a stand-in for the default service | The address, with a reason for missing IPv6 | Correct |
| `cargo test --workspace` | All pass | All passed, one test skipped because it needs a server |

**Windows code under Wine 9:** both speed tests ran without encryption, with 95.7 and 95.5 Mbit/s down and 19.2 Mbit/s up. Encrypted connections failed, because Wine could not complete the certificate check that Windows provides. In `slothbar-network` only the known socket owner test failed.

**Not tested:** the public servers of Measurement Lab and ipify, which the test machine cannot reach, anything on Windows or macOS itself, encrypted connections on Windows, Wi-Fi, metered connections, IPv6, and speeds above 100 Mbit/s.
