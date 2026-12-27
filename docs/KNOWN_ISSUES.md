# Known issues

## Limits of the current baseline

| Issue | Effect | Plan |
|---|---|---|
| Adapter types are guessed from names | A renamed adapter, or a name in another language on Windows, can be classified wrongly. On macOS, Wi-Fi counts as Ethernet. Choosing adapters by hand is not affected | Read the type from each system |
| Automatic selection adds up all connected physical adapters | A computer that is also a bridge or router can count forwarded traffic twice | Prefer the default route |
| Traffic between two samples is lost when SlothBar starts or stops | Totals are slightly low | By design. The counter's earlier value is unknown |
| A crash loses up to one minute of traffic totals | Totals are slightly low | Consider more frequent writes against disk wear |
| History grows without limit | About 1,400 small rows per adapter and day | Aggregation and retention in phase 9 |
| Closing the window quits | No background monitoring | Works once a system has a tray icon (phase 4) |
| Cached and compressed memory, core types and thread counts are "n/a" | Missing detail | Native collectors |

## Accepted advisory

[RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724) (medium) affects `zbus` before 6.9, which the Linux accessibility bridge brings in. Another program in the same desktop session could disconnect SlothBar's link to a screen reader until SlothBar restarts. It does not expose data, and Windows and macOS builds do not contain it.

No release of `accesskit_unix` accepts the fixed version yet. The alternative is to remove screen reader support on Linux, which is worse. Three related "unmaintained" notices (RUSTSEC-2026-0370, 0371 and 0372) have the same cause. All four exceptions are in `deny.toml` and must go as soon as an update is available.
