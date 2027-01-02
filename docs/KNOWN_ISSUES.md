# Known issues

## Limits of the current baseline

| Issue | Effect | Plan |
|---|---|---|
| Rows of the application tables tell Windows that they are switches, not that they are selected | A screen reader can announce a selected row as "on" | The library behind it does not support selected table rows on Windows yet |
| On macOS, adapter types are guessed from names, and gateways, link speed and connections per application are missing | Wi-Fi counts as Ethernet. Automatic selection cannot prefer the adapter that leads to the internet | Native macOS collectors |
| Automatic selection uses the physical adapters with a default route. Behind a virtual switch or a VPN that removes the route, it adds up all connected physical adapters | A computer that forwards traffic between two adapters can then count it twice | Choose the adapter by hand |
| Speeds per application exist only for Windows, where they were compared with known amounts on one computer | On other systems connections are counted, and speeds show a reason instead of a number | Native collectors for macOS and Linux |
| A program of your account could replace the helper for these speeds before you allow it | It would get administrator rights | [Explained in SECURITY.md](../SECURITY.md#network-speed-per-application-on-windows). A signature and an installation for all users would help |
| Wi-Fi signal and name on Windows use calls that Microsoft documents as free of location access, but nobody has confirmed this on a real computer yet | Windows could still ask for location access when the network details open | Check on Windows 11 24H2 or later |
| The Wi-Fi name is not read on Linux and macOS | It shows a reason instead | Native collectors |
| A Measurement Lab test uses one connection | Very fast or distant connections can show less than several parallel downloads would | By design of that test. A LibreSpeed test uses four |
| A LibreSpeed server far away, with a round trip of 200 ms | Upload shows 5 to 9% too little, because a connection is idle until each body is confirmed | Choose a server nearby |
| Speed tests do not notice metered connections on Linux and macOS | A scheduled test could use paid data | Leave the schedule off there, or set a low limit |
| An outage shorter than the check interval can be missed, and its start is known only to within one interval | Outage times are approximate | By design. Shorter intervals can be set |
| Networks that block pings and direct connections, such as some company networks | Internet quality says that it cannot tell | Enter an address inside the allowed network, with a port |
| The time since an adapter connected is missing if it was connected before SlothBar started | Only the first connection after a start | By design. The systems do not report it in one common way |
| An answer that takes longer than about 1.8 seconds counts as lost | A connection that is slower than that looks broken | By design. A round must end before SlothBar can quit |
| Some Linux systems do not let users send pings | Internet quality says so | Enter targets with a port, as in `1.1.1.1:443` |
| Traffic between two samples is lost when SlothBar starts or stops | Totals are slightly low | By design. The counter's earlier value is unknown |
| A crash loses up to one minute of traffic totals | Totals are slightly low | Consider more frequent writes against disk wear |
| On Linux, a data folder path over 86 characters on a system without `XDG_RUNTIME_DIR` leaves no place for the socket between copies | Starting SlothBar again does not open its window. A second copy still never records | Use a shorter path |
| Closing the window quits on desktops without a tray, such as GNOME without its AppIndicator extension, unless the floating widget is shown | No background monitoring there | By design, so that SlothBar never runs out of reach |
| On macOS, SlothBar only started from its disk image on one of GitHub's machines and stayed open for ten seconds. Nobody has used the menu bar or start at sign-in | They may fail | Check by hand on a real Mac |
| The Linux tray shows arrows instead of the sloth | It looks different from Windows | Panels do not say which colors they use. Find a drawing that suits light and dark ones |
| "System" always means the light theme on Linux | It ignores a dark desktop | Ask the desktop portal |
| Packages are unsigned | Windows and macOS warn or refuse at first | A [Microsoft Store version](PACKAGING.md#the-microsoft-store) for Windows, which has no warning, is being prepared |
| Notifications on macOS have never run on a Mac | An alert may not appear, or may carry another program's name | Show them from the packaged application (phase 11) |
| The Windows strip was tested on one real Windows 11 computer, with the taskbar at the bottom | Other edges ran only with a stand-in. Notifications have not run on Windows, and a real sign-in was not tried | More tests on real Windows 11 |
| The metrics were gone from the Windows taskbar for up to 2.6 seconds once, when the network came back | Windows had built its taskbar anew. They came back by themselves. The [cause is unknown](TEST_RESULTS.md#27-december-2026-first-runs-on-real-windows-11): another display or a restart of Explorer | [#36](https://github.com/Hashamjavedofficial/slothbar/issues/36) |
| A metric that is clicked while Start is open on Windows opens its overlay only for a moment | The overlay closes by itself | [#38](https://github.com/Hashamjavedofficial/slothbar/issues/38). Until then, click it again when Start is closed. Probably the overlay never becomes the active window |
| If SlothBar starts while Windows has lifted its taskbar, for example from Start, the metrics stay covered until the taskbar comes down | Usually less than a second after Start closes. The taskbar was once seen to stay up for more than six minutes | None yet. Windows does not accept the strips before |
| After an Explorer restart the strip relies on what was on the taskbar before, until Windows describes the new one | A control that moved meanwhile can be covered for some seconds | None planned. The strip gives way as soon as Windows reports the control |
| The first overlay after the start can take over 100 ms to open on Windows | Over the budget of 100 ms. It took 68 ms in the [latest run](PERFORMANCE.md#1-january-2027-first-overlay-on-real-windows) and 103 ms in a disturbed one before it | Measure more starts |
| About 4 MB of private memory stay in use on Windows after the main window has closed | 35.4 MB, just over the budget of 35 MB in the background. The private working set, which Task Manager shows, is 30 MB | Measure again after the next change to the main window |
| With the dashboard open, memory still grew by 13 to 32 KB a minute in the second hour of a run on Linux | 39 MB after two hours, against a budget of 75 MB. An earlier run of 89 minutes became level | Not explained. Measure over a night. See [PERFORMANCE.md](PERFORMANCE.md#28-december-2026-main-window-without-a-graphics-driver) |
| A new button on a crowded taskbar can be covered for up to 5 seconds | The button cannot be clicked there | Listen to changes through UI Automation if real tests show the problem |
| The strip appears on one secondary taskbar, and only for metrics placed there | Other displays show no metrics | Repeating metrics on every display is open |
| No shortcuts that work everywhere on Wayland and macOS | The settings say why. On Wayland, the desktop's own keyboard settings can start SlothBar, which opens its window | Wayland: the desktop portal for shortcuts, where a desktop has it. macOS: not built |
| On many keyboards AltGr is the same as Ctrl+Alt on Windows | A shortcut such as Ctrl+Alt+E can take the euro sign away. The settings say so | By design of Windows. Choose one with Shift or a function key |
| Old hours and days are UTC hours and days | For periods more than two years ago, a day at the edge can include hours of its neighbor. In time zones that are not whole hours from UTC, such as India, it can include part of an hour after 35 days. Reports show how many bytes are affected | By design. The default retention keeps hours for two years |
| A data limit alert can appear twice on Windows | Only if the shell takes more than five seconds to accept it, because SlothBar then tries again | Accepted. A lost alert would be worse |
| PDF reports cannot show every script | Characters outside Western European languages in adapter and plan names become "?" | Embed a font if users need it. CSV and JSON are not affected |
| Application history keeps the 24 busiest applications of each minute | Quiet applications are missing. The number left out is saved | By design, to limit size |
| Disk use per program on Windows counts all files, including network drives and data that never reaches the disk | The totals can be higher than what the disk did | Exact figures need administrator rights |
| Disk use per program is not counted for programs that start and end within a few seconds | Short commands and the last seconds of a program are missing from the totals on Windows. On Linux they count for the program that started them | By design. Seeing every start needs administrator rights |
| Traffic measured while the clock is wrong is saved under the wrong date | It counts towards the wrong day or billing period | There is no reliable way to find the right date later. Deleting all history removes it |
| After a break of more than three days, old traffic, metrics and disk use per program are kept until the third day of use | They stay a little longer than chosen, and for good if every break is longer than 60 days | By design, so that a wrong clock deletes nothing. Application history goes on time |
| A clock that is years ahead on three days of use in a row is trusted | Old history expires too early. Application history goes within an hour of recording | There is no reliable way to tell this from a real change |
| A damaged history file that was set aside is never cleaned up | If application history was on, the file still contains it after its 7 days | By design, because a change could destroy what can still be rescued. Deleting history in SlothBar removes the file |
| Application history recorded while the date was in the future stays until that date has passed | The names of programs from that time are kept for longer than chosen | Deleting application history removes it |
| If SlothBar ends while the date is wrong and starts again after it was corrected, the time between can count as "computer off" | Gaps look known, and a forecast is not held back | The time asleep is certain only within one run |
| At most 100 missed scheduled reports are written after a break | Older ones must be exported by hand. The window says so | By design, so that a wrong clock does not fill the folder |
| Reports cannot be sent by email | Scheduled reports are only saved to a folder | QTA-06 in phase 10 |
| On macOS, cached and compressed memory, core types, thread counts, disk use per process and GPU engines are missing | Shown with a reason | Native macOS collectors |
| On macOS, a disk is identified by the name of its volume | Of two volumes with the same name, such as two called "Untitled", only one appears in the disk rates | Native macOS collectors |
| CPU temperature is missing on Windows | Shown with a reason | None. It needs a kernel driver, and SlothBar ships none |
| On Windows, processor clock and power gave plausible values on one computer and were not compared with other tools. Thermal zones and batteries were not looked at there | They may be missing or wrong | Compare them with Task Manager before the first release |
| On Linux, Intel graphics show their clock and no use | Shown with a reason | The kernel gives use only with extra rights |
| On Linux, processor power needs an administrator | Shown as missing | By design. SlothBar never asks for these rights |
| Bluetooth batteries and motherboard sensors on Windows are not read | No reading | Phase 10 |
| A Windows disk is asleep or its power state cannot be confirmed | Only cached values or a reason. Windows may expose no health data behind USB, RAID or an unsupported driver | Leave the drive asleep. Check again when it is already active |
| SATA attributes use vendor-specific units. Windows can withhold failure thresholds | Raw attributes may be available without a byte total or limit | Only decode documented units. No elevation prompt |
| Linux has no accessible running UDisks2 or no recent cached report | Metadata only or an older report with its timestamp | SlothBar never starts UDisks2 or requests a refresh |
| macOS disk health has no provider yet | Activity only | A read-only native provider is still needed |
| Graphs in overlays combine saved minutes with live measurements | For the time before SlothBar started, each minute is a flat line at its average | By design |
| Overlays list the applications of a past moment only for the last hour | Older moments have no list there, even with application history on | Read saved application history in the overlays |
| In the 24 hour range of the dashboard each point is the average of a minute | A short spike looks lower than in a shorter range | By design |
| The reports page writes dates in English and chosen dates as year-month-day | No local date format | Translations |
| Traffic totals in the network overlay are renewed once a minute | They can lag behind the graph, and are pending until the first minute is saved | By design |
| Graphs in an overlay average their points: 5 seconds in 15 minutes, 15 seconds in 1 hour and 5 minutes in 24 hours | A short spike looks lower in a long range. In 60 seconds and 5 minutes each point is one measurement | By design. The range buttons say it |
| A past moment lists the 24 busiest processes at most | Quieter ones are missing. The overlay says how many | By design, to keep the record small |
| The graph in the disk overlay shows reading and writing added together | Only the numbers above it and the list tell them apart | Keep both directions in the graph's history |
| Overlays open beside the metric only from the Windows strip, the macOS menu bar and the floating widget | From the window, and on Linux, the desktop chooses the place | Linux panels have one icon and no metrics, and Wayland does not let a program choose the place |
| Pinned overlays, and the floating widget on macOS and Linux, blink when the main window opens or closes | They move to an event loop of their own | Accepted. Keeping the hidden window would cost its memory |
| Quitting from the menu of the tray icon, or signing out, discards layout and data plan changes that were not saved | They have to be made again. Closing the window asks first | Signing out must not wait for an answer. The tray could ask |
| Overlay sizes and pins from an imported settings file apply after a restart | Until then the overlays keep their own | Pass them to the open overlays |
| On macOS an overlay redraws at most ten times a second while the main window is hidden | Scrolling is less smooth | Give each overlay its own drawing |

## Accepted advisories

The Linux accessibility bridge, `accesskit_unix`, needs version 5 of `zbus`. That brings in `zvariant`, `zvariant_derive` and `zbus_names`, which have become a part of `zbus` 6 and get no updates of their own (RUSTSEC-2026-0370 to 0372). No weakness is known in the versions that SlothBar uses. The alternative is to remove screen reader support on Linux, which is worse. The three exceptions are in `deny.toml` and must go as soon as the bridge moves to `zbus` 6. Windows and macOS builds do not contain these crates.

## Fixed after 0.2.0

The Linux packages of 0.2.0 contain `zbus` 5.19.0 and 6.9.0, which have three known weaknesses: [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724), [0740](https://rustsec.org/advisories/RUSTSEC-2026-0740) and [0741](https://rustsec.org/advisories/RUSTSEC-2026-0741). Another program in the same desktop session could cut SlothBar off from the tray, notifications or a screen reader until SlothBar restarts, or make it use much memory. They do not expose data. The next version has the fixes. Windows and macOS builds are not affected.

The same versions of `zbus` also have [RUSTSEC-2026-0752](https://rustsec.org/advisories/RUSTSEC-2026-0752), a deadlock in programs that add or remove objects on the bus while they answer a call. The tray icon of SlothBar does not do that, and a look at the code of the accessibility bridge found no such place either. The next version has the fix anyway.
