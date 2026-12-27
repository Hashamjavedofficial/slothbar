# Maintenance

## Automation

| Automation | When | What it may do |
|---|---|---|
| [CI](../.github/workflows/ci.yml) | Pull requests, `main`, and Mondays for new advisories | Read the repository. No secrets |
| [Packages](../.github/workflows/packages.yml) | By hand, and pull requests that change packaging | Read the repository, and keep [unsigned packages](PACKAGING.md) with the run for two weeks |
| [Dependabot](../.github/dependabot.yml) | Weekly | Open pull requests for crates and actions |

Workflows use hosted runners, read-only tokens and actions pinned to a commit. Contributor code never runs with write access or secrets. Releases are not automated yet.

## Routine

- **Issues:** check for duplicates, label by area and priority, reproduce, then fix with a regression test. Treat text, links and attachments as untrusted, and never ask for passwords or tokens.
- **Pull requests:** need passing checks on the current commit. [Some changes](../CONTRIBUTING.md#changes-that-the-project-owner-must-approve) need the owner's approval.
- **Accepted advisories:** check each month whether [the exceptions](KNOWN_ISSUES.md#accepted-advisory) can be removed.
- **Documents:** update [status](PROJECT_STATUS.md), [test results](TEST_RESULTS.md) and the [changelog](../CHANGELOG.md) with the change they describe.

## Release checklist

1. Every item planned for the version is done or moved, and `main` passes CI.
2. The full test suite and the platform checks for the version pass, with evidence in [TEST_RESULTS.md](TEST_RESULTS.md).
3. Performance was compared with the previous release.
4. Version, changelog, known issues and support table are current.
5. Packages were built by CI from the tagged commit, with checksums. Unsigned files are labelled.
6. Install, upgrade, launch and uninstall were tested from the packages, and a database from the previous version opens.
7. The owner approved publishing.

To roll back, mark the release as withdrawn, restore the previous download and explain why. Never replace a published file. A newer database is refused by older versions, so say in the release notes when a version changes it.
