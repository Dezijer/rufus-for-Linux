# Rufus for Linux 0.2.0 Preview

[Русская инструкция](../README.ru.md) · [Release files](https://github.com/Dezijer/rufus-for-Linux-/releases/tag/linux-v0.2.0) · [Test coverage](TESTING.md)

## Install

Linux 5.15 or newer, x86-64 or ARM64. Use the DEB or RPM package for a
desktop launcher and Polkit policy. Authenticate disk access through your
desktop's Polkit agent. Run the GUI and image preparation as a regular user.

| Feature | Runtime dependencies |
| --- | --- |
| Raw writes, drive tests, checksums | The static release executable |
| Desktop | Python 3.11+, Tk and pkexec for disk access |
| Windows ISO | Python 3.11+, pycdlib, mtools, wimlib for WIM splitting |
| GPT, NTFS, portable Windows | sfdisk, mkntfs, ntfscp and wimlib-imagex |
| Persistent Linux image | Python 3.11+ and mkfs.ext4 |
| Download | Python 3.11+, CA certificates and a trusted SHA-256 |

On Debian 13 the additional packages are `python3-tk pkexec python3-pycdlib
mtools wimtools fdisk ntfs-3g e2fsprogs bubblewrap ca-certificates`.
The AppImage includes the executable and desktop resources. Python, Tk and
the external media tools come from the host. For FUSE restrictions use
`./rufus-linux-0.2.0-x86_64.AppImage --appimage-extract-and-run gui`
or the native package. The archive contains `usr/bin/rufus-linux`.
The Arch release includes a PKGBUILD for local review and `makepkg -si`.

Build from the **whole repository** with Rust 1.85+ and a linker. The
builder reuses the project's existing boot records and UEFI:NTFS driver.

```sh
cargo build --manifest-path linux/Cargo.toml --release --locked
export PATH="$PWD/linux/target/release:$PATH"
rufus-linux gui
```

The remaining examples assume an installed binary. For a local build,
use the full path to the executable in commands requiring sudo.

## Write an image

Back up the selected disk. Check the device model and size against the
physical drive. Unmount **all** its partitions. Replace `/dev/sdX` with
the whole disk, `27` with its current disk sequence and `image.img`
with a disk image or hybrid ISO intended for direct writing.

```sh
rufus-linux list
lsblk -o PATH,TYPE,SIZE,MODEL,TRAN,RM,RO,MOUNTPOINTS
sudo rufus-linux write image.img /dev/sdX --dry-run --diskseq 27
```

Dry run opens the target read-only, acquires an exclusive claim, checks
capacity and probes direct I/O at both ends. It cannot guarantee write
access. The CLI checks ISO 9660 and MBR markers for files named `.iso`.
Use `windows-image` first for Microsoft installation ISOs.

**This next command destroys existing data.** Recheck the disk and sequence.

```sh
sudo rufus-linux write image.img /dev/sdX --erase --diskseq 27
```

Use `list --allow-fixed-usb` to include external USB SSDs and append
`--allow-fixed-usb` **after** `--diskseq N` for their disk operations.
Only whole USB disks qualify. Check the sequence again after a reconnect
or reboot. Internal disks are excluded.

The tool syncs the disk and compares bytes using aligned Linux `O_DIRECT`
reads. It refuses unsupported direct I/O. Hardware caches can still affect
readback. A write clears stale `EFI PART` signatures at the second and last
logical sectors outside the image. Other trailing data remains, including
unreferenced partition entries. This is not a secure erase. A GPT image
keeps its original geometry on a larger drive. Tools may offer to relocate
its backup header when expanding it.

Use Ctrl+C or **Остановить** to stop a write at a chunk boundary. Wait for
the disk to sync. An interrupted drive may be unbootable. Start again from
the beginning. Reconnect after completion to refresh the partition table.

## Windows installer USB (UEFI)

Use an official x64 or ARM64 ISO and a new output path on a filesystem
supporting hard links. Use a 512-byte logical-sector drive. Choose one
of the following examples and [write the output](#write-an-image).

```sh
rufus-linux windows-image Windows.iso fat32.img
rufus-linux windows-image Windows.iso gpt.img --gpt
rufus-linux windows-image Windows.iso ntfs.img --ntfs --gpt
rufus-linux windows-image Windows.iso legacy.img --bios
```

- FAT32 defaults to MBR. Large `install.wim` files are split into SWM
  parts. Other files above the FAT32 limit require NTFS.
- `--ntfs` creates an NTFS data partition and a separate UEFI:NTFS boot
  partition. Firmware support and certificate trust vary.
- `--bios` installs the x64 BOOTMGR boot records and requires an ISO with
  BIOS files. It cannot be combined with GPT or NTFS.
- `--relax-win11` adds Windows PE setup options for TPM, Secure Boot and
  RAM checks. `--oobe` requests reduced setup prompts for wireless setup
  and privacy options. Both are optional. An existing Autounattend.xml is
  preserved by refusing the conflict. Microsoft can change or ignore these
  settings. Unsupported PCs may have compatibility and update limitations.

The builder checks UDF or Joliet entries, names, resource limits, free space,
required file signatures and split WIM membership. It creates files exclusively
inside a private directory. With usable unprivileged namespaces and bubblewrap,
the extraction helper runs without networking in a separate mount namespace.
Otherwise it announces the fallback to a bounded, unprivileged Python reader.
Use trusted media. These checks cannot authenticate an ISO or prove bootability.

### Experimental portable Windows

```sh
rufus-linux windows-image Windows.iso portable.img --to-go 1 64
```

The numbers select the WIM/ESD index and total GiB. This experimental
Windows To Go workflow targets x64 UEFI. Use a compatible licensed image.
Allow over twice the requested size in free workspace plus extracted files.
It applies the selected Windows image to NTFS and adds a FAT32 WinPE volume.

**A manual Windows step is required.** After writing and booting the USB,
at Windows Setup press Shift+F10. Find the `WINPE` volume with `diskpart`,
`list volume`, then `exit`. Run its `Finalize.cmd` using the actual drive
letter. It looks for the unique deployment marker, applies the offline SAN
policy and invokes Microsoft BCDBoot. Stop if the correct volume cannot
be identified. Reboot only after successful completion. This handoff has
not been validated on a real installation.

## Linux persistence

```sh
rufus-linux persistence debian-live.iso live.img 4096 persistence
rufus-linux persistence ubuntu-live.iso ubuntu.img 4096 writable
```

The size is in MiB. A free MBR partition slot and a compatible live system
are required. The new ext4 filesystem is unencrypted. Debian receives a
`persistence.conf` with `/ union`. Select or add the distribution's persistence
boot option (`persistence` for Debian, `persistent` for Ubuntu). GPT hybrid
images are rejected. Boot menu configuration is left intact.

## Diagnostics and logs

```sh
sudo rufus-linux --json scan /dev/sdX --diskseq 27 2>scan.jsonl
```

A scan reads every block and stops at the first I/O error. To detect false
capacity, **the following command overwrites the entire disk** with
address-dependent patterns before reading them back. It destroys all
partitions. A mismatch can also indicate faulty media.

```sh
sudo rufus-linux capacity-test /dev/sdX --erase --diskseq 27
```

Place `--json` before a disk command for JSON Lines on stderr. Progress
includes phase, byte count, total, bytes per second and ETA in seconds.
`--json list` reports one device per line on stdout. Logs are saved only
when explicitly redirected.

## Checksums and downloads

```sh
rufus-linux checksum image.iso
rufus-linux checksum image.iso --sha512
rufus-linux download "$OFFICIAL_HTTPS_URL" verified.iso "$PUBLISHER_SHA256"
```

Supply a direct HTTPS URL and independently obtained SHA-256. The downloader
checks each redirect against Microsoft, Ubuntu, Debian, Fedora and Arch
domains. It requires a declared length, checks available space, and publishes
the new output file only when the digest matches. External mirrors and
download portals requiring a browser may not work. No third-party ISO is bundled.
