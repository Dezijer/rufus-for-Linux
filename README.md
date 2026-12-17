# Rufus for Linux

[Download 0.2.1 Preview](https://github.com/Dezijer/rufus-for-Linux/releases/tag/linux-v0.2.1) · [Русская инструкция](README.ru.md) · [Linux guide](linux/README.md) · [Contributing](CONTRIBUTING.md)

Write bootable USB media from Linux using a desktop app or the command line.
This community fork of [Rufus](https://github.com/pbatard/rufus) targets x86-64
and ARM64. The Linux app is experimental. The desktop defaults to English and uses Russian on Russian locales. The CLI is in English.

![Linux desktop showing Windows boot options and the destination image picker](linux/docs/desktop.png)

| Task | Where to start |
| --- | --- |
| Write a raw disk image or hybrid ISO | Choose the USB device, run a dry run, then confirm the write. |
| Prepare a Windows installer | Choose FAT32 or UEFI:NTFS, MBR or GPT. Legacy BIOS uses MBR and FAT32. |
| Use an external USB SSD | Explicitly opt in and confirm the disk sequence. Fixed drives are hidden by default. |
| Check a drive | Scan for read errors or perform a destructive full-capacity comparison. |
| Keep files across Linux live sessions | Append ext4 storage to a compatible MBR hybrid image. |
| Verify an ISO | Calculate SHA-256 or SHA-512. Verified downloads are available from the CLI. |

**Writing or testing capacity destroys data on the selected disk.** Back up
the drive first. Unmount every partition and check the model, size and path.
A read-only scan and dry run are available before writing.

## Get started

[Download the preview](https://github.com/Dezijer/rufus-for-Linux/releases/tag/linux-v0.2.1)
for your architecture. The AppImage includes Python and Tk; it still needs
a compatible Linux graphical session and system tools for optional media operations.
Native packages include the desktop launcher and Polkit policy. For example, after downloading the x86-64 Debian package, run

```sh
sudo apt install ./rufus-linux_0.2.1_amd64.deb
rufus-linux gui
```

To build from this repository, use Rust 1.85 or newer and a system linker.

```sh
cargo build --manifest-path linux/Cargo.toml --release --locked
linux/target/release/rufus-linux list
```

See [dependencies and examples](linux/README.md) for image preparation,
portable Windows deployment and the exact limits of verification.
[Testing notes](linux/TESTING.md) distinguish synthetic media, virtual USB
devices and checks that still require hardware.

For the original Windows application, see the [upstream project](https://github.com/pbatard/rufus).
[License](LICENSE.txt) · [Security policy](SECURITY.md)
