# Contributing to Regards

Thank you for helping. Please read this page before opening a pull request.

Found a security hole? Don't open an issue or a pull request: report it privately, as [SECURITY.md](SECURITY.md) explains.

## 1. Clean-room rules (mandatory)

Regards is an independent project. Its workflows are *inspired by* other email clients, but it contains none of their code ([ADR-0001](docs/adr/0001-clean-room-policy.md)).

- **Never copy** code, decompiled logic, assets, icons, sounds, CSS, UI text, translation files or identifier names from **Spark** (Spark Mail Limited / Readdle) or from **Alice** (`get-alice/alice`, AGPL-3.0), or from any other incompatibly licensed project. This includes close paraphrase and line-by-line translation.
- **Work from specifications:** our research documents, ADRs, open standards (RFCs) and provider documentation.
- **AI coding agents** working on this repository must not be given access to Spark's installation files or to the Alice source code.
- **Don't use other products' trademarks** in the product, UI or marketing.

Pull requests that break these rules are closed.

## 2. Sign your commits (DCO)

Every commit needs a `Signed-off-by:` line, certifying the [Developer Certificate of Origin](https://developercertificate.org/):

```sh
git commit -s -m "Describe the change"
```

By contributing, you agree that your contribution is licensed under **Apache-2.0 OR MIT**, the licence of this repository. Server components added later are AGPL-3.0-only and live in separate directories ([ADR-0004](docs/adr/0004-licensing-and-trademark.md)).

## 3. Code standards

Before you push, run what CI will run:

```sh
node scripts/check.mjs
```

It compares your branch with `main` and runs the checks of the CI jobs your files can change, with CI's commands; a change to the documents runs none. It also says when this computer cannot give CI's answer: a Rust older than the latest stable, which CI builds with (`rustup update stable`), or installed web packages that are not the lock file's (`npm ci`). `--all` runs every check, `--list` only says which would run.

What CI asks:

- `cargo fmt --all` (120 columns, see `rustfmt.toml`)
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`; new behaviour comes with tests
- `cargo deny check` (licences, advisories, sources); new dependencies must be permissively licensed (`deny.toml`)
- `unsafe` is denied workspace-wide. Platform code that needs it (for example Windows security descriptors) allows it per module, with a `SAFETY:` comment on every block.
- Windows, macOS and Linux are all first-class platforms ([ADR-0013](docs/adr/0013-cross-platform-support.md)); CI must pass on all three.

## 4. Decisions

Significant design changes need an Architecture Decision Record in [`docs/adr/`](docs/adr/README.md). Copy the template in the index and open it as `Proposed`.

## 5. Privacy

Regards collects no data and ships no third-party analytics ([ADR-0015](docs/adr/0015-privacy-telemetry-and-ai.md)). Never log message bodies, addresses or secrets.

## 6. The website

The public page in [`website/`](website/README.md) says what Regards does. Keep it true: a change to what it describes (a feature, what agents can do, the supported email providers, the platforms, the installers and how they are signed or updated, the price) changes the page in the same pull request, in English and in French.

## 7. Advisories

A known vulnerability in a dependency, or a version its authors withdrew (yanked), is not something a pull request causes: it appears on a given day, for everyone. So it is checked apart from the rest ([`advisories.yml`](.github/workflows/advisories.yml)):

- **every day on `main`.** A failure opens an issue with the label `advisories`; the issue closes by itself when the check passes again;
- **on a pull request that changes the dependencies** (`Cargo.lock`, `apps/desktop/package-lock.json`) or the policy (`deny.toml`), where it must pass like any other check.

Other pull requests are not held up by it, and need no update once the answer is on `main`.

One pull request answers the issue:

- **take the fixed version** (`cargo update -p <crate>`; for a web package, `npm audit fix`), when it was published at least two weeks ago;
- **or wait for it.** When the fix is younger than that, or there is none, and Regards is not exposed: add the advisory to `ignore` in `deny.toml`, with the reason Regards is not exposed and the day from which the fix can be taken. The entries already there show how.

The same check on your computer: `cargo deny check advisories`, and `npm audit --package-lock-only` in `apps/desktop`.

Fewer advisories reach `main` when the dependencies are kept up to date, because a fix often ships weeks before its advisory is published. Every Monday, Dependabot ([`dependabot.yml`](.github/dependabot.yml)) opens one pull request for the crates and one for the web packages, with their minor and patch releases; a major release comes in a pull request of its own. Once a month it opens one for the GitHub Actions. It waits two weeks before proposing a release, but not always for what comes with it: for the crates, Cargo can fill the lock file with releases of the day.

**Every version a pull request brings in must be two weeks old**, whoever opened it. The *Dependency age* job ([`check-dependency-age.mjs`](scripts/check-dependency-age.mjs)) looks up the publish date of each crate, web package and GitHub Action the pull request adds to `Cargo.lock`, `apps/desktop/package-lock.json` or the workflows, and names the newest version that is old enough. Take that one: `cargo update -p <name>@<version> --precise <older>`, `npm install <name>@<older>` in `apps/desktop`, or an older commit of the action. A security fix the maintainer agrees to take earlier goes in [`.github/dependency-age.json`](.github/dependency-age.json), with its reason and the day it was approved:

```json
{ "name": "rustls-webpki", "version": "0.103.16", "why": "fixes RUSTSEC-2026-0382", "approved": "2026-10-21" }
```

The same check on your computer: `node scripts/check-dependency-age.mjs`.
