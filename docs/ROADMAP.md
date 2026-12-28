# Detailed roadmap

Last updated: 28 December 2026. Phases set the order of work. Versions set what each release contains. No dates are promised.

A phase is finished only when its exit evidence is recorded, not when its code is merged. Requirement IDs refer to [FEATURE_MATRIX.md](FEATURE_MATRIX.md), and acceptance criteria are in [PRODUCT_REQUIREMENTS.md](PRODUCT_REQUIREMENTS.md).

## Overview

| Phase | Deliverable | Depends on | Release | Status |
|---|---|---|---|---|
| 1 | Identity and design | None | — | In progress |
| 2 | Public project, architecture and CI | 1 (name) | — | In progress |
| 3 | Lightweight monitoring engine | 2 | v0.1.0 | In progress |
| 4 | Network at the notification area | 3 | v0.2.0 | In progress |
| 5 | Left-side CPU, GPU and RAM | 3, 4 (strip) | v0.2.0 | In progress |
| 6 | Four interactive overlays | 4, 5 | v0.2.0 | In progress |
| 7 | Unified application inspector | 6 | v0.2.0 | In progress |
| 8 | Widget placement and personalization | 5, 6 | v0.2.0 | In progress |
| 9 | Historical analytics, database and quotas | 3, 7 | v0.3.0 | In progress |
| 10 | Advanced hardware and network monitoring | 9 | v0.4.0 to v0.7.0 | In progress |
| 11 | macOS and Linux refinement | 8, and 10 for parity | v0.8.0 | In progress |
| 12 | Performance and extended reliability | 10, 11 | Candidate for v0.9.0 | In progress |
| 13 | Public beta and production release | 12 | v0.9.0, v1.0.0 | Not started |
| 14 | Continuous maintenance | 2 | Every release | Not started |

"In progress" means that code is on `main` and its exit evidence is not complete. [Project status](PROJECT_STATUS.md) says what works.

Performance checks, accessibility review, security checks and issue triage begin as soon as there is code. Windows, macOS and Linux build and run tests from phase 3 onwards.

### What can run in parallel

- Once the workspace and shared contracts are on `main`: the network, hardware and storage collectors, and the taskbar prototypes.
- Once the first strip works: overlays and personalization.
- The storage design for phase 9 can start in phase 3, because byte accounting must be right from the first sample.

## Early risks to settle first

| Risk | Action | When |
|---|---|---|
| No supported way to extend the Windows 11 taskbar | Compare an independent window with a child window, on every edge | Start of phase 4 (decision D1) |
| The 35 MB background budget may not allow a GPU-backed interface | Measure an egui strip against a small native strip | Before phase 4 (decision D3) |
| Per-application network rates need privileged access | Prototype the elevated helper, then ask for owner review | During phase 3, so phase 6 is not blocked (decision D2) |
| Antivirus false positives on new unsigned software | No drivers, no packers, published checksums, and a signing route agreed early | Before v0.2.0 |
| Hosted machines cannot test a real taskbar or GPU | Agree on physical test machines and record what was not tested | Before phase 4 |

## Phases

Each row is one proposed GitHub issue. Issue numbers will be added when they are filed. The feature matrix records the phase that first delivers a capability. An ID can also appear earlier here as preparation, or later as refinement.

### Phase 1. Identity and design

| Work item | IDs | Issue |
|---|---|---|
| Research, requirements and feature matrix | All | — |
| Name check and decision | — | — |
| Six logo concepts reviewed at every size | — | — |
| Three interface directions compared, one chosen | — | — |
| Design system with tokens, states and contrast checks | DSH-04, A11-01 | — |

**Exit evidence:** research complete, the name confirmed, six logo concepts inspected at every size, a direction chosen from three prototypes, and the design system documented.

### Phase 2. Public project, architecture and CI

| Work item | IDs | Issue |
|---|---|---|
| Public repository with licence, templates, labels and milestones | — | — |
| Workspace, shared contracts and error model | ENG-01, ENG-02 | — |
| Build, lint, test, audit and licence checks on three systems | — | — |
| Backlog issues created from the feature matrix | All | — |
| Interface framework memory and startup prototype | PERF-01 | — |

**Exit evidence:** owner and visibility verified, required checks passing on `main`, and any access gap written down.

### Phase 3. Lightweight monitoring engine (v0.1.0)

| Work item | IDs | Issue |
|---|---|---|
| Sampling engine with injected clock, schedules and bounded history | ENG-01, ENG-02, ENG-04, ENG-06 | — |
| Sleep, hot-plug, failure isolation and shutdown | ENG-05 | — |
| Network counters, rates and double-counting rules | NET-01, NET-02, NET-04 | — |
| CPU and memory collectors | HW-01, HW-03 | — |
| GPU totals on supported hardware | HW-05 | — |
| Headless CLI | ENG-03 | — |
| First performance baseline | PERF-01 | — |
| Connection list and no-elevation check | SEC-01, SEC-02 | — |
| Research: Windows per-application network helper | APP-01, APP-06 | — |

**Exit evidence:** real readings compared with the system's own tools, plus demonstrations of a counter reset, a lost adapter, sleep and a clean shutdown.

### Phase 4. Network at the notification area

| Work item | IDs | Issue |
|---|---|---|
| Prototype and choose the taskbar attachment method | TSK-02, TSK-05 | — |
| Tray icon, menu and recovery after a shell restart | TSK-01, TSK-08 | — |
| Live rates strip with floating fallback | TSK-02, TSK-06 | — |
| Adapter selection and units | NET-03, NET-05 | — |
| Connection details and opt-in Wi-Fi details | NET-06, NET-07 | — |

**Exit evidence:** live rates beside the tray, with source selection, VPN handling, units, refresh and Explorer restart checked on a real Windows 11 computer.

### Phase 5. Left-side CPU, GPU and RAM

| Work item | IDs | Issue |
|---|---|---|
| Three independent metrics with accessible targets | TSK-03, TSK-04 | — |
| Every edge, small taskbar, auto-hide and collisions | TSK-05, TSK-06 | — |
| Core groups, frequency, pressure and load | HW-02, HW-04, HW-15 | — |
| GPU temperature, clock, power and fan | HW-07 | — |

**Exit evidence:** correct values on supported hardware, clear unavailable states, and no overlap with system controls.

### Phase 6. Four interactive overlays

| Work item | IDs | Issue |
|---|---|---|
| Overlay window: anchoring, focus, pinning, keyboard | OVL-01, OVL-02, OVL-03 | — |
| Process enumeration, grouping and icons on demand | ENG-07 | — |
| CPU overlay | OVL-04 | — |
| GPU overlay and per-application GPU use | OVL-05, HW-06 | — |
| RAM overlay | OVL-06 | — |
| Network overlay and privacy mode | OVL-07, OVL-08, APP-02, APP-04 | — |
| Per-application rates after owner review | APP-01, APP-06 | — |
| Per-application disk rates | HW-10 | — |
| Accessibility review | A11-01 | — |

**Exit evidence:** each metric opens useful content in under 100 ms, known test programs appear in the correct rank, and pinning, dismissal and keyboard use are recorded.

### Phase 7. Unified application inspector

| Work item | IDs | Issue |
|---|---|---|
| Stable application identity and process tree | INS-02 | — |
| Inspector with synchronized graphs | INS-01, INS-04 | — |
| Confirmed process actions | INS-05 | — |
| Overview, compact dashboard, storage and battery pages | DSH-01, HW-11, HW-13 | — |

**Exit evidence:** one program followed across every live metric, including children, exit, a reused process ID and a missing provider.

### Phase 8. Widget placement and personalization (v0.2.0)

| Work item | IDs | Issue |
|---|---|---|
| Layout options, presets and profiles | WID-01, WID-02, WID-04 | — |
| Drag and drop, keyboard alternative and preview | WID-03 | — |
| Multiple displays, floating widget, startup and shortcuts | TSK-07, TSK-09, TSK-10 | — |
| Themes and onboarding | DSH-04, DSH-02 | — |
| Portable ZIP and installer | PKG-01 | — |
| Run the first usable preview test | — | — |

**Exit evidence:** the preview gate below passes on a real Windows 11 computer.

### Phase 9. Historical analytics, database and quotas (v0.3.0)

| Work item | IDs | Issue |
|---|---|---|
| Storage, aggregation, migrations and recovery | HIS-01, HIS-02, HIS-03 | — |
| Retention and deletion | HIS-04 | — |
| Usage periods and billing cycles | NET-09, QTA-01, QTA-02 | — |
| Alerts and forecasts | QTA-03, QTA-04 | — |
| Export | QTA-05 | — |
| Range comparison and per-process history | DSH-03, INS-03, HIS-05 | — |

**Exit evidence:** totals match to the byte across restart, migration and aggregation.

### Phase 10. Advanced hardware and network monitoring

| Release | Work item | IDs | Issue |
|---|---|---|---|
| v0.4.0 | Latency, loss, jitter and outage diagnosis | IQ-01, IQ-02, IQ-03 | — |
| v0.4.0 | Speed tests and plan comparison | IQ-04, IQ-05 | — |
| v0.4.0 | Public IP and credential storage | NET-08, SEC-03 | — |
| v0.5.0 | CPU, board and fan sensors | HW-08, HW-09 | — |
| v0.5.0 | Drive health and Bluetooth batteries | HW-12, HW-14 | — |
| v0.6.0 | Connection list and per-application history | APP-03, APP-05 | — |
| v0.7.0 | Additional widgets | WID-05 | — |
| v0.7.0 | Rules and scheduled reports | ADV-03, QTA-06 | — |
| v0.7.0 | Router totals | ADV-01 | — |
| v0.7.0 | Paired computers, after a security review | ADV-02 | — |
| v0.7.0 | Clocks, calendar, weather and astronomy | ADV-04, ADV-05 | — |
| v0.7.0 | Evaluate extensions | ADV-06 | — |
| v0.7.0 | Evaluate fan control, after owner review | HW-16 | — |

**Exit evidence:** each release passes its own gate. A blocked item moves to a later release with its reason and does not hold up the others.

### Phase 11. macOS and Linux refinement (v0.8.0)

| Work item | IDs | Issue |
|---|---|---|
| macOS menu bar behavior and hidden item detection | TSK-11 | — |
| Linux panels on GNOME, KDE Plasma and one wlroots desktop | TSK-01, TSK-09, TSK-10 | — |
| Parity review of every "Researching" row | All | — |
| macOS bundle and DMG | PKG-02 | — |
| AppImage, DEB and RPM | PKG-03 | — |

**Exit evidence:** native behavior, packaging, accessibility and fallbacks checked on real desktops. Remaining gaps are published.

### Phase 12. Performance and extended reliability

| Work item | IDs | Issue |
|---|---|---|
| Profile release builds against every budget | PERF-01 | — |
| Trials of 30 minutes, 2, 8 and 24 hours | PERF-02 | — |
| Fault recovery and leak checks | ENG-05, ENG-07 | — |

**Exit evidence:** no unexplained regression above 10% in CPU or memory, or 15% in startup. Skipped trials are listed with reasons.

### Phase 13. Public beta and production release

| Work item | IDs | Issue |
|---|---|---|
| Trademark database search | — | — |
| Signing | PKG-04 | — |
| Update check | PKG-05 | — |
| Install, upgrade and rollback tests on every package | PKG-01, PKG-02, PKG-03 | — |
| Beta feedback triage | — | — |

**Exit evidence:** v0.9.0 passes its gate, its feedback is resolved or scheduled, and v1.0.0 ships only when every production gate passes.

### Phase 14. Continuous maintenance

Issues, reviews, dependency updates, regressions, accessibility, documentation and releases. Re-test the taskbar on each Windows feature update.

## Release gates

| Release | Contents | Gate |
|---|---|---|
| v0.1.0 | Internal monitoring engine and CLI | Phase 3 evidence. An internal step that is not published |
| v0.2.0 | First usable preview, and the first published version | The preview test below and the [release checklist](RELEASE_CHECKLIST.md) |
| v0.3.0 | Usage history and quotas | Exports match stored totals exactly |
| v0.4.0 | Internet quality | No probe while disabled. Each failure type identified in fixtures |
| v0.5.0 | Expanded hardware | Every sensor has a named source and an unavailable state |
| v0.6.0 | Per-application network analytics | Attribution verified with concurrent and short-lived programs |
| v0.7.0 | Advanced widgets and customization | Every optional service is off by default |
| v0.8.0 | Cross-platform stabilization | macOS and Linux verified, or gaps disclosed |
| v0.9.0 | Public beta | Phase 12 evidence and install tests |
| v1.0.0 | Production release | All gates pass on the release candidate itself |

### First usable preview test (v0.2.0)

Run in a release build on a real Windows 11 computer. Record expected and actual results, screenshots and timings.

1. On a clean profile, find the tray icon, both network rates, and CPU, GPU and RAM on the left. Check that Open, Settings and Quit are reachable.
2. Create known CPU, memory, GPU and network load. Click each metric and confirm that the program appears in the right place. Compare with the system's own tools.
3. Click download, then upload, and confirm that the order changes. Open the same program from two overlays, inspect its children, pin a view, dismiss it, and confirm that focus returns.
4. Change the layout, preview, cancel, then apply another. Restart. Change scaling, disconnect a display, use a full-screen application and reconnect an adapter. Confirm that there are no duplicates or false spikes.
5. Hide the dashboard and confirm low background use. Quit, and confirm that nothing is left running.

## Actions that need the project owner

| Action | Needed for |
|---|---|
| Review the privileged helper for per-application network rates | Phase 6 |
| Provide or approve physical test machines | Phases 4 to 8, then 11 |
| Approve a Windows signing route. [SignPath Foundation](https://signpath.org/terms) is free for qualifying projects, but it requires an existing release, multi-factor sign-in for the team and a published signing policy | v0.9.0, sooner if possible |
| Decide on paid Apple Developer membership | PKG-02, v0.8.0 |
