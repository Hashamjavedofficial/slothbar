# User guide

How to use SlothBar, from the first start to scripts. To install it, see the [front page](../README.md#install).

- [First start](#first-start)
- [The numbers on the taskbar](#the-numbers-on-the-taskbar)
- [Overlays](#overlays)
- [One program in detail](#one-program-in-detail)
- [The main window](#the-main-window)
- [Settings](#settings)
- [Internet checks and speed tests](#internet-checks-and-speed-tests)
- [Data plans and reports](#data-plans-and-reports)
- [Pause, quit, update and remove](#pause-quit-update-and-remove)
- [Command line tool](#command-line-tool)
- [When something is wrong](#when-something-is-wrong)

## First start

SlothBar asks up to three things, and you can change all of them later in **Settings**:

- **Start SlothBar when I sign in.**
- **Record applications in the background.** This lets you see later what caused a spike. The busiest programs of each minute are saved on your computer for 7 days. It is off unless you choose it.
- **Check internet quality.** This regularly sends a small probe to public servers. It is off unless you choose it.

Choose **Start monitoring**, and the numbers appear.

## The numbers on the taskbar

On Windows, CPU, GPU and RAM are at the left of the taskbar. Download and upload are beside the notification area. If there is no room, SlothBar moves the numbers to a floating widget that you can drag anywhere.

On Linux, SlothBar has a tray icon and the floating widget. On macOS, the numbers are in the menu bar.

The sloth beside the clock is SlothBar's icon. On Windows its left eye lights up while your computer downloads, and its right eye while it uploads. Click it to open the main window, or right-click it for the menu.

## Overlays

Click a number to open its overlay: a graph, the most important facts, and the programs behind the number.

| To do this | Do that |
|---|---|
| Change the time shown | Choose 60 s, 5 min, 15 min, 1 h or 24 h |
| Look at an earlier moment | Click it in the graph. **Back to now** returns |
| Find a program | Type its name in the search field |
| Sort | Click the title of a column |
| See the processes of a program | Click the arrow beside its name |
| Close a program | Point at it and click the cross at the end of its name, or right-click it. [More](#closing-a-program) |
| Keep the overlay open | Click the pin. Otherwise it closes when you click elsewhere |
| Close it | Press Escape or click the cross |

**Internet speed of each program** is available on Windows only. Open the download or upload overlay and choose **Show speeds**. Windows then asks for administrator rights for a small helper. It goes on measuring until you quit SlothBar, so the speeds and totals are there each time you open the overlay. Windows asks again after the next start of SlothBar. To end it earlier, choose **Stop measuring applications** in the menu of the overlay. [What the helper can do](../SECURITY.md#network-speed-per-application-on-windows).

**Disk:** choose **Settings > Taskbar and widget**, add Disk and choose **Apply layout**. Click the new number to see what each program reads and writes now. The disk overlay also shows how busy the disk is, how much space is free, and for each disk its health, the life it has left, everything written to it so far (TBW) and its temperature. Click a disk for all its details. [Totals by day and month](#what-each-program-reads-and-writes) are off until you turn them on.

## Closing a program

Point at a program in an overlay and click the cross beside its name. You can also right-click it, or select it with the arrow keys and press Delete. SlothBar asks before anything happens:

| Choice | What it does |
|---|---|
| **Close program** | Asks the program to close, like its own close button. It can save first, or ask you whether to |
| **End now** | Stops the program and all of its processes at once. What was not saved is lost |

Some programs only hide when they are asked to close. SlothBar then says that the program is still running, and you can end it. To end one process of a program, click the arrow beside the program first.

Windows itself, the taskbar and SlothBar cannot be ended here. A program that runs as administrator or belongs to another user cannot be ended either, because SlothBar does not ask for more rights.

## One program in detail

Click a program in an overlay, or choose **Inspect** in the main window under **Applications**. You see everything SlothBar can measure about it on one time axis, and all of its processes. Click a moment in the graphs to see what was running then.

## Check a disk

Choose **Disks** or click a drive in the disk overlay. Select a drive on the left. The page shows the model, firmware, interface, size, temperature, operating hours, power cycles, lifetime data transfers, remaining rated life and reported error counts. Expand **All values that the disk reports** for the individual attributes. **Unavailable readings** explains missing totals or unknown units.

**Show serial number** reveals it on this page only, outside privacy mode. **Copy details** leaves it out. An asleep drive keeps its last readings when available. The page marks these as old. Unknown health does not count as Good.

**Show health history** opens 90 UTC days of daily status and remaining rated life. Point to a day to inspect its values. Expand **Changes in error counts** for increases and decreases. Each day holds the latest measured values, so a brief temperature spike may appear in a warning without appearing in the day's final reading.

Under **Settings > Privacy and history**, **Record system metrics and disk health** controls background measurements, history and warnings. It starts on. Turn it off to keep disk health on demand only. Changing this setting leaves saved readings in place. Deleting all history removes them. Program totals have their own switch.

See [how the readings work](MEASUREMENTS.md#disks) and the [comparison with other disk tools](COMPETITIVE_ANALYSIS.md#disk-monitoring).

## What each program reads and writes

Open **Disks** in the main window. **Now** lists the programs that are using files at this moment.

Choose **Start tracking** to also see totals for today, this week, this month and this year. SlothBar then saves the names of programs and how much they read and wrote, on your computer only. It counts from that moment on, and only while SlothBar is running. **Stop tracking** ends it, and you can delete the totals under **Settings > Privacy and history**. [What the numbers mean](MEASUREMENTS.md#disks).

## The main window

| Page | What it shows |
|---|---|
| **Timeline** | Every reading on one time axis, up to 24 hours back. **Compare with before** adds the period just before it |
| **Network** | Adapters, addresses, internet quality and speed tests |
| **Hardware** | Processor, memory, graphics, battery and sensors |
| **Disks** | Drive health, attributes, history, space and file use across all disks |
| **Applications** | Every program and what it uses |
| **Reports** | Data use per day, week, month or billing period, and outages |

Closing the window does not stop SlothBar. It keeps measuring in the background as long as its icon or the floating widget is there.

## Settings

| Section | What you can change |
|---|---|
| **General** | Start at sign-in, theme, row height and units |
| **Taskbar and widget** | Which numbers you see, where, and how they look. Start from a preset, drag to reorder, and check the preview. Nothing changes until you choose **Apply layout** |
| **Keyboard shortcuts** | Shortcuts that work in every program, on Windows and on Linux with X11. None is set at first |
| **Measuring** | How often SlothBar measures |
| **Network** | Adapters, internet quality, speed tests and your public address |
| **Data plans and reports** | Data limits, warnings and scheduled reports |
| **Privacy and history** | What is saved, for how long, backups and deletion. Privacy mode hides addresses, for example before you share your screen |
| **Profiles** | Saved sets of settings, and moving settings to another computer |

## Internet checks and speed tests

Both are off until you turn them on under **Settings > Network**.

- **Internet quality** measures latency, packet loss and outages. It tells apart a problem at home, such as the router, from one at your provider.
- **Speed tests** need a server that you choose. If you choose Measurement Lab, a public research project, your results and your IP address are published. SlothBar asks you before it uses it. A test can transfer several hundred megabytes, so take care on a connection with a data limit.

[Security and privacy](../SECURITY.md#connections) lists exactly what is sent and to whom.

## Data plans and reports

Create a plan under **Settings > Data plans and reports**. Enter your limit and when it renews. SlothBar warns you at 50, 75, 90 and 100 percent unless you choose other values, and shows a forecast once it has measured enough.

SlothBar counts the traffic of this computer only. Your provider also counts your other devices, so its number can be higher.

The **Reports** page exports your data use as PDF, CSV or JSON. SlothBar can also save a report after each period.

### Data plans in the settings file

You can also write a plan into `settings.toml` in the [data folder](../README.md#settings-and-data). Quit SlothBar first. Limits are in bytes. Leave a limit out for no limit.

```toml
application_history = false      # true saves which applications were busy

[usage]
record_disk_use = false          # true saves what each program reads and writes
time_zone = "Europe/Berlin"      # left out: the system's time zone

[usage.reports]
enabled = true
cycle = { every = "month", day = 1 }

[[usage.plans]]
id = "home"
name = "Home"
cycle = { every = "month", day = 31 }   # the last day in shorter months
limits = { combined = 200000000000 }    # also: download, upload
```

## Pause, quit, update and remove

- **Pause or quit:** right-click the sloth beside the clock.
- **Update:** SlothBar does not look for updates. Download the new version from the [Releases page](https://github.com/Hashamjavedofficial/slothbar/releases), quit SlothBar and install it over the old one. Your settings and history stay.
- **Remove on Windows:** quit SlothBar, then uninstall it under **Settings > Apps** in Windows. The uninstaller asks whether to delete your settings and history too.
- **Remove on Linux or macOS:** first turn off starting at sign-in, then remove the package or the application. Your settings and history stay in the [data folder](../README.md#settings-and-data) until you delete it.

## Command line tool

`slothbar-cli` gives the same readings as the window, as JSON for scripts. It comes with every package:

| System | Where it is |
|---|---|
| Windows, installed | `%LOCALAPPDATA%\Programs\SlothBar\slothbar-cli.exe` |
| Windows, ZIP | `slothbar-cli.exe` in the folder |
| Linux, DEB or RPM | `slothbar-cli`, from any folder |
| macOS | `/Applications/SlothBar.app/Contents/MacOS/slothbar-cli` |

| Command | What it does |
|---|---|
| `slothbar-cli capabilities` | Shows which measurements work on this computer |
| `slothbar-cli sample cpu memory network` | Takes one measurement |
| `slothbar-cli stream network --count 5` | Prints one line per measurement |
| `slothbar-cli usage` | Shows your data use and plans |
| `slothbar-cli disk-health` | Shows current disk details, verdicts and findings without serial numbers |
| `slothbar-cli sample disk disk-health` | Shows activity and health with matching disk IDs |
| `slothbar-cli disk-history` | Daily readings and changed errors over the last 90 local dates. Two optional dates select an inclusive range |
| `slothbar-cli disk-usage 2026-12-01 2026-12-31` | Shows what each program read and wrote. Needs tracking |
| `slothbar-cli report 2026-12-01 2026-12-31 > december.csv` | Saves a report. The **Reports** page can also save a PDF |
| `slothbar-cli history` | Checks the saved history and shows its size |
| `slothbar-cli quality` | Checks the internet connection. **Contacts other computers** |
| `slothbar-cli speed-test --help` | Explains speed tests. They need a server that you choose |

`slothbar-cli --help` lists every command. From the source code, write `cargo run --release -p slothbar-cli --` instead of `slothbar-cli`.

## When something is wrong

| What you see | What it means |
|---|---|
| A reading says "n/a" or shows a reason | Your computer or its driver does not report it. [What works where](PROJECT_STATUS.md#what-works) |
| The numbers are not on the taskbar | There may be no room, and they are in the floating widget. If you just started SlothBar from Start, they appear once Start has closed |
| An overlay closes at once | This happens if you click a number while Start is open. Click it again when Start is closed |
| No tray icon on GNOME | GNOME needs its AppIndicator extension |

More is in the [known issues](KNOWN_ISSUES.md). For anything else, see [getting help](../SUPPORT.md).
