# Test results

Only checks that were run are listed. A passing build proves that the code compiles, and a simulated test proves only the simulated logic.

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
