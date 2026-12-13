# Contributing to Rufus for Linux

Target `master` in **[Dezijer/rufus-for-Linux-](https://github.com/Dezijer/rufus-for-Linux-)**
when opening a Linux pull request. GitHub may suggest the original Windows
repository as the base for a fork. Check the owner before submitting.

The CLI lives in [linux/](linux/). Keep changes focused and include a
regression test for a bug fix. Describe what you actually tested and list
any hardware or firmware checks still needed.

## Local checks

Run these commands from the repository root with stable Rust, rustfmt and
Clippy. The minimum Rust version is 1.85.

```sh
cd linux
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --release --locked
```

For the full suite, install `7zip`, `genisoimage`, `mtools` and `wimtools`
(package names on Debian 13). From the same `linux/` directory run
`cargo test --locked -- --include-ignored`. The tests use temporary files,
synthetic ISO and WIM data, and simulated device attributes. No USB disk
or administrator access is needed. See the [Linux workflow](.github/workflows/linux.yml)
for the checks on x86-64 and ARM64.

## Reporting a problem

If the **Issues** tab is available here, use the Linux issue template.
Include your distribution, `uname -srmo`, `rufus-linux --version`, the
command, the error text, and what you expected. Remove private paths and
device identifiers. Never repeat a destructive write just to produce a log.

Linux reports belong with this fork. The original project's
[FAQ](https://github.com/pbatard/rufus/wiki/FAQ) covers its Windows program.
For a sensitive report, follow [SECURITY.md](SECURITY.md).
