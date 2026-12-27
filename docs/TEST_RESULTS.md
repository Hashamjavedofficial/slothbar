# Test results

Only checks that were run are listed. A passing build proves that the code compiles, and a simulated test proves only the simulated logic.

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

**Not tested:** Windows and macOS, a real GPU, network use per application, display scaling, several displays, a screen reader, and touch.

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
