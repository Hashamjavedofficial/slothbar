# Release checklist

Nothing is published before every gate has evidence for the commit that is released. A gate that cannot be met is never counted as passed: its feature is taken out of the release, or the release waits.

## Every release

1. Every item planned for the version is done or moved, and `main` passes [CI](../.github/workflows/ci.yml) on Windows, macOS and Linux.
2. The platform checks for the version pass, with evidence in [TEST_RESULTS.md](TEST_RESULTS.md).
3. Performance was compared with the previous release, and the budgets are met or the exceptions are explained in [PERFORMANCE.md](PERFORMANCE.md).
4. Version, [changelog](../CHANGELOG.md), release notes, [known issues](KNOWN_ISSUES.md) and [status](PROJECT_STATUS.md) are current.
5. Packages were built by the [Packages workflow](PACKAGING.md#build-them) from the tagged commit, with checksums. Unsigned files say so in their names.
6. Install, upgrade, start and removal were tested from those packages, and a database from the previous version opens.
7. No security finding is open that a user would have to know about and does not.
8. The owner approved publishing.

## Version 0.2.0, the first usable preview

State on 29 December 2026. The version numbers follow the [roadmap](ROADMAP.md#release-gates): 0.1.0 is an internal step, so 0.2.0 is the first version that is published. It is marked as a pre-release.

| Gate | State | What is missing |
|---|---|---|
| Public repository with `main` | **Passed** | It is public since 28 December 2026 |
| CI on three systems | **Passed** | `0db2978` passed on Windows, Linux, and Macs with Apple silicon and Intel. It has to pass once more for the tagged commit. The latest result is on the [Actions page](https://github.com/Hashamjavedofficial/slothbar/actions/workflows/ci.yml) |
| Packages from the tagged commit | **Open** | The [workflow passed](TEST_RESULTS.md#28-december-2026-packages-built-by-github) for `d25dd2b` on all three systems. It has to pass once more for the tagged commit |
| Preview test on real Windows 11 | **Passed with one gap** | A planned test at another scale ([#37](https://github.com/Hashamjavedofficial/slothbar/issues/37)). It is in the release notes. See below |
| Administrator helper for speeds per application | **Passed** | It started after permission, [counted within 0.3% of what the test programs counted themselves](TEST_RESULTS.md#27-december-2026-network-speed-per-application) and ended cleanly on one Windows 11 computer. A click on "No", uploads over TCP and other Windows accounts were not tried |
| Budgets | **Accepted as they are** | Processor time is met on Windows, and so is memory with the main window open. After that window closes, private memory is 0.4 MB over the 35 MB for the background. The first overlay takes 125 to 153 ms instead of 100. Issues [#7](https://github.com/Hashamjavedofficial/slothbar/issues/7) and [#8](https://github.com/Hashamjavedofficial/slothbar/issues/8) |
| Upgrade from an earlier version | Does not apply | There is no earlier version |
| Documents and [release notes](releases/v0.2.0.md) | **Passed** | Nothing |
| Owner's approval | Given | The owner asked on 28 December 2026 to publish the first version once it is done. The [step that uploads the files](#publish) is approved for 0.2.0 only |

### Preview test on real Windows 11

The [five steps](ROADMAP.md#first-usable-preview-test-v020), with a release build installed from the package. Results so far come from [single runs](TEST_RESULTS.md#27-december-2026-first-runs-on-real-windows-11) on one laptop, with the installer that GitHub built from `d25dd2b`, with GitHub's package of the last fix (`880aef7`), and before that with development builds.

| Step | Seen on real Windows | Still to do |
|---|---|---|
| 1. Clean profile, icon and metrics | The first launch, strip with all metrics, one tray icon, and Open, Settings, Network details and Quit in the menu of the strip. The menu opened from the icon itself, and its line Open, by hand | Nothing |
| 2. Known load against Windows' own tools | Total processor use, memory, GPU, disk and network, and a known program in the CPU, RAM and GPU lists | Nothing |
| 3. Sorting, one program in two overlays, children, pinning, focus | Opening, closing and focus of overlays, by mouse and by shortcut, sorting, pinning, details of one program from the CPU and RAM lists, with the list of its child processes | Nothing |
| 4. Layout, restart, scaling, displays, full screen, adapters | Applying and cancelling a layout, keeping it after a restart, three displays, a display that goes away, full screen, an Explorer restart, a taskbar that hides itself, a network that goes away and comes back, and Start, Search, quick settings, the calendar, hidden icons and Task View, after a [fix](TEST_RESULTS.md#27-december-2026-first-runs-on-real-windows-11) | Another scale. It was seen once by accident, at about 225%: the metrics moved to the floating widget and came back |
| 5. Hiding the dashboard and quitting | Background use, one running copy, a clean end, also with the administrator helper running | Nothing |

### Not required for 0.2.0

These are listed in the release notes instead: SlothBar on a real Mac, GNOME and KDE Plasma, screen readers, Windows 10, a taskbar at another edge, notifications from data plans, runs of 8 and 24 hours, and signed packages.

## Publish

1. Set the version without `-dev`, date the changelog and the release notes, and commit.
2. Wait until CI passes on that commit. Tag it as `v` and the version.
3. Start the [Release workflow](../.github/workflows/release.yml) from the tag. It builds and tests the packages, compares their checksums and creates a draft release with the notes.
4. Download the files from the draft, check one per system, and publish.
5. Set the next version with `-dev`.

The last job of the workflow may write to the repository, which is a [change that the owner approves](../CONTRIBUTING.md#changes-that-the-project-owner-must-approve). The owner approved it on 28 December 2026 for version 0.2.0 only, and the workflow refuses other versions.

## Withdraw a release

Mark the release as withdrawn, make the previous one the latest again and explain why. Never replace a published file. A newer database is refused by older versions, so the release notes say when a version changes it.
