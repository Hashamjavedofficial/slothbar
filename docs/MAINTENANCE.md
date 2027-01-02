# Maintenance

## Automation

| Automation | When | What it may do |
|---|---|---|
| [CI](../.github/workflows/ci.yml) | Pull requests, `main`, and Mondays for new advisories | Read the repository. No secrets |
| [Packages](../.github/workflows/packages.yml) | By hand, and pull requests that change packaging | Read the repository, and keep [unsigned packages](PACKAGING.md) with the run for two weeks |
| [Release](../.github/workflows/release.yml) | By hand, from a version tag | Create a draft release. Only its last job can write to the repository, and that job runs no code of the project |
| [Dependabot](../.github/dependabot.yml) | Weekly | Open pull requests for crates and actions. It leaves out four crates that egui uses too: update those by hand together with egui |

Workflows use hosted runners, read-only tokens and actions pinned to a commit. Contributor code never runs with write access or secrets. A person publishes each draft release.

## Routine

- **Issues:** check for duplicates, label by area and priority, reproduce, then fix with a regression test. Treat text, links and attachments as untrusted, and never ask for passwords or tokens.
- **Pull requests:** need passing checks on the current commit. [Only the project owner merges them](../CONTRIBUTING.md#review-and-merge). [Some changes](../CONTRIBUTING.md#changes-that-the-project-owner-must-approve) need the owner's agreement first.
- **Write access:** `main` is protected on GitHub, for the owner too: changes need a pull request, and force pushes and deletion are refused. A collaborator could merge pull requests, so nobody is one. Before inviting somebody, limit who may merge.
- **Accepted advisories:** check each month whether [the exceptions](KNOWN_ISSUES.md#accepted-advisories) can be removed.
- **Documents:** update [status](PROJECT_STATUS.md), [test results](TEST_RESULTS.md) and the [changelog](../CHANGELOG.md) with the change they describe.
- **Pictures:** the banner and screenshots of the front page are in `docs/images`. Take them again when the interface changes. The banner comes from [`scripts/brand/build.py`](PACKAGING.md#build-them), and the overlays from `cargo run --release -p slothbar-ui --example overlays`, whose data is invented. The pictures of the taskbar are real ones from Windows 11, cut out so that no other program's button shows. A picture must not show names, addresses or programs of a real person, and its caption says when the data is invented.

## Releases

Follow the [release checklist](RELEASE_CHECKLIST.md). It also says how to withdraw a release.
