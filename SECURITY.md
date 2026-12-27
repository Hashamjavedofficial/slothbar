# Security and privacy

## Report a vulnerability

Please use [private vulnerability reporting](https://github.com/Hashamjavedofficial/slothbar/security/advisories/new). Do not open a public issue. Include the version or commit, your operating system, and the steps to reproduce the problem. Never send passwords, tokens or network captures.

Only the latest code on `main` is supported until the first release.

## What SlothBar stores

| Data | Where | Contents |
|---|---|---|
| Settings | `settings.toml` | Your choices. No secrets |
| History | `history.db` | Bytes, measured time and peak speed per network adapter and minute, with the adapter's name |

Both files are in a [folder on your computer](README.md#settings-and-data). History is not deleted automatically yet. Adapters are identified by a digest of their name and hardware address, so the address itself is not stored. The digest is an identifier and not protection against someone who can guess the address.

Process names, processor use and memory use are held in memory and never saved. Command lines, file paths and network contents are not read.

## Connections

| Connection | Purpose | When |
|---|---|---|
| None | — | — |

Any future connection will be off until you turn it on, and will be listed here.

## Permissions

SlothBar runs as a normal user. It does not ask for administrator rights, install a driver or service, or place code in other programs.
