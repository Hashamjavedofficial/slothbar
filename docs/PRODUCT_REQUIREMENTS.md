# Product requirements

Last updated: 27 December 2026. Status: baseline before production code.

SlothBar is a free, open-source desktop monitor. Its job is to let someone notice a slowdown, click the metric, see which application is responsible, and return to work without losing focus.

Requirement IDs match [FEATURE_MATRIX.md](FEATURE_MATRIX.md). Delivery order is in [ROADMAP.md](ROADMAP.md), and platform limits are in [PLATFORM_SUPPORT.md](PLATFORM_SUPPORT.md).

## Who it is for

| User | Needs |
|---|---|
| Everyday user | Find out why the computer or connection is slow, without technical knowledge |
| Developer | Spot a runaway build, container or language server, and see child processes |
| Gamer or creator | Watch GPU, VRAM and temperature with almost no overhead |
| Person with a data cap | Know what was used, what remains, and what used it |
| Laptop user | Keep monitoring without draining the battery |
| Keyboard or screen-reader user | Do all of the above without a mouse |

## Principles

1. **Answer first.** One click from the taskbar to the likely cause.
2. **Never invent a reading.** A missing value states why it is missing and what the user can do.
3. **Local and private.** No account, telemetry or advertising. No outbound connection the user did not enable.
4. **Works without elevation.** Optional permissions add detail. They never unlock the basics.
5. **Overhead is a feature.** Collect only what is visible, recorded or needed for an alert.
6. **Always reachable.** If the taskbar integration fails, SlothBar is still easy to open and to quit.

## User journeys

### J1. Find what is slowing the computer (first experience to prove)

1. The user sees CPU at 92% on the taskbar and clicks it.
2. The CPU overlay opens beside the metric with the busiest application at the top.
3. The user recognizes the application, expands its processes, and presses Escape.
4. Focus returns to the application they were using.

**Accepted when** useful content appears in under 100 ms on the reference machine, a known test program appears in its correct rank, the selected row stays selected while rows reorder, and focus returns to the previous window.

### J2. Find what is using the connection

1. The user clicks the download rate. The overlay opens sorted by download. Clicking the upload rate sorts by upload.
2. Without extra permission, the overlay shows interface rates, totals and connection counts per application. A message above the table says that permission is needed, with a button that asks for it.
3. If the user chooses to enable per-application rates, SlothBar explains what will change, what is collected and how to undo it before the system prompt appears.

**Accepted when** two concurrent test programs show measured rates in the right order, refusing permission leaves everything else working, unattributed traffic has its own row, and no missing rate is shown as zero.

### J3. Inspect one application

The user opens the same application from the CPU overlay and then from the network overlay. Both open the same inspector, with synchronized graphs, child processes and uptime.

**Accepted when** both routes show the same identity and values from the same snapshot, and a reused process ID never inherits the old application's history.

### J4. Look back at a spike

The user opens yesterday's CPU history and selects a spike. If per-process history was on, SlothBar lists the applications active then, including ones that have exited. If it was off, it says so and offers to turn it on.

**Accepted when** the list comes only from records of that time, never from the current process list.

### J5. Stay within a data cap

The user enters a 200 GB monthly quota that renews on the 31st. SlothBar shows remaining data and warns at 50, 75, 90 and 100 percent.

**Accepted when** each alert appears once per period even after a restart, months without a 31st renew on their last day, and exports match the stored totals exactly.

### J6. Arrange the taskbar

The user picks the Gaming preset, moves GPU to the front, previews the result, cancels, then applies a different layout.

**Accepted when** cancel restores the exact previous layout, the applied layout survives a restart, and the whole task can be done by keyboard.

### J7. Know whether the problem is local

The connection stalls. SlothBar says whether the evidence points to the local network, the gateway, DNS, one remote site or the wider internet, or that it cannot tell.

**Accepted when** each fixture failure gives the right category and one failed probe never creates a confirmed outage.

### J8. First launch

SlothBar starts with working CPU, GPU, RAM and network readings, points out where they are, and asks about start at sign-in. It asks for no other permission at this stage.

**Accepted when** a user on a clean profile can reach Open, Settings and Quit within the first minute, and no network request has been made.

## Functional requirements

"Must" items are needed for the listed release. Every row also needs tests, an error state and documentation.

### Engine and accuracy (v0.1.0)

| ID | Acceptance criteria |
|---|---|
| ENG-01, ENG-02 | Each reading has a source, unit, time and state. A test for each state shows the right reason in the CLI and the interface |
| ENG-03 | The CLI and the interface agree on the same snapshot. Structured output has a documented, versioned format |
| ENG-04, ENG-07 | Default intervals: network, CPU, RAM and GPU 1 s, disk activity 2 s, temperature 3 s, battery 10 s, capacity 30 s, drive health 5 min. Opening and closing every overlay 100 times returns workers, handles and subscriptions to their starting count |
| ENG-05 | With one source disconnected and another denied, the rest keep updating. After resume there is a visible gap and no false spike |
| ENG-06 | Memory stays flat after the history buffer has filled |
| NET-01 | 6,000,000 bytes received over 1.5 s is shown as 32 Mbps. Rates use actual elapsed time |
| NET-02, NET-04 | A single transfer seen on a VPN and its physical adapter is counted once in the total, or both are shown separately with a reason |
| SEC-01, SEC-02 | On a clean profile and a standard account, core readings work and no network request leaves the machine. Every optional connection is listed with its purpose, destination and data |
| PERF-01 | Every run records hardware, system version, commit, power mode, sampling settings, duration and method |
| HW-01, HW-03, HW-05 | Readings match the system's own tool within a documented tolerance over the same window, idle and under load |

### Taskbar and overlays (v0.2.0)

| ID | Acceptance criteria |
|---|---|
| TSK-01 | Open, Settings and Quit are always reachable. Quit ends every process and helper |
| TSK-02, TSK-03, TSK-04 | CPU, GPU and RAM on the left and rates near the notification area, each with its own target, accessible name and keyboard action |
| TSK-05 | Correct on bottom, top, left and right edges, with the small taskbar and with auto-hide where Windows allows it |
| TSK-06 | The strip never covers Start, application buttons, the clock or system icons. When space runs out it reflows, then falls back to floating, and says so |
| TSK-07 | Correct on mixed scaling and rotated displays. Removing the chosen display keeps the controls reachable, and reconnecting creates no duplicate |
| TSK-09, TSK-10 | The floating widget and start at sign-in work without the taskbar strip. A shortcut already in use is reported instead of failing silently |
| TSK-08 | After Explorer restarts, the strip and icon return once within 5 seconds |
| OVL-01, OVL-02 | Opens in under 100 ms, inside the usable area of the right display. Cached data shows its age |
| OVL-03 | An outside click closes an unpinned overlay and leaves a pinned one open. Escape and a close button always work |
| OVL-04 | Percentages use whole-machine capacity in totals, groups and rows, and the interface says so. Group totals equal the sum of their processes |
| OVL-05 | Activity on different GPU engines is never added into one total. An idle discrete GPU and a missing driver each have a clear state |
| OVL-06 | Shared memory is not counted twice. Growth is labelled as growth, not as a leak |
| OVL-07, APP-01, APP-02, APP-04, APP-06 | As in journey J2 |
| HW-02, HW-04, HW-15 | Core groups appear only on hybrid processors. Pressure and load averages are shown only where the system defines them, never estimated |
| HW-06, HW-07, HW-10 | Per-application GPU and disk rows come from measured data. Temperature, clock, power and fan each have their own unavailable state |
| OVL-08 | Privacy mode hides addresses in overlays, previews and exports |
| OVL-09 | Lists read and write rates per application, and says what the figures count on this system. Totals over time stay off until the user turns them on |
| NET-05 | Units always distinguish bits (Mbps) from bytes (MB/s). The default is Mbps with download first. Both can be changed |
| NET-03, NET-06 | The interface always names the adapter that automatic selection chose and why. Changing adapter causes no spike. Addresses, gateway, DNS and link speed update after a reconnect |
| NET-07 | Location consent is requested only when the user asks for Wi-Fi details. Refusal leaves all other network features working |

### Inspector and personalization (v0.2.0)

| ID | Acceptance criteria |
|---|---|
| INS-01, INS-04 | Metrics share one time cursor. A missing provider shows its reason in place of the graph |
| INS-02 | Processes are identified by process ID and start time together |
| INS-05 | Ending a process always needs a confirmation that names it |
| WID-01 | Seven positions: far left, left of application icons, right of application icons, near the notification area, floating, on a secondary display, and hidden. An unavailable position says why |
| WID-02 | Presets: Minimal, Balanced, Developer, Gaming, Network monitoring, Battery saver, plus Custom |
| WID-03, WID-04 | As in journey J6. Settings survive a restart. Exported profiles contain no secrets |
| DSH-01, DSH-02 | The overview, compact dashboard and detail pages show the same values as the overlays. First launch follows journey J8 |
| HW-11, HW-13 | Capacity and battery match the system's own values. Computers without a battery show no battery section |
| PKG-01 | The portable ZIP and the installer both start on a clean computer. Uninstalling removes the start-up entry and asks before deleting history |
| DSH-04, A11-01 | Text contrast is at least 4.5:1, or 3:1 for large text and graph lines. Color is never the only signal. Reduced motion is respected |

### History and quotas (v0.3.0)

| ID | Acceptance criteria |
|---|---|
| HIS-01, HIS-02 | Totals are identical to the byte before and after aggregation, restart and migration |
| HIS-03, HIS-04 | An interrupted write or a full disk never damages existing history. Deletion states its scope and asks first |
| NET-09, QTA-02 | Session and period totals, peaks and averages come from stored counters. Upload, download, combined and unlimited quotas work independently |
| QTA-05 | CSV, JSON and PDF exports state units, source, period, timezone and coverage, and match the stored totals |
| DSH-03 | Two ranges of different length can be compared, with gaps shown in both |
| QTA-01 | Correct for leap and non-leap February, renewals on the 29th to 31st, and daylight saving changes |
| QTA-03 | Crossing several thresholds at once produces one clear notification |
| QTA-04 | No forecast is shown when measurement coverage is too low. The threshold is documented |
| INS-03, HIS-05 | As in journey J4. Off by default, with a retention limit |

### Later releases

| Release | IDs | Key acceptance criteria |
|---|---|---|
| v0.4.0 | IQ-01 to IQ-05, NET-08, SEC-03 | No probe leaves the machine while disabled. Credentials are stored only in the system credential store. Speed tests state expected data use, stop at their limit and count in usage |
| v0.5.0 | HW-08, HW-09, HW-12, HW-14 | Every sensor names its source. Unsupported hardware gives a reason. Drive health covers remaining endurance, bytes written, power-on hours, temperature and media errors where the drive reports them |
| v0.6.0 | APP-03, APP-05 | Correct for short connections, child processes and reused process IDs |
| v0.7.0 | WID-05, ADV-01 to ADV-06, HW-16, QTA-06 | Each is optional and off by default. Remote access requires pairing and can be revoked |
| v0.8.0 | TSK-11, PKG-02, PKG-03 | Verified on real macOS and Linux desktops, or the gap is disclosed |
| v0.9.0 | PERF-02, PKG-04, PKG-05 | Long trials finish with flat memory. Downloads have checksums and are signed or clearly labelled unsigned. Update checks can be turned off |

## Performance budgets

These are targets, not results. Measured results go in `docs/PERFORMANCE.md`.

| Scenario | Target |
|---|---|
| Background: strip visible, everything else closed | Average CPU below 0.3% of the whole machine, resident memory below 35 MB |
| Active: an overlay or the dashboard open | Average CPU below 1%, resident memory below 75 MB |
| Cold start to usable controls | Below 1 second |
| Click to useful overlay content | Below 100 ms |

## Screens and states

| Release | Surfaces |
|---|---|
| v0.2.0 | First launch, main overview, compact dashboard, network, hardware, CPU, GPU, memory, disk, battery, application usage, widget customization, settings, about |
| v0.3.0 | Historical reports, data quotas |
| v0.4.0 | Internet quality |
| v0.5.0 | Temperature and sensors |
| v0.6.0 | Network connections |
| v0.7.0 | Notification rules (basic alerts arrive with quotas in v0.3.0) |

Each surface needs normal, loading, empty, error, permission-denied and unsupported-hardware states where they apply, checked in light, dark and high-contrast themes.

## Edge cases that must be designed

| Area | Cases |
|---|---|
| Time | Sleep, clock change, daylight saving, time zone change during a billing cycle |
| Counters | Reset, wrap, adapter replaced under the same name, zero elapsed time |
| Processes | Exits while selected, reused ID, protected process, hundreds of children |
| Taskbar | Explorer restart, taskbar moved while running, very crowded, full-screen application, Windows update that changes its structure |
| Displays | Selected display removed, mixed scaling, rotation |
| Permissions | Refused, revoked while running, managed device that forbids them |
| Storage | Disk full, damaged database, newer schema than the application |
| Desktop | No tray available, screen reader active, high contrast, remote session |

## Out of scope

- Packet capture and payload inspection
- Kernel drivers shipped with SlothBar
- Code injection into the Windows shell
- Ending processes or clearing memory automatically
- Accounts, hosted services, telemetry and paid features

## Decisions still open

| # | Decision | Decided by | Needed before |
|---|---|---|---|
| D1 | How the strip attaches to the Windows taskbar | Prototype comparison, recorded in `TECHNICAL_DECISIONS.md` | Phase 4 |
| D2 | How per-application network rates get permission on Windows | Owner review, because it involves privileged access | Phase 6 |
| D3 | Whether the strip uses egui or a small native window | Memory measurement | Phase 4 |
| D4 | Signing for Windows, and Apple Developer membership for macOS | Owner, because of cost and identity checks | v0.9.0, or v0.8.0 for macOS |
| D5 | Windows 10 support level, since its regular support ended in October 2025 | Maintainers | v0.2.0 |
