// SPDX-License-Identifier: GPL-3.0-or-later

use crate::staging::Staging;
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SECTOR_BYTES: u64 = 512;
const START_SECTOR: u32 = 2048;
const CLUSTER_SECTORS: u64 = 8;
const CLUSTER_BYTES: u64 = SECTOR_BYTES * CLUSTER_SECTORS;
const MAX_FAT_FILE: u64 = u32::MAX as u64;
const MIB: u64 = 1024 * 1024;

fn media(action: &str) -> Command {
    let mut cmd = Command::new("python3");
    cmd.args(["-B", "-P", "-c", include_str!("media.py"), action]);
    cmd
}

pub fn helper(action: &str, args: &[OsString]) -> io::Result<()> {
    let mut cmd = media(action);
    cmd.args(args);
    run(cmd)
}

pub fn build_image(iso: &Path, output: &Path, flags: &[OsString]) -> io::Result<()> {
    let has = |name: &str| flags.iter().any(|f| f == name);
    let portable = matches!(flags,[option,_,_] if option=="--to-go");
    if !portable
        && (flags.iter().any(|arg| {
            !matches!(
                arg.to_str(),
                Some("--gpt" | "--ntfs" | "--bios" | "--oobe" | "--relax-win11")
            )
        }) || has("--bios") && (has("--gpt") || has("--ntfs")))
    {
        return Err(invalid(
            "invalid Windows options. Legacy BIOS requires MBR and FAT32",
        ));
    }
    let ntfs = has("--ntfs");
    let iso = iso.canonicalize().map_err(|err| {
        io::Error::new(
            err.kind(),
            format!("cannot locate {}: {err}", iso.display()),
        )
    })?;
    let metadata = iso.metadata()?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(invalid("the input ISO must be a nonempty regular file"));
    }
    let name = output
        .file_name()
        .ok_or_else(|| invalid("output needs a filename"))?;
    let parent = output.parent().filter(|path| !path.as_os_str().is_empty());
    let parent = parent.unwrap_or(Path::new(".")).canonicalize()?;
    let output = parent.join(name);
    match output.symlink_metadata() {
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "output already exists",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let staging = Staging::new(&parent)?;
    let files = staging.path().join("files");
    fs::create_dir(&files)?;

    eprintln!("Validating and extracting Windows ISO...");
    let mut unpack = media("extract");
    unpack.current_dir(staging.path()).arg(&iso).args(flags);
    run(unpack)?;

    // Reject symbolic links and case-insensitive naming collisions before giving
    // paths to wimlib or mtools.
    allocated_bytes(&files, false)?;
    let efi = child(&files, "efi")?;
    let boot = child(&efi, "boot")?;
    let loaders = ["bootx64.efi", "bootaa64.efi"];
    if !loaders.iter().any(|name| {
        file_named(&boot, name)
            .and_then(|p| check_magic(&p, b"MZ"))
            .is_ok()
    }) {
        return Err(invalid("ISO needs an x64 or ARM64 UEFI fallback loader"));
    }
    let microsoft = child(&efi, "microsoft")?;
    check_magic(&file_named(&child(&microsoft, "boot")?, "bcd")?, b"regf")?;
    let sources = child(&files, "sources")?;
    check_magic(&file_named(&sources, "boot.wim")?, b"MSWIM\0\0\0")?;
    check_magic(&file_named(&files, "setup.exe")?, b"MZ")?;
    if portable || has("--bios") {
        check_magic(&file_named(&boot, "bootx64.efi")?, b"MZ")?;
        file_named(&files, "bootmgr")?;
        file_named(&child(&files, "boot")?, "bcd")?;
    }
    if let Some(wim) = find_child(&sources, "install.wim")? {
        let metadata = wim.metadata()?;
        if !metadata.is_file() || metadata.len() == 0 {
            return Err(invalid("install.wim must be a nonempty regular file"));
        }
        check_magic(&wim, b"MSWIM\0\0\0")?;
        if metadata.len() > MAX_FAT_FILE && !ntfs && !portable {
            eprintln!("Splitting install.wim into FAT32-compatible files...");
            split_wim(&sources, &wim, "3800")?;
        }
    } else if find_child(&sources, "install.esd")?.is_some() {
        check_magic(&file_named(&sources, "install.esd")?, b"MSWIM\0\0\0")?;
    } else if find_child(&sources, "install.swm")?.is_some() {
        validate_split_wim(&sources)?;
    } else {
        return Err(invalid(
            "ISO needs sources/install.wim, install.esd or install.swm",
        ));
    }

    let disk = staging.path().join("windows.img");
    if portable || ntfs {
        let mut builder = if portable {
            let mut cmd = media("portable");
            cmd.args(&flags[1..]);
            cmd
        } else {
            fs::write(
                staging.path().join("uefi-ntfs.img"),
                include_bytes!("../../res/uefi/uefi-ntfs.img"),
            )?;
            let mut cmd = media("ntfs");
            cmd.args(flags);
            cmd
        };
        builder.current_dir(staging.path());
        run(builder)?;
    } else {
        let contents = allocated_bytes(&files, true)?;
        let partition_sectors = partition_sectors(contents)?;
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&disk)?;
        file.set_len((u64::from(START_SECTOR) + u64::from(partition_sectors)) * SECTOR_BYTES)?;
        file.write_all(&partition_table(partition_sectors))?;
        drop(file);

        if has("--gpt") {
            let mut gpt = media("gpt");
            gpt.current_dir(staging.path())
                .arg(partition_sectors.to_string());
            run(gpt)?;
        }
        eprintln!("Creating FAT32 installer partition...");
        let offset = u64::from(START_SECTOR) * SECTOR_BYTES;
        // mtools interprets the first @@ as an offset, even in a directory name.
        // Keep the user's output path out of the mtools drive specification.
        let drive = format!("windows.img@@{offset}");
        let mut format = Command::new("mformat");
        format
            .current_dir(staging.path())
            .env("MTOOLSRC", "/dev/null")
            .args(["-i"])
            .arg(&drive)
            .args([
                "-F",
                "-v",
                "WINSETUP",
                "-c",
                &CLUSTER_SECTORS.to_string(),
                "-H",
                &START_SECTOR.to_string(),
                "-T",
                &partition_sectors.to_string(),
                "::",
            ]);
        run(format)?;

        eprintln!("Copying Windows Setup files...");
        let mut copy = Command::new("mcopy");
        copy.current_dir(staging.path())
            .env("MTOOLSRC", "/dev/null")
            .args(["-i"])
            .arg(&drive)
            .arg("-s");
        for entry in fs::read_dir(files)? {
            copy.arg(Path::new("files").join(entry?.file_name()));
        }
        copy.arg("::/");
        run(copy)?;
        if has("--bios") {
            install_bios(&disk, offset)?;
        }
    }

    OpenOptions::new().write(true).open(&disk)?.sync_all()?;
    fs::hard_link(&disk, &output).map_err(|err| {
        io::Error::new(
            err.kind(),
            format!("cannot create {} with a hard link: {err}", output.display()),
        )
    })?;
    println!("Windows UEFI disk image ready: {}", output.display());
    Ok(())
}

fn check_magic(path: &Path, magic: &[u8]) -> io::Result<()> {
    let mut record = vec![0; magic.len()];
    File::open(path)?.read_exact(&mut record)?;
    if record != magic {
        return Err(invalid(format!(
            "invalid Windows file signature: {}",
            path.display()
        )));
    }
    Ok(())
}

fn install_bios(path: &Path, offset: u64) -> io::Result<()> {
    let disk = OpenOptions::new().write(true).open(path)?;
    let code = include_bytes!(concat!(env!("OUT_DIR"), "/mbr_win7"));
    disk.write_all_at(code, 0)?;
    disk.write_all_at(&[0x80], 446)?;
    for (at, data) in [
        (
            0,
            &include_bytes!(concat!(env!("OUT_DIR"), "/br_fat32_0x0"))[..],
        ),
        (
            0x52,
            &include_bytes!(concat!(env!("OUT_DIR"), "/br_fat32pe_0x52"))[..],
        ),
        (
            0x3f0,
            &include_bytes!(concat!(env!("OUT_DIR"), "/br_fat32pe_0x3f0"))[..],
        ),
        (
            0x1800,
            &include_bytes!(concat!(env!("OUT_DIR"), "/br_fat32pe_0x1800"))[..],
        ),
    ] {
        disk.write_all_at(data, offset + at)?;
    }
    Ok(())
}

fn split_wim(sources: &Path, wim: &Path, part_size_mib: &str) -> io::Result<()> {
    if !wim.is_file() || find_child(sources, "install.swm")?.is_some() {
        return Err(invalid(
            "expected an install.wim with no existing split files",
        ));
    }
    // Use a dedicated directory so numbered parts cannot replace existing files.
    let work = Staging::new(sources)?;
    let mut split = Command::new("wimlib-imagex");
    split
        .arg("split")
        .arg(wim)
        .arg(work.path().join("install.swm"))
        .args([part_size_mib, "--check"]);
    run(split)?;
    for entry in fs::read_dir(work.path())? {
        let entry = entry?;
        if find_child(sources, &entry.file_name().to_string_lossy())?.is_some() {
            return Err(invalid("split WIM part conflicts with an existing file"));
        }
        fs::rename(entry.path(), sources.join(entry.file_name()))?;
    }
    validate_split_wim(sources)?;
    fs::remove_file(wim)
}

// A directory can contain install.swm but still be missing the final part.
// The WIM header records the set GUID, part number and total number of parts.
fn validate_split_wim(sources: &Path) -> io::Result<()> {
    fn header(path: &Path) -> io::Result<[u8; 44]> {
        let mut bytes = [0; 44];
        File::open(path)?.read_exact(&mut bytes).map_err(|err| {
            io::Error::new(
                err.kind(),
                format!("cannot read WIM header in {}: {err}", path.display()),
            )
        })?;
        if &bytes[..8] != b"MSWIM\0\0\0" {
            return Err(invalid(format!("invalid WIM header in {}", path.display())));
        }
        Ok(bytes)
    }

    let first = header(&file_named(sources, "install.swm")?)?;
    let count = u16::from_le_bytes([first[42], first[43]]);
    if first[40..42] != 1u16.to_le_bytes() || count == 0 {
        return Err(invalid("invalid part numbers in install.swm"));
    }
    for number in 2..=count {
        let name = format!("install{number}.swm");
        let part = header(&file_named(sources, &name)?)?;
        if part[24..40] != first[24..40]
            || part[40..42] != number.to_le_bytes()
            || part[42..44] != first[42..44]
        {
            return Err(invalid(format!("{name} does not match install.swm")));
        }
    }
    Ok(())
}

fn run(mut command: Command) -> io::Result<()> {
    let tool = command.get_program().to_string_lossy().into_owned();
    let status = command
        .stdin(Stdio::null())
        .status()
        .map_err(|error| io::Error::new(error.kind(), format!("{tool}: {error}")))?;
    if !status.success() {
        return Err(io::Error::other(format!("{tool} failed ({status})")));
    }
    Ok(())
}

fn child(parent: &Path, name: &str) -> io::Result<PathBuf> {
    find_child(parent, name)?.ok_or_else(|| invalid(format!("ISO is missing {name}")))
}

fn file_named(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let path = child(parent, name)?;
    let metadata = path.metadata()?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(invalid(format!("{name} must be a nonempty regular file")));
    }
    Ok(path)
}

fn find_child(parent: &Path, name: &str) -> io::Result<Option<PathBuf>> {
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        if entry
            .file_name()
            .as_encoded_bytes()
            .eq_ignore_ascii_case(name.as_bytes())
        {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

fn allocated_bytes(directory: &Path, check_file_size: bool) -> io::Result<u64> {
    let mut bytes = 0u64;
    let mut dir_bytes = 64u64;
    let mut names = HashSet::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| invalid("invalid filename in ISO"))?;
        if name.ends_with([' ', '.'])
            || name
                .chars()
                .any(|c| c.is_control() || r#"<>:"\|?*"#.contains(c))
        {
            return Err(invalid(format!("invalid FAT filename in ISO: {name:?}")));
        }
        if !names.insert(name.to_uppercase()) {
            return Err(invalid(format!("conflicting FAT filenames in ISO: {name}")));
        }
        // Budget one short directory entry and one long entry per 13 UTF-16
        // code units, including a possible terminator.
        dir_bytes += 32 * (1 + (name.encode_utf16().count() as u64 + 1).div_ceil(13));
        let metadata = entry.path().symlink_metadata()?;
        let size = if metadata.is_dir() {
            allocated_bytes(&entry.path(), check_file_size)?
        } else if metadata.is_file() {
            if check_file_size && metadata.len() > MAX_FAT_FILE {
                return Err(invalid(format!("{name} exceeds the FAT32 file size limit")));
            }
            metadata.len().div_ceil(CLUSTER_BYTES) * CLUSTER_BYTES
        } else {
            return Err(invalid(format!(
                "ISO contains an unsupported entry: {name}"
            )));
        };
        bytes = bytes
            .checked_add(size)
            .ok_or_else(|| invalid("ISO is too large"))?;
    }
    bytes
        .checked_add(dir_bytes.div_ceil(CLUSTER_BYTES) * CLUSTER_BYTES)
        .ok_or_else(|| invalid("ISO is too large"))
}

fn partition_sectors(contents: u64) -> io::Result<u32> {
    // Allow room for both FATs, reserved sectors, and directory growth. The
    // minimum keeps the FAT32 cluster count valid even for a tiny test ISO.
    let bytes = contents
        .checked_add(contents / 50 + 32 * MIB)
        .ok_or_else(|| invalid("ISO is too large"))?
        .max(320 * MIB);
    let sectors = bytes.div_ceil(MIB) * (MIB / SECTOR_BYTES);
    u32::try_from(sectors)
        .ok()
        .filter(|count| count.checked_add(START_SECTOR).is_some())
        .ok_or_else(|| invalid("ISO exceeds the supported MBR disk size"))
}

// Recognize this builder's exact MBR and length. Raw images may have their
// own sector layout, so do not assume that all of them require 512 bytes.
pub fn check_sector_size(image: &File, length: u64, sector_size: u64) -> io::Result<()> {
    if sector_size == SECTOR_BYTES || length % SECTOR_BYTES != 0 {
        return Ok(());
    }
    let Some(sectors) = (length / SECTOR_BYTES)
        .checked_sub(u64::from(START_SECTOR))
        .and_then(|n| u32::try_from(n).ok())
    else {
        return Ok(());
    };
    let mut mbr = [0; SECTOR_BYTES as usize];
    image.read_exact_at(&mut mbr, 0)?;
    if mbr == partition_table(sectors)
        || (mbr[510..] == [0x55, 0xaa]
            && matches!(mbr[450], 0x0c | 0x07 | 0xee)
            && (mbr[454..458] == START_SECTOR.to_le_bytes()
                || (mbr[450] == 0xee && mbr[454..458] == 1u32.to_le_bytes())))
    {
        return Err(invalid(format!(
            "this Windows installer requires 512-byte logical sectors, but the drive uses {sector_size} bytes"
        )));
    }
    Ok(())
}

fn partition_table(partition_sectors: u32) -> [u8; SECTOR_BYTES as usize] {
    let mut mbr = [0; SECTOR_BYTES as usize];
    // FAT32 LBA primary partition. Windows Setup can access it as a data volume.
    mbr[447..450].copy_from_slice(&[0xfe, 0xff, 0xff]);
    mbr[450] = 0x0c;
    mbr[451..454].copy_from_slice(&[0xfe, 0xff, 0xff]);
    mbr[454..458].copy_from_slice(&START_SECTOR.to_le_bytes());
    mbr[458..462].copy_from_slice(&partition_sectors.to_le_bytes());
    mbr[510..].copy_from_slice(&[0x55, 0xaa]);
    mbr
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructs_a_fat32_lba_partition() {
        let count = partition_sectors(4096).unwrap();
        let mbr = partition_table(count);
        assert_eq!(mbr[450], 0x0c);
        assert_eq!(&mbr[454..458], &START_SECTOR.to_le_bytes());
        assert_eq!(&mbr[458..462], &count.to_le_bytes());
        assert_eq!(&mbr[510..], &[0x55, 0xaa]);
        assert!(partition_sectors(u64::MAX).is_err());
    }

    #[test]
    #[ignore = "requires wimlib-imagex"]
    fn splits_install_wim_into_multiple_parts() -> io::Result<()> {
        let work = Staging::new(&std::env::temp_dir())?;
        let input = work.path().join("input");
        let sources = work.path().join("sources");
        fs::create_dir(&input)?;
        fs::create_dir(&sources)?;
        for value in 0..4u8 {
            fs::write(input.join(value.to_string()), vec![value; 768 * 1024])?;
        }
        let wim = sources.join("Install.WIM");
        let mut capture = Command::new("wimlib-imagex");
        capture
            .arg("capture")
            .arg(input)
            .arg(&wim)
            .args(["Fixture", "--compress=none", "--quiet"]);
        run(capture)?;
        split_wim(&sources, &wim, "1")?;
        assert!(!wim.exists());
        assert!(sources.join("install2.swm").is_file());
        let mut verify = Command::new("wimlib-imagex");
        verify
            .arg("verify")
            .arg(sources.join("install.swm"))
            .arg(format!("--ref={}/*.swm", sources.display()));
        run(verify)
    }

    #[test]
    fn rejects_incomplete_or_mismatched_split_installers() -> io::Result<()> {
        let work = Staging::new(&std::env::temp_dir())?;
        let mut part = [0; 44];
        part[..8].copy_from_slice(b"MSWIM\0\0\0");
        part[40] = 1;
        part[42] = 2;
        fs::write(work.path().join("Install.SWM"), part)?;
        assert!(validate_split_wim(work.path()).is_err());
        let second = work.path().join("INSTALL2.swm");
        fs::write(&second, part)?;
        assert!(validate_split_wim(work.path()).is_err());
        part[40] = 2;
        fs::write(&second, part)?;
        validate_split_wim(work.path())?;
        part[24] = 42;
        fs::write(&second, part)?;
        assert!(validate_split_wim(work.path()).is_err());
        Ok(())
    }

    #[test]
    fn rejects_unrepresentable_fat_entries() -> io::Result<()> {
        let work = Staging::new(&std::env::temp_dir())?;
        for name in ["bad:name", "trailing.", "trailing "] {
            let path = work.path().join(name);
            fs::write(&path, b"data")?;
            assert!(allocated_bytes(work.path(), true).is_err());
            fs::remove_file(path)?;
        }
        fs::write(work.path().join("file"), b"a")?;
        fs::write(work.path().join("FILE"), b"b")?;
        assert!(allocated_bytes(work.path(), true).is_err());
        fs::remove_file(work.path().join("FILE"))?;
        std::os::unix::fs::symlink("file", work.path().join("link"))?;
        assert!(allocated_bytes(work.path(), true).is_err());
        Ok(())
    }

    #[test]
    fn preserves_existing_outputs_including_broken_symlinks() -> io::Result<()> {
        let work = Staging::new(&std::env::temp_dir())?;
        let iso = work.path().join("input.iso");
        let output = work.path().join("output.img");
        fs::write(&iso, b"input")?;
        std::os::unix::fs::symlink("missing", &output)?;
        for path in [&iso, &output] {
            let err = build_image(&iso, path, &[]).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        }
        assert_eq!(fs::read(&iso)?, b"input");
        assert!(output.is_symlink());
        Ok(())
    }

    #[test]
    fn checks_sector_size_only_for_generated_windows_layout() -> io::Result<()> {
        let work = Staging::new(&std::env::temp_dir())?;
        let path = work.path().join("windows.img");
        let sectors = partition_sectors(1)?;
        let length = (u64::from(START_SECTOR) + u64::from(sectors)) * SECTOR_BYTES;
        let mut image = File::create_new(&path)?;
        image.set_len(length)?;
        check_sector_size(&image, length, 4096)?;
        image.write_all(&partition_table(sectors))?;
        check_sector_size(&image, length, 512)?;
        assert!(check_sector_size(&image, length, 4096).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "requires genisoimage, Python with pycdlib and mtools"]
    fn builds_and_reads_a_windows_installer_in_a_path_with_at_signs() -> io::Result<()> {
        let work = Staging::new(&std::env::temp_dir())?;
        let parent = work.path().join("Windows @@ media");
        let tree = parent.join("tree");
        let iso = parent.join("Test.iso");
        let output = parent.join("test.img");
        let entries = [
            "EFI/BOOT/BOOTAA64.EFI",
            "EFI/Microsoft/Boot/BCD",
            "Sources/boot.wim",
            "Sources/install.esd",
            "Setup.EXE",
        ];
        fn fixture(name: &str) -> Vec<u8> {
            let prefix: &[u8] = if name.ends_with("BCD") {
                b"regf"
            } else if name.starts_with("Sources/") {
                b"MSWIM\0\0\0"
            } else {
                b"MZ"
            };
            [prefix, name.as_bytes()].concat()
        }
        for name in entries {
            let path = tree.join(name);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, fixture(name))?;
        }
        let mut create = Command::new("genisoimage");
        create
            .args(["-quiet", "-J", "-R", "-udf", "-o"])
            .arg(&iso)
            .arg(&tree);
        run(create)?;
        build_image(&iso, &output, &[])?;

        let image = File::open(&output)?;
        let mut mbr = [0; 512];
        image.read_exact_at(&mut mbr, 0)?;
        let start = u32::from_le_bytes(mbr[454..458].try_into().unwrap());
        let count = u32::from_le_bytes(mbr[458..462].try_into().unwrap());
        let offset = u64::from(start) * 512;
        assert_eq!(offset, MIB);
        assert_eq!(image.metadata()?.len(), offset + u64::from(count) * 512);
        let mut boot = [0; 512];
        image.read_exact_at(&mut boot, offset)?;
        assert_eq!(&boot[82..90], b"FAT32   ");
        assert_eq!(&boot[28..32], &start.to_le_bytes());
        for name in entries {
            let read = Command::new("mtype")
                .current_dir(&parent)
                .env("MTOOLSRC", "/dev/null")
                .arg("-i")
                .arg(format!("test.img@@{offset}"))
                .arg(format!("::/{name}"))
                .output()?;
            assert!(read.status.success(), "failed to read {name}");
            assert_eq!(read.stdout, fixture(name));
        }
        assert_eq!(fs::read_dir(parent)?.count(), 3, "staging area left behind");
        Ok(())
    }
}
