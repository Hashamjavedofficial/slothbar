# Security and privacy

## Report a vulnerability

Please use [private vulnerability reporting](https://github.com/Hashamjavedofficial/slothbar/security/advisories/new). Do not open a public issue. Include the version or commit, your operating system, and the steps to reproduce the problem. Never send passwords, tokens or network captures.

Only the latest release and the latest code on `main` are supported.

## What SlothBar stores

| Data | Where | Contents |
|---|---|---|
| Settings | `settings.toml` | Your choices. No secrets |
| Unreadable settings | A copy next to `settings.toml` | Your earlier file, kept when SlothBar could not read it and you replaced it |
| Traffic history | `history.db` | Bytes, measured time and peak speed per network adapter and minute, with the adapter's name |
| Reading history | `history.db` | Average and highest value per minute of the readings that were being measured, such as processor use, and when the computer was asleep or off. `usage.record_metrics = false` turns the readings off |
| Outages | `history.db` | Only with internet quality checks on: when the connection was checked, when it failed, and whether the network, router, name server or internet was the cause. No addresses |
| Speed tests | `history.db` | Only when you run or schedule tests: the time, the speeds, the amount of data and the server's name |
| Application history | `history.db` | **Off until you turn on `application_history`.** Names, process IDs and resource use of the 24 busiest applications of each minute |
| Disk use per program | `history.db` | **Off until you choose Start tracking.** Names of the programs that read or wrote files, and how many bytes, per quarter of an hour. No file names |
| Disk health | `history.db` | With `usage.record_metrics` on, an opaque disk ID, daily status, endurance, temperature, lifetime totals, hours, error counts and their changes. No serial, raw report, model or mount path |
| Sent alerts | `history.db` | Which data limit and disk alerts were shown |
| Copies of the history | `history.*.db` | A daily backup, and copies made before an update of the format or a restore, or of a damaged file |
| Reports | The folder you choose, or `reports` | Usage per adapter and day, only if you export or schedule them |

These files are in a [folder on your computer](README.md#settings-and-data). The Microsoft Store version keeps them in [a folder of its own](docs/PACKAGING.md#the-microsoft-store), which Windows deletes when you remove SlothBar. On Linux and macOS only your user can open it. A folder that you choose with `SLOTHBAR_DATA_DIR` keeps its permissions if it exists already. By default, details per minute are kept for 35 days, per hour for two years and per day for ten years. Application history is kept for 7 days, and disk use per program for one year, after 35 days only per day. Settings > Privacy shows how much would be deleted before you confirm. Deleting history from SlothBar also deletes its backups and copies, but not reports. An exported settings file leaves out your adapters, displays and the reports folder, and importing one never turns on more recording or reports, and never changes how long history is kept. Adapters are identified by a digest of their name and hardware address, so the address itself is not stored. The digest is an identifier and not protection against someone who can guess the address.

Application history and disk use per program are also deleted after their time from the copies that SlothBar makes before a restore or an update. The daily backup can hold them for a day longer. A damaged history file that was set aside is not changed, so it can hold them until you delete history in SlothBar.

Process names and their processor, memory, GPU and disk use are held in memory and not saved, unless you turn on application history or the tracking of disk use. Two more things are read, used at once and not kept with a process:

- **The arguments of browsers, editors and similar programs**, to tell a window from an extension or a language server. Only that label is kept. The list of programs is in [`roles.rs`](crates/collectors/src/process/roles.rs). The arguments of other programs are not read.
- **The path of a program's file**, to find its display name and icon while you look at a process list.

Network contents are not read.

Your IP addresses, gateway, name servers and the endpoints of open connections are read only while something shows them. The name of your Wi-Fi network is read only after you turn it on under **Settings > Network**, and your public address only after you turn that lookup on. None of these is ever saved or written to the log. The [helper for speeds per application](#network-speed-per-application-on-windows) sees the addresses of all traffic while it runs, and passes none of them on. `slothbar-cli` prints the others when you ask for `adapter-details`, `connections` or `public-address`, so check its output before you share it.

## Connections

SlothBar contacts nobody until you turn on one of the three features below. All of them are off by default.

### Internet quality checks

Turned on in Settings > Network, or for one run with `slothbar-cli quality`. Each round makes these connections:

| Destination | What is sent | Purpose |
|---|---|---|
| Your targets, up to five. Default: `1.1.1.1` (Cloudflare), `8.8.8.8` (Google) and `9.9.9.9` (Quad9) | Up to three pings with a fixed 32-byte text. For a target with a port, up to three TCP connections that are closed at once | Latency, jitter, packet loss and outages |
| Your gateway, usually your router | One or two pings | Tells a local problem from an internet problem |
| The name servers your system already uses | One query for `example.com`, or for the name you set. If they do not answer, the same lookup through the system | Name resolution time |
| Name lookup through your system | The host name of a target that you entered as a name | Finds its address |

A round runs every 10 seconds, or every 20 in Maximum efficiency mode, and three seconds after a failed one. With the default targets a round transfers about 1.5 KB in both directions, or roughly 13 MB a day. The checks also run while no window shows them, because an outage would otherwise go unnoticed.

As with any connection, the other side sees your public IP address. The checks send no other information about you or your computer. Latency and outages are saved in the history.

### Speed tests

Off until you choose a server under **Settings > Network**, or with `slothbar-cli speed-test`. SlothBar asks once more before it uses Measurement Lab, because the results become public. There is no default server, because the choice decides who learns about the test.

| Server | Connections | What the other side gets |
|---|---|---|
| Measurement Lab (`mlab`), a public research project | One request to `locate.measurementlab.net`, which names nearby servers. Then one encrypted connection per direction to a server of `measurement-lab.org` | Your public IP address, SlothBar's name and version, and the results. **Measurement Lab publishes these, including your IP address.** Read its [privacy policy](https://www.measurementlab.net/privacy/) before you choose it |
| A [LibreSpeed](https://github.com/librespeed/speedtest) server whose address you enter | Requests to `backend/empty.php` and `backend/garbage.php` below that address | Your public IP address, SlothBar's name and version, and meaningless data. SlothBar does not send the results |

A test takes about 20 seconds and transfers as much as your connection can carry in that time, up to a limit for both directions together (500 MB unless you change it). It stops at the limit, except for data that is already on its way. This data counts towards your allowance and appears in SlothBar's totals.

You start every test yourself unless you turn on automatic tests, up to four a day at random times. Automatic tests are skipped while Windows says that the connection is metered. Linux and macOS are not asked, so do not schedule tests on a connection that is paid by volume there.

Results are saved in the history for ten years by default, and deleted with it. They contain the time, the speeds, the amount of data and the server's name, and no address of yours.

### Public address

Turned on under **Settings > Network**, or for one lookup with `slothbar-cli public-address`. SlothBar then asks `api.ipify.org` and `api6.ipify.org` ([ipify](https://www.ipify.org), which says that it keeps no logs) for the address they see. It asks once when the network changes and every 30 minutes, or five minutes after a failure. The request contains SlothBar's name and version. You can choose another service there. Only encrypted services are accepted.

### For all three

Encrypted connections are checked against the certificates that your system trusts. If the system has a proxy in the `HTTPS_PROXY` variable, requests use it, but the measuring connections to Measurement Lab do not.

`slothbar-cli quality` and `slothbar-cli public-address` use the targets and services from your settings, if you changed them.

Any other connection that is added will be off until you turn it on, and will be listed here.

## Permissions

SlothBar runs as a normal user. It installs no driver or service and places no code in other programs. Everything except the feature below works without administrator rights.

### Network speed per application, on Windows

The Microsoft Store version does not have this feature or the helper.

Windows tells only administrators how much each program transfers. If you ask SlothBar for these speeds, it starts a small second program, `slothbar-traffic-helper.exe`, and Windows asks you to allow it. The main program never gets these rights.

| | |
|---|---|
| When it runs | Only after you click **Show speeds**, and then until you quit SlothBar, also while the network overlay is closed. Windows asks again after the next start of SlothBar. **Stop measuring applications** in the menu of the overlay ends it earlier. If you decline, SlothBar shows the reason and does not ask by itself |
| What it reads | Network events of Windows: process ID, number of bytes and addresses. The addresses are used to leave out traffic inside your computer, and then dropped. The contents of the traffic are not part of these events |
| What it sends to SlothBar | Once a second: process IDs with bytes received and sent, the length of the interval, and how many events Windows dropped |
| What it accepts | One random identifier when it starts. No commands, settings, files or other paths. It opens no network connection |
| Who can connect | The pipe between the two has a random name, takes one connection from this computer, and is open to your account, administrators and Windows itself. SlothBar checks that the program at the other end is the one it started. The helper does not let SlothBar act with its rights |
| When it ends | When you stop it, or SlothBar quits or crashes, within about two seconds. Also when measuring is paused; it does not start again by itself afterwards. If SlothBar hangs, after about 12 seconds |

If the helper is ended by force, its recording session stays in Windows until the next start of the helper or of the computer. It is named "SlothBar network use per application".

**A limit you should know:** the installer and the ZIP put SlothBar in a folder that programs of your account can change. A malicious program that already runs in your account could replace the helper and wait for you to allow it. The same is true of any program that is started with administrator rights from such a folder. The helper is not signed, so Windows shows an unknown publisher. If this matters to you, keep SlothBar in a folder that only administrators can change, such as one below `C:\Program Files`, or do not use this feature.
