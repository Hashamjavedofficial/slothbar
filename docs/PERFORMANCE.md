# Performance

## Budgets

| Scenario | Target |
|---|---|
| Background: strip visible, everything else closed | Under 0.3% CPU and 35 MB resident memory |
| Active: dashboard or overlay open | Under 1% CPU and 75 MB |
| Cold start to usable controls | Under 1 second |
| Overlay to first useful frame | Under 100 ms |

CPU is a share of the whole machine. Memory is resident set size on Linux. The equivalent for Windows and macOS will be chosen with their first measurements.

## Measurements

### 27 December 2026, first baseline

Release build, Ubuntu 24.04 virtual machine, 4 logical processors at 2.3 GHz, one-second sampling. One run of 30 seconds each after a 5-second warm-up, read from `/proc`.

| Program | CPU | Resident memory | Of which private | Threads |
|---|---|---|---|---|
| `slothbar-cli stream cpu memory network` | 0.02% | 3.5 MB | 0.5 MB | 10 |
| `slothbar` window with the process list | 0.25% | 117 MB | 39 MB | 20 |

The network collector alone, measured the same way after adapter types and routes were added: 0.01% CPU, 3.7 MB resident, 0.4 MB private. One sample took about 0.5 ms. Quality checks of two local addresses used no measurable CPU over 30 seconds.

Encrypted connections for speed tests and the public address added 2.5 MB to the program file (15.9 to 18.4 MB on Linux). Without them turned on, they add one sleeping thread. The processor use of a running test was not measured.

**How to read this:** the engine is far below the budget. The window is not, but the machine had no GPU, so drawing ran on a software renderer whose code and buffers count as memory here. This says nothing reliable about Windows with a real GPU. One short run also cannot show leaks or variation.

### 27 December 2026, opening an overlay

Release build on the same virtual machine with software drawing, CPU overlay, 3 runs each, from the request to the first finished frame.

| Situation | Time |
|---|---|
| The main window is open | 10 ms, 10 ms, 10 ms |
| Only the tray is there | 194 ms (first run after the build), 61 ms, 61 ms |

The first frame of a list with 500 processes takes about 3 ms to lay out, and later frames less than 0.3 ms, without drawing.

**How to read this:** without a main window, most of the time goes into creating a window and its graphics context. That depends on the graphics driver, so it has to be measured again on Windows.

**Not measured:** startup, overlay latency on Windows, disk writes, wakeups, battery use, and anything on Windows or macOS.

### 27 December 2026, dashboard and floating widget

Release build on the same kind of virtual machine (4 logical processors) with software drawing and one-second sampling. Two sessions with one run of 12 seconds each. The dashboard was measured first.

| Situation | CPU | Resident memory | Of which private | Threads |
|---|---|---|---|---|
| Overview and floating widget open | 1.19% and 1.23% | 125 MB | 40 MB | 26 |
| Only the floating widget, after an overlay was opened and the main window closed | 0.17% in both | 136 MB | 54 MB | 26 |

Later that day, with a day of saved history and in one run of 8 to 10 seconds per page, in percent of all processors: the timeline of 24 hours used 3.3%, of which about 2 points were software drawing, and the reports page 1.0%.

**How to read this:** the open dashboard is over the processor budget, and both are over the memory budget. As in the first baseline, software drawing is part of both numbers. Private memory did not fall when the main window closed. Runs this short cannot tell memory kept for reuse from a leak, so this needs a longer test.

### 27 December 2026, hardware collectors

Release build on a similar virtual machine (4 logical processors at 2.6 GHz, about 90 processes). One run of 30 seconds each after a 5-second warm-up, two at a time.

| Program | CPU | Resident memory | Of which private |
|---|---|---|---|
| `slothbar-cli stream cpu memory gpu sensors battery` | 0.02% | 3.8 MB | 0.5 MB |
| `slothbar-cli stream cpu memory gpu disk processes` | 0.05% | 4.1 MB | 0.8 MB |

Every collector was then opened and closed 60 times within 30 seconds. Open files stayed at 4 and threads at 10. Private memory rose from 0.7 to 0.9 MB, and more slowly towards the end. After closing, 10 seconds passed without measurable processor time.

The machine had no GPU, sensors or battery, so those collectors only found nothing. This says nothing about Windows.

### 27 December 2026, tray only on Linux

Release build on the same kind of virtual machine, started with `--background`, Xfce panel, default settings. One run of 30 seconds after a 10-second warm-up.

| Processor | Resident memory | Of which private |
|---|---|---|
| 0.03% | 9.9 MB | 7.5 MB |

This is without any window since the start. After a window was open, more stays in use, as listed under [known issues](KNOWN_ISSUES.md#limits-of-the-current-baseline).

### 27 December 2026, taskbar strip under Wine

Release build for Windows under Wine 9 on the first virtual machine, one-second sampling, with software graphics. One run of 20 and 15 seconds, read from `/proc` for the SlothBar process, which includes Wine's own libraries.

| State | CPU | Private memory | Proportional memory |
|---|---|---|---|
| Strip and tray icon, no window | 0.11% | 30 MB | 36 MB |
| The same with the main window open | Not comparable | 79 MB | 147 MB |

**How to read this:** a window drawn by egui adds far more than the strip needs. The absolute numbers say little about Windows, where the graphics driver, UI Automation and the system's own libraries differ. Wine also draws every frame in software, so the processor time of the window means nothing.

This build came before the Windows graphics collector. With it, the same background state takes 78 MB of private and 148 MB of proportional memory under Wine, because asking for graphics devices loads Wine's software renderer. Whether real Windows loads anything comparable has to be measured there.

### 27 December 2026, history

Release build on the same virtual machine, with `cargo run --release -p slothbar-storage --example history_benchmark`. It simulates 60 days with three adapters, metrics, and 250 processes in the last week. Queries are the median of five runs with a warm disk cache.

| Measurement | Result |
|---|---|
| Recording, including the simulation | 0.8 s per simulated day |
| Slowest single write, with hourly maintenance | 61 ms |
| Database size | 33.8 MB |
| Traffic totals for everything | 39 ms |
| Traffic chart per day | 89 ms |
| Processor chart for 24 hours | 0.4 ms |
| Applications at a past moment | 0.06 ms |
| Open with an integrity check | 129 ms |

A simulated year, measured shortly before graphics processors had their own history, was as large as 60 days were then: 30 MB. The size stays level because old detail moves to coarser levels. Opening the database takes part of the startup budget, and a slow disk will need longer.

The release window ran for 40 seconds with history, a plan and the process list on: 120 MB resident with the same software renderer, and 23 threads. This is one short run.

### 27 December 2026, first runs on real Windows

Release build of commit 07e680f on a Windows 11 Pro laptop (build 26200, 12 logical processors, one 1920 × 1080 display, 53-pixel taskbar) with one-second sampling. The laptop was in normal use, with other programs busy. Three runs, with samples of 10 to 40 seconds. Processor time comes from Windows' own count for the process.

| State | CPU | Private memory | Private working set | Working set |
|---|---|---|---|---|
| Strip and tray icon, no window | 0.11%, 0.11%, 0.10% | 28, 27, 29 MB | 24 MB (one run) | 58 MB (one run) |
| CPU overlay open | 0.30%, 0.40%, 0.27% | 122, 121, 122 MB | 100 MB (one run) | 176 MB (one run) |
| 1 to 17 seconds after closing it | 1.73%, 0.12%, 0.14% | 46, 47, 45 MB | Not reliable | 89 MB (one run) |

The overlay window appeared 501, 251 and 304 ms after the click. That is the window, not the first useful frame.

**How to read this:** the background state is within the processor budget. For memory it depends on the count: private memory and the private working set are within 35 MB, and the whole working set, which includes system libraries shared with other programs, is not. An open overlay is over its memory budget of 75 MB, and it opens more slowly than the budget of 100 ms.

**Not explained:** in the second run, processor use rose to 3.05% for about 20 seconds, starting 11 to 21 seconds after the overlay was closed. In that time the drawing thread was busy and memory was as high as with an open overlay, so an overlay was probably open and in use. The script did not record the windows. The 1.73% in the first run may have the same cause.

**Found:** the invisible parent window of the overlays was not destroyed after they closed. It is now. The 20 MB that stay after closing do not come from it, as the next run shows.

### 28 December 2026, five overlays on real Windows

Release build of commit a8612c5 on the same laptop, now with three displays at 110% (2560 × 1440, 1920 × 1080 and 1080 × 1920). The CPU overlay was opened and closed five times within about a minute. The laptop was busy, with processor use of 89% at the start.

| Moment | Private memory | Handles |
|---|---|---|
| Before the first overlay | 27 MB | 385 |
| 2 seconds after closing, rounds 1 to 5 | 99, 104, 105, 100, 104 MB | 451 each time |
| 40 seconds after the last one | 48 MB | 448 |

The overlay window appeared after 521, 503, 132, 140 and 136 ms. In the 40 seconds after the last overlay closed, SlothBar used 0.22% of the processor, and no overlay opened in that time.

**How to read this:** nothing piles up over five rounds. Most of the memory is given back only some seconds after closing, and about 20 MB stay, which is still over the budget for the background. The first overlay after a pause takes about half a second. Processor use was higher than in the first runs, and one run on a busy computer with more displays cannot say why.

## Rules

- Measure release builds, and record the commit, system, hardware, sampling settings and duration.
- Investigate a rise of more than 10% in CPU or memory, or 15% in startup time, before merging.
- Report skipped measurements. Do not estimate them.
