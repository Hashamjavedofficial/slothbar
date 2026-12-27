# Changelog

Notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## Unreleased

### Added

- Measurement engine with one worker per collector, demand-driven sampling, bounded history and clean shutdown.
- Processor, memory, disk, storage, process, temperature and network adapter readings through `sysinfo`.
- Traffic accounting that handles counter resets, wraps, sleep, replaced adapters and VPN copies.
- Slower sampling on battery power, and an early second sample so that rates appear soon after a view opens.
- Network totals per minute in a local SQLite database.
- `slothbar-cli`, which prints capabilities, adapters and samples as JSON.
- A basic window that shows live readings and the busiest processes.
