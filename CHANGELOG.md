# Changelog

Notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## Unreleased

### Added

- **Disks** shows a drive's condition, model, firmware, rated life, lifetime reads and writes, power, temperature, errors and detailed SMART or NVMe readings. Windows uses read-only queries. Linux uses sysfs and a running UDisks2 service. macOS reports health as unavailable. Serial numbers stay in memory and are hidden by default.
- Daily disk history, a 90-day graph, changes in error counts and desktop warnings for poor health and temperature. The new commands are `slothbar-cli disk-health` and `slothbar-cli disk-history`.
- **Disks** lists what each program reads and writes now. Choose **Start tracking** to see totals for today, this week, this month and this year. Tracking is off at first, because it saves the names of programs. `slothbar-cli disk-usage` prints the same totals.
- A disk overlay with the speed of the disks, their health, life left, total data written (TBW) and temperature, and what each program reads and writes now. Add Disk under **Settings > Taskbar and widget** to open it from the taskbar.
- A program can be closed or ended from the CPU, RAM, GPU, disk and network overlays and from its details, after a question. Programs that the computer needs are left alone.

### Changed

- The network overlay has a clear button for the use per application. One permission from Windows now lasts until SlothBar quits, so the speeds and totals are there each time the overlay opens. Before, they ended when the overlay closed.
- On Windows, the first overlay after the start opens faster. On one laptop it took 68 ms instead of 125 to 153 ms.

### Fixed

- On Windows, the taskbar covered the metrics for a moment when Task View opened.
- On Windows, a metric that lost its place on the taskbar and got it back while Start was open could stay hidden until the taskbar came down.
- On Linux, a program such as a terminal also showed the disk use of programs that it had started and that had ended.
- The sizes under **Disks > Space** no longer cover the percentage.
- On Windows, a short red line showed at the top edge of every overlay, and the line at its bottom edge was missing.
- The lines at the left and right edges of an overlay had small gaps.

### Security

- On Linux, another program in the same desktop session could cut SlothBar off from the tray, notifications or a screen reader, or make it use much memory. Windows and macOS were not affected. See [Known issues](docs/KNOWN_ISSUES.md#fixed-after-020).

## 0.2.0 (30 December 2026)

The first published version. 0.1.0 was an internal step.

### Added

- A [user guide](docs/USER_GUIDE.md), and pictures on the front page.
- "Settings" and "Network details" in the menu of the tray icon.
- Keyboard shortcuts that work in every program, for the metrics on the taskbar, the window and the details of each metric. There are none until the user chooses one, and one that is taken is reported. On Windows and on Linux with X11.
- A question before the window closes and changes to the layout or a data plan that were not saved are lost.
- Other services for the public address can be chosen in the settings.
- Speed tests on the network page, with the results of the last 90 days, a graph and the comparison with the internet plan. Before Measurement Lab is used, SlothBar explains that it publishes the results and asks.
- The public address on the network page, and settings for it, the internet plan and the Wi-Fi name.
- Measurement engine with one worker per collector, demand-driven sampling, bounded history and clean shutdown.
- Processor, memory, disk, storage, process, temperature and network adapter readings.
- Core types, processor power, installed, cached and compressed memory, memory pressure, disk operations and activity, where the system gives them.
- Private memory, threads, disk use and the role of browser and editor processes. Application names and icons on Windows.
- Graphics readings: use per engine, memory, temperature, clock, power and fan. On Windows also use per application.
- Battery charge, power, time left, health and cycles.
- Adapter types from Windows and Linux instead of names, and automatic selection of the adapters that lead to the internet.
- Addresses, gateways, name servers, link speed and, on Linux, Wi-Fi signal.
- Open connections and their count per process on Windows and Linux.
- Internet quality checks, off by default: latency, jitter, packet loss, name server time and outages, with local, router, name server and wider failures told apart.
- Speed tests, off until a server is chosen: Measurement Lab or a LibreSpeed server, by hand or up to four times a day, with a data limit and a comparison with the internet plan.
- The public IP address and a notice when it changes, off by default.
- Wi-Fi signal on Windows, and the Wi-Fi name if the user turns it on.
- Network speed per application on Windows, measured on request by a small helper that Windows asks you to allow. The network overlay has a button that explains it first. `slothbar-cli app-traffic` measures it too.
- Traffic accounting that handles counter resets, wraps, sleep, replaced adapters and VPN copies.
- Slower sampling on battery power, and an early second sample so that rates appear soon after a view opens.
- Network totals per minute in a local SQLite database.
- `slothbar-bench`, which measures processor time, memory, start time and overlays in a repeatable way. Not part of a release.
- `slothbar-cli`, which prints capabilities, adapters and samples as JSON.
- A main window with an overview, pages for network, processor, memory, graphics, storage and sensors and applications, one time axis for every graph, and a compact form.
- A first launch that asks what to show, how to measure and whether to start at sign-in.
- Settings for appearance, layout, measuring and network, with six presets, live preview, drag and drop or arrow keys, and Apply, Cancel and Reset.
- Profiles, and settings that can be exported and imported.
- A floating widget that stays on the desktop without the main window.
- History per minute, hour and day with retention, daily backups, recovery from a damaged database, and deletion by range.
- Data plans with daily, weekly, monthly, yearly and custom cycles, separate and combined limits, a recommended daily use and a forecast that is hidden when too much time was not measured.
- Data limit alerts at 50, 75, 90 and 100 percent, once per period.
- Usage reports as CSV, JSON and PDF, on request or on a schedule.
- Saved speed test results.
- A reports page with data plans, usage per day, week, month, year, billing period or chosen dates, a comparison of two periods, and outages of the internet connection.
- Settings for data plans, the start of a week, the time zone of days, scheduled reports, how long history is kept, and backup and restore.
- A 24 hour range in the dashboard from saved averages per minute, and a comparison with the time before for every range.
- Saved outages of the internet connection, with the time it was checked.
- Today's traffic, the data plan and 24 hours of history in the overlays.
- Optional history of the busiest applications of each minute, off by default.
- Saved applications, or all history, can be deleted from the privacy settings after seeing how much that is. Problems with saving, plans and reports are shown in the window.
- `slothbar-cli usage`, `report` and `history`.
- Overlays for network, CPU, RAM and GPU with history, search, sorting, pinning, resizing and keyboard control.
- An application inspector that shows every resource of one program on one time axis, with its processes and what else was running at an earlier moment.
- A note in the CPU overlay when much of the processor use belongs to no listed application.
- Product names and icons of applications in the overlays on Windows. Search finds both product and file names.
- Windows are drawn without the graphics driver on Windows and Linux, which takes much less memory.
- Privacy mode in the network overlay, which hides addresses, also the public one.
- The public IP address and speed tests in the network overlay. Both stay off until the user turns them on or starts them.
- Tray icon on Linux and menu bar items on macOS with activity, live rates and a menu. SlothBar keeps measuring when the window closes, and a second start opens the window of the running copy.
- Unsigned packages: Windows installer and ZIP, macOS disk image, AppImage, DEB and RPM.
- A strip on the Windows taskbar: processor, graphics and memory at the left, and transfer rates beside the notification area. It works on every edge, makes room for application buttons and falls back to a floating widget.
- A tray icon on Windows whose left eye lights up for downloads and right eye for uploads, notifications, starting at sign-in and a single running copy.
