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

For the full suite install `genisoimage mtools wimtools python3-pycdlib
python3-tk xauth xvfb fdisk ntfs-3g e2fsprogs` (Debian 13). Use Python 3.11+.
From `linux/`, run the following as a regular user.

```sh
cargo test --locked -- --include-ignored
python3 tests/media_test.py
xvfb-run -a python3 tests/desktop.py
```

[QEMU checks](linux/TESTING.md) use temporary file-backed devices.
See the [workflow](.github/workflows/linux.yml) for the guest prerequisites.
Use a readable kernel and matching modules. Never run the guest init script on the host.

## Release packages

From `linux/`, install the two musl targets and build the static binaries.

```sh
rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
cargo build --locked --release --target x86_64-unknown-linux-musl --target aarch64-unknown-linux-musl
packaging/build
tests/packages
```

The package builder uses dpkg-deb, rpmbuild, squashfs-tools, tar and curl.
It checks pinned SHA-256 values for the AppImage runtimes before packaging.
Use a local `RUNTIME_DIR` containing both runtime files for an offline build.
Testing also uses rpm2cpio, cpio, rpmkeys and qemu-user. Check `target/dist/`
before publishing a preview. The generated PKGBUILD refers to the tagged
archives, so its checksums change with every rebuild.

## Reporting a problem

If the **Issues** tab is available here, use the Linux issue template.
Include your distribution, `uname -srmo`, `rufus-linux --version`, the
command, the error text, and what you expected. Remove private paths and
device identifiers. Never repeat a destructive write just to produce a log.

Linux reports belong with this fork. The original project's
[FAQ](https://github.com/pbatard/rufus/wiki/FAQ) covers its Windows program.
For a sensitive report, follow [SECURITY.md](SECURITY.md).
