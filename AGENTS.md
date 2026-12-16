# Project guidance for agents

Jarvis is a public repository. Keep real household IP addresses, private
hostnames and URLs, passwords, API keys, tokens, private keys, provider
credentials, and household data out of Git. This applies to source,
documentation, examples, tests, generated files, and commit messages.

Store deployment settings in ignored local configuration such as `deploy/.env`
or a private secret store. Use placeholders and synthetic fixtures in tracked
files. Before committing or pushing, review the staged changes and every
outgoing commit for sensitive values.

## Installation stays automatic

`INSTALL.md` and the install scripts are how people and agents install Jarvis
Desktop. Any change to setup must update, in the same change: `INSTALL.md`,
`scripts/install-desktop-windows.ps1`, `scripts/install-desktop-macos.sh`,
`jarvis-setup` (`assistant/app/src-tauri/src/bin/jarvis-setup.rs`) and its smoke
test (`jarvis-setup check`). Setup includes dependencies, config keys, the data
folder layout, services, models, OpenCode registration and permissions. Run the
doctor script (`scripts/doctor-desktop-windows.ps1` or
`scripts/doctor-desktop-macos.sh`) to test it.

## Versions, changelog and updates

To update an installed copy ("update Jarvis"), follow `UPDATING.md`.

The user decides when a new version starts; never change the version on your own.
The current version is the first section of `CHANGELOG.md` and the `version` in
`assistant/app/package.json`, `assistant/app/src-tauri/Cargo.toml` and
`assistant/app/src-tauri/tauri.conf.json` (keep the three, and the lock files,
the same). When the user starts a new version, update those files and add a new
section to `CHANGELOG.md` and to "Steps for each version" in `UPDATING.md`.

Every change a user would notice, or that changes setup, adds a line to the
current version's section of `CHANGELOG.md` in the same change. When applying a
change to an installed copy takes more than re-running the install script (a
manual step, a migration, something to tell the user), add it to that version's
section in `UPDATING.md`. Never create or push Git tags for versions.
