# Architecture

SlothBar is one local application built from a reusable engine. The window and the command line tool use the same engine and read the same snapshot.

```mermaid
flowchart LR
    C[Collectors<br/>one thread each] -->|bounded queue| A[Aggregator thread]
    A -->|every update, first| S[Sinks<br/>traffic accounting]
    A -->|then| P[Snapshot and<br/>metric history]
    S --> D[(SQLite)]
    P --> V[Strip, overlays,<br/>dashboard, CLI]
    V -->|DemandGuard| C
```

## Crates

| Crate | Responsibility | Must not |
|---|---|---|
| `core` | Contracts, counters, units, settings, engine | Depend on an interface, a database or a system API |
| `collectors` | CPU, memory, disk and process collectors | Know about views |
| `network` | Adapters, their selection and details, connections per process, internet quality | Send anything while quality checks are off, or log an address |
| `hardware` | GPU, sensor and battery providers | Write to hardware |
| `native` | Safe wrappers over Windows calls. The only crate with unsafe code for measurements | Decide what a value means, or write to hardware |
| `storage` | SQLite schema, traffic recorder, settings file | Decide what a total means |
| `analytics` | Summaries, and later billing periods, quotas and forecasts | Read a clock, file or database |
| `notifications` | Alert identity, deduplication and delivery contract | |
| `platform` | Displays, taskbars, tray and strip hosting per system | Inject code into other processes |
| `theme` | Design tokens, fonts and shared drawing | |
| `widgets` | Compact metric text and the strip | Collect or block |
| `ui` | Overlays, dashboard and settings views | Collect or block |
| `cli` | `slothbar-cli` | |
| `application` | `slothbar`: connects everything | Contain business rules |

Dependencies point towards `core`. Collector crates may use `native`, which depends on nothing here. Collector crates, `storage`, `platform` and view crates do not depend on each other, except that `ui` uses `widgets` and `theme`.

System-specific code goes in a module inside the crate that needs it, such as `crates/platform/src/windows/`, behind `cfg`. There is no separate top-level `platform/` folder, because Cargo already keeps those modules apart.

## How a measurement travels

1. A consumer calls `engine.request(topic)` and keeps the `DemandGuard`. A topic without a guard is not measured, and its worker sleeps without waking.
2. The topic's worker calls `Collector::collect` at the interval set by `SamplingPolicy`. An error or a panic becomes a reading with a reason and does not affect other topics.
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
- **`ActivityLog`** holds the busiest processes of the last hour in memory. It has a gap wherever processes were not measured. Never explain a past moment with the current process list.
- **`Application`** groups a process with its descendants of the same name. Processor and network use add up. GPU engines and memory shared between processes do not.
- **`Overlays`** in the `ui` crate owns every overlay and inspector window. It requests topics when one opens and releases them when it closes. The application calls `show` once per frame and carries out the returned `Action`s.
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

`history.db` uses SQLite in write-ahead mode. Each migration runs in its own transaction, and a database from a newer version is refused without changes. Traffic is kept per adapter, minute and session. A row replaces an earlier one with the same key, so writing it again does not count it twice. An interval belongs to the minute in which it ended.

If writing fails, up to a day of rows for ten adapters stays in memory and the window shows the error. Aggregation, retention and backup are not built yet.

## Threads

One per collector, one aggregator and the window's own threads. An idle worker waits on a condition variable. There is no async runtime, because every collector is a short blocking call.

`Background` in `crates/application` owns the engine, history, settings, tray icon and taskbar strip. It lives in `main`, so closing the window frees the window and its graphics memory while monitoring goes on. On macOS the window is hidden and not closed, because the menu bar needs the event loop. The floating widget and pinned overlays then continue in an event loop of their own, whose main window is one transparent pixel off the screen. Without a tray icon or the floating widget, closing the window quits, so that SlothBar never runs out of reach. While no window is open, `main` waits on a `Bell`, which on Windows also answers messages. Without that, closed windows would stay, and programs that send a message to every window would wait for SlothBar.

## Windows taskbar

Three parts keep the strip testable without a taskbar:

| Part | Knows | Where |
|---|---|---|
| Placement | Which space is free, and which metrics go where or give up detail | `platform::strip`, on every system |
| Picture | Values, graphs, colors and click areas | `widgets::compact`, on every system |
| Window | Showing a picture, following Explorer, pointer, keyboard and screen readers | `platform::windows` |

`application::strip` connects them to the engine through `platform::surface::StripContent`. It keeps only the visible metrics measured.

Two threads belong to the shell. One owns the tray icon, the strip windows and a hidden window that receives broadcasts. The other asks Explorer what is on the taskbar, because that call can wait for Explorer.

The strip never places a window inside Explorer and runs no code there. If there is no room, or the taskbar does not answer, metrics move to the floating widget.

On Windows the strip draws the floating widget too, in a window without a graphics context. Other systems have no strip, so `application::widget` hosts it in an egui window. Both, and the preview in Settings, show the same picture.
