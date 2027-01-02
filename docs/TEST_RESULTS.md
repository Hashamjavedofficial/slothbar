# Test results

Only checks that were run are listed. A passing build proves that the code compiles, and a simulated test proves only the simulated logic.

## 2 January 2027, disk health

Windows 11 x64, standard user, isolated data directory. A real NVMe device returned a health log, firmware, capacity, lifetime transfers, temperature, power-on hours and power cycles. The three physical activity IDs matched the three health entries. The power check skipped two devices. An unconfirmed power state is not proof that a disk was sleeping.

CrystalDiskInfo 9.6.3 had a saved report from earlier the same day. The reported remaining life, power-on hours and cycle count matched. The real desktop app displayed Good and the same temperature as the saved report. Host writes were higher in the later reading. The daily row appeared on the 90-day graph and in the history command. The CLI reported the same byte total as the database. A separate CLI sample during compilation had a higher temperature. These were not simultaneous samples and do not establish a temperature or TBW accuracy tolerance. The comparison used no write workload or self-test.

Under Linux in WSL, the CLI found five sysfs devices on a private D-Bus with no UDisks2 owner. The bus name stayed unowned. A stand-in service on that bus then returned ATA and NVMe fixtures. The CLI decoded the two verdicts, hours, NVMe bytes, life, temperature, ATA cycles and thresholds. It withheld an unknown unit and omitted the test serial. The Windows parsers also ran under Linux. SQLite tests cover the upgrade from version 4, preserved program history, one row per day, repeated reports, gaps, resets, deletion and incident identity. Real SATA, USB, a Linux drive reporting SMART through UDisks2, macOS hardware and delivery of a real failing-disk warning are unconfirmed.

## 1 January 2027, closing programs and the disk overlay

The application itself on Linux, on a virtual display with a window manager, used with a mouse. Three small programs made for this were running: one that ends when asked, one that ignores it, and one that writes 4 MB ten times a second.

| Check | Result |
|---|---|
| **Close program** in the CPU overlay, for the program that ends when asked | It was asked once and had ended within a second. The overlay said so |
| The same for the program that ignores it | It was asked once. After 5 seconds the overlay said that it was still running and offered to end it |
| **End now** there | Ended within a second |
| The disk overlay | The writing program came first, with 36.0 MB/s. All disks together wrote 36.1 MB/s |
| **End now** in the disk overlay | Ended. For one measurement, the shell that had started the program showed what it wrote last |
| Today's total with tracking on | Shown, and **By program** beside it |

The same on Windows Server 2025, a machine of GitHub, with three programs made the same way, and Notepad:

| Check | Result |
|---|---|
| **Close program** for the program that closes when asked | It was asked once and was gone at once |
| The same for the program that refuses | It was asked once. After 5 seconds the overlay offered to end it, and **End now** did |
| The same for Notepad with text that was not saved | Notepad came to the front and asked whether to save. Nothing was lost |
| Windows Explorer | It has no cross |
| The disk overlay | The writing program came first. **End now** ended it |

**Not tested:** a program that runs as administrator, apps from the Microsoft Store, and closing programs on a Mac.

## 1 January 2027, disk use per program

On Linux, in a debug build of the application with tracking on.

| Check | Result |
|---|---|
| A program wrote 200,000,000 bytes in 40 steps and then ended | 200,376,320 bytes saved for it. Linux counts whole blocks of 4,096 bytes |
| Eight copies of 20 MB, each ending within a second or two | One was seen and counted for `cp`. The others were counted for the shell that had started them |
| The list under **Now** while one program was writing | The same speed as the disk itself, 5.7 MB/s |

The Windows version was only built, and tested without real Windows. Its totals have not been compared with known amounts there.

## 30 December 2026, red line at the top of overlays on Windows

Seen in pictures from the Windows 11 laptop: a red line, 1 pixel high and 21 wide, above the X of every overlay. `winit` moves the content of a window without decorations down by one row to get a shadow from Windows. The free row shows a piece of Windows' own title bar with its close button, and the last row of the overlay is cut off. The same pictures show that too. SlothBar no longer asks for that shadow, which was hardly visible.

A new test for Windows compares the content of such a window with its outline. Under Wine 9 it fails without the change, by one row, and passes with it.

**Windows Server 2025**, a machine of GitHub at 100% scale. Without the change, the content of an overlay begins one row below the window's outline, a second, fainter frame shows around it, and its own line at the bottom is missing. With the change, content and outline are the same, and the overlay has one line on every side. The application itself gave the same result, also after dragging the upper edge by 40 pixels, which moved only that edge. The red line did not show there even without the change, so its absence proves nothing on that machine.

**The laptop with Windows 11 on which the red line was seen**, on 1 January 2027, one display at 110%, dark theme, over a plain green window. No red line, no second frame, and one even line along the top and bottom edges and around the four corners. Content and outline are the same. Dragging the upper edge by 40 pixels moved only that edge. Escape closed the overlay after 53 and 43 ms, a second click on the metric after 56 ms. The same build also created the window for the next overlay early, see [the times](PERFORMANCE.md#1-january-2027-first-overlay-on-real-windows).

An earlier try on the same day gave no answer. The strip received a second click 0.2 seconds after the script's only one, which closed the overlay. Somebody probably used the mouse. The script now waits until nobody does, and the second click did not come back.

**Seen there, fixed afterwards:** the lines at the left and right edges had gaps of 1 to 3 pixels where the lines inside the overlay reached them. Overlays now draw both sides again at the end. On Linux at 100%, 110%, 125%, 150% and 200% the gaps were there before and are gone, and nothing else in the pictures changed except a slightly stronger smoothing beside these two lines. A new test fails without the change. On real Windows this is not tested yet.

**Not tested:** a second display.

## 28 December 2026, packages built by GitHub

The Packages workflow ran for the first time, on commit `d25dd2b`. All packages are unsigned.

| System | Built | Tried by the workflow | Result |
|---|---|---|---|
| Windows x64 | Installer and ZIP, with MSVC | Installing without questions, installing over an existing copy, the list of installed applications, start at sign-in, removal with and without the data | Passed |
| Linux x64 | DEB, RPM and AppImage on Ubuntu 22.04, for glibc 2.35 or later | DEB and AppImage opened the window. DEB and RPM were installed, gave readings and were removed. The RPM ran on Fedora without a window | Passed |
| macOS, Intel and Apple silicon in one file | Disk image | Signature, readings, and the application stayed open for ten seconds and created its history. It ran on Apple silicon only | Passed |

The first try for macOS did not run, because GitHub had no free machine.

The first run of the automatic tests failed in one test on Windows. That test shared one pretend line between two cases, so data left over from the first one slowed the second. The measurement itself was right: 23.97 Mbit/s on a line of 24. Each case now has its own line.

The same test failed on macOS for another reason. The machines there wake a sleeping thread up to 90 ms late, so the pretend line was slower than it claimed. It now catches up, and the test read 24.0 and 24.8 to 25.5 Mbit/s there. The other 513 tests passed on Apple silicon.

## 28 December 2026, identity and rates of disks

**Linux x64**, a virtual machine whose eight disks share two serial numbers. `slothbar-cli stream disk` gave them two identities, although each had its own row and rates. Now it gives eight. A serial number no longer counts alone, only a worldwide name does, and disks that share even that are kept apart by their device name. An automated test covers both cases. No window looks disks up by identity, so only readers of the command line's output were affected.

The [disk rates that differed from Windows](#27-december-2026-first-runs-on-real-windows-11) in the first preview test: the code was read again, and no fault was found. SlothBar shows the rate that Windows itself calculates, over the exact time between two samples. The test program compared unequal periods. SlothBar's average came from about four samples, and the first of them probably began before those of Windows. So one short burst by another program could raise the whole average a lot. **Afterwards:** over the same seconds both agreed, in the ninth run on that computer.

## 28 December 2026, "Settings" and "Network details" in the tray menu

**Linux x64** with X11 (virtual display) and a small stand-in for the panel that sends the same messages. SlothBar ran in the background. "Network details" opened the network overlay, "Settings" opened the window on its settings, and "Quit SlothBar" ended it cleanly. By the author of the change, both new lines also worked by mouse under Wine 9. **Not tested:** a real panel, real Windows and macOS.

## 28 December 2026, Linux packages without graphics libraries

DEB, RPM and AppImage built by hand on Ubuntu 24.04 from a92238c with the version set to 0.2.0. They need glibc 2.39, unlike the ones from the workflow.

| Check | Result |
|---|---|
| Installing the DEB, the command line tool, `scripts/smoke_window.sh`, removing it | Passed. The package no longer asks for OpenGL or EGL |
| `scripts/smoke_window.sh` with the AppImage | **Failed** once with "did not end cleanly". Without a file system driver, the AppImage ends before the program that it started. The script now starts the contents directly, and passed three times |
| Installing the RPM | Not tried again |

## 28 December 2026, narrow windows

By the author of the change. On a Windows 11 PC the settings were cut off at the right edge of a window that was 877 pixels wide. The pages always took 620 points, however narrow the window was. The first launch did the same, the facts about the processor did not move to a second row, and a long floating widget was cut off in the preview of the layout.

All four now follow the window. An automated test opens every page and every device at eight widths, from 880 points down to the smallest window of 400, and fails if a text or control passes the right edge. It failed before the change. It does not see text that is painted without a name for screen readers, such as cells of tables, so the main pages were also looked at in pictures 400 points wide, on Linux. A larger display scale leaves fewer points for the same window, so it is covered by the narrow widths. The change has not been run on Windows.

## 28 December 2026, choosing keyboard shortcuts, and shortcuts on Linux

**Linux x64** with X11 (virtual display, Openbox). The release build ran with real key events from `xdotool`:

| Check | Result |
|---|---|
| The shortcut for the window, while the main window was closed and only the widget was open | The window opened, also with Num Lock on |
| The shortcut for the CPU details | It opened the overlay, and closed it when pressed again |
| The same keys held for 0.9 to 1.6 seconds, three times | They counted once each time |
| A shortcut that the window manager uses | It was reported with the reason when SlothBar started |
| Choosing a shortcut that belongs to another action | It did not act while it was being chosen. SlothBar said whom it belongs to and asked |
| Choosing a new one | It was saved in the settings file |

Automated tests cover refused combinations, Esc, removing, importing and a keyboard with digits on other keys.

**Found and corrected:** the first version ended the choice as soon as Ctrl was pressed. The automated test had not sent the held keys by themselves, and does now.

**Not tested:** the settings page on Windows, other window managers, other keyboard layouts on a real system, macOS and a screen reader.

## 28 December 2026, keyboard shortcuts for the strip

By the author of the change. The settings page for shortcuts did not exist yet, so a private copy of the program read them from the settings file and passed them on.

**Windows build under Wine 9,** with a stand-in taskbar and a text field of another program in front. Shortcuts were pressed as real keys:

| Pressed | Result |
|---|---|
| The shortcut for the strip | The keyboard moved to the first metric. Escape, or the same shortcut again, gave it back to the text field |
| Enter on that metric | Its overlay opened. Escape closed it, and the text field had the keyboard again |
| The shortcut of a metric on the strip | The same as a click on it |
| The shortcut of a metric that is not on the strip | It was passed on to the application |
| A shortcut that another program had registered | It was reported, with the reason |

**Failed:** the very first press after the start moved the keyboard for a moment only. A small test window, which draws itself anew when it gets the keyboard, as the strip does, lost it in the same way under Wine. So Wine is the likely cause, and real Windows has to confirm that.

**Not tested:** real Windows, and a keyboard layout with AltGr, where Ctrl+Alt with a letter can already write a character.

## 27 December 2026, independent check of three late changes

Release builds of commit 7a88a97d, on Linux x64 (virtual machine, Openbox) and as a Windows build under Wine 9 with a stand-in taskbar.

**The button for speeds per application.** With sample data on Linux it worked with the mouse and with the keyboard alone. Every control of the overlay can be reached with Tab and Shift+Tab. The explanation fits in the smallest overlay, in the light, dark and high contrast themes, and at 150% scaling. An overlay that is not pinned stayed open while another window had the focus for the "prompt", got the focus back, and closed at the next click elsewhere. In the Windows build without its helper program, the overlay said what is missing and what to do, and offered the button again.

**Overlays beside the floating widget, under Wine.** The widget was dragged to seven places and used at its first one. CPU, GPU and RAM opened in each: 24 overlays, none of them over the widget or outside the screen, and the second click closed each one.

**Clicks while a window closes.**

| Case | Clicks | Lost |
|---|---|---|
| Windows build, an overlay closing by a click, Escape or its window, or switched twice, 0 to 400 ms later | 180 | 0 |
| Windows build, main window closing, 0 to 500 ms later | 72 | 0 |
| The same build without the fix, main window closing, 0 to 250 ms later | 60 | 6, all those at 0 ms |
| Linux, an overlay closing or switched twice, 0 to 400 ms later | 39 | 0 |
| Linux, main window closing, 0 to 400 ms later | 18 | 5, all within 20 ms |

A click on the metric whose overlay is closing at that instant counts as the second click, which closes it. On Linux the floating widget is a new window after the main window has closed, and for about 20 ms there is none that could be clicked. Nobody is likely to notice.

**Found, small:** after Escape closes the explanation or the menu, no control has the keyboard focus. The next Tab starts at the first button instead of going on from where the user was. Corrected afterwards: the focus goes back to the button that opened the menu, which an automated test and the same steps with real keys on Linux confirm.

**Not tested:** the Windows prompt and measured speeds on real Windows, a second display and a screen reader.

## 27 December 2026, the button for speeds per application

By the author of the change. The independent check is [above](#27-december-2026-independent-check-of-three-late-changes).

**Linux, with real clicks and sample data.** "Show speeds" explained what Windows will ask, and Escape closed only the explanation. After "Continue", another window took the focus for two seconds, as the Windows prompt does. The overlay stayed open, got the focus back and showed the speeds. After that, a click elsewhere closed it as usual.

**Windows build with the real helper under Wine 9.** The button was missing at first, because no program had a connection. That is fixed. Wine cannot record events, so the helper ended with an error. The overlay stayed open, showed the reason and offered the button again. An overlay opened from the floating widget was partly covered by it. It now opens beside the whole widget.

**Not tested:** the Windows prompt and measured speeds in the overlay on real Windows.

## 27 December 2026, independent check of overlays without a graphics driver

Release builds of commit 6df7c1f6.

**Linux x64** (virtual machine, Openbox, 1920×1080 virtual display), with live readings and started with `--background`:

| Check | Result |
|---|---|
| 22 checks with real clicks and keys: opening, switching, focus, Escape in the search, a menu and the inspector, fast typing, moving, resizing, title buttons, pinning, two overlays, 10 fast clicks | All passed. Passed again with the main window open, and after it was closed |
| Opening the main window from a pinned overlay, and closing it again | The overlay and the widget stay at their places |
| Rounded corners with a compositor (xcompmgr) | Smooth |
| 150% scaling: widget, network overlay with its menu, inspector | Text, sizes and places correct |
| Until an overlay is on screen, 7 times | 16 to 20 ms. The old one was gone after 34 to 36 ms |
| 240 openings | 22 threads and 19 open files before and after. Memory went from 27.9 to 29.5 MB |
| `cargo test --workspace` | 536 passed, 0 failed, 3 ignored |

**Windows build under Wine 9** with a stand-in taskbar, on a changed copy without UI Automation: overlays opened from the strip and from the floating widget at the right places, switched and closed. The inspector, search, Escape and pinning worked after the overlay had been given the focus by hand, because Wine often did not. An overlay was on screen after 15 to 34 ms. Only the very first one after installing the build took 739 ms, and three later fresh starts did not repeat that.

**Seen, not caused by this change:** while the main window is open, the older drawing shows a black line and black corners around overlays on this machine, with a compositor too. The driver here is a software renderer, so another computer may not show it.

**Not tested:** real Windows, with its transparency, focus, memory and opening time. Also Wayland, macOS, a second display and a screen reader.

## 28 December 2026, main window without a graphics driver

**Linux x64** (virtual machine, Xvfb and Openbox), by the author of the change.

| Check | Result |
|---|---|
| Timeline, network, hardware, applications, reports and settings pages, light and dark, and the compact form | Drawn correctly, by eye |
| Clicking, typing in a search field and scrolling | Worked |
| Resizing 40 times in a row, maximizing, minimizing, and another window in front and gone again | The content was complete each time |
| Closing with a data plan that was not saved | SlothBar asked, and stayed open until answered |
| Overlays opened from the floating widget beside the open main window | Shown after 27 to 30 ms. The corners are clean with a compositor (xcompmgr), where OpenGL left them black, and black without one |
| Main window opened and closed 30 times | Shown every time. Threads, open files and memory level |
| At 200% on a 3840 × 2160 display | Sharp and complete |
| Wayland (Weston 13) | Drawn correctly |
| `scripts/smoke_window.sh` and all tests | Passed |

**Windows build under Wine 9:** the main window opened from a second start, was drawn correctly and had SlothBar's icon. Without a built-in icon file, as in a build straight from the source, Windows chooses the icon.

**Not tested:** real Windows, a screen reader, and a comparison with the OpenGL picture pixel by pixel.

## 27 December 2026, overlays without a graphics driver

**Linux x64** (virtual machine, Openbox), by the author of the change. The independent check is [above](#27-december-2026-independent-check-of-overlays-without-a-graphics-driver).

| Check | Result |
|---|---|
| Three overlays with still sample data, compared with the OpenGL picture | No color differs by more than 2 of 255 |
| Moving, resizing, arrow keys, Enter, Escape, fast typing, menus and closing by a click elsewhere, with real key presses and sample data | As before |
| The application in the background: floating widget, an overlay opened from it 6 times, the dashboard opened from the overlay and closed again | Worked |
| A window opened and closed 30 times on one event loop | Shown every time. Threads and memory level |
| An overlay with sample data under Wayland (Weston 13) | Drawn correctly. Its corners are square and light, because `softbuffer` does not pass on transparency there |
| `scripts/smoke_window.sh` | Passed |

**Repeated during the review** on another virtual machine without a window manager: the application started in the background with the floating widget, and the main window was opened and closed three times. The widget came back each time, 3 milliseconds after the main window was gone instead of about 30. As before the change, it shows only its first metric for about 15 milliseconds until its size is known. Resident memory was 24 MB before the main window opened, and 126, 142 and 152 MB after closing it.

**Windows build under Wine 9**, with sample data: overlays, inspector, arrow keys, Enter and Escape worked. A window opened and closed 20 times appeared every time.

The real application, started with `--background` beside no taskbar: the floating widget appeared, and overlays opened from it seven times, switched and closed again. The first took 91 ms, the later ones 34 to 40 ms. Memory after six was the same as after the first. Escape closed an overlay only when the window manager had given it the focus, which it mostly did not. The version before the change behaved the same.

**Not tested:** real Windows, where the rounded corners depend on how Windows treats a transparent window without OpenGL. Also a screen reader, macOS, and a display with another scale.

## 27 December 2026, uploads to a LibreSpeed server

**Linux x64.** A small server took a fixed amount of data per second for all connections together. In the last three rows, a tunnel limited the line and delayed each packet, and LibreSpeed's own server program answered. Each row is two or three runs of the release build.

| Case | Most that can arrive | Shown before | Shown now |
|---|---|---|---|
| Server takes 20 Mbit/s | 20 Mbit/s | 17.0 | 20.0 |
| Server takes 50 Mbit/s | 50 Mbit/s | 39.6 to 39.7 | 50.0 |
| Server takes 300 Mbit/s, 500 MB limit reached | 300 Mbit/s | Not measured | 302 to 303 |
| Server takes 20 Mbit/s, 20 MB limit reached | 20 Mbit/s | Not measured | 21.6 to 21.8 |
| 20 ms round trip | 19.3 Mbit/s | 19.3 to 19.4 | 19.1 |
| 80 ms round trip, buffer of one second | 19.3 Mbit/s | 19.2 | 19.0 to 19.1 |
| 200 ms round trip | 38.6 Mbit/s | 38.7 to 40.1 | 35.0 to 36.5 |

**Cause:** bytes counted when they were handed to the system, where they can wait in buffers for seconds. A new test fails with the old way of counting and passes now.

**Not tested:** Windows, macOS, Wi-Fi and a server on the internet.

## 27 December 2026, tabs and choices for screen readers

On the Windows 11 computer, UI Automation offered the settings sections and the layout presets as switches. The cause was the state that SlothBar reported for them. Tabs, sections, devices, presets and the metrics of a layout now report that they are selected, and which list they belong to. An automated test checks that on four pages, and another one opens the settings, a section and a preset the way a screen reader does.

**Not tested:** the corrected version with UI Automation on Windows, and any screen reader.

## 27 December 2026, network speed per application

**Windows code under Wine 9.** This is not a test on Windows. Wine cannot record events, so a temporary change to the helper made some up, about 100 times a second for two process IDs:

| Check | Expected | Result |
|---|---|---|
| `slothbar-cli app-traffic` with two IDs, one of a running program | Its speed and total, the rest unattributed | 94 to 97 KB/s each way for both, close to the 100 KB/s that the loop aims at |
| SlothBar ends, or is ended by force | The helper ends | Gone within two seconds |
| SlothBar is frozen | The helper gives up | Gone after 8 to 12 seconds. The first version stayed, because the pipe's buffer hid the hang |
| Measuring is paused while the speeds are open | The helper ends and stays away | Gone about two seconds later, with the reason shown |
| The helper fails while SlothBar is frozen | The helper gives up | Gone after 4 to 5 seconds in three runs |
| A second copy measures at the same time | A reason | "Another copy of SlothBar is measuring already" |
| The helper is missing, or cannot record events | A reason | Correct for both |
| Pipe: wrong process at the other end, silence, a second pipe of the same name | Refused, timeout, refused | Passed |

**Every system:** tests cover the event layout, damaged messages, two programs at once, a reused process ID, programs that end between samples, closed views, a refusal, a pause, and reports that nobody collects.

**Windows 11 (build 26200), first run on 28 December 2026.** `slothbar-cli app-traffic` was started three times, and nobody answered the prompts. Windows closed each one after about two minutes. SlothBar then gave the reason, and no helper was left running. It said "You did not allow it", which is wrong for a prompt that nobody saw. The text now fits both cases.

**The same computer, second run on 28 December 2026,** with the "Show speeds" button:

| Check | Expected | Result |
|---|---|---|
| Prompt allowed, on the command line and from the overlay | The helper starts | Started 8.8 and 3.8 seconds after the question, which includes the time for the answer |
| Two downloads by known programs | Both programs with their traffic | Both listed. Nothing was left without a program, and Windows dropped no events |
| curl, limited to 1,048,576 bytes a second (8.4 Mbps), in the overlay | Its speed and a growing total | 1.6 to 10.1 Mbps, and 17.6 MB after 24 seconds. What curl itself counted was not recorded, so this does not show how exact the numbers are. The next run does |
| SlothBar quits while the helper runs | Both end, and no recording is left | Helper gone after 0.75 seconds, no recording session |
| Processor use with the overlay open and speeds shown | Low | 0.26% of all processors |
| Prompt not allowed | A reason, and the button again | As expected. The prompt closed after 123 seconds, so a click on "No" is still not shown |

**The same computer, third run on 28 December 2026,** with programs that count their own traffic. `slothbar-cli app-traffic` measured all three at once for 45 seconds:

| Program | What it counted itself | SlothBar | Difference |
|---|---|---|---|
| Download of a file over HTTPS | 8,780,269 bytes received | 8,801,347 bytes | +0.24%. The program counts the file alone, without encryption and headers |
| 2,000 UDP packets to an address on the internet | 2,000,000 bytes sent | 2,000,000 bytes | None |
| The same program, inside the computer | 20,000,000 bytes sent and received | 0 bytes | None. Such traffic must not count |
| curl, limited to 204,800 bytes a second | 204,317 bytes a second over 55 seconds | 196,385 bytes a second at the end | 4% less. The periods differ, so this is only a rough comparison |

Windows dropped no events, nothing was left without a program, and the helper was gone 1.9 seconds after the end.

**Not tested:** uploads over TCP, IPv6 on its own, a click on "No", other Windows accounts, and the effect on the processor during fast transfers.

## 27 December 2026, third check of the history

The rules for deleting old history, checked again after their correction. Linux x64, with simulated dates.

| Check | Result |
|---|---|
| 336 random calendars of up to 39 starts with a correct clock and breaks of up to 59 days, starting the program again each time | Application history went at the first cleanup after it was due. Traffic went by the third day of use |
| 336 random calendars in which the date is sometimes years off, at most twice in a row | No traffic was deleted before its time |
| Six faults planted in the rules | All six were caught by the tests |
| The recorder killed at 1,478 random moments | No saved byte lost or doubled |
| A scheduled report for a period that was also exported into the same folder | Both files stay |

`cargo test --workspace` with the new tests: 508 passed, 0 failed.

**Found:** application history that was recorded while the date was in the future stays after its 7 days. It is in the [known issues](KNOWN_ISSUES.md).

**Found and fixed since:** copies made before a restore or an update kept application history for good. A damaged file that was set aside still does.

- A cleanup of such a copy that was killed was never repeated, its journal stayed after deleting all history, and a few names stayed readable in unused parts of the file. The cleaned copy is now prepared in a file of its own. Killed 180 times, 177 of them halfway, and then left alone once, every copy was clean and whole.
- The random calendars found one more case in a later run: if SlothBar was first used with a wrong date and that date came back, recent history was deleted. A new history now begins without a trusted date.
- A restore that was killed left an unfinished copy with the names of programs. Such files are now deleted at the start.

The tests of history, reports and periods also passed as Windows programs under Wine 9: 83 passed, 0 failed. Wine is not Windows, so a real computer has still to confirm it.

**Not tested:** Windows, macOS and a real computer whose clock is changed.

## 27 December 2026, closing with unsaved changes

Same Linux x64 virtual machine. In the release window, a changed layout was not applied and the window was closed with the keyboard. SlothBar asked first. After "Close without saving", the window closed and the floating widget stayed. Automated tests cover the same for data plans, staying in the window, and other services for the public address.

**Not tested:** Windows and macOS.

## 27 December 2026, second check of security and recovery

Commit `3f24fdc`, debug build on Linux x64 with a virtual display. Each fault of the first check was repeated by hand.

| Check | Result |
|---|---|
| `history.db` empty or missing, next to a two-day-old backup of 200,000 bytes | All 200,000 bytes were back, and the backup kept them |
| Damaged `history.db` on a full disk, then a start with free space | The backup stayed untouched while the disk was full. All bytes were back afterwards |
| Clock set back by 3 minutes and by 5 hours after 25 seconds, ended by force 95 seconds later | The time before and after the change was saved |
| `SIGTERM` with and without a window, `SIGINT` | Exit code 0 within 0.1 seconds, traffic saved, socket removed |
| New and existing default data folder | Mode 0700. Another user could not read the history |
| Second start with a path of more than 100 characters, with and without `XDG_RUNTIME_DIR` | The second copy ended, the first kept running |

**What is contacted**, from the system calls of the running program:

| Situation | Internet connections |
|---|---|
| First start, without a choice | None |
| First launch finished with its defaults, then every page, Settings and the network and CPU overlays | None |
| Question about Measurement Lab opened and dismissed | None |
| Address of a LibreSpeed server typed but not used | None |
| Quality checks and public address on, Measurement Lab chosen but no test started | The chosen targets, the name server of the system and `api.ipify.org`. Nothing from Measurement Lab |

**Found and corrected:** Settings > Privacy left out the router and the name servers of the system, which the quality checks contact too, and still said "Nothing else is contacted". Importing settings could replace the targets of the quality checks while they were on.

**Not tested:** pings, because this machine does not allow them, a speed test against a real server, the Wi-Fi name on Windows, and everything on real Windows and macOS.

## 27 December 2026, speed tests and public address in the window

**Linux x64** (virtual machine, virtual display with one screen, software drawing):

| Check | Result |
|---|---|
| `cargo test --workspace` | 446 passed, 0 failed, together with the independent history tests |
| `cargo clippy --workspace --all-targets -- -D warnings` | Passed. Also for `x86_64-pc-windows-gnu`, without the tests |
| A test started with the button in the release window, against LibreSpeed's own server program on a line limited to 100 Mbit/s | 99.3 Mbit/s down and 98.2 Mbit/s up. The speed and the data so far were shown during the test, and the result was in the database afterwards |
| Choosing Measurement Lab | Used only after the question about published results was answered with yes |
| An address of a LibreSpeed server | Used only after the button, not while it is typed |
| Stopping a test, the comparison with the plan, the list of contacted servers and privacy mode | Automated tests of the window |

**Not tested:** the public servers of Measurement Lab and ipify, Windows and macOS, and a screen reader.

## 27 December 2026, reports and data plans

**Linux x64** (virtual machine, virtual display with one screen, software drawing):

| Check | Result |
|---|---|
| `cargo test --workspace` | 423 passed, 0 failed |
| `cargo clippy --workspace --all-targets -- -D warnings` | Passed. Also for `x86_64-pc-windows-gnu`, without the tests |
| Reports page with 34 days of made-up minutes in the database, one day and four hours of each night without measurements | The table showed 83% measured for full days. The forecast was hidden at 79%, as the 80% rule asks |
| A day without measurements | Shown as "Not measured" and as blank cells, not as zero |
| Timeline of 24 hours with the same data | The hours without measurements are gaps. The day before can be drawn behind it |
| Adding, changing and deleting a data plan, choosing dates, deleting history and restoring a backup | Automated tests of the window. Limits count only after saving, and deleting and restoring ask first |
| Saving a report from the page | An automated test wrote the CSV file. The folder dialog itself was not tested |

**Not tested:** Windows and macOS, the folder dialog, the restore of a backup from the running window, and a screen reader.

## 27 December 2026, saved speed tests

Same Linux x64 virtual machine. `cargo test --workspace`: 414 passed, 0 failed. Clippy passed for Linux and `x86_64-pc-windows-gnu`.

The tests cover a restart, a speed that was not measured, a full disk, deletion and retention. The release window upgraded a version 2 database with a day of made-up traffic, and kept a copy of it.

**Not tested:** a real speed test whose result the running window saved, and anything on Windows or macOS.

## 27 December 2026, dashboard, settings and floating widget

**Linux x64** (virtual machine, virtual display with one screen, software drawing):

| Check | Result |
|---|---|
| `cargo clippy --workspace --all-targets -- -D warnings` | Passed. Also for `x86_64-pc-windows-gnu`, without the tests |
| `cargo test --workspace` | 336 passed, 0 failed, together with the taskbar strip and usage history |
| Every page with readings, before the first reading, with missing readings and paused | Drawn without an unnamed control or a missing character |
| Every page in light, dark and high contrast, wide and narrow | Looked at with sample data |
| First launch, then restart | Settings were saved and used |
| Close the main window with the floating widget open, and reopen it from the widget's menu | Worked in a window manager (Openbox) |
| Drag the widget four times in a row, restart | Its place was saved each time, and it came back there |
| Click a metric in the widget, with and without the main window | Its overlay opened beside the widget |
| `scripts/smoke_window.sh` with the release build | Passed |

**Found and fixed while running it:** the widget's place was not saved after a drag, its menu was cut off at the edge of the screen and did not open on a metric, every second drag did nothing, and sliders had no name for screen readers.

**Not tested:** Windows and macOS, the Windows strip with these settings, a real GPU, the file dialogs for export and import, start at sign-in, several displays, display scaling, and a screen reader.

## 27 December 2026, second check of the overlays by hand

**Linux x64** (virtual machine, Openbox, 1920×1080 virtual display at 100% scaling), release builds of commits ce937f9 and 3f24fdc with live readings:

| Check | Result |
|---|---|
| Escape in the inspector | Closes only the inspector. The overlay has the focus, and its list keeps the selected row |
| Arrow keys and Enter right after opening | Select a row and open its inspector |
| Moving and resizing an overlay that is not pinned, then clicking a button | It stays open, and the first click counts |
| Pin and close buttons | Work at the first click |
| Floating widget at mid-height, near the right and near the left edge | The overlay opens beside it and covers nothing of it |
| A past moment in the CPU, RAM and network overlays | Current values are hidden, apart from the labelled "Now" |
| CPU, RAM and network at 340 points | No overlapping text |
| Usage history and data limit in the menu | Open the reports page and the data plan settings |
| Public address from a service that does not answer | "Error", with the reason in the tooltip |
| Speed test against a small server on the same computer that takes 50 Mbit/s | Progress, result and Stop work. 50.0 Mbit/s down, but see below for up |

**Found:**

| Fault | Expected |
|---|---|
| Escape while the menu of the network overlay is open closes the overlay too | Only the menu closes |
| Typing fast right after opening loses the second letter, "xvfb" becomes "xfb" (12 ms between keys, not at 60 ms) | Every letter arrives |
| The speed test shows 39.7 to 40.8 Mbit/s up, in three runs, while the server receives a steady 50 Mbit/s | About 50 Mbit/s |

**All three were corrected afterwards.** The upload speed is covered in [uploads to a LibreSpeed server](#27-december-2026-uploads-to-a-librespeed-server). With real key presses under Openbox and sample data, Escape closed only the menu, and a word typed at 12 ms between keys arrived complete. A drag that starts on a title button no longer moves the window, which an automatic test checks. `cargo test --workspace`: 469 passed, 0 failed, 3 ignored.

The independent tester repeated the check by hand under Openbox with a release build of commit 1defb98d. Escape closed only the menu, and a second Escape the overlay (2 of 2 tries). The word arrived complete at 5, 12 and 60 ms between keys (6 of 6). Dragging from the open, pin and close buttons left the window in place, dragging the title moved it, and plain clicks on pin and close worked.

**Not tested:** Windows, a second display, the public address services on the internet, and pictures of the GPU overlay with a real GPU.

## 27 December 2026, overlay corrections after the independent check

**Linux x64** (virtual machine, Openbox, sample data), by the author of the overlays. The independent check has not been repeated yet.

| Check | Result |
|---|---|
| Move an unpinned overlay by its title row, and resize it at an edge and a corner, several times in a row | Stays open, and every drag takes effect |
| Down twice and Enter right after opening | Opens the inspector of the second application |
| Escape in the inspector, then again | Closes the inspector, then the overlay |
| A click elsewhere | Closes an unpinned overlay |
| Buttons in the title row, also right after moving the window | Work at the first click |
| Painted text at every overlay size, theme and scale in the tests, also with busy GPU engines, 3 decimals and a past moment | No overlap, nothing under the minimum contrast |
| Network overlay with a public address and a running speed test | Shown, with a button to stop. Real lookups and speed tests were not started from the overlay |

**Not tested:** the corrected position on a second display with another scale, which needs such a computer, and all of this on Windows.

## 27 December 2026, independent check of the strip, tray, overlays and inspector

The programs were built from commit 0d6c6f5, and the automatic tests ran on commit 2e06b0a.

**Linux x64** (virtual machine, Openbox, 1920×1080 virtual display), release build with live readings:

| Check | Result |
|---|---|
| Click opens, a second click closes, another metric switches, a click elsewhere closes, a pinned overlay stays | Worked. 10 fast clicks and double clicks left nothing open and no second copy |
| Overlay on screen after a click, while another build used the processor | 21 to 133 ms |
| 240 openings | 25 threads and 12 open files before and after |
| A known busy program | First in the CPU and memory lists. Its group opens to 3 processes |
| A program that ends and starts again while its inspector is open | Marked as closed, with a link to the new one. Never swapped in |
| Reading further down the list for 5 seconds | The list kept its place |
| Size after closing and opening | Remembered |
| Display scale of 150% | Text and layout correct |

**Windows release build under Wine 9** with a stand-in taskbar at 100% scaling, on a changed copy without UI Automation:

| Check | Result |
|---|---|
| Taskbar at each edge, centered and left-aligned icons, 4 and 22 applications | No overlap. Metrics without space moved to the floating widget and back |
| Taskbar process ends and returns | The metrics moved to the floating widget, and were back on the taskbar 2.5 seconds after it returned |
| A window over the whole display, and a taskbar that slides away | The strip hid and came back |
| Changing from one overlay to another | Old one gone and new one visible within 0.1 seconds |
| Dragging the floating widget, also past the edge of the display | Stayed on the display. Same place after a restart |
| Menu: pause, resume, quit | Worked. Paused metrics show a dash. Quit took about 0.2 seconds |

`cargo test --workspace`: 414 passed, 0 failed, 3 ignored. New tests measure the finished picture of the strip: contrast of labels and values, a visible difference between states in every theme, and a common baseline at seven scales.

**Found and corrected afterwards**, see "overlay corrections after the independent check":

| Fault | Expected |
|---|---|
| Escape in the inspector also closes the overlay it came from | One step back |
| After opening, the arrow keys do nothing. The list is 16 presses of Tab away | The list can be used at once |
| Moving or resizing an overlay that is not pinned closes it (Linux) | It stays open |
| The floating widget covers part of its own overlay when it is at mid-height | It opens beside the widget |
| A selected past moment is shown together with current clock speed, temperature, use of today and similar values | Values of that moment, or a label |
| Text runs into other text: thread captions at 340 points, GPU engines at 100%, values with 3 decimals, and the inspector at 340×560 with a past moment | Everything can be read |
| The "?" symbol for unattributed traffic has a contrast of 2.86 (dark) and 1.32 (high contrast) | At least 4.5 |

**Found and corrected:** "Up" counted from when SlothBar first saw the adapter. It now appears only for a connection that SlothBar saw begin.

**Read in the code and not tried:** an overlay may open at the wrong place on a second display with another scale. The code was changed afterwards, still untried.

**Not tested in this check:** Windows itself, several displays, mixed scaling, the high contrast mode of Windows, a screen reader and touch. The first usable preview is not complete until these and the other taskbar edges have been tried on real Windows.

## 27 December 2026, independent check of security, recovery and packages

**Linux x64** (Ubuntu 24.04 virtual machine, virtual display, software drawing, no GPU, sensors or battery).

| Check | Result |
|---|---|
| Every file version in the history searched for credentials, private paths, mail and hardware addresses | None found |
| Workflow actions compared with their release tags | All four match. Read-only token, no secrets |
| `cargo deny check` | Passed, with four [exceptions](KNOWN_ISSUES.md#accepted-advisories) |
| System calls of the window for 25 seconds, quality checks off | No internet socket was opened and no program was started |
| The same with quality checks on | Name server and ping sockets only, as listed in [SECURITY.md](../SECURITY.md#connections) |
| No network at all, quality checks on | Keeps running and says that no network is connected |
| An ordinary user who sees no other processes and no `/sys` | Every topic gives a value or a reason |
| 21 settings files with extreme, wrong or missing values | No crash, and the file was never overwritten |
| Killed 12 times at random moments | Database intact, no saved byte lost |
| Damaged or cut database, damaged backup too, newer database, read-only folder, broken settings | Recovered or reported |
| Clock ahead by 3 years, or wrong from the start (1971, 2100) | Old history kept |
| Desktop without a tray, window closed | SlothBar ended and had saved its data |
| DEB on Ubuntu 24.04: install, replace while running, remove | Passed. Only the user's data stayed |
| RPM on Fedora 43: install, verify, replace, remove | Passed, without checking dependencies |
| AppImage | Started |
| `cargo check` for `aarch64-apple-darwin` and `aarch64-unknown-linux-gnu` | Passed. Nothing was run there |

**Found and fixed since:** with an empty or missing `history.db`, history started again although a good backup existed. After the clock was set back in the first minute, nothing was saved until it had caught up. Other users of the computer could read the data folder. Ending by a signal on Linux, as at sign-out, lost up to a minute of traffic. With a very long path of the data folder, a second copy could start and count traffic twice. New tests cover all five.

**Not tested:** anything on Windows or a Mac, the Windows installer, a real power loss, real sleep, GNOME and KDE Plasma, and runs longer than three minutes.

## 27 December 2026, second check of the history

**Linux x64** (virtual machine), the corrections on commit a7ba8d1. All faults of the [first check](#27-december-2026-independent-history-check) were looked for again, those of the running program with a release build.

| Check | Result |
|---|---|
| `cargo test --workspace` | 478 passed, 0 failed |
| Recovery and restore, each killed at random moments up to three times and then started again, 5,430 times | The saved history and the damaged or replaced file were always still there |
| The release window after a recovery that had stopped halfway, with a backup two days old | The history came back, and the backup kept its data |
| The release window started on a full disk, with space free after 15 seconds | It recorded from the next attempt on |
| A second copy without `instance.sock`, and SIGTERM | The second copy ended. The last minute was saved |
| The release window for 11 minutes with a mistake in `settings.toml`, and with valid settings | All 40,938 old minutes stayed. With a valid retention of 35 days, 33,771 of them became hours as they should |
| The release window while the computer moved to another time zone | A daily report that was due in the new zone came after about 6 minutes, without a restart |
| The recorder killed at 665 random moments, a real full disk, 23,920 periods in all time zones, 25 random reports | As in the first check: nothing lost or doubled, and all equal |
| An old date at each start, and a clock that is 12 years ahead for three hours every day | No recent history expired |

**Found and fixed since:** doubts about one date counted for another, so a clock that jumped years ahead after a break could be trusted at once. On a computer used for an hour a week nothing expired for about 24 weeks, not even application history. A scheduled report replaced an exported one for the same period.

## 27 December 2026, independent history check

**Linux x64** (virtual machine), commit b070e7e. The checks try to lose, double or misdate saved data.

| Check | Expected | Result |
|---|---|---|
| The recorder killed at 668 random moments while it writes, rolls up and backs up | Nothing lost after a confirmed write, nothing doubled, no damage | Passed |
| A real file system that fills up while recording, making a backup, upgrading from version 1 and saving settings | Error shown, old files intact, all bytes there after space is free | Passed |
| 107,640 periods in all 598 time zones, half of them close to a clock change, against a separate calculation in Python | Equal | Equal |
| 75 reports on random history at all three levels in 14 time zones, against sums from the database made in Python | Equal bytes, coverage and uncertain bytes in CSV, equal totals in JSON and PDF | Equal |
| A plan that renews on the 30th, through 29 February 2028. A clock that visits the next month and returns | Right totals, no repeated alert | Passed |
| Random rollups with late rows, and deletions against their preview | Equal to the byte | Equal |

The new tests cover the last two rows. Five faults put into the code on purpose were each caught.

**Found and fixed since:** a recovery that stopped halfway or found the disk full left an empty history, and later an empty backup. Two copies could count the same traffic if `instance.sock` was missing. Signing out on Linux lost up to a minute.

- **Wrong clocks:** a clock ten years ahead deleted all history after ten minutes. A corrected date counted as time without power. Deleting older history could make the rest look unmeasured after the clock was set back.
- **Copies:** a second restore or a second damaged database replaced the copy of the first. Restoring an older backup repeated alerts.
- **Start:** with a full disk nothing was recorded until the next start. With a mistake in `settings.toml`, the default retention was applied to history that the user wanted to keep.
- **Reports:** a report on another plan overwrote one for the same period. After a long break only the latest 12 were written, without a message. A new time zone was used only after a restart.

These corrections were checked with the tests that showed the faults, and in the release window with a file system that was really full.

**Not tested:** Windows and macOS, a real loss of power, real sleep, and changing the clock of a real computer. The clock faults were shown with a simulated clock.

## 27 December 2026, independent accuracy check

**Linux x64** (virtual machine, 4 logical processors, no GPU, sensors, battery or Wi-Fi). A separate program read the kernel's counters every 20 to 50 ms while `slothbar-cli` ran.

| Check | Kernel or known value | SlothBar |
|---|---|---|
| Processor use: idle, one busy thread, four, many short programs | 0.54%, 25.32%, 100%, 27.95% | 0.54%, 25.30%, 100%, 27.92% |
| Use of single processors at uneven load | 0.7%, 40.1%, 0.2%, 89.8% | 0.7%, 40.1%, 0.1%, 89.7% |
| Used memory while a program holds 0, 1 and 3 GiB | 621, 1,674 and 3,812 MB | Equal to the megabyte |
| Direct disk writes and reads | 524.3 and 596.1 MB/s, 39.4% and 30.0% busy | 524.3 and 595.8 MB/s, 39.4% and 30.0% busy |
| Bytes received in 12 seconds, with idle and with busy processors | 57,590,594 and 57,497,254 | Equal to the byte. Each speed within 0.8% |
| An adapter replaced under the same name during a transfer | No spike above the 40 Mbps line | New baseline, or a visible gap if the hardware address is the same |
| Pings with a steady 40 ms, and alternating between 30 and 50 ms | 40 ms, 20 ms change within a target | 40.6 ms. Jitter 10.0 ms, the average of both targets |
| Evenly spread packet loss | 21.4% | 21.4% |
| `cargo test --workspace` | All pass | 250 passed, 0 failed |

Tests with random input cover adapter events, unit formatting and the traffic database. Six faults put into the code on purpose were each caught.

**Found and corrected:** programs that end between two samples used 28% of the processor, and the process list showed 0.9% without a note. The list cannot contain them, so the CPU overlay now says how much is not listed. Six other faults are corrected: [packet loss of single targets](#27-december-2026-internet-quality-against-known-delay-and-loss), and [memory, processor share, disk rates and process identity](#27-december-2026-corrections-after-the-accuracy-check).

**Windows code under Wine 9:** core 54, hardware 16, network 39 of 40 and native 11 of 14 passed. The four failures are those listed below, which Wine causes. The collector tests stopped at the process test for the same reason.

**Not tested:** anything on Windows or macOS itself, any real GPU, sensor or battery, Wi-Fi, IPv6, and real sleep and resume.

## 27 December 2026, internet quality against known delay and loss

**Linux x64**, addresses on a tunnel that answers after a fixed delay and drops a known share of the probes. The dropped probes were counted on the tunnel:

| Case | Loss on the tunnel | Loss shown |
|---|---|---|
| Steady 40 ms, and 30 and 50 ms in turn | 0% | 0% |
| Random loss, one address alone | 25.0% | 25.0% |
| Loss in bursts next to a healthy address | 35.7% | 35.7% for that address, 0% for the connection |
| An address that dies next to a healthy one | 45.5% | 45.5% for that address, 0% for the connection |
| Answers after 700 and 950 ms | 0% | 0%, with the right latency |

**Found and fixed by this test:** rounds in which only one address was silent were left out of that address's loss, and an answer after more than 900 ms counted as lost. `cargo test -p slothbar-network` then passed 69 of 69, with 1 ignored. A second round found that a slow name lookup left too little time for the check, which then counted as lost. Such a check is now skipped with a reason.

## 27 December 2026, overlays and inspector

**Linux x64** (same virtual machine, virtual display, software drawing):

| Check | Result |
|---|---|
| `cargo clippy --workspace --all-targets -- -D warnings` | Passed. Also for `slothbar-ui` built for `x86_64-pc-windows-gnu` |
| `cargo test --workspace` | 175 passed, 0 failed |
| Opening and closing overlays 40 times | No topic stays requested |
| Overlay without the main window, pin, Escape | Worked in a window manager (Openbox) with live CPU and process readings |
| Pinned overlay after the main window closes | Stays open at the same place |
| Light, dark and high contrast, largest and smallest size, missing permissions | Looked at with sample data (`cargo run -p slothbar-ui --example overlays`) |

**Found and fixed while running it:** an open overlay redrew without a pause and used a whole processor core, and it could close itself while it was opening because the focus moved.

**Windows build under Wine 9, sample data only:** the CPU overlay opened, and clicking a program opened the inspector beside it. Wine drew a title bar over the overlays' own title row, so that row still has to be looked at on real Windows. The full application stops under Wine, because Wine lacks a performance counter function that SlothBar uses.

**Application names and icons:** tested with a stand-in catalog. The real lookup exists only on Windows and has not been seen in an overlay yet.

**Not tested:** real Windows, macOS, a real GPU, network use per application, display scaling, several displays, a screen reader, and touch.

## 27 December 2026, history, quotas and reports

Same Linux x64 virtual machine, Rust 1.100.1.

| Check | Result |
|---|---|
| Formatting, Clippy, `cargo deny check`, document links | Passed |
| `cargo test --workspace` | 306 passed, 0 failed |
| Clippy for `x86_64-pc-windows-gnu` with tests | Passed |
| Release window on a virtual display, with a 2 MB plan and 9.5 MB of real traffic | One alert reached a stand-in notification service. It did not repeat in 75 seconds after a restart |
| The same without a notification service | The alert stayed pending and was tried again |
| `slothbar-cli usage`, `report` and `history` on that data | CSV and JSON totals were equal. The PDF page was checked by eye |
| Network and CPU overlays over a day of made-up saved history with a two-hour gap | The 24 hour graph showed the curve and the gap, and today, plan and quota figures matched `slothbar-cli usage` |

The automated tests cover duplicate writes, a write interrupted at each step, a full disk, migration from version 1, a restart within a minute, a damaged database, backup and restore, pruning, totals across levels to the byte, cycles that end on the 31st, and daylight saving changes.

**Not tested:** Windows and macOS at run time, a real desktop's notifications, real sleep, a real full disk or power loss, and more than two minutes of recording at a time.

## 27 December 2026, first baseline

**Linux x64** (Ubuntu 24.04 virtual machine, 4 logical processors, no GPU, sensors or battery), Rust 1.100.1:

| Check | Result |
|---|---|
| `cargo fmt`, `cargo clippy -D warnings`, `cargo deny check` | Passed, with the [accepted advisory](KNOWN_ISSUES.md#accepted-advisories) |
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

## 27 December 2026, hardware monitoring

**Linux x64** (virtual machine, 4 logical processors, no GPU, sensors or battery):

| Check | Expected | Result |
|---|---|---|
| `cargo test --workspace` | All pass | 166 passed, 0 failed |
| Processor use while idle, with one busy thread, with four, and with many short programs | The kernel's own count: 0.1%, 25.1%, 100% and 25.5% | 0.1%, 25.1%, 100% and 25.5% |
| Processor use of one busy program | 25% of the machine | 25.0%, and 25.0% each for four of them |
| Used memory against total minus available in `/proc/meminfo` | Equal, apart from the moment of reading | Within 19 MB of 16.9 GB while idle, under 2 MB in the other three runs |
| Installed memory against `lsmem` | Equal | Equal |
| AMD, Intel and NVIDIA graphics, sensors, batteries | Correct from files written for the test | Passed. No real device was read |

**Found and fixed:** a busy program showed 0% if it had used no processor time before the first sample. A regression test covers it.

**Windows code under Wine 9** on the same machine. This is not a test on Windows:

| Check | Result |
|---|---|
| `slothbar-hardware` tests | 16 passed, 0 failed |
| Tests of `slothbar-native`, without its network part | 9 passed, 2 failed |
| `slothbar-collectors` tests, one at a time | 13 passed, 1 failed, 1 stopped by Wine |

The failures come from what Wine lacks: performance counters with several instances, reading command lines, and private memory of processes. The tests stay strict, so that they check these on real Windows.

Clippy passed for Windows (`x86_64-pc-windows-gnu`), and for the `collectors` and `hardware` crates for macOS (`aarch64-apple-darwin`). `cargo deny check` passed with the new libraries.

**Not tested:** anything on Windows or macOS itself, any real GPU, sensor or battery, whether a laptop's second graphics processor falls asleep, and runs longer than a minute.

## 27 December 2026, first runs on real Windows 11

Release build of commit 07e680f on a Windows 11 Pro laptop (build 26200) with one display at 106 dpi, a centered taskbar at the bottom and 17 application buttons. A script started SlothBar in the background, read the taskbar through UI Automation, posted clicks to the strip and took pictures of the taskbar and SlothBar's windows.

| Check | Expected | Result |
|---|---|---|
| Strip at the start | CPU, GPU and RAM at the left end, rates beside the notification area | As expected, visible after 0.96 seconds |
| Overlap with buttons, icons and the clock | None | None. The rates had 24 pixels to the last button and 4 to the notification area |
| Background of the strip | Looks like the taskbar | No visible edge |
| Clicking the CPU metric | Its overlay opens above it and gets the focus | As expected, 9 pixels above the taskbar. The metric was marked |
| Clicking it again | The overlay closes and the focus returns | As expected |
| Windows that Alt+Tab would list | None | **Failed:** the overlay and its invisible parent. Fixed afterwards |
| Windows after the overlay has closed | Strip and tray only | Not checked in these runs. Under Wine, the invisible parent stayed. Fixed afterwards |
| Quitting | Within 6 seconds after the message that Windows sends at sign-out | As expected in all three runs. The third run below shows what this limit hid |

The two fixes were tested under Wine: neither window can be in Alt+Tab, nothing is left after three rounds of opening and closing, and a message to every window on the system is answered within 0.11 seconds. Processor time and memory are in [PERFORMANCE.md](PERFORMANCE.md#27-december-2026-first-runs-on-real-windows).

**Second run, 28 December 2026,** commit a8612c5 on the same laptop with three displays, all at 110%, and a taskbar on each:

| Check | Expected | Result |
|---|---|---|
| Strip on the main taskbar | As in the first run | Visible after 0.68 seconds. It covered none of the 37 items found on that taskbar |
| The other two taskbars | No strip, because no metric is placed there | As expected |
| Five rounds of opening and closing the CPU overlay, twice with Escape | It closes, and the focus returns | As expected in all five |
| Windows that Alt+Tab would list | None | None, by the style of the windows. The list itself was not opened |
| Windows after the overlay has closed | Strip and tray only | As expected in all five |
| Every window of SlothBar answers messages | Within 2 seconds | As expected, with and without an overlay |

**Third run, 28 December 2026,** commit 2ec79ed on the same laptop and displays, with RAM placed on a second display:

| Check | Expected | Result |
|---|---|---|
| Strips on two taskbars | CPU and GPU at the left end and rates beside the notification area on the main one, RAM on the second | As expected. They covered none of the 46 items found on the three taskbars |
| Names for screen readers | A toolbar with one button per metric | As expected, such as "Processor use 21%, open details". No screen reader was used |
| Processor use over 10 seconds | The same as a counter of Windows | 43.4%. "% Processor Time" gave 43.0%, and "% Processor Utility", which counts clock speeds above the base speed, 101.2% |
| Starting SlothBar again while it runs | The window of the running copy opens | Open after 0.22 seconds. The second copy ended by itself |
| Another layout in Settings | The strip changes with "Apply layout" and not before | As expected, also on the second display |
| Explorer restart | Everything is back within 5 seconds, once | **Failed:** 6.4 seconds after the new taskbar appeared. A floating widget showed for about 4.5 seconds. Nothing was there twice, nothing was covered afterwards, and there was one tray icon |
| Starting SlothBar while the last copy ends | One copy runs in the end | As expected |
| Quitting after the message that Windows sends at sign-out | Data is saved before Windows ends the program | **Failed:** the process took 4.1 seconds. It started to save only after 4 of the 5 seconds that Windows allows |

Both faults are fixed, but the fixes have not run on real Windows yet. The new taskbar was visible before it could say what is on it, and SlothBar asked again only after 5 seconds. Now it asks twice a second, and metrics wait for their taskbar instead of moving to the floating widget and back. At sign-out, saving no longer waits for the thread that keeps Windows waiting.

Under Wine 9 with a stand-in taskbar:

| Situation | Result |
|---|---|
| The new taskbar is empty for 2 seconds, and then its buttons arrive one by one for 1.2 seconds | The strip was back 0.3 seconds after the last button, without a floating widget in between |
| The new taskbar does not react for 3 seconds, and then fills in the same way | The strip was back at the first check after the last button. The tray icon was added as soon as the taskbar reacted |
| The message that Windows sends at sign-out | Data was saved and the process had ended within 0.1 seconds |

**Fourth run, 28 December 2026,** commit baea472 on the same laptop and displays. A first try with an older build stopped after 47 seconds: a click made while the last overlay was still closing was lost. Commit baea472 corrects that.

| Check | Expected | Result |
|---|---|---|
| CPU overlay opened and closed 20 times | Every click counts | As expected. [Times and memory](PERFORMANCE.md#28-december-2026-overlays-without-a-graphics-driver-on-real-windows) |
| Escape while the overlay is in front, 10 times | It closes at the first try, and the focus goes back | As expected |
| Windows that Alt+Tab would list | None | None, by the style of the windows |
| Overlay beside the main window, where OpenGL draws it | No black line or corners | As expected at one point on the top edge and at one corner. Everything behind the other corners was black |
| Corners of an overlay without OpenGL | What is behind them shows through | **Unknown:** everything behind them was black |
| Items on the taskbars that a strip covers | None | None of 45, before the restart, right after it and 25 seconds later |
| Explorer restart | Everything is back within 5 seconds, once | **Failed:** 7.5 seconds after the last new taskbar appeared, 8.0 after the first. A floating widget showed for about 2 seconds. Nothing was there twice |
| Quitting after the message that Windows sends at sign-out | Data is saved before Windows ends the program | As expected: it ended by itself within 0.25 seconds |
| What controls tell a screen reader | Tabs and choices can be selected, switches can be turned | **Not finished:** the test script failed after the first button, "Settings", which offers Toggle |

Asking more often did not help, because Windows took about 5 seconds to say what is on a taskbar that was long visible. SlothBar no longer waits for that. If a new taskbar is exactly where the old one was, the metrics go back at once, keep clear of everything that was there before, and give way to whatever Windows reports meanwhile. Under Wine 9 with a stand-in that is empty for 4.8 seconds and announces itself after 4.9:

| Situation | Result |
|---|---|
| Before this change | As on the laptop: a floating widget after 4.4 seconds for one second, and the strip back 6.6 seconds after the new taskbar started |
| The new taskbar has the same place | The strip was back within one second after the new taskbar started, and stayed where it was |
| It has the same place and 22 buttons instead of 4 | The strip was back as quickly. The metrics moved aside while the buttons arrived, and to the floating widget when there was no room left |

**Fifth run, 28 December 2026,** commit beec6c4 on the same laptop and displays:

| Check | Expected | Result |
|---|---|---|
| Explorer restart | Everything is back within 5 seconds, once | As expected: 0.4 seconds after the last new taskbar appeared, in the old places, without a floating widget. Nothing was there twice |
| Items on the taskbars that a strip covers after the restart | None | None of 45 in 11 checks, the first 4.5 seconds after the restart. Before that, Windows reported no items, so nothing could be compared |
| Corners of an overlay without OpenGL, before a white window | What is behind them shows through | As expected: the two upper corners were white. The two lower ones showed the dark grey that lay there |
| Corners of an overlay beside the main window, where OpenGL draws it | The same | As expected, over dark grey |
| "Settings" | A switch for screen readers | Offers Toggle, which opened the settings |
| "Taskbar and widget" | A tab that can be selected | Offers SelectionItem, and Select opened the tab |
| "Developer" | A choice that can be selected | Offers SelectionItem, and Select chose it |
| Closing the window with a layout that was not applied | A question first | As expected. "Close without saving" closed it |
| Quitting after the message that Windows sends at sign-out | Data is saved before Windows ends the program | As expected, within 0.25 seconds |

The script's own result for the restart was wrong, because it took the old taskbars for new ones during the first moments. The times above come from its log of what was on the screen.

**Sixth run, 28 December 2026,** the program code of 72c0d67 on the same laptop and displays, with real key presses and mouse clicks:

| Check | Expected | Result |
|---|---|---|
| "Automatically hide the taskbar" is turned on | The strips go with the taskbar | As expected, on both displays. No floating widget appeared |
| The pointer reaches the edge | The strips come back with the taskbar | As expected: they were in place in the same moment as the taskbar. None of 32 items was covered |
| An overlay while the taskbar is out | Opens beside the taskbar | As expected |
| The pointer leaves | The strips slide out with the taskbar | As expected. They hide shortly before the taskbar is gone |
| The setting is turned off again | The old places | As expected |
| Choosing shortcuts on the settings page | The page shows the keys | As expected for the strip, the battery and memory |
| The shortcut for the strip while another program is in front | The strip gets the keyboard, and pressing it again returns it | As expected, on the first press too |
| Enter on the strip, then Escape | The overlay opens, then the other program is in front again | As expected |
| The shortcut of a metric on the strip, and of one that is not | Its overlay, or the main window | As expected |
| Characters that reached the other program | None | None |
| The corner of the main window is dragged | No garbage and no empty band | As expected in 8 pictures at different sizes |
| Closing with a data plan that was not saved | A question first | As expected, with "Cancel" and with "Close without saving" |
| Quitting after the message that Windows sends at sign-out | Data is saved before Windows ends the program | As expected, within 0.31 seconds |

Five times something other than SlothBar was in front, or nothing at all, so a combination that is already taken and Escape after an arrow key could not be tested. The script also saw the first overlay only 0.9 seconds after its click. A seventh run settled both.

**Seventh run, 28 December 2026,** commit 47d2a79 on the same laptop and displays:

| Check | Expected | Result |
|---|---|---|
| Choosing a combination for memory that belongs to the processor | It is refused, and nothing opens | As expected: the page asks whether to use it here or leave it |
| Six arrow keys over all metrics on two displays, then Escape | The keyboard stays on the strips, then returns | As expected, back in 0.16 seconds |
| The shortcut of a metric, then Escape | Its overlay, then the other program | As expected, back in 0.11 seconds |
| Who is in front meanwhile, noted every few milliseconds | SlothBar or the test | As expected. So SlothBar did not lose the front by itself in the sixth run |
| From the click on a metric to its first overlay, by SlothBar's log | Under 100 ms | 125 ms, of which 1 ms passes before the overlay is asked for. The rest of the 0.9 seconds was the script |

A combination that another program holds has still been tried only under Wine.

**Not tested on real Windows:** a taskbar on another edge, mixed scaling, high contrast, screen readers, notifications, starting at sign-in, and Windows 10.

**Eighth run, 28 December 2026,** commit 3c11131 on the same laptop with three displays, all at a custom size of 110%. This was the first run of the whole [preview test](RELEASE_CHECKLIST.md#preview-test-on-real-windows-11), from a release build that was not installed.

| Check | Result |
|---|---|
| First launch with a clean profile | The window came after 1.1 seconds, with all choices and no strip. "Start monitoring" showed both strips and the icon |
| Choosing a layout, cancelling, applying, restarting | The preview changed nothing on the taskbar, Cancel kept the old layout, and the applied one was still there after the restart |
| A program in full screen on the main display | The strips were gone when looked at after 0.6 seconds, and came back to their places when it ended |
| A display switched off and on again | The strips were at their old places 6.4 seconds after the start. No strip covered any of 48 taskbar items |
| Background use after the main window closed | 0.22% of all processors over 20 seconds, 27.9 MB private working set, 31.4 MB private bytes |
| Graphics at partial load, busiest engine | SlothBar 23.4%, Windows 22.3% |
| Memory in use while a program held 1 GiB | SlothBar 48,312 MiB, Windows 48,443 MiB |
| Limited download | SlothBar 1,858 KiB/s, Windows 1,687, `curl` 1,576. The three cover slightly different seconds |
| Limited upload | SlothBar 393 KiB/s, `curl` 397. Windows' average was 162, probably because it covered other seconds |
| Processor at half load | Says nothing: SlothBar and Windows both read 100%, because other programs were busy too |
| Disk, 20 MiB a second each way | Not comparable, repeated in the ninth run: SlothBar read 180.6 and wrote 159.1 MiB/s, Windows 27.3 and 31.6. The averages did not cover the same seconds. In a quiet moment later both were between 0.2 and 2.7 MiB/s |
| Speeds per application | Both times the helper started after permission, reported the downloads of the test, and was gone 2.0 and 0.8 seconds after its end. No recording session stayed. With the overlay open, SlothBar used 0.26% of all processors |
| The Windows prompt not allowed | No helper started. The overlay said so and offered the button again. The prompt ended after 123 seconds, so it probably ran out instead of being refused |
| Log files | No warnings besides the prompt that was not allowed |

**Not tested, although planned:**

- The menu of the icon, sorting, the place of a known program in the overlays, details, pinning and focus. The pointer was not where the script had put it, probably because somebody used the mouse, and the script could not read the menu.
- How exact the speeds per application are. The script recorded neither the size of the file nor the speed that `curl` reached.
- An adapter that goes away. The computer was not using Wi-Fi.
- Another scale, as intended. The script did not know custom sizes, and Windows switched the main display to what looks like 225% until the display test. The metrics had no room on the taskbar then and moved to the floating widget, and they returned to the taskbar with the old size.

**Ninth run, 28 December 2026,** the same build and computer. It was meant to repeat the clicks, and compared the disk again:

| Check | Result |
|---|---|
| Disk with 20 MiB a second each way from the test and other programs beside it, averages over the same 20.3 seconds | Read: 33.85 MiB/s in SlothBar and in Windows. Written: 24.06 and 23.97. Two idle disks showed 0 in both |
| Graphics at partial load, busiest engine | SlothBar 11.6%, Windows 12.5% |
| Memory in use | SlothBar 44,872 MiB, Windows 44,858 MiB |
| Processor | Says nothing: it was at 99.9% before the test added any load |

**Not tested:** everything that needs a click, again. The pointer could not be moved, most likely because a program that runs as administrator was in front, where Windows ignores input from other programs. The script now notices this and asks. The exact speeds per application were not measured either.

**Tenth run, 28 December 2026,** the same build and computer, with real mouse clicks and keys. Other programs kept the processor at 100% the whole time:

| Check | Result |
|---|---|
| Menu, opened with a right click on the strip: Open SlothBar, Settings, Network details, Quit SlothBar | All four worked. The window came after 57 ms and the network overlay after 62 ms. SlothBar ended with exit code 0 |
| Overlays opened by a click | Shown 58 to 88 ms after the click by SlothBar's own log. None closed by itself |
| Place of a known program | CPU: row 1. RAM: row 7, with 1.0 GiB. **GPU: not among the six rows that were visible.** The list covers one graphics processor at a time, so it may have shown the other one. The script did not record which |
| Sorting the network list by upload and by download, closing it with a second click | As expected |
| Details of the program from the CPU list | The right program, after 26 ms |
| Details of the program from the RAM list | **Not confirmed:** they were not those of the test program. The list may have changed its order just before the click. The script now looks for the row again when the pointer is on it |
| Pinned details while another program is clicked, then Escape after unpinning | They stayed while the RAM list closed. Escape closed them and gave the keyboard back |
| Keys that reached the other program | None |
| Disk per drive, 20 seconds | Read: 21.22 MiB/s in SlothBar, 21.17 in Windows. Written: 22.28 and 22.21 |
| Graphics, memory | SlothBar 12.8%, Windows 13.6%. SlothBar 45,230 MiB, Windows 45,224 MiB |

**Not tested:** the menu on the icon itself, because the script used the one on the strip.

**Eleventh run, 28 December 2026,** the same build and computer. It has Intel UHD graphics and an NVIDIA GeForce RTX 3050. The test program used the Intel one and held 1 GiB of memory:

| Check | Result |
|---|---|
| Use of the test program, average over the same period | 7.3% in SlothBar, 7.6% in Windows. It was in first place of 37 processes on that graphics processor |
| GPU overlay as it opened | It showed the NVIDIA card, so the test program was not in the list. The busiest one is chosen when the overlay opens |
| After choosing the Intel graphics in the overlay | The test program was listed, with 19.7%. That is one reading and the 7.3% above is an average from another time, so the two were not compared |
| Details of the test program from the RAM list, three times, with the row looked up again when the pointer was on the list | The right program each time. The wrong one in the tenth run came from the script |
| Log file | No warnings or errors |

**Twelfth run, 29 December 2026,** the installer that GitHub built from `d25dd2b` (0.2.0-dev, SHA-256 `9c627601…`), on the same computer. The owner downloaded it with a browser and installed it by hand, past the warning "Windows protected your PC". The script then worked with that copy, in a normal terminal:

| Check | Result |
|---|---|
| Entries after the installation | Listed under installed apps with name, version, publisher and both uninstall commands. The link in the Start menu leads to the program, and no file is missing |
| Network disconnected and connected again | "No monitored network adapter is connected" on the taskbar. The speeds were there again 2.6 seconds after the connection was seen, and the strips were gone in between, see below |
| Start at sign-in, switched in Settings | Off removed the entry, on wrote the right command. That command, run by the script, showed the strips after 382 ms and no window |
| List of child processes in the details | The test program and its one child process, the same two process IDs as in Windows |
| Background use | 20.8 MB private working set, 25.4 MB private bytes |
| Silent installer while SlothBar runs | Exit code 2. SlothBar kept running |
| Installer with pages while SlothBar runs | It asked to quit SlothBar. After that and Retry it installed over the copy and started it. The settings, the start at sign-in and the places on the taskbar were the same. It was the same version, so this says nothing about an update from an older one |
| Clean end, four times | Exit code 0 after 44 to 694 ms |
| Afterwards | The copy, its settings and its start at sign-in were as before, and so were the entries of other programs |
| Log files of two of the five starts | One warning: the taskbar did not answer once, about when the network was disconnected |

**The strips were gone for a moment** when the network came back. Windows had built its taskbar anew, and the log says it was ready after 1.26 seconds. The pointer was in the middle of the display at that time, so a display may have been connected together with the network. A restart of Explorer is not ruled out. The cause was not found.

**Not tested:**

- The menu opened from the icon itself, by the script. The icon was among the hidden ones, something else was under the pointer, and the script clicked nothing. The owner tried it by hand afterwards: the menu opened, and "Open SlothBar" worked.
- Removal on this computer, because the copy stays in use. The [check on GitHub's Windows machine](#28-december-2026-packages-built-by-github) covers it.
- The content of the history after the update. The script compared only the size of the main file, which does not hold the newest records. The history was opened without a warning after an earlier end in the same run.
- A real sign-out and sign-in, and another scale.

**Thirteenth run, 29 December 2026,** on the same computer, after the owner reported that the metrics vanish with a click on Start.

**Cause:** while Start, Search or another panel is open, Windows lifts its taskbar into a layer above all ordinary windows, also those that stay on top. The strips were still there, but covered. The taskbar can stay in that layer after the panel has closed, once for more than six minutes. A small test window that belonged to the taskbar was lifted with it.

**Fix:** the strips now belong to their taskbar. Tried with the package that GitHub built from `880aef748`, beside the installed copy and with a clean profile:

| Check | Result |
|---|---|
| Start by mouse and by key, Search, quick settings, calendar, hidden icons | The strips stayed in front |
| Task View | Covered for about 0.2 seconds after it opens, and one strip once for 0.04 seconds after it closes. They came back by themselves |
| SlothBar stopped for 4 seconds, then a click on Start, four times | Start opened after 2 to 22 ms, as fast as without. A test window that did not separate its input from the taskbar held Start up for 3.4 seconds after a click on it |
| SlothBar started while Start is open | Covered until the taskbar came down, then in front after about 0.5 seconds. They stayed in front with the next two Starts |
| Explorer restarted | The strips closed with the old taskbar. They were gone for about 2.8 seconds and came back once each, in the same places |
| 25 seconds with an ordinary window in front | Same places, 0.21% of all processors, 33.3 MB private bytes after overlays had been open |
| A metric clicked while Start is open | **Fault:** in the four clicks that were followed closely, the overlay closed again within 0.6 seconds three times, and was not seen once. With Start closed it opened and stayed. Before the fix the metrics were covered then and could not be clicked |

**Not tested:** Windows 10, taskbars on other displays and edges while a panel is open there, and notifications that lift the taskbar.

## 27 December 2026, Windows taskbar strip and tray

| Check | Result |
|---|---|
| `cargo test --workspace` on Linux | 239 passed, 0 failed |
| Clippy for Linux and Windows (`x86_64-pc-windows-gnu`), `cargo deny check` | Passed |
| Random taskbars and layouts: nothing overlaps occupied space and no metric is lost | Passed |

**The Windows program under Wine 9** with a stand-in taskbar, a small program with the window classes, buttons and clock of a real one. This is not a test on Windows. Wine has no usable UI Automation, so a test build listed the stand-in's child windows instead.

| Situation | Result |
|---|---|
| Taskbar at the bottom, top and left, icons centered or at the left | CPU, GPU and RAM at the left, rates beside the clock, nothing covered |
| 14 and 22 application buttons | With 22, rates moved to the left end and the rest into the floating widget |
| The taskbar disappears for 7 seconds and comes back | The strip hid, the floating widget took over after 5 seconds, and the strip was back within 2.5 seconds without duplicates. The tray icon was added again |
| A window covers the whole display, then closes | The strip hid and came back |
| The taskbar slides out of the display and back | The strip hid and came back within 1.3 seconds |
| The floating widget is dragged | It stayed there, and the position was saved |
| A metric is clicked | Its overlay opened beside it, and the metric was marked |
| Display scaling of 150%, SlothBar started in the background | Strip, floating widget and overlay had the right size and place |

**Found in review and fixed, tested at 150% under Wine and not with different scales on several displays:** the thread that measures the taskbar got positions for a scale of 100% on every display, because the program had not told Windows that it handles scaling.

**Found and fixed:** the strip took the empty desktop for a full-screen program, the floating widget could cover a taskbar that hides itself, and SlothBar quit when it started in the background before the tray was ready.

**Not tested:** real Windows and the real taskbar, UI Automation, window events from Explorer, transparency, several displays, mixed scaling, rotation, high contrast, screen readers, returning the focus, notifications, starting at sign-in, and Windows 10.

## 27 December 2026, tray, menu bar and packages

**Linux x64** (Ubuntu 24.04 virtual machine, virtual displays, software drawing):

| Check | Result |
|---|---|
| `cargo test --workspace`, Clippy, `cargo deny check` | 257 passed, 0 failed. Clippy and `cargo deny` passed |
| Xfce panel: icon, tooltip, menu, left click opens, close keeps measuring, second start opens the first copy, Quit | Passed by mouse and over D-Bus |
| The Xfce panel is killed and started again | The icon came back and worked |
| The Xfce panel is gone for good | The window opened again after 15 seconds |
| Waybar on Sway (Wayland): icon, close, reopen, quit | Passed |
| LXQt panel: registration, close, reopen, second start, quit | Passed over D-Bus. The icon was not confirmed in a picture |
| A notification on Xfce with `<`, `>` and `&` in its text | Shown as written |
| DEB on a clean Ubuntu 24.04: install with dependencies, start, install again, remove | Passed, and the data stayed. Built before the latest changes. The current one was built in a clean system and its program started |
| RPM on Fedora 43: verify, command line tool, replace, remove | Passed without checking dependencies. Built before the latest changes |
| AppImage | Its window opened. The bundled libraries were used |

**Found and fixed:** SlothBar quit at once when it started in the background, because the tray was not ready yet. `scripts/smoke_window.sh` now covers it.

**Ending and starting again**, with the application on a virtual display:

| Check | Result |
|---|---|
| 20 MB downloaded, then `SIGKILL` 3 seconds later | The minute is missing from history, as expected after a crash |
| The same with `SIGTERM`, which Linux sends at sign-out | The whole amount was saved |
| `SIGTERM` with and without a window | Ended with exit code 0 within 0.1 seconds and removed its socket |
| Data folder path of 135 characters: second start with `XDG_RUNTIME_DIR` | The first copy opened its window |
| The same without `XDG_RUNTIME_DIR` | The second copy ended without recording. The first did not open its window |

**Found by testers and fixed:** a start while the previous copy was closing failed, a long path let two copies record the same traffic, and `SIGTERM` lost up to a minute of history. Tests cover the first two, and `scripts/smoke_window.sh` covers a clean end. The matching step for macOS, which ends programs inside their event loop, has not run.

**The Windows installer under Wine 9**, built with `x86_64-pc-windows-gnu`. This is not a test on Windows:

| Check | Result |
|---|---|
| `packaging/windows/check_installer.py`: install, list the application, run the command line tool, replace an older copy, remove, keep data and foreign files, and remove with `/DELETEDATA` | All 17 checks passed |
| Answering Yes and No to the question about deleting data | Yes left only a saved report. No kept everything |
| Install and uninstall while a copy is running | Both stopped with exit code 2 and changed nothing |

**macOS:** the code passes Clippy for `aarch64-apple-darwin`. Nothing was linked or run.

**Not tested:** anything on a Mac or on real Windows, the [Packages workflow](PACKAGING.md#build-them) and with it packages built on Ubuntu 22.04, GNOME, KDE Plasma, Cinnamon, MATE, several displays, scaling other than 100%, screen readers, a real sign-in, and ARM64.

## 27 December 2026, speed tests and public address

**Linux x64**, with the server programs of [Measurement Lab](https://github.com/m-lab/ndt-server) and [LibreSpeed](https://github.com/librespeed/speedtest-go) in a separate network namespace. The kernel limited the line to 100 Mbit/s down and 20 Mbit/s up. These limits include packet headers, so about 95 and 19 Mbit/s of data are the most that can arrive.

| Check | Download | Upload |
|---|---|---|
| Measurement Lab's protocol, encrypted | 95.6 Mbit/s | 19.2 Mbit/s |
| Measurement Lab's protocol, not encrypted | 95.7 Mbit/s | 19.2 Mbit/s |
| LibreSpeed, encrypted | 95.5 Mbit/s | 19.7 Mbit/s |
| Measurement Lab's protocol with a 20 MB limit | 96.3 Mbit/s, 10.5 MB used | 19.2 Mbit/s, 10.5 MB used |
| LibreSpeed with a 20 MB limit | 89.0 Mbit/s, 10.1 MB used | 32.0 Mbit/s, 10.0 MB used |

The last upload is wrong because the test ended while buffers were still filling. This was corrected later, see [uploads to a LibreSpeed server](#27-december-2026-uploads-to-a-librespeed-server). Results that hit the limit are marked and left out of the comparison with the plan.

| Check | Expected | Result |
|---|---|---|
| A server with an unknown certificate, for speed tests and the public address | Refused | Refused |
| A web server that is not LibreSpeed | A clear message | Correct |
| The public address from a stand-in for the default service | The address, with a reason for missing IPv6 | Correct |
| `cargo test --workspace` | All pass | All passed, one test skipped because it needs a server |

**Windows code under Wine 9:** both speed tests ran without encryption, with 95.7 and 95.5 Mbit/s down and 19.2 Mbit/s up. Encrypted connections failed, because Wine could not complete the certificate check that Windows provides. In `slothbar-network` only the known socket owner test failed.

**Not tested:** the public servers of Measurement Lab and ipify, which the test machine cannot reach, anything on Windows or macOS itself, encrypted connections on Windows, Wi-Fi, metered connections, IPv6, and speeds above 100 Mbit/s.

## 27 December 2026, corrections after the accuracy check

Checked with the scripts of the accuracy check on Linux x64 (virtual machine, 4 logical processors):

| Finding | Before | Now |
|---|---|---|
| Private memory of six forked processes that use 410 MB together | 2,433 MB | 408 MB |
| One busy thread of four, with SlothBar limited to one processor | 100% | 25.0% |
| Disk rate after a view was closed during a large copy | An average over the closed time | No value until the second sample |
| A second program with the same process id within one second | Taken for the first one | Recognized as new |
| Owner of a connection against the process list | Could differ after the clock was set | The same stamp in two separate runs. The clock was not set in this test |

Processor power had the same fault as the disks and is corrected too. No test machine has a readable energy counter.

On Linux, SlothBar now reads processes from `/proc` itself instead of through `sysinfo`. Parent, thread count, memory and name of 89 processes matched `ps`. Start times were up to 3 seconds apart, because the kernel's boot time drifts from the corrected clock.

Cost with about 240 processes, one of them with 3 GB of memory: 0.126% of the machine's processor time, against 0.119% before, both measured at the same time for 40 seconds.

## 27 December 2026, names cut inside a letter and processor use on Windows

**Linux x64:** a program with a long Cyrillic name showed no memory and no connections, because Linux cuts names after 15 bytes, even inside a letter. Both are read again, and the full name is shown. Two regression tests cover it.

**Windows code under Wine 9**, not on Windows: processor use now comes from the system's processor times and needs no performance counters. Before, damaged counters left it missing, and Wine stopped the program.

| Busy threads of 4 | The kernel's own count | SlothBar, eight readings |
|---|---|---|
| None | 0.4% | 0% to 0.7% |
| One | 25.6% | 25.3% to 26.5%, once 32.2% |
| Four | 100% | 100% |

The single 32.2% was probably time spent waiting for the disk, which Wine counts as busy. An independent check saw the same effect, with and without that time in the kernel's figure.

**Not tested:** the new source on real Windows, and computers with more than 64 logical processors, which use a different system call.
