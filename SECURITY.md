# Security

Regards holds people's mail and the passwords to their accounts, so a hole in it matters. Thank you for looking.

## Reporting a vulnerability

**Please don't open a public issue.** Report it privately on GitHub, under the repository's **Security** tab › **Report a vulnerability** ([direct link](https://github.com/lucienPochon/regards/security/advisories/new)). Only the maintainers see the report.

We answer in the report itself. If you want, we work on the fix together in a private fork. The advisory is published with the release that fixes it, and names you unless you'd rather not be named.

A useful report says:

- **the version:** Settings › Support, or `regards --version`;
- **the system:** Windows, macOS or Linux, and which version;
- **what an attacker needs:** a mail they send, a link the person clicks, a program already running on the same computer, …;
- **how to reproduce it.** The diagnostics file from Settings › Support helps too. It holds the versions, the service's state and its log, but no mail, addresses, passwords or tokens.

## Supported versions

Only the latest release gets fixes. A fix reaches people as a new release, which Regards can install itself (Settings › Support).

## What we most want to hear about

- **A received mail that does more than show itself:** runs a script, loads remote content the person didn't allow, or reaches the computer's files or the daemon.
- **Another user or program on the computer talking to the daemon.** Only the current user's own clients should reach it, and the desktop app has more rights than the CLI or an agent ([ADR-0006](docs/adr/0006-local-ipc-and-security.md)).
- **Passwords or tokens** leaving the system's credential store, or showing in a log or a diagnostics file.
- **Updates and downloads:** a file Regards would install as an update without the project's update key having signed it, or an installer that the Release workflow didn't build.

## Checking a download

Every installer and package from 0.4.0 on comes with a build attestation: a signed statement, kept by GitHub, that this repository's Release workflow built it from the release's tag. With the [GitHub CLI](https://cli.github.com):

```
gh attestation verify Regards_0.5.0_x64-setup.exe --repo lucienPochon/regards
```

It fails for a file that was changed, or built anywhere else ([docs/releasing.md](docs/releasing.md#checking-where-a-download-was-built)).
