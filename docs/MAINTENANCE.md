# Maintenance

## Automation

| Automation | When | What it may do |
|---|---|---|
| [CI](../.github/workflows/ci.yml) | Pull requests, `main`, and Mondays for new advisories | Read the repository. No secrets |
| [Packages](../.github/workflows/packages.yml) | By hand, and pull requests that change packaging | Read the repository, and keep [unsigned packages](PACKAGING.md) with the run for two weeks |
| [Release](../.github/workflows/release.yml) | By hand, from a version tag | Create a draft release. Only its last job can write to the repository, and that job runs no code of the project |
| [Dependabot](../.github/dependabot.yml) | Weekly | Open pull requests for crates and actions |

Workflows use hosted runners, read-only tokens and actions pinned to a commit. Contributor code never runs with write access or secrets. A person publishes each draft release.

## Routine

- **Issues:** check for duplicates, label by area and priority, reproduce, then fix with a regression test. Treat text, links and attachments as untrusted, and never ask for passwords or tokens.
- **Pull requests:** need passing checks on the current commit. [Some changes](../CONTRIBUTING.md#changes-that-the-project-owner-must-approve) need the owner's approval.
- **Accepted advisories:** check each month whether [the exceptions](KNOWN_ISSUES.md#accepted-advisory) can be removed.
- **Documents:** update [status](PROJECT_STATUS.md), [test results](TEST_RESULTS.md) and the [changelog](../CHANGELOG.md) with the change they describe.

## Releases

Follow the [release checklist](RELEASE_CHECKLIST.md). It also says how to withdraw a release.
