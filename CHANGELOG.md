# Changelog

Notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## Unreleased

### Added

- Measurement engine with one worker per collector, demand-driven sampling, bounded history and clean shutdown.
- Processor, memory, disk, storage, process, temperature and network adapter readings through `sysinfo`.
- Adapter types from Windows and Linux instead of names, and automatic selection of the adapters that lead to the internet.
- Addresses, gateways, name servers, link speed and, on Linux, Wi-Fi signal.
- Open connections and their count per process on Windows and Linux.
- Internet quality checks, off by default: latency, jitter, packet loss, name server time and outages, with local, router, name server and wider failures told apart.
- Speed tests, off until a server is chosen: Measurement Lab or a LibreSpeed server, by hand or up to four times a day, with a data limit and a comparison with the internet plan.
- The public IP address and a notice when it changes, off by default.
- Wi-Fi signal on Windows, and the Wi-Fi name if the user turns it on.
- Traffic accounting that handles counter resets, wraps, sleep, replaced adapters and VPN copies.
- Slower sampling on battery power, and an early second sample so that rates appear soon after a view opens.
- Network totals per minute in a local SQLite database.
- `slothbar-cli`, which prints capabilities, adapters and samples as JSON.
- A basic window that shows live readings and the busiest processes.
