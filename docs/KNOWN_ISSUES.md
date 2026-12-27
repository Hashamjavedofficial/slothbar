# Known issues

## Limits of the current baseline

| Issue | Effect | Plan |
|---|---|---|
| On macOS, adapter types are guessed from names, and gateways, link speed and connections per application are missing | Wi-Fi counts as Ethernet. Automatic selection cannot prefer the adapter that leads to the internet | Native macOS collectors |
| Automatic selection uses the physical adapters with a default route. Behind a virtual switch or a VPN that removes the route, it adds up all connected physical adapters | A computer that forwards traffic between two adapters can then count it twice | Choose the adapter by hand |
| No speeds per application | Connections are counted, and speeds show a reason instead of a number | Needs an optional permission on Windows, [to be decided](PLATFORM_SUPPORT.md#per-application-network-data) |
| Wi-Fi signal and name on Windows use calls that Microsoft documents as free of location access, but nobody has confirmed this on a real computer yet | Windows could still ask for location access when the network details open | Check on Windows 11 24H2 or later |
| The Wi-Fi name is not read on Linux and macOS | It shows a reason instead | Native collectors |
| Speed test results are kept only in memory | They are gone after a restart | A table in the history |
| Speed tests, the public address and quality checks can be set only in `settings.toml` | No buttons yet | The dashboard |
| A Measurement Lab test uses one connection | Very fast or distant connections can show less than several parallel downloads would | By design of that test. A LibreSpeed test uses four |
| Speed tests do not notice metered connections on Linux and macOS | A scheduled test could use paid data | Leave the schedule off there, or set a low limit |
| An outage shorter than the check interval can be missed, and its start is known only to within one interval | Outage times are approximate | By design. Shorter intervals can be set |
| Networks that block pings and direct connections, such as some company networks | Internet quality says that it cannot tell | Enter an address inside the allowed network, with a port |
| An answer that takes longer than about 1.8 seconds counts as lost | A connection that is slower than that looks broken | By design. A round must end before SlothBar can quit |
| Some Linux systems do not let users send pings | Internet quality says so | Enter targets with a port, as in `1.1.1.1:443` |
| Traffic between two samples is lost when SlothBar starts or stops | Totals are slightly low | By design. The counter's earlier value is unknown |
| A crash loses up to one minute of traffic totals | Totals are slightly low | Consider more frequent writes against disk wear |
| History grows without limit | About 1,400 small rows per adapter and day | Aggregation and retention in phase 9 |
| Closing the window quits on desktops without a tray | No background monitoring there | By design, so that SlothBar never runs out of reach |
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
| Overlays open beside the metric only from the Windows strip | From the window, and on other systems, the desktop chooses the place | The same for the macOS menu bar and Linux panels where they report a position |
| Pinned overlays blink when the main window closes | They move to an event loop of their own | Accepted. Keeping the hidden window would cost its memory |
| On macOS an overlay redraws at most ten times a second while the main window is hidden | Scrolling is less smooth | Give each overlay its own drawing |

## Accepted advisory

[RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724) (medium) affects `zbus` before 6.9, which the Linux accessibility bridge brings in. Another program in the same desktop session could disconnect SlothBar's link to a screen reader until SlothBar restarts. It does not expose data, and Windows and macOS builds do not contain it.

No release of `accesskit_unix` accepts the fixed version yet. The alternative is to remove screen reader support on Linux, which is worse. Three related "unmaintained" notices (RUSTSEC-2026-0370, 0371 and 0372) have the same cause. All four exceptions are in `deny.toml` and must go as soon as an update is available.
