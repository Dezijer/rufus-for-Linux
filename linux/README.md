# Rufus Linux CLI

[Overview](../README.md) · [Русская инструкция](../README.ru.md) · [Testing](../CONTRIBUTING.md#local-checks)

This experimental CLI runs on Linux 5.15 or newer on x86-64 and AArch64.
Build it with Rust 1.85 or newer, Cargo and a system linker. The executable
has no Cargo dependencies. All examples start in the repository root.

```sh
cargo build --manifest-path linux/Cargo.toml --release --locked
linux/target/release/rufus-linux --help
linux/target/release/rufus-linux --version
```

## Write an image

Use a raw disk image or a hybrid ISO intended for direct USB writing. For a
Windows ISO, [build an installer image](#windows-installer-usb-uefi) first.

1. Back up the USB drive. Check its model, capacity and path using both commands.

   ```sh
   linux/target/release/rufus-linux list
   lsblk -o PATH,TYPE,SIZE,MODEL,TRAN,RM,RO,MOUNTPOINTS
   ```

2. Unmount all partitions of your USB drive. Replace `/dev/sdX` with the
   **whole disk** and `27` with the `diskseq` value from `list`. Substitute
   your image path for `image.img`. Check the target without writing.

   ```sh
   sudo linux/target/release/rufus-linux write image.img /dev/sdX --dry-run --diskseq 27
   ```

   The dry run opens the device read-only and requests an exclusive claim.
   It checks the image type and length, disk eligibility, identity and
   capacity. It cannot confirm write access, media health or bootability.
   The optional `--diskseq` check protects against a path being reused for
   another disk during this boot. Check `list` again after any reconnect or reboot.

3. **The next command destroys existing data on the selected disk.**
   Check the target again and keep the same sequence value.

   ```sh
   sudo linux/target/release/rufus-linux write image.img /dev/sdX --erase --diskseq 27
   ```

4. Wait for verification to finish, then reconnect the USB drive so Linux
   rereads the partition table. Test booting on the intended computer.

The writer flushes the disk and compares the written range byte for byte.
Linux may serve the readback from its cache. Data beyond the end of the
image remains untouched, so this command cannot securely erase a disk.
Always check the image publisher's checksum before writing.

## Windows installer USB (UEFI)

Use an official Windows x64 or ARM64 ISO. Install [7-Zip](https://www.7-zip.org/)
(`7z` or `7zz`) and mtools. Splitting large WIMs also requires `wimlib-imagex`.
On Debian 13, run `sudo apt install 7zip mtools wimtools`.

Build as your regular user. Choose a new output filename on a filesystem
that supports hard links, such as ext4. Leave room for extracted files, the
output image and temporary WIM parts.

```sh
linux/target/release/rufus-linux windows-image Windows.iso windows-usb.img
```

Then [write the image](#write-an-image) using `windows-usb.img` and a disk
with **512-byte logical sectors**. The CLI detects the exact layout it
generates and refuses to write that layout to a disk with a different sector
size. For other raw images check sector compatibility with the image publisher.

The builder creates an MBR with a FAT32 primary partition. It accepts
`sources/install.wim`, `install.esd` or a split set beginning with `install.swm`.
It checks split part numbers, counts and set identifiers. It splits an
oversized `install.wim` into `install*.swm` files. Other individual files
larger than the FAT32 limit stop the build.

The destination computer needs UEFI and support for the ISO's architecture
and bootloader. Legacy BIOS and Windows To Go are unsupported.

[Microsoft's Windows installation USB instructions](https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/install-windows-from-a-usb-flash-drive)

## Troubleshooting

| Message | What to check |
| --- | --- |
| No writable removable USB disks found | Check `lsblk` for USB transport, `RM=1` and `RO=0`. Some USB devices identify as fixed disks. |
| Cannot claim the disk | Check permissions, unmount its partitions and close applications using the disk. |
| Disk sequence changed | Stop and identify the disk again. Its device path may have been reassigned. |
| Output already exists | Pick a new output path. Existing files and symbolic links are preserved. |
| Verification failed | Treat the copy as unreliable. Check the image checksum and the drive before retrying. |

## Porting notes

The upstream Rufus maintainer identified the Win32 interface, formatting APIs,
Windows To Go boot configuration, VHD and ReFS as major porting costs.
This CLI uses Linux block-device operations and builds Windows installer media
using the installer ISO's existing bootloader and boot configuration. Windows
To Go would additionally need to apply the Windows image and configure its
own boot files and BCD store.

[Upstream FAQ](https://github.com/pbatard/rufus/wiki/FAQ#do-you-plan-to-port-rufus-to-linuxmac-ossome-other-os) ·
[Maintainer's porting discussion](https://github.com/pbatard/rufus/issues/679#issuecomment-172692258)
