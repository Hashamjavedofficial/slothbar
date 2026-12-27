# Technical decisions

Each entry gives the choice, the reason and what would change it. Dates are when it was decided.

## 1. egui and eframe with the OpenGL renderer (2026-12-27, provisional)

**Why:** native Rust, one code base for three systems, AccessKit accessibility and full control over small, dense drawings. Tauri would add a system web view to a program that must stay small, and separate native interfaces would triple the work.

**Not proven:** memory. The first measurement is above the 35 MB background budget, on a software renderer that inflates it. See [PERFORMANCE.md](PERFORMANCE.md).

**Revisit:** before phase 4, by measuring an egui strip against a small native one on real Windows hardware. If egui is over budget, the strip becomes native and egui draws only overlays and the dashboard, created on demand. The engine does not depend on either.

## 2. `sysinfo` as the baseline collector (2026-12-27)

**Why:** maintained, covers three systems, and gives real readings from the first day.

**Limits:** it reports no GPU engines, performance and efficiency cores, compressed memory or adapter types. Native collectors replace it topic by topic through the `Collector` trait.

## 3. One thread per collector, no async runtime (2026-12-27)

**Why:** collectors are short blocking system calls. A thread isolates a slow driver, and an idle one costs a small stack and no wakeups. Tokio would add size and still need blocking threads.

**Revisit:** when internet quality or router monitoring needs many concurrent connections.

## 4. Collection follows demand (2026-12-27)

**Why:** closing an overlay must stop its cost. Reference-counted guards make that automatic, and tests can check that counts return to where they started.

## 5. SQLite, bundled (2026-12-27)

**Why:** transactional, inspectable and needs no server. Bundling it gives every system the same version, at the cost of a C compiler during the build.

## 6. A decreasing 64-bit counter is a reset (2026-12-27)

**Why:** a real 64-bit wrap would take centuries. A 32-bit wrap is accepted only if it implies less than half the range, because a reset would otherwise look like gigabytes of traffic. Intervals over a minute, including sleep, become gaps. This can undercount. It never invents traffic.

## 7. Apache License 2.0 (2026-12-27)

**Why:** permissive and widely understood, with an explicit patent grant that MIT lacks. `cargo deny` accepts only compatible permissive licences for dependencies, plus the font licences that egui needs.

## 8. Rust 1.95 minimum, 1.100.1 pinned (2026-12-27)

**Why:** `sysinfo` 0.40 and egui 0.38 require 1.95. The pinned toolchain gives everyone the same formatter and lints. The minimum version is declared but not yet tested in CI.

## 9. One advisory tool (2026-12-27)

**Why:** `cargo audit` and `cargo deny` read the same RustSec database. `cargo deny` also checks licences and sources, so only it runs, and exceptions are recorded in one place: `deny.toml`.
