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
| Some Linux systems do not let users send pings | Internet quality says so | Enter targets with a port, as in `1.1.1.1:443` |
| Traffic between two samples is lost when SlothBar starts or stops | Totals are slightly low | By design. The counter's earlier value is unknown |
| A crash loses up to one minute of traffic totals | Totals are slightly low | Consider more frequent writes against disk wear |
| History grows without limit | About 1,400 small rows per adapter and day | Aggregation and retention in phase 9 |
| Closing the window quits | No background monitoring | Works once a system has a tray icon (phase 4) |
| Cached and compressed memory, core types and thread counts are "n/a" | Missing detail | Native collectors |

## Accepted advisory

[RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724) (medium) affects `zbus` before 6.9, which the Linux accessibility bridge brings in. Another program in the same desktop session could disconnect SlothBar's link to a screen reader until SlothBar restarts. It does not expose data, and Windows and macOS builds do not contain it.

No release of `accesskit_unix` accepts the fixed version yet. The alternative is to remove screen reader support on Linux, which is worse. Three related "unmaintained" notices (RUSTSEC-2026-0370, 0371 and 0372) have the same cause. All four exceptions are in `deny.toml` and must go as soon as an update is available.
