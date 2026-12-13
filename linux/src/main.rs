// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]

mod device;
mod staging;
mod windows;

use std::env;
use std::ffi::OsString;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "Usage:
  rufus-linux list
  rufus-linux windows-image WINDOWS_ISO OUTPUT_IMG
  rufus-linux write IMAGE DEVICE (--dry-run | --erase) [--diskseq N]
  rufus-linux --help | --version

Use windows-image as a regular user to prepare a Windows UEFI disk image.
For write, select a whole removable USB disk and unmount all its partitions.

  --dry-run     Check the target and capacity without writing to the disk.
  --erase       Overwrite data on the selected disk and verify the result.
  --diskseq N   Require the disk sequence number shown by list.";
const BUFFER_SIZE: usize = 1024 * 1024;

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("rufus-linux: {err}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WriteMode {
    DryRun,
    Erase,
}

fn run(args: &[OsString]) -> io::Result<()> {
    match args {
        [command] if command == "list" => device::list(),
        [command] if command == "--help" || command == "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        [command] if command == "--version" || command == "-V" => {
            println!("rufus-linux {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [command, iso, output] if command == "windows-image" => {
            windows::build_image(Path::new(iso), Path::new(output))
        }
        [command, image, disk, flag, options @ ..] if command == "write" => {
            let mode = match flag.to_str() {
                Some("--dry-run") => WriteMode::DryRun,
                Some("--erase") => WriteMode::Erase,
                _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, USAGE)),
            };
            let sequence = match options {
                [] => None,
                [option, value] if option == "--diskseq" => Some(
                    value
                        .to_str()
                        .and_then(|s| s.parse::<u64>().ok())
                        .filter(|&n| n > 0)
                        .ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidInput,
                                "--diskseq requires a positive integer",
                            )
                        })?,
                ),
                _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, USAGE)),
            };
            write_image(Path::new(image), Path::new(disk), mode, sequence)
        }
        _ => Err(io::Error::new(io::ErrorKind::InvalidInput, USAGE)),
    }
}

fn write_image(path: &Path, disk: &Path, mode: WriteMode, sequence: Option<u64>) -> io::Result<()> {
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

    let target = device::open_exclusive(disk, mode, sequence)?;
    eprintln!("Target: {}\t{}", disk.display(), target.description);
    transfer(image, input, target, mode)
}

fn transfer(
    mut image: File,
    input: Metadata,
    target: device::Target,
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
    if mode == WriteMode::DryRun {
        println!("Dry run: {length} bytes fit on the selected disk. No data written.");
        return Ok(());
    }

    let mut disk = target.file;
    eprintln!("Writing {length} bytes...");
    copy_image(&mut image, &mut disk, length)?;
    disk.sync_all()?;

    eprintln!("Verifying {length} bytes...");
    verify_image(&mut image, &mut disk, length)?;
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
    println!("Wrote and verified {length} bytes.");
    Ok(())
}

fn copy_image(image: &mut impl Read, disk: &mut impl Write, length: u64) -> io::Result<()> {
    let copied = io::copy(&mut image.take(length), disk)?;
    if copied != length {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the input image ended before all bytes could be written",
        ));
    }
    Ok(())
}

fn verify_image(
    image: &mut (impl Read + Seek),
    disk: &mut (impl Read + Seek),
    length: u64,
) -> io::Result<()> {
    image.seek(SeekFrom::Start(0))?;
    disk.seek(SeekFrom::Start(0))?;
    let mut expected = vec![0; BUFFER_SIZE];
    let mut actual = vec![0; BUFFER_SIZE];
    let mut offset = 0;
    while offset < length {
        let size = (length - offset).min(BUFFER_SIZE as u64) as usize;
        image.read_exact(&mut expected[..size])?;
        disk.read_exact(&mut actual[..size])?;
        if let Some(index) = expected[..size]
            .iter()
            .zip(&actual[..size])
            .position(|(expected, actual)| expected != actual)
        {
            return Err(io::Error::other(format!(
                "verification failed at byte {}",
                offset + index as u64
            )));
        }
        offset += size as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn copies_and_verifies_the_image_without_touching_trailing_bytes() {
        let mut image = Cursor::new(vec![0xa5; BUFFER_SIZE + 17]);
        let mut disk = Cursor::new(vec![0x5a; BUFFER_SIZE + 18]);
        let length = image.get_ref().len() as u64;
        copy_image(&mut image, &mut disk, length).unwrap();
        verify_image(&mut image, &mut disk, length).unwrap();
        assert_eq!(disk.into_inner()[length as usize], 0x5a);
    }

    #[test]
    fn rejects_a_short_source() {
        let error = copy_image(&mut &b"x"[..], &mut Vec::new(), 2).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn reports_corruption_in_the_last_chunk() {
        let mut image = Cursor::new(vec![0; BUFFER_SIZE + 1]);
        let mut disk = image.clone();
        disk.get_mut()[BUFFER_SIZE] = 1;
        let error = verify_image(&mut image, &mut disk, BUFFER_SIZE as u64 + 1).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("verification failed at byte {BUFFER_SIZE}")
        );
    }

    #[test]
    fn rejects_a_truncated_readback() {
        let mut image = Cursor::new(b"abc");
        let mut disk = Cursor::new(b"ab");
        let error = verify_image(&mut image, &mut disk, 3).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }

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
        let error = write_image(&source, &disk, WriteMode::Erase, None).unwrap_err();
        assert!(error.to_string().contains("nonempty"));
        std::fs::write(&source, b"image")?;
        for mode in [WriteMode::DryRun, WriteMode::Erase] {
            let error = write_image(&source, &disk, mode, Some(27)).unwrap_err();
            assert!(error.to_string().contains("block device"));
        }
        assert_eq!(std::fs::read(disk)?, b"unchanged");
        Ok(())
    }
}
