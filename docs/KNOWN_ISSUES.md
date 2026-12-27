# Known issues

## Limits of the current baseline

| Issue | Effect | Plan |
|---|---|---|
| On macOS, adapter types are guessed from names, and gateways, link speed and connections per application are missing | Wi-Fi counts as Ethernet. Automatic selection cannot prefer the adapter that leads to the internet | Native macOS collectors |
| Automatic selection uses the physical adapters with a default route. Behind a virtual switch or a VPN that removes the route, it adds up all connected physical adapters | A computer that forwards traffic between two adapters can then count it twice | Choose the adapter by hand |
| No speeds per application | Connections are counted, and speeds show a reason instead of a number | Needs an optional permission on Windows, [to be decided](PLATFORM_SUPPORT.md#per-application-network-data) |
| Wi-Fi signal is missing on Windows | It shows a reason instead | Ask for location access only when the user wants it |
| An outage shorter than the check interval can be missed, and its start is known only to within one interval | Outage times are approximate | By design. Shorter intervals can be set |
| Networks that block pings and direct connections, such as some company networks | Internet quality says that it cannot tell | Enter an address inside the allowed network, with a port |
| Some Linux systems do not let users send pings | Internet quality says so | Enter targets with a port, as in `1.1.1.1:443` |
| Traffic between two samples is lost when SlothBar starts or stops | Totals are slightly low | By design. The counter's earlier value is unknown |
| A crash loses up to one minute of traffic totals | Totals are slightly low | Consider more frequent writes against disk wear |
| History grows without limit | About 1,400 small rows per adapter and day | Aggregation and retention in phase 9 |
| Closing the window quits on desktops without a tray, such as GNOME without its AppIndicator extension | No background monitoring there | By design, so that SlothBar never runs out of reach |
| Nothing in the interface turns on starting at sign-in yet | It cannot be used | The settings screen (phase 8) |
| The macOS menu bar, start at sign-in and packages have never run on a Mac | They may fail there | Run the [Packages workflow](PACKAGING.md#build-them), then check by hand |
| Notifications do not work on macOS | An error is reported | They need the user's consent and a bundled application (phase 11) |
| The Linux tray shows arrows instead of the sloth | It looks different from Windows | Panels do not say which colors they use. Find a drawing that suits light and dark ones |
| On Linux, some memory stays in use after the window closes, because the graphics libraries stay loaded | 154 MB with software drawing in a debug build, against 10 MB before a window ever opened | Measure with a graphics driver first |
| "System" always means the light theme on Linux | It ignores a dark desktop | Ask the desktop portal |
| Packages are unsigned | Windows and macOS warn or refuse at first | [An owner decision](PACKAGING.md#what-users-see-because-nothing-is-signed) |
| The Windows strip was tested only with a stand-in taskbar | It may look or behave differently on a real one | Tests on real Windows 11 |
| A new button on a crowded taskbar can be covered for up to 5 seconds | The button cannot be clicked there | Listen to changes through UI Automation if real tests show the problem |
| The strip appears on one secondary taskbar, and only for metrics placed there | Other displays show no metrics | Repeating metrics on every display is open |
| No keyboard shortcut moves the focus to the strip | Keyboard users reach the metrics through the tray menu and the window | Needs a setting for the shortcut |
| On macOS, cached and compressed memory, core types, thread counts, disk use per process and GPU engines are missing | Shown with a reason | Native macOS collectors |
| CPU temperature is missing on Windows | Shown with a reason | None. It needs a kernel driver, and SlothBar ships none |
| Windows counters for the GPU, processor clock and power, disks and thermal zones have not run on real Windows | They may be missing or wrong there | Compare them with Task Manager before the first release |
| On Linux, Intel graphics show their clock and no use | Shown with a reason | The kernel gives use only with extra rights |
| On Linux, processor power needs an administrator | Shown as missing | By design. SlothBar never asks for these rights |
| Drive health, Bluetooth batteries and motherboard sensors on Windows are not read | No reading | Phase 10 |
| Overlays offer 24 hours, and memory holds about one | The older part of the graph is empty | Read recorded history (phase 9) |
| Today's traffic, the period's traffic and the quota in the network overlay are missing | They read "Not reported" | Connect them to recorded history (phase 9) |
| Graphs in an overlay average their points: 5 seconds in 15 minutes, 15 seconds in 1 hour and 5 minutes in 24 hours | A short spike looks lower in a long range. In 60 seconds and 5 minutes each point is one measurement | By design. The range buttons say it |
| A past moment lists the 24 busiest processes at most | Quieter ones are missing. The overlay says how many | By design, to keep the record small |
| Overlays open beside the metric only from the Windows strip and the macOS menu bar | From the window, and on Linux, the desktop chooses the place | Linux panels have one icon and no metrics, and Wayland does not let a program choose the place |
| Pinned overlays blink when the main window closes | They move to an event loop of their own | Accepted. Keeping the hidden window would cost its memory |
| On macOS an overlay redraws at most ten times a second while the main window is hidden | Scrolling is less smooth | Give each overlay its own drawing |

## Accepted advisory

[RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724) (medium) affects `zbus` before 6.9, which the Linux accessibility bridge brings in. Another program in the same desktop session could disconnect SlothBar's link to a screen reader until SlothBar restarts. It does not expose data, and Windows and macOS builds do not contain it.

No release of `accesskit_unix` accepts the fixed version yet. The alternative is to remove screen reader support on Linux, which is worse. Three related "unmaintained" notices (RUSTSEC-2026-0370, 0371 and 0372) have the same cause. All four exceptions are in `deny.toml` and must go as soon as an update is available.
