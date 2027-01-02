# Architecture

SlothBar is one local application built from a reusable engine. The window and the command line tool use the same engine and read the same snapshot.

```mermaid
flowchart LR
    C[Collectors<br/>one thread each] -->|bounded queue| A[Aggregator thread]
    A -->|every update, first| S[Sinks<br/>history recorder]
    A -->|then| P[Snapshot and<br/>metric history]
    S --> D[(SQLite)]
    D -->|read-only connection| U[Usage service<br/>plans, alerts, reports]
    U --> V
    P --> V[Strip, overlays,<br/>dashboard, CLI]
    V -->|DemandGuard| C
```

## Crates

| Crate | Responsibility | Must not |
|---|---|---|
| `core` | Contracts, counters, units, settings, engine | Depend on an interface, a database or a system API |
| `collectors` | CPU, memory, disk and process collectors | Know about views |
| `network` | Adapters, their selection and details, connections per process, internet quality, speed tests, public address | Contact anyone before the user turns that feature on, or log an address |
| `traffic-helper` | `slothbar-traffic-helper`: counts bytes per process on Windows with administrator rights. Its library part has the messages and the event format | Take commands, write files, contact anyone, or send addresses |
| `hardware` | GPU, sensor and battery providers | Write to hardware |
| `native` | Safe wrappers over Windows calls. The only crate with unsafe code for measurements | Decide what a value means, or write to hardware |
| `storage` | SQLite schema, recorder, queries, retention, backup, settings file | Decide what a total means |
| `analytics` | Calendar periods, coverage, plans, forecasts and report formats | Read a clock, file or database |
| `notifications` | Alert identity, deduplication and delivery | |
| `usage` | Background service that turns history into usage, alerts and scheduled reports | Write history except through the recorder |
| `platform` | Displays, taskbars, tray or menu bar icon, start at sign-in, single copy and strip hosting per system | Inject code into other processes |
| `theme` | Design tokens, fonts and shared drawing | |
| `widgets` | Compact metric text and the strip | Collect or block |
| `ui` | Overlays, dashboard and settings views | Collect or block |
| `window` | egui windows drawn by the processor: all of them on Windows and Linux | Load a graphics driver, or know what it shows |
| `cli` | `slothbar-cli` | |
| `bench` | `slothbar-bench`: repeatable measurements and leak checks | Be part of a release |
| `application` | `slothbar`: connects everything | Contain business rules |

Dependencies point towards `core`. Collector crates, `storage` and `platform` may use `native`, which depends on nothing here. Collector crates, `storage`, `platform` and view crates do not depend on each other, except that `ui` uses `widgets`, `theme` and the result types of `analytics`, and `usage` joins `storage`, `analytics` and `notifications`.

System-specific code goes in a module inside the crate that needs it, such as `crates/platform/src/windows/`, behind `cfg`. There is no separate top-level `platform/` folder, because Cargo already keeps those modules apart.

## How a measurement travels

1. A consumer calls `engine.request(topic)` and keeps the `DemandGuard`. A topic without a guard is not measured, and its worker sleeps without waking.
2. The topic's worker calls `Collector::collect` at the interval set by `SamplingPolicy`. An error or a panic becomes a reading with a reason and does not affect other topics. All workers keep one common beat: each measures at the next multiple of its interval since the engine started. Their results then arrive together and need one new frame instead of several.
3. The update enters a bounded queue. If the queue is full, the collector waits. Nothing is dropped.
4. The aggregator gives the update to every `ObservationSink` before publishing it, so a slow or closed window cannot lose counted traffic.
5. It then publishes a new immutable `Snapshot` and calls the change listener, which asks the window to repaint.

`Engine::shutdown` stops the workers, waits for them up to a limit, reports any that are stuck, and flushes the sinks.

## Contracts to rely on

- **`Reading<T>`** is a value or a reason: pending, disabled, unsupported, permission denied, disconnected, stale or error. A valid zero is always a value.
- **`Slot<T>`** holds a topic's latest result and its last good value. `fresh(now, max_age)` turns an old value into a stale one.
- **`CounterStep`** is the only input for accounting. A gap or a baseline is never counted.
- **`SourceId`** survives a restart and changes when a device is replaced, even under the same name.
- **`ProcessKey`** is a process ID with its start time, so a reused ID is a different process.
- **`AppTraffic`** in the `network` crate measures speeds per application while an `AppTrafficView` exists. Call `show` only when the user asks for it, because Windows then asks for administrator rights. The application holds one view from that click until the user stops it or quits, together with a demand for the topic, because a collector that rests ends the helper.
- **`ActivityLog`** holds the busiest processes of the last hour in memory. It has a gap wherever processes were not measured. Never explain a past moment with the current process list.
- **`Application`** groups a process with its descendants of the same name. Processor and network use add up. GPU engines and memory shared between processes do not.
- **Saved history in the window:** a page names what it wants to know as a `Question`. The application asks `UsageService` in the background, hands the `Answers` to the next frames, and asks again when history was renewed. A page that has no answer yet says so.
- **`Overlays`** in the `ui` crate owns every overlay and inspector window. It requests topics when one opens and releases them when it closes. The application calls `show` once per frame and carries out the returned `Action`s.
- **Ending programs:** an overlay asks the user, and only then returns `Action::EndProgram`. The `platform` crate checks each process again by its `ProcessKey` and refuses what the session needs. Nothing else may end a program, and nothing does so by itself.
- **Views** get a `View` with the snapshot, settings and host state, and return `Action`s. They never collect, query or save. `MainWindow::topics` names what the open page needs, and the application holds the guards.
- **`Background::change`** is the only way to apply settings. It normalizes them, updates sampling, demand and quality checks, and hands them to the one writer of `settings.toml`.
- **Percentages** run from 0 to 100. Process and total CPU use share one denominator: the whole machine.
- **Time ranges** are half-open, and stored time is UTC.

## Add a measurement

1. For an existing topic, implement `Collector`, or a narrower provider such as `GpuProvider` or `InterfaceSource`. Register it in the crate's `all()` function or in the application.
2. For a new topic, add its sample type to `core::sample` and one line to the `topics!` list in `core::collector`. The compiler then points to every place that must handle it.
3. Test it with a replayed source and a `ManualClock`. Cover a missing device, a refused permission and a reset.
4. Compare it with the system's own tool, and record the result in [TEST_RESULTS.md](TEST_RESULTS.md).

## Storage

`history.db` uses SQLite in write-ahead mode. Each migration runs in its own transaction after a copy of the database is made, and a database from a newer version is refused without changes.

**One writer.** `Recorder` is the only writer. It is an engine sink, and clones of it change options, delete, restore and remember sent alerts. Everything that reads opens its own read-only connection, so a slow query never delays a write.

**Three levels that never overlap.** Traffic and metrics are written per minute. Once an hour, minutes that are too old move into hours, and old hours into days. Adding to the coarser level and deleting the finer rows is one transaction, so every byte is in exactly one place and a total is a plain sum. Rows are keyed by source, start and session, so writing one again does not count it twice. An interval belongs to the minute in which it ended.

**Ranges.** A bucket belongs to the range that contains its start. Days are UTC days, so a range in another time zone can cut through an old hour or day. Queries return those bytes as `uncertain` and do not guess how to divide them.

**Coverage.** Spans record when each adapter was measured and when the computer was asleep or off. The time in between is missing. A forecast needs at least 80% of the elapsed time to be known, and enough elapsed time. Otherwise it gives the reason that it is absent.

**Failures.** If writing fails, up to a day of rows for ten adapters stays in memory and the window shows the error until a write succeeds. A damaged database is set aside under a name of its own and never deleted, unless the user deletes history. If the history cannot be opened at the start, for example because the disk is full, SlothBar tries again every minute and records from then on. While `settings.toml` cannot be read, nothing is moved or deleted, because the defaults may keep less than the user chose. The last backup takes its place, also if the database is missing or empty. The copy is complete before anything is replaced, so a full disk changes nothing and the next start tries again. Deleting history also deletes its backups, so it does not come back. Backups are made daily.

**Outages.** The latest list of outages arrives with every internet quality sample. An outage is keyed by its start, so its end replaces the open entry. An end that nobody saw is stored as unknown, and the time after the last failed check does not count as down. Deleted outages do not return, although the collector still lists them.

**Speed tests.** Each completed test is written at once. If that fails, it is written with the next measurements. Saved results are loaded at the start, so that the schedule knows how many tests already ran.

**Applications.** With `application_history` on, the recorder saves the busiest applications of each minute. `UsageQueries::past_activity` answers what ran at a past moment only from those rows, or says why there is no answer.

**Disk use per program.** With `usage.record_disk_use` on, the recorder adds up how far the read and write counters of each process moved between two samples, and writes the sums per program name and quarter of an hour. After 35 days quarters move into days in the same way as traffic. A process that was running before the first sample, or before a gap of more than 60 seconds, is counted from there on and not from its start. `UsageQueries::disk_use` returns the totals of a range and the time that was recorded. Tracking keeps the process list measured in the background.

**Disk health.** `DiskHealthCollector` runs on its own worker. Windows joins performance counter instances to physical disk numbers, then hashes maker, product and serial through `SourceId`. Repeated identities include the disk number. Linux shares the activity collector’s sysfs identity rules. The D-Bus client first resolves the unique owner of UDisks2 so that even a service exit between calls cannot cause activation.

**Migration 5.** The recorder transforms fresh reports into `DiskDay` using an explicit list of fields. The existing batch transaction updates `disk_day` once per source and UTC day and appends counter transitions to `disk_error`. Unknown values do not reset a baseline. Repeated reports with the same timestamp do not create new observations. Both tables follow daily retention, backup and history deletion. The usage worker passes active incidents to the notification ledger. A continuing incident keeps its key overnight. The view asks for history only when expanded.

## Usage service

`UsageService` has one thread that wakes once a minute. It publishes an immutable `UsageView`, so a view reads it without waiting. The overlays take their totals from it. Other questions go through `query`, `export`, `delete` and similar calls, which return an `Answer` to poll from the interface. While an overlay is open, the application loads the saved minutes of the last day this way and puts them in front of the live graph.

An alert is identified by its rule, plan, period and threshold. It is recorded as sent only after the desktop accepted it, and it is tried again otherwise. If usage passes several thresholds at once, only the highest is shown. The period is identified by its first local date, so changing the time zone does not repeat an alert.

## Threads

One per collector, one aggregator, one for the usage service and the window's own threads. An idle worker waits on a condition variable. There is no async runtime, because every collector is a short blocking call.

`Background` in `crates/application` owns the engine, history, settings, tray icon and taskbar strip. It lives in `main`, so closing the window frees its memory while monitoring goes on. On macOS the window is hidden and not closed, because the menu bar needs the event loop. On the other systems `crates/window` shows every window, and the processor draws them. The floating widget and pinned overlays move to a new run of it when the main window opens or closes. A process can have only one event loop, so the runs take turns on it. Without a tray icon or the floating widget, closing the window quits, so that SlothBar never runs out of reach. While no window is open, `main` waits on a `Bell`, which on Windows also answers messages. Without that, closed windows would stay, and programs that send a message to every window would wait for SlothBar.

## Windows taskbar

Three parts keep the strip testable without a taskbar:

| Part | Knows | Where |
|---|---|---|
| Placement | Which space is free, and which metrics go where or give up detail | `platform::strip`, on every system |
| Picture | Values, graphs, colors and click areas | `widgets::compact`, on every system |
| Window | Showing a picture, following Explorer, pointer, keyboard and screen readers | `platform::windows` |

`application::strip` connects them to the engine through `platform::surface::StripContent`. It keeps only the visible metrics measured.

Two threads belong to the shell. One owns the tray icon, the strip windows and a hidden window that receives broadcasts. The other asks Explorer what is on the taskbar, because that call can wait for Explorer.

The strip never places a window inside Explorer and runs no code there. If there is no room, or the taskbar does not answer, metrics move to the floating widget. After an Explorer restart, a taskbar in the old place is used at once with what was on the old one, until Explorer describes it. Otherwise metrics wait up to 4 seconds for their taskbar first (`windows::recovery`).

Shortcuts that work everywhere are data in `core::shortcut` and are registered through `platform::shortcut`. On Windows the shell thread owns them, so the shortcut for the strip and those of metrics on it work like a click. Everything else goes to the application.

On Windows the strip draws the floating widget too, in a window without a graphics context. Other systems have no strip, so `application::widget` hosts it in an egui window. Both, and the preview in Settings, show the same picture.
