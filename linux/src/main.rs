// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]

mod device;
mod operation;
mod staging;
mod windows;

use sha2::{Digest, Sha256, Sha512};
use std::env;
use std::ffi::OsString;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "Usage:
  rufus-linux gui
  rufus-linux [--json] list [--allow-fixed-usb]
  rufus-linux windows-image WINDOWS_ISO OUTPUT_IMG [--gpt] [--bios | --ntfs] [--relax-win11] [--oobe]
  rufus-linux windows-image WINDOWS_ISO OUTPUT_IMG --to-go INDEX SIZE_GiB
  rufus-linux persistence HYBRID_ISO OUTPUT_IMG SIZE_MiB [persistence|writable]
  rufus-linux download HTTPS_URL OUTPUT_ISO SHA256
  rufus-linux write IMAGE DEVICE (--dry-run | --erase) [--diskseq N]
  rufus-linux scan DEVICE [--diskseq N]
  rufus-linux capacity-test DEVICE --erase --diskseq N
  rufus-linux checksum IMAGE [--sha512]
  rufus-linux --help | --version

Use windows-image as a regular user to prepare a Windows UEFI disk image.
For write, select a whole removable USB disk and unmount all its partitions.

  --dry-run     Check the target and capacity without writing to the disk.
  --erase       Overwrite data on the selected disk and verify the result.
  --diskseq N   Require the disk sequence number shown by list.
  --allow-fixed-usb   Include USB SSDs. Put last, requires --diskseq for I/O.
  --json        Put first for JSON Lines diagnostics on write, scan and capacity-test.
  capacity-test destroys ALL data. scan only reads the device.";
const BUFFER_SIZE: usize = 1024 * 1024;

fn main() -> ExitCode {
    let mut args: Vec<_> = env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--json") {
        operation::JSON.store(true, std::sync::atomic::Ordering::Relaxed);
        args.remove(0);
    }
    if args.first().is_some_and(|a| a == "--cancel-stdin") {
        args.remove(0);
        operation::watch_stdin();
    }
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            operation::event("error", &format!("rufus-linux: {err}"));
            if err.kind() == io::ErrorKind::Interrupted {
                ExitCode::from(130)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WriteMode {
    DryRun,
    Erase,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn disk_options(mut args: &[OsString]) -> io::Result<(Option<u64>, bool)> {
    let fixed = args.last().is_some_and(|a| a == "--allow-fixed-usb");
    if fixed {
        args = &args[..args.len() - 1];
    }
    let seq = match args {
        [] if !fixed => None,
        [flag, value] if flag == "--diskseq" => Some(
            value
                .to_str()
                .and_then(|v| v.parse::<u64>().ok())
                .filter(|&n| n > 0)
                .ok_or_else(|| invalid("--diskseq requires a positive integer"))?,
        ),
        _ => return Err(invalid(USAGE)),
    };
    Ok((seq, fixed))
}

fn checksum<H>(path: &Path) -> io::Result<()>
where
    H: Default + Digest,
{
    let mut file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("expected a regular file"));
    }
    let mut hasher = H::new();
    let mut buffer = vec![0; BUFFER_SIZE];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        };
        hasher.update(&buffer[..n]);
    }
    let digest = hasher
        .finalize()
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect::<String>();
    println!("{digest}");
    Ok(())
}

fn run(args: &[OsString]) -> io::Result<()> {
    match args {
        [command] if command == "gui" => {
            let status = std::process::Command::new("python3")
                // Isolate sys.path on Python 3.10 as well as newer versions.
                .args(["-B", "-I", "-c", include_str!("gui.py")])
                .arg(env::current_exe()?)
                .status()?;
            if status.success() {
                Ok(())
            } else {
                Err(io::Error::other("GUI exited unsuccessfully"))
            }
        }
        [command] if command == "list" => device::list(false),
        [command, flag] if command == "list" && flag == "--allow-fixed-usb" => device::list(true),
        [command, image] if command == "checksum" => checksum::<Sha256>(Path::new(image)),
        [command, image, flag] if command == "checksum" && flag == "--sha512" => {
            checksum::<Sha512>(Path::new(image))
        }
        [command, disk, flags @ ..] if command == "scan" || command == "capacity-test" => {
            let (mode, options) = match flags {
                [erase, rest @ ..] if command == "capacity-test" && erase == "--erase" => {
                    (WriteMode::Erase, rest)
                }
                _ if command == "scan" => (WriteMode::DryRun, flags),
                _ => return Err(invalid(USAGE)),
            };
            let (seq, fixed) = disk_options(options)?;
            if mode == WriteMode::Erase && seq.is_none() {
                return Err(invalid(
                    "capacity-test destroys all data and requires --diskseq N",
                ));
            }
            operation::signals()?;
            let target = device::open_exclusive(Path::new(disk), mode, seq, fixed)?;
            operation::event("target", &target.description);
            operation::scan(target, mode)
        }
        [command] if command == "--help" || command == "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        [command] if command == "--version" || command == "-V" => {
            println!("rufus-linux {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [command, iso, output, options @ ..] if command == "windows-image" => {
            windows::build_image(Path::new(iso), Path::new(output), options)
        }
        [command, rest @ ..] if command == "persistence" || command == "download" => {
            windows::helper(command.to_str().unwrap_or_default(), rest)
        }
        [command, image, disk, flag, options @ ..] if command == "write" => {
            let mode = match flag.to_str() {
                Some("--dry-run") => WriteMode::DryRun,
                Some("--erase") => WriteMode::Erase,
                _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, USAGE)),
            };
            let (sequence, fixed) = disk_options(options)?;
            operation::signals()?;
            write_image(Path::new(image), Path::new(disk), mode, sequence, fixed)
        }
        _ => Err(io::Error::new(io::ErrorKind::InvalidInput, USAGE)),
    }
}

fn check_hybrid(image: &File, length: u64) -> io::Result<()> {
    use std::os::unix::fs::FileExt;
    if length < 17 * 2048 || length % 512 != 0 {
        return Err(invalid("truncated ISO"));
    }
    let mut mbr = [0; 512];
    image.read_exact_at(&mut mbr, 0)?;
    let mut signature = [0; 5];
    image.read_exact_at(&mut signature, 16 * 2048 + 1)?;
    if mbr[510..] != [0x55, 0xaa] || &signature != b"CD001" || mbr[446..510].iter().all(|&v| v == 0)
    {
        return Err(invalid(
            "expected a hybrid ISO with a disk partition table. Use windows-image for Windows media",
        ));
    }
    Ok(())
}

fn write_image(
    path: &Path,
    disk: &Path,
    mode: WriteMode,
    sequence: Option<u64>,
    fixed: bool,
) -> io::Result<()> {
    let image = OpenOptions::new()
        .read(true)
        .custom_flags(device::O_NONBLOCK)
        .open(path)
        .map_err(|err| {
            io::Error::new(err.kind(), format!("cannot open {}: {err}", path.display()))
        })?;
    let input = image.metadata()?;
    if !input.is_file() || input.len() == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the image must be a nonempty regular file",
        ));
    }

    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("iso"))
    {
        check_hybrid(&image, input.len())?;
    }
    let target = device::open_exclusive(disk, mode, sequence, fixed)?;
    operation::event(
        "target",
        &format!("{}\t{}", disk.display(), target.description),
    );
    transfer(image, input, target, mode)
}

fn transfer(
    mut image: File,
    input: Metadata,
    mut target: device::Target,
    mode: WriteMode,
) -> io::Result<()> {
    let length = input.len();
    let capacity = target.capacity;
    if length > capacity {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("image is {length} bytes but the disk only has {capacity} bytes"),
        ));
    }
    windows::check_sector_size(&image, length, target.sector_size)?;
    operation::preflight(&target)?;
    if mode == WriteMode::DryRun {
        operation::event(
            "complete",
            &format!("Dry run: {length} bytes fit on the selected disk. No data written."),
        );
        return Ok(());
    }

    if let Err(err) = operation::write_verify(&mut image, &mut target, length) {
        let flush = target.file.sync_all();
        operation::event(
            "incomplete",
            "Disk may contain a partial or unverified image. Do not boot it. Rewrite from the beginning.",
        );
        flush?;
        return Err(err);
    }
    let current = image.metadata()?;
    if (
        current.len(),
        current.mtime(),
        current.mtime_nsec(),
        current.ctime(),
        current.ctime_nsec(),
    ) != (
        length,
        input.mtime(),
        input.mtime_nsec(),
        input.ctime(),
        input.ctime_nsec(),
    ) {
        return Err(io::Error::other(
            "the input image changed during the operation",
        ));
    }
    operation::event("complete", &format!("Wrote and verified {length} bytes."));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requires_exactly_one_mode_and_valid_disk_sequence() {
        for flags in [
            "",
            "--erase --dry-run",
            "--dry-run --erase",
            "--erase --yes",
            "--erase --diskseq",
            "--erase --diskseq 0",
            "--dry-run --diskseq -1",
            "--erase --diskseq 18446744073709551616",
            "--diskseq 1",
        ] {
            let args = format!("write image disk {flags}");
            let args: Vec<_> = args.split_whitespace().map(OsString::from).collect();
            assert_eq!(
                run(&args).unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
                "{flags}"
            );
        }
    }

    #[test]
    fn dry_run_and_insufficient_capacity_leave_target_untouched() -> io::Result<()> {
        let work = staging::Staging::new(&env::temp_dir())?;
        let source = work.path().join("source");
        let disk = work.path().join("disk");
        std::fs::write(&source, b"image")?;
        std::fs::write(&disk, b"123456789")?;
        let simulate = |mode, capacity| {
            let image = File::open(&source)?;
            let input = image.metadata()?;
            let target = device::Target {
                file: OpenOptions::new()
                    .read(true)
                    .write(mode == WriteMode::Erase)
                    .open(&disk)?,
                capacity,
                sector_size: 512,
                description: String::new(),
            };
            transfer(image, input, target, mode)
        };
        simulate(WriteMode::DryRun, 9)?;
        for mode in [WriteMode::DryRun, WriteMode::Erase] {
            assert_eq!(
                simulate(mode, 4).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
        assert_eq!(std::fs::read(&disk)?, b"123456789");
        simulate(WriteMode::Erase, 9)?;
        assert_eq!(std::fs::read(disk)?, b"image6789");
        Ok(())
    }

    #[test]
    fn rejects_empty_images_and_regular_file_targets() -> io::Result<()> {
        let work = staging::Staging::new(&env::temp_dir())?;
        let source = work.path().join("source");
        let disk = work.path().join("disk");
        std::fs::write(&source, b"")?;
        std::fs::write(&disk, b"unchanged")?;
        let error = write_image(&source, &disk, WriteMode::Erase, None, false).unwrap_err();
        assert!(error.to_string().contains("nonempty"));
        std::fs::write(&source, b"image")?;
        for mode in [WriteMode::DryRun, WriteMode::Erase] {
            let error = write_image(&source, &disk, mode, Some(27), false).unwrap_err();
            assert!(error.to_string().contains("block device"));
        }
        assert_eq!(std::fs::read(disk)?, b"unchanged");
        Ok(())
    }
}
