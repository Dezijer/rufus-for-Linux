# Rufus for Linux

[Русская инструкция](README.ru.md) · [Linux guide](linux/README.md) · [Contributing](CONTRIBUTING.md) · [GPL v3](LICENSE.txt)

Create bootable USB drives from a Linux terminal. This community fork of
[Rufus](https://github.com/pbatard/rufus) adds an **experimental Rust CLI**
for x86-64 and ARM64. The original Windows application is still in this
repository. Its graphical interface and Windows-specific features are separate
from the Linux CLI.

| Starting point | What to do |
| --- | --- |
| A raw disk image or a hybrid ISO | Use `write` to copy it to a removable USB disk and verify the written bytes. |
| A Windows x64 or ARM64 ISO | Run `windows-image` to build a FAT32 UEFI installer, then write the resulting `.img`. |
| Unsure which drive to use | Run `list` and check the model, capacity and disk sequence. Use `--dry-run` before writing. |

## Build and list drives

You need Linux 5.15 or newer, Rust 1.85 or newer, Cargo and a system linker.
There are no third-party Rust dependencies. Build as your regular user.

```sh
git clone https://github.com/Dezijer/rufus-for-Linux-.git
cd rufus-for-Linux-
cargo build --manifest-path linux/Cargo.toml --release --locked
linux/target/release/rufus-linux list
```

## Check before writing

Back up the USB drive and unmount its partitions. Replace `image.img` with
your image, `/dev/sdX` with the whole USB disk and `27` with its current
`diskseq` from `list`. The following command opens the disk read-only.

```sh
sudo linux/target/release/rufus-linux write image.img /dev/sdX --dry-run --diskseq 27
```

**Writing destroys existing data on the selected disk.** Check the target
again before using `--erase`. See the [full write procedure](linux/README.md#write-an-image)
and [Windows installer instructions](linux/README.md#windows-installer-usb-uefi)
for the next steps. A successful comparison checks the copied bytes only.
Bootability depends on the image and the target computer.

## Project scope

- The [Linux code](linux/src) targets writable, removable USB disks. It skips internal drives and USB disks that report themselves as fixed.
- Windows installer creation supports UEFI with 512-byte logical sectors. Legacy BIOS installation media and Windows To Go are outside the Linux CLI's scope.
- For the original Windows program, see the [upstream build instructions](https://github.com/pbatard/rufus#compilation) and [official Rufus website](https://rufus.ie/).

Linux changes and reports belong in [this fork](https://github.com/Dezijer/rufus-for-Linux-).
See [how to test and contribute](CONTRIBUTING.md) and the [security policy](SECURITY.md).
