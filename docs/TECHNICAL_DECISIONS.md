# Technical decisions

Each entry gives the choice, the reason and what would change it. Dates are when it was decided.

## 1. egui and eframe with the OpenGL renderer (2026-12-27, provisional)

**Why:** native Rust, one code base for three systems, AccessKit accessibility and full control over small, dense drawings. Tauri would add a system web view to a program that must stay small, and separate native interfaces would triple the work.

**Not proven:** memory. The first measurement is above the 35 MB background budget, on a software renderer that inflates it. See [PERFORMANCE.md](PERFORMANCE.md).

**Since then:** the Windows strip is drawn without egui ([decision 16](#16-the-strip-is-drawn-in-software-without-egui-2026-12-27-decision-d3-provisional)), and all windows without OpenGL ([decision 29](#29-windows-are-drawn-by-the-processor-2026-12-27-provisional)). Only macOS still uses eframe and OpenGL.

## 2. `sysinfo` as the baseline collector (2026-12-27)

**Why:** maintained, covers three systems, and gives real readings from the first day.

**Limits:** it reports no GPU engines, performance and efficiency cores, compressed memory or adapter types. Native collectors replace or complete it topic by topic through the `Collector` trait ([decision 12](#12-windows-calls-live-in-one-crate-2026-12-27)).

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

## 10. How internet failures are judged (2026-12-27)

**Rules:** one failed round confirms nothing. It is repeated after three seconds, and two in a row confirm a failure. An outage needs two silent targets, a router that answered before and stopped, or no network at all. Loss of the router counts only if it has answered before, because many never do. If names resolve but no target has ever answered on this network, the result is "uncertain", because the network may block the checks. A gap from sleep or a pause ends an outage with an unknown end.

**Why:** a wrong "offline" costs more trust than a late one. The price is that short outages can be missed.

**Probes:** ordinary pings, which need no administrator rights on any of the three systems, or TCP connections where the user gives a port. The name server is asked directly, because the system's lookup would often answer from its cache in no time.

## 11. Automatic adapter selection follows the default route (2026-12-27)

**Why:** adding up every physical adapter mixes in networks that do not lead to the internet. All physical adapters are used only where the route does not show which one carries the traffic. A VPN's copy of the same bytes is never added.

## 12. Windows calls live in one crate (2026-12-27)

**Why:** `native` is the only measuring crate with unsafe code, so a review of memory safety has one place to look. It holds only calls and conversions. What a value means is decided in safe, portable code, whose tests run on every system. `sysinfo` stays for what it does well.

## 13. Vendor libraries are loaded at run time (2026-12-27)

**Why:** `nvml-wrapper` (MIT or Apache-2.0) opens the library that NVIDIA's driver installs. SlothBar starts without it and ships nothing from NVIDIA. AMD and Intel devices are read through Windows itself, which gives no power, and through the kernel on Linux.

**Revisit:** if power on AMD and Intel devices is worth one more library each.

## 14. `starship-battery` for batteries (2026-12-27)

**Why:** maintained, licensed under ISC, and the only library found that reads charge, power, capacity and cycles on all three systems. `sysinfo` has no batteries.

## 15. The Windows strip is a set of independent windows over free taskbar space (2026-12-27, decision D1, provisional)

**Why:** our own top-level windows change nothing in Explorer, so a fault or a hang stays in SlothBar. They receive `TaskbarCreated` directly, and Explorer's own window structure does not matter. Free space comes from UI Automation, which also knows the parts of the Windows 11 taskbar that have no window of their own.

**Cost:** SlothBar must follow the taskbar itself. It listens to window events from outside Explorer, compares the taskbar's position every second and reads its content again at least every 5 seconds. A new application button can therefore stay covered for up to 5 seconds if Windows reports no event for it.

**Not proven:** the comparison with a child window inside the taskbar (`SetParent`) was not made, because that needs real Windows. The choice rests on the documented risks in [PLATFORM_SUPPORT.md](PLATFORM_SUPPORT.md#options-for-the-strip).

**Seen on a real Windows 11 taskbar:** UI Automation reported Start, every application button, every notification icon and the clock, and the strip covered none of them. It looked like part of the taskbar. After an Explorer restart it came back without duplicates, but after 6.4 and 7.5 seconds instead of 5, because a new taskbar is visible about 5 seconds before UI Automation can describe it. If the new taskbar is exactly where the old one was, SlothBar now uses the old description at once, together with whatever is reported meanwhile. The price is that a control that moved during the restart can be covered for some seconds. With it, the strip was back after 0.4 seconds. Other edges have not been tried there.

**Changed on 29 December 2026: the strips belong to their taskbar.** They are still our own top-level windows, but the taskbar is their owner. Windows 11 lifts its taskbar into a layer above every ordinary window while Start, Search or another panel is open, and only windows that belong to it go along. The [test on real Windows](TEST_RESULTS.md#27-december-2026-first-runs-on-real-windows-11) showed three things that the code depends on:

- Windows ignores a new owner without an error while the taskbar is lifted. SlothBar checks it and tries again. Since 0.3.0 it also keeps the window of a metric that loses its place, hidden, because a new one could not join the taskbar then.
- An owner in another program joins the input of both threads, so a busy SlothBar could hold up a click on Start. SlothBar separates the input again right away.
- Task View puts the taskbar in front of its own windows, and the order of windows in the higher layer cannot be read. SlothBar looks at what is visible in the middle of each strip instead. In the test the strips came back only after about 0.2 seconds, probably because no event told SlothBar that the taskbar had come forward. So since 0.3.0 it looks every 15 milliseconds for 1.5 seconds after another window became active. This has not been tried on real Windows yet.

The price is that Windows closes the strips together with the taskbar when Explorer ends. SlothBar makes new ones, which takes 2 to 3 seconds.

**Revisit:** if tests on real taskbars show that the strip falls behind the taskbar or lags visibly.

## 16. The strip is drawn in software, without egui (2026-12-27, decision D3, provisional)

**Why:** an open egui window took 49 MB more private memory than the strip in the first comparison, which is more than the whole background budget of 35 MB. The strip uses `vello_cpu` and `skrifa`, which egui already brings in for text, and draws only when something visible changed. Settings shows the same picture, so the preview cannot differ from the taskbar.

**Seen on real Windows:** the strip and tray use 27 to 29 MB of private memory, and took 121 to 122 MB while an egui overlay was open with OpenGL. See [PERFORMANCE.md](PERFORMANCE.md#27-december-2026-first-runs-on-real-windows) and [decision 29](#29-windows-are-drawn-by-the-processor-2026-12-27-provisional).

**Not proven:** the strip itself drawn by egui was compared only under Wine with software graphics.

## 17. On Windows, notifications go through the tray icon (2026-12-27)

**Why:** Windows shows them as ordinary notifications without a package identity or a shortcut in the Start menu, which newer interfaces need. They have no buttons, which SlothBar does not need.

## 18. `jiff` for calendars and time zones (2026-12-27)

**Why:** billing periods need correct daylight saving rules, and dates such as the 31st in a short month. `jiff` handles both. Its bundled time zone database gives every system the same answers, including Windows, which has no standard one. The cost is a larger program.

## 19. Levels of detail that never overlap (2026-12-27)

**Why:** if the same traffic were kept at several levels at once, every query would have to choose the right one. A mistake there counts bytes twice or not at all. Moving rows in one transaction makes every total a plain sum that can be checked to the byte.

**Cost:** an old period has only the detail that is left.

## 20. Missing time is measured, not assumed (2026-12-27)

**Why:** traffic stops while a computer sleeps, but not while only SlothBar is closed. Comparing the wall clock with the time the computer was awake tells the two apart. Without this, a forecast would treat a night asleep as missing data, or a day without SlothBar as a day without traffic. While SlothBar runs, the comparison uses the system's own count of time since the start and not the wall clock, because a corrected date is not time without power.

**A date that jumps is not trusted at once.** Retention deletes history by date, so a clock that is years ahead for an hour could delete everything. If the date is more than three days from the previous cleanup, traffic and metrics are not moved or deleted until it was seen there on three days of use, each at most 60 days after the one before. A new history starts the same way. The price is that old history stays a little longer after a break. Application history is private and has no such delay, so a wrong clock can delete it early.

## 21. `pdf-writer` for PDF reports (2026-12-27)

**Why:** small, free of unsafe code, and enough for tables and bars with the standard PDF fonts. A layout engine would add megabytes for one page style.

**Limit:** the standard fonts cover Western European text only.

## 22. Desktop alerts (2026-12-27)

**Choice:** Linux uses the desktop's notification service through the D-Bus library that the tray already needs, macOS uses `notify-rust`, and Windows uses the tray icon ([decision 17](#17-on-windows-notifications-go-through-the-tray-icon-2026-12-27)).

**Why:** a single library for all three would add a second D-Bus client on Linux, and Windows accepts its notifications only from an installed application.

## 23. Our own tray and menu bar code on Linux and macOS (2026-12-27)

**Why:** the common `tray-icon` crate needs GTK 3 and libappindicator on Linux, which would add another interface toolkit and its memory. On macOS its icon does not react to VoiceOver's press action unless a menu opens on the left click. SlothBar speaks the StatusNotifierItem and menu protocols through `zbus` 6, and calls AppKit through `objc2`.

**Price:** about 1,400 lines to maintain, and a second version of `zbus` until the accessibility bridge moves to it.

**Revisit:** if a panel needs the older XEmbed icons.

## 24. The window is created again instead of hidden (2026-12-27)

**Why:** a hidden window keeps its graphics context and memory. The engine, storage and tray live outside the window, so the window can close completely. Without a window, a release build used 10 MB. macOS is the exception: its menu bar needs the main event loop, so the window is hidden there.

## 25. One script and system tools for packages (2026-12-27)

**Why:** a single Python script calls NSIS, `hdiutil`, `dpkg-deb`, `rpmbuild` and `mksquashfs`, so every file in a package can be found in one place. NSIS was chosen because it can be built and checked on any system, and installs for one user without administrator rights. The C runtime is linked into the Windows programs, because a clean computer lacks it.

## 26. Speed test servers (2026-12-27)

**Choice:** Measurement Lab's ndt7 test or a LibreSpeed server that the user names. There is no default. The user decides after reading what each server learns.

**Why:** a public application needs a service that allows it.

| Service | Finding |
|---|---|
| Measurement Lab | [Invites other applications](https://www.measurementlab.net/develop/) without a key. It asks for informed consent, at most four automatic tests a day and random times. It [publishes results with the IP address](https://www.measurementlab.net/aup/) |
| LibreSpeed | Open source and easy to host. Nobody else is involved |
| Cloudflare | Its [endpoints are documented](https://developers.cloudflare.com/network-quality/reference/measurement-endpoints/), but no page says that other applications may use them |

**Accuracy:** uploads to Measurement Lab use the server's count, because data in this computer's buffers has not been sent yet. LibreSpeed has no such count, so SlothBar sends bodies that take about two seconds each and counts a body once the server has answered it. A body that was partly sent within the measured time counts in proportion. The first two seconds are left out, in which connections speed up. The plan is compared with the median of several complete tests.

## 27. `ureq`, `tungstenite` and `rustls` for encrypted connections (2026-12-27)

**Why:** they work without an async runtime ([decision 3](#3-one-thread-per-collector-no-async-runtime-2026-12-27)), and certificates are checked by the operating system, so company certificates and revocations are respected.

**Price:** about 2.5 MB in the program file. `rustls` marks its `ring` provider as deprecated, because it lacks key exchange that resists quantum computers. The other provider adds a large C library. These connections carry random data and one IP address, which is no secret worth storing for decades, so `ring` stays. Review this when `rustls` removes it, or before any password is ever sent.

## 28. A helper that runs only while it is needed (2026-12-27)

**Choice:** `slothbar-traffic-helper` records network events with administrator rights and sends bytes per process to SlothBar. The project owner chose this over a permanent permission or a service.

**How:** SlothBar creates a pipe with a random name and starts the helper through the Windows prompt. The helper records the `Microsoft-Windows-Kernel-Network` provider, whose layout is known from [Microsoft's own reader](https://github.com/microsoft/Tx/blob/master/Generated/Microsoft_Windows_Kernel_Network.cs), and adds up bytes per process ID. SlothBar ties the IDs to processes and shows the result.

**How long:** from the click on "Show speeds" until the user stops it or quits SlothBar (changed on 1 January 2027). At first it ended with the overlay. An overlay closes at every click beside it, so the user had to answer the Windows prompt again and again, and mostly saw a table without speeds. A rest of the collector still ends the helper, so nothing with administrator rights runs while measuring is paused.

**Why this way:**

- The helper only writes, so a fault in the main program cannot make it do anything else.
- It is a separate small program, because everything in it runs with administrator rights.
- An ordinary recording session is enough, so other tools can go on using the NT Kernel Logger.
- The session has a fixed name, as [Microsoft asks](https://learn.microsoft.com/windows/win32/api/evntrace/nf-evntrace-starttracew), so that a session left behind can be found and stopped. Two copies of SlothBar cannot measure at the same time.

**Result:** on one Windows 11 computer the totals matched [what the test programs counted themselves](TEST_RESULTS.md) to within 0.3%. A test with real events is also part of CI on Windows, which has not run yet.

## 29. Windows are drawn by the processor (2026-12-27, provisional)

**Choice:** on Windows and Linux, `crates/window` shows the main window, the overlays and the floating widget. It keeps egui, turns its triangles into pixels itself and hands them to the system through `softbuffer` (MIT or Apache-2.0). `winit` and `egui-winit` were already there through eframe.

**Why:** an OpenGL window loads the whole graphics driver for one small, mostly still picture. On the Linux test machine that was 97 of 120 MB. The picture stays the same: with sample data, no color differed by more than 2 of 255 from the OpenGL one, which adds a little noise on purpose.

**Price:** about 1,100 lines to maintain, and the processor does the drawing. A window is drawn again only when something in it changes. That makes even a large main window cheap, because it is still most of the time.

**The main window** came last (2026-12-28), because it was expected to be too large for this. Measured, it takes a quarter of the memory and less processor time than with OpenGL. Its memory is also given back when it closes, which a graphics driver never did.

**macOS keeps eframe and OpenGL.** One window stays there for as long as SlothBar runs, and none of this has been tried on a Mac.

**The next overlay's window exists before it is needed.** On a real computer, creating the first window took 84 of the 152 ms until the overlay was shown, even after another window had been created and closed. SlothBar therefore creates a hidden window when the pointer reaches the strip, and the overlay takes it. The window stays between two runs of the event loop. `winit` promises that for no system, but on Windows a window depends only on its thread. If a new version of `winit` breaks this, leaving out the call to `prepare` only costs time.

**Would change it:** content that moves all the time, or a large window that is slow on a real computer.

**Side effects:** overlays need no invisible parent window any more. Each one is connected to screen readers, which eframe did only for the main window. That has not been tried with a screen reader.

**Seen on real Windows:** an open overlay takes 7 MB instead of about 94 MB, and opens in 41 to 72 ms after the first one. See [PERFORMANCE.md](PERFORMANCE.md#28-december-2026-overlays-without-a-graphics-driver-on-real-windows). Its rounded corners are clean there.

## 30. Shortcuts are registered with the system, and there are none at first (2026-12-28)

**Choice:** on Windows, `RegisterHotKey` with a hidden window of SlothBar. A letter or digit needs two of Ctrl, Alt, Shift and the Windows key, and a function key needs one.

**Why:** the system reports a shortcut that is already in use, and SlothBar never sees any other key. A keyboard hook would see everything the user types. A shortcut works in every program, so one like Ctrl+S would break saving elsewhere, and any default could take something the user needs.

**Price:** a program that reads the keyboard by itself may not notice that SlothBar took a shortcut.

## 31. Programs are asked to close before they are ended (2027-01-01)

**Choice:** the overlays can close a program after a question that names it. "Close program" posts `WM_CLOSE` to its windows on Windows, uses the system's own request on macOS and sends `SIGTERM` on Linux. "End now" ends all of its processes. A program that the session needs is refused, by a list of names and, on Windows, by the system's own mark for critical processes. SlothBar never asks for more rights to do it. The project owner asked for this feature.

**Why:** a program that is asked can save. Each process is opened and compared with its start time before anything is sent, so a reused process id cannot hit another program. The topmost process ends first, because it would start the others again.

**Price:** a program of an administrator or another user cannot be ended. Some programs only hide when they are asked, and need the second step. A harmful program could take a name from the list to be refused here. Task Manager can still end it.
