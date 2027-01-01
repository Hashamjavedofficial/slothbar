# Performance

## Budgets

| Scenario | Target |
|---|---|
| Background: strip visible, everything else closed | Under 0.3% CPU and 35 MB resident memory |
| Active: dashboard or overlay open | Under 1% CPU and 75 MB |
| Cold start to usable controls | Under 1 second |
| Overlay to first useful frame | Under 100 ms |

CPU is a share of the whole machine. Memory is resident set size on Linux. The equivalent for Windows and macOS will be chosen with their first measurements.

## Where it stands

As of 28 December 2026. Details and limits are in the sections below.

| Budget | Real Windows 11 laptop | Linux virtual machine, software drawing |
|---|---|---|
| Background CPU, 0.3% | Met: 0.10% to 0.13% | Met: 0.04% without a window, 0.05% to 0.07% with the floating widget |
| Background memory, 35 MB | Met by private memory (27 to 33 MB) until the main window was open once. [Just missed after that](#28-december-2026-main-window-without-a-graphics-driver-on-real-windows) (35.4 MB). Not met by the whole working set (58 MB) | Met without a window (10 MB resident) and with the floating widget (24 MB). [Met after the main window was open](#28-december-2026-main-window-without-a-graphics-driver) (25 to 29 MB) |
| Active CPU, 1% | Met with one overlay: 0.27% to 0.40%. Dashboard not measured | Met: 0.2% to 0.3% with the dashboard |
| Active memory, 75 MB | [Met with one overlay](#28-december-2026-overlays-without-a-graphics-driver-on-real-windows): 36 MB private, and [with the main window](#28-december-2026-main-window-without-a-graphics-driver-on-real-windows): 42 MB | Met with an overlay (27 MB) and [with the dashboard](#28-december-2026-main-window-without-a-graphics-driver) (28 to 30 MB, 39 MB after two hours) |
| Start, 1 second | Not measured | Met: 0.07 s until the window can be seen |
| Overlay, 100 ms | [Met in the latest run](#1-january-2027-first-overlay-on-real-windows): 68 ms for the first, then 32 and 34 ms. A disturbed run before it took 103 ms for the first | Met: 20 to 34 ms from the floating widget |

## How to measure

`slothbar-bench` measures in the same way every time. It is not part of a release.

```sh
cargo build --release -p slothbar -p slothbar-bench
cd target/release

# Processor time, memory, threads, handles, wakeups and disk writes. Starts the program 3 times.
./slothbar-bench usage --scenario background --save background.json -- ./slothbar --background
./slothbar-bench usage --scenario dashboard --save dashboard.json -- ./slothbar
./slothbar-bench usage --seconds 1800 --runs 1 --scenario soak -- ./slothbar

# The time until the first frame is on the screen.
./slothbar-bench startup --runs 10 -- ./slothbar

# Without a window. `overlays` fails if threads, handles, topics or memory stay behind.
./slothbar-bench overlays
./slothbar-bench first-readings
./slothbar-bench collectors
./slothbar-bench history

# Fails if the second report is clearly worse, by the limits under "Rules".
./slothbar-bench compare before.json after.json
```

Each start uses an empty data folder, so the user's own history is never touched. `usage --pid` measures a program that is already running. To see how long real overlays take to open, start `slothbar` with `SLOTHBAR_LOG=slothbar::timing=debug`. On Windows, send its error output to a file, because it has no console.

Which memory figure to use:

- **Resident memory** (the working set on Windows) counts shared libraries in full. The budgets use it.
- **Private memory** leaves out what other processes share. On Linux it drops when a second program uses the same libraries, so do not compare runs in which other windows were open.
- **Memory of its own** (`anonymous_mb`, Linux only) is heaps, stacks and buffers. It does not depend on other programs, so growth is judged by it.

Processor time on Linux is counted in steps of 10 ms. A run of 25 seconds on 4 processors therefore resolves 0.01%.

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

### 27 December 2026, repeated runs and leak checks

Release build of the commit that added `slothbar-bench`, based on bdc74f6. Ubuntu 24.04 virtual machine, 4 logical processors (Intel Xeon at 2.1 GHz), 16 GB of memory, no battery or GPU, about 100 processes. Xvfb display with software drawing, one-second sampling, default settings. Three runs of 25 seconds after a 6-second warm-up, with the lowest and highest in brackets. Other tests ran on the machine at the same time.

| Scenario | CPU | Resident memory | Of its own | Threads | Wakeups per second |
|---|---|---|---|---|---|
| Engine, history and drawing the strip, without showing it | 0.04% (0.03 to 0.05) | 10.8 MB | 1.4 MB | 16 | 10 |
| `--background`, with the floating widget that Linux shows by default | 0.14% (0.13 to 0.16) | 120 MB | 39 MB | 33 | 174 |
| Dashboard and floating widget | 1.32% (1.30 to 1.43) | 126 MB | 41 MB | 33 | 304 |

**Most of the memory of a window is the graphics library.** An allocation trace of the earlier, simpler window found about 5 MB from SlothBar and egui in a heap of 49 MB. The program code of the software renderer adds about 64 MB of resident memory (54 MB LLVM, 10 MB Mesa). So making SlothBar's own data smaller cannot bring a window under the budget. Drawing in another way might. The real laptop has a graphics driver instead of this renderer, and its share was not measured.

**The dashboard drew too often.** Each collector kept its own time, so their results arrived spread over the second and each one caused a new frame. In a trial build, collectors with the same interval measured at the same moment:

| Dashboard, runs of 20 or 25 seconds | CPU | Wakeups per second |
|---|---|---|
| As it is, 5 runs | 1.30% to 1.43% | 286 to 306 |
| Measuring at the same moment, 4 runs | 0.50% to 0.53% | 90 to 92 |
| Repeated on a newer version (3f24fdc), as it is, 3 runs | 1.29% to 1.40% | 258 to 273 |
| The same version, measuring at the same moment, 3 runs | 0.53% to 0.54% | 82 to 86 |

All collectors now keep one beat. The final change, measured at the same time as the version just before it, on a similar machine with 3 runs of 20 seconds each: 0.40% to 0.43% instead of 0.88% to 1.13%, and 88 to 92 wakeups per second instead of 200 to 262. This is within the processor budget of 1%. A second check on the first machine gave 0.55% (0.53 to 0.55) instead of 1.43% (1.43 to 1.50), and 88 wakeups per second instead of 262.

**Start and overlays**

| Measurement | Result |
|---|---|
| Start to the first frame, 10 runs with files in memory | 111 ms (92 to 126) |
| The same after emptying the file cache, 5 runs. Libraries that other programs had open stayed in memory | 117 to 137 ms |
| Overlay opened from the floating widget, 10 times, until its first frame is finished | 9 to 16 ms |
| The same with the dashboard open, 12 times | 13 to 20 ms |
| Fresh process list in a newly opened overlay | 10 to 25 ms |
| Processor use per process in a newly opened overlay | 0.5 s, because it is the difference between two measurements |

**Leaks**

| Check | Result |
|---|---|
| 800 overlays opened and closed, without a window | Threads, handles and topics back to the start. 0.4 KB left per overlay, and 1.0 to 1.2 KB in later runs of an older and a newer version side by side |
| The main window opened and closed 32 times | Threads and open files back to the start. Memory of its own rose from 40 to 86 MB in the first 8 times, then to 89, 90 and 90 MB. It levels off, but is not given back |
| Earlier build (0d6c6f5), engine and strip for 30 minutes | 9.9 MB resident, 0.04% CPU. Growth of 6 KB a minute, which is the history of the last hour filling up. 26 KB a minute written to disk |
| Dashboard and floating widget open for 30 minutes (a65ac32) | 0.61% CPU. Threads stayed at 31, open files between 19 and 22. Memory of its own rose from 41 to 47 MB, by 0.5 MB a minute in the first 8 minutes and then steadily by 0.1 MB a minute. 49 KB a minute written to disk |
| The same for 89 minutes on a newer version (3513fa07) | 0.57% CPU. 31 threads and 19 open files at the end. Memory of its own rose from 40 to 52 MB and then stopped, as shown below |

**How to read this:** the growth in the overlay check follows time, not the number of overlays. With 400 overlays each, 4.19 MB were in use at the end when each stayed open three times as long, and 3.54 MB otherwise, both from about 2.8 MB. The history of the last hour fills up meanwhile. Keep the default `--hold`, because a longer one can fail the check without a leak. The growth of the dashboard has the same reason, and it stopped in this run. [A later run of two hours](#28-december-2026-main-window-without-a-graphics-driver) slowed down but did not stop.

| Growth of the dashboard, KB a minute | Normal, keeps one hour | Trial build that keeps 5 minutes |
|---|---|---|
| Minutes 0 to 10 | 454 | 411 |
| Minutes 10 to 20 | 127 | 15 |
| Minutes 20 to 30 | 144 | 40 |
| Minutes 30 to 40 | 147 | 7 |
| Minutes 40 to 60 | 121, 114 | Not run |
| Minutes 60 to 80 | 34, 18 | Not run |
| Minutes 80 to 89 | 1 | Not run |

The trial build kept 150 samples of the busiest processes instead of 1,800, and 300 points of each graph instead of 3,600.

**Found and fixed**

| Problem | Before | After |
|---|---|---|
| The record of the busiest processes kept room for every process | 84.8 MB for an hour with 300 processes | 9.7 MB |
| Every overlay left its widget state behind while another window stayed open | 10.5 KB per overlay | 0.4 KB |
| An overlay opened again soon after closing waited for the rest of the interval | Process list after 1.4 s | 10 ms |

**Time for one measurement**, 50 each: processes 2.2 ms (longest 12.4 ms), connections 2.7 ms, network use per process 2.6 ms, and every other collector under 0.7 ms at the middle. GPU, sensors and battery found nothing to read here.

**The Windows program under Wine 9** (0d6c6f5, with one unsupported call removed from a private copy of `sysinfo`): overlays opened from the floating widget 24 times left threads and handles where they were. Memory of its own rose from 76 to 121 MB with the first overlays and then to 125 MB. While an overlay was open, the main thread woke up about 35,000 times a second and used half a processor. Wine reported a pending repaint that it never delivered. The laptop did not show this, so it is probably a fault of Wine.

**Not measured:** runs longer than two hours, GPU use, battery use, other sampling modes, heavy load, large transfers, VPNs, several displays, sleep and resume, start on real Windows, and anything on macOS.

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

### 27 December 2026, overlays without a graphics driver

Overlays and the floating widget are now drawn by the processor while the main window is closed ([decision 29](TECHNICAL_DECISIONS.md#29-windows-are-drawn-by-the-processor-2026-12-27-provisional)). Release builds before (1e922c75) and after the change, on the Ubuntu virtual machine with 4 processors, Xvfb and Openbox. One run each.

| Real application, started with `--background` | Before | After |
|---|---|---|
| Floating widget: resident memory, of its own | 120 MB, 38 MB | 23 MB, 3 MB |
| With the network overlay: the same | 123 MB, 39 MB | 27 MB, 4 MB |
| After five overlays were opened and closed | 123 MB, 39 MB | 26 MB, 5 MB |
| Threads with the widget | 31 | 22 |
| Processor time of the widget in 10 seconds | 40 ms | 20 ms |
| Until an overlay is shown, 6 times | 9 to 15 ms | 21 to 24 ms |

Before, the driver and an invisible window were already loaded for the widget, so opening another window was quick. Now the time includes laying the overlay out once before its window exists.

| CPU overlay with sample data | OpenGL | Without |
|---|---|---|
| Resident memory, of its own | 119 MB, 41 MB | 20 MB, 5 MB |
| Processor time for 250 pointer movements over it in about 5 seconds | 5190 ms | 680 ms |

The first windows of a new process, which no other window prepared: a small test window (`cargo run --release -p slothbar-window --example repeat`) was shown after 19 to 20 ms every time, and memory stayed level. Under Wine 9 the same took 59 ms once and then 26 to 28 ms. Two overlays with sample data took 24 MB of its own there, against 67 MB with OpenGL.

**How to read this:** the driver on this machine is a software renderer, which makes OpenGL look worse than a real one would. The laptop has to show what the change saves there. Memory that the main window's driver took is still not given back when the main window closes: 124 MB resident afterwards. Opening and closing the main window 30 times brought it to 177 MB, 91 MB of its own. It grew by 47 MB of its own in the first 12 rounds, by 5 MB in the next 8, and by 2 MB in the last 10.

**Repeated on another machine of the same kind** (6df7c1f against 3513fa07, started with `--background`, 3 runs of 15 seconds each at the same time):

| Floating widget | Before | After |
|---|---|---|
| Resident memory, of its own | 118 MB, 38.6 MB | 24 MB, 3.7 MB |
| CPU | 0.10% (0.08 to 0.10) | 0.07% (0.05 to 0.07) |
| Threads | 31 | 22 |
| Wakeups per second | 82 | 29 |

Overlays for processor, graphics, memory and network were then opened from the widget and closed with Escape 451 times. Every one was shown, after 20 to 34 ms with a middle of 23 ms. Threads stayed at 22 and open files at 19. Memory of its own rose from 3.7 to 10.5 MB, about 10 KB per overlay beyond the first ones, and resident memory reached 32.5 MB. The version before grew by about 12 KB per overlay. Most of this is the record of the busiest processes, which gets extra samples when an overlay opens: in a build that keeps 150 samples, the growth had fallen to about 2 KB per overlay after 300 openings. A small leak below that cannot be ruled out.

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

### 28 December 2026, overlays without a graphics driver on real Windows

Release build of commit baea472 on the same laptop and displays, with the main window closed. The CPU overlay was opened and closed 20 times within about 40 seconds. "Private working set" is the number that Task Manager shows.

| Moment | CPU | Private memory | Private working set | Handles |
|---|---|---|---|---|
| Before the first overlay | 0.13% | 28.9 MB | 25.1 MB | 404 |
| First overlay open | Not measured | 35.9 MB | 31.6 MB | 447 |
| After closing, rounds 5, 10, 15 and 20 | Not measured | 31.8, 32.9, 32.9, 32.9 MB | 27.7, 28.4, 28.5, 28.7 MB | 444, 444, 444, 439 |
| 20 seconds after the last one | 0.13% | 31.9 MB | 28.3 MB | 439 |
| After opening the main window once and an Explorer restart | Not measured | 47.4 MB | 33.0 MB | 502 |

From the click to the first picture, by SlothBar's own log: 153 ms for the first overlay, then 41 to 72 ms, with a median of 61 ms.

**How to read this:** an open overlay takes 7 MB, against about 94 MB with OpenGL on the same laptop. Memory with an overlay, memory after it and processor use are within the budgets, and so is every opening except the first. After the main window and the Explorer restart, memory was over the budget of 35 MB. The next run shows that the main window causes this.

**Changed since:** when the pointer first reaches a metric on the strip, SlothBar now creates its event loop and one window that is never shown. The first overlay then finds most of what Windows loads for any window. Under Wine 9 the first overlay took 73 and 75 ms before and 42 to 44 ms after the change, with 0.3 seconds between pointing and clicking. Later ones take about 30 ms there. What remains is mostly showing the first window. A click without a pause gains less. Not measured on real Windows.

### 28 December 2026, memory after the main window on real Windows

Release build of commit beec6c4, from before the preparation for the first overlay, on the same laptop and displays. The laptop was busy: SlothBar showed 100% processor use while its window was open.

| Moment | Private memory | Private working set | Handles |
|---|---|---|---|
| Before the first overlay | 29.0 MB | 25.0 MB | 404 |
| First overlay open | 35.1 MB | 31.5 MB | 444 |
| After closing the fifth overlay | 31.9 MB | 27.9 MB | 452 |
| 15 seconds after the main window closed | 48.5 MB | 32.9 MB | 504 |
| 25 seconds after an Explorer restart | 45.6 MB | 32.2 MB | 505 |

The overlays were shown after 144, 180, 81, 84 and 71 ms, and beside the main window after 55 and 51 ms.

**How to read this:** the main window leaves about 17 MB behind, and the Explorer restart adds nothing. The private working set stays within 35 MB, and private memory does not. On a busy computer the second overlay was over the budget of 100 ms too.

### 28 December 2026, main window without a graphics driver on real Windows

Release build with the program code of commit 72c0d67 on the same laptop and displays.

| Moment | Private memory | Private working set | Handles |
|---|---|---|---|
| Before the first overlay | 27.9 MB | 24.5 MB | 404 |
| The pointer has reached the strip | 28.1 MB | 24.7 MB | 427 |
| After closing the fifth overlay | 31.2 MB | 27.3 MB | 442 |
| Main window open for 21 seconds | 41.9 MB | 38.0 MB | 469 |
| 40 seconds after the main window closed | 35.4 MB | 30.1 MB | 487 |

While the mouse wheel turned over the applications page for 4.4 seconds, the window answered after 1 ms in the middle, 8 ms at 95% and 41 ms at most, and SlothBar used 2.7% of all processors.

The overlays were shown 152, 116, 72, 84 and 64 ms after they were asked for, and later ones after 76, 67 and 58 ms. For the first, creating the window took 84 ms, against 15 to 34 ms later.

**How to read this:** the open main window is well within the budget of 75 MB. After closing it, private memory is 0.4 MB over the budget of 35 MB, instead of 11 to 14 MB before. The preparation at the first touch of the pointer does not bring the first overlay under 100 ms on this laptop.

### 1 January 2027, first overlay on real Windows

Release build of the commit that creates the next overlay's window when the pointer reaches the strip ([decision 29](TECHNICAL_DECISIONS.md#29-windows-are-drawn-by-the-processor-2026-12-27-provisional)), on the same laptop with one display at 110%. A script moved the pointer onto the strip, waited 0.9 seconds and clicked. The times are from SlothBar's log, from the request to the first finished frame.

| Overlay | Before, 28 December | Now |
|---|---|---|
| First after the start | 125 to 153 ms | 68 ms |
| Second | 86 ms in the last run | 32 ms |
| Third | | 34 ms |

Of the 68 ms, getting the window took 2 ms, connecting screen readers 27 ms and showing the window 15 ms. Private memory was 14.2 MB before the pointer reached the strip, 14.3 MB after it had been there without a click, and 17.7 MB after the three overlays.

**How to read this:** it is one run of three overlays. In a run an hour earlier the first overlay took 103 ms, 77 of them for showing the window, and it was probably disturbed by somebody using the mouse. Somebody who clicks at once after reaching the strip gains less, because the window is not ready by then.

### 28 December 2026, main window without a graphics driver

The processor now draws the main window too ([decision 29](TECHNICAL_DECISIONS.md#29-windows-are-drawn-by-the-processor-2026-12-27-provisional)). Release builds on the Ubuntu virtual machine with 4 processors, Xvfb and Openbox, with the timeline page at 972 × 640. One run each, except where the text says otherwise.

| Main window | OpenGL | Without |
|---|---|---|
| Resident memory, of its own | 123 MB, 39 MB | 28 MB, 4 MB |
| Threads | 32 | 23 |
| Processor time in 10 seconds without input | 150 ms | 90 ms |
| Processor time for 100 pointer movements in about 2 seconds | 3080 ms | 150 ms |
| After it was closed for the first time | 124 MB | 24 MB, 4 MB |
| After it was opened and closed 30 times | 177 MB, 91 MB | 25 MB, 5 MB |

The figures for OpenGL after closing are [from the day before](#27-december-2026-overlays-without-a-graphics-driver).

| Size of the main window | Resident memory | 100 pointer movements | 120 steps of the mouse wheel |
|---|---|---|---|
| 972 × 640 | 28 MB | 150 ms | 910 ms |
| 1910 × 1040 | 34 MB | 160 ms | 920 ms |
| 3830 × 2100, at 200% | 59 MB | 180 ms | 1080 ms |

Before pictures that did not change were skipped, 100 pointer movements took 330, 530 and 1120 ms. Drawing and showing one picture took 1.3 ms in the smallest window (middle value) and 4.5 ms in the largest, with a slowest one of 20 ms.

`slothbar-bench`, 3 runs of the dashboard: 0.19% CPU (0.19 to 0.20), 28 MB resident, 5.4 MB of its own, 23 threads, 43 wakeups per second. The window was on the screen 41 ms after the start (37 to 47 ms, 10 runs).

**How to read this:** the driver on this machine is a software renderer, which makes OpenGL look worse than a real one would. The memory figures without it do not depend on that. The laptop still has to show memory with the main window open and after it.

**Repeated on another machine of the same kind** (9a847a1 against 571a8ea, both at the same time):

| Main window | OpenGL | Without |
|---|---|---|
| Resident memory, of its own, 3 runs of 20 seconds | 126 MB, 40 MB | 30 MB, 5.5 MB |
| CPU | 0.54% (0.51 to 0.54) | 0.29% (0.28 to 0.29) |
| Wakeups per second | 87 | 42 |
| Start by SlothBar's own log, 10 times | 107 ms (102 to 116) | 54 ms (52 to 58) |
| Start until a pixel of the window is light on the screen, 10 times | 145 ms (109 to 174) | 70 ms (48 to 82) |
| 3830 × 2100 at 100%, one run: CPU without input, resident memory | 3.05%, 151 MB | 0.57%, 59 MB |
| The same size: 100 pointer movements, 60 steps of the mouse wheel | 8690 ms, 22510 ms | 260 ms, 740 ms |

The main window was opened and closed 32 times. It left 28 MB after 8 rounds and 29 MB after 32, with threads and open files level.

**Two hours with the dashboard open:** 0.27% CPU, 23 threads and 21 open files, and 39 MB resident at the end. Memory of its own rose from 6.3 to 14.6 MB:

| Growth, KB a minute | Normal, keeps one hour | Trial build that keeps 5 minutes |
|---|---|---|
| Minutes 0 to 10 | 176 | 96 |
| Minutes 10 to 34 | 109 to 112 | 0 to 5 |
| Minutes 34 to 60 | 106 to 109 | Not run |
| Minutes 60 to 100 | 24, 20, 19, 13 | Not run |
| Minutes 100 to 120 | 30, 32 | Not run |

**How to read this:** growth falls to about a fifth when the kept hour is full, but it did not stop within two hours, unlike in the [run of 89 minutes](#27-december-2026-repeated-runs-and-leak-checks) before. The trial build stays almost level, so the rest comes with the kept readings and not with drawing. Samples with more processes that replace smaller ones could explain it: programs were built on the machine during the last 20 minutes. That is not proven. A smaller database cache made no difference. A run over a night would settle it.

## Rules

- Measure release builds, and record the commit, system, hardware, sampling settings and duration.
- Investigate a rise of more than 10% in CPU or memory, or 15% in startup time, before merging.
- Report skipped measurements. Do not estimate them.
