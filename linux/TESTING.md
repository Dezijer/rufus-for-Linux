# Preview validation

## Automated tests

Run the commands in [Contributing](../CONTRIBUTING.md). The
[Linux workflow](../.github/workflows/linux.yml) runs Rust and Python tests
and a headless Tk check on x86-64 and ARM64. Its x86-64 job boots Linux
under QEMU with two file-backed USB disks. It checks exclusive access,
sequence changes, fixed-disk opt-in, the read-only scan, a full capacity
test, cancellation, GPT cleanup and independent host comparison.

## Windows boot checks

The preview was tested in QEMU x86-64 with Windows Server 2022 Evaluation
from the [Microsoft Evaluation Center](https://www.microsoft.com/en-us/evalcenter/download-windows-server-2022).
The original 5,044,094,976-byte ISO had SHA-256
`3e4fa6d8507b554856fc9ca6079cc402df11a8b79344871669f0251535255325`.

| Source | Firmware | Observed |
| --- | --- | --- |
| Original Microsoft ISO as optical media | OVMF | Setup language screen |
| MBR FAT32 USB built with `--bios` | SeaBIOS and OVMF | Setup language screen |
| GPT UEFI:NTFS USB built with `--gpt --ntfs` | OVMF | Setup language screen |

The USB fixtures used the original bootloader, Setup and boot.wim with a small
test WIM replacing install.wim due to workspace limits. These tests establish
startup only. The portable layout was exercised with a synthetic WIM. Full
installation, portable Windows finalization, Windows 11 options, persistent
live sessions and physical media remain unverified.

## Hardware checklist for a disposable drive

1. Record the OS, kernel, controller, model, capacity, sector size and firmware.
   Back up all data. Disconnect unrelated external drives.
2. Check listing, mount refusal and dry run. Reconnect, then verify that the
   previous disk sequence is refused. Never reuse a stale sequence.
3. Only on a drive approved for erasure, compare written bytes after power
   cycling and test interrupted writes, capacity and read errors.
4. Boot the intended PC. Record the selected mode and result separately for
   BIOS, UEFI and Secure Boot. Use an isolated test PC for any installation.
