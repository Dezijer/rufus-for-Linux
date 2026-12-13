// SPDX-License-Identifier: GPL-3.0-or-later

use crate::WriteMode;
use std::ffi::c_int;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

// Linux x86-64 and AArch64 UAPI constants from asm-generic/fcntl.h
// and linux/fs.h. Both ioctl results are written to an unsigned 64-bit value.
const O_EXCL: i32 = 0o200;
pub const O_NONBLOCK: i32 = 0o4000;
const BLKGETSIZE64: u32 = 0x8008_1272;
const BLKGETDISKSEQ: u32 = 0x8008_1280;

unsafe extern "C" {
    fn ioctl(fd: c_int, request: std::ffi::c_ulong, ...) -> c_int;
}

struct Device {
    id: u64,
    sequence: u64,
    sysfs: PathBuf,
    sector_size: u64,
    fixed: bool,
}

impl Device {
    fn description(&self, bytes: u64) -> String {
        let model = ["vendor", "model"]
            .iter()
            .filter_map(|field| fs::read_to_string(self.sysfs.join("device").join(field)).ok())
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        // Device-supplied strings must not send control codes to the terminal.
        let model = model.escape_default();
        let label = if self.fixed { "[FIXED USB] " } else { "" };
        format!(
            "{bytes} bytes\t{} B/sector\tdiskseq={}\t{label}{model}",
            self.sector_size, self.sequence
        )
    }

    fn check_sequence(&self, expected: Option<u64>) -> io::Result<()> {
        if expected.is_some_and(|number| number != self.sequence) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "disk sequence changed. Run 'rufus-linux list' again and check the target",
            ));
        }
        Ok(())
    }
}

pub fn list(allow_fixed: bool) -> io::Result<()> {
    let mut devices = Vec::new();
    for entry in fs::read_dir("/sys/block")? {
        let entry = entry?;
        let path = Path::new("/dev").join(entry.file_name());
        if let Ok(device) = identify(&path, allow_fixed) {
            // sysfs reports capacity in 512-byte units even on 4Kn disks.
            let Ok(sectors) = read_number(&device.sysfs.join("size")) else {
                continue; // The drive may have disappeared during enumeration.
            };
            if let Some(bytes) = sectors.checked_mul(512).filter(|bytes| *bytes > 0) {
                devices.push((path, device.description(bytes)));
            }
        }
    }
    devices.sort_unstable();
    if crate::operation::JSON.load(std::sync::atomic::Ordering::Relaxed) {
        for (path, description) in devices {
            println!(
                "{}",
                serde_json::json!({"event":"device","path":path,"description":description})
            );
        }
        return Ok(());
    }
    if devices.is_empty() {
        println!("No writable removable USB disks found.");
    }
    for (path, description) in devices {
        println!("{}\t{description}", path.display());
    }
    Ok(())
}

pub struct Target {
    pub file: File,
    pub capacity: u64,
    pub sector_size: u64,
    pub description: String,
}

pub fn open_exclusive(
    path: &Path,
    mode: WriteMode,
    sequence: Option<u64>,
    allow_fixed: bool,
) -> io::Result<Target> {
    if allow_fixed && sequence.is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--allow-fixed-usb requires --diskseq N",
        ));
    }
    let device = identify(path, allow_fixed).map_err(|err| {
        io::Error::new(
            err.kind(),
            format!("cannot identify {}: {err}", path.display()),
        )
    })?;
    device.check_sequence(sequence)?;

    // Linux claims the whole block device with O_EXCL. A filesystem mount
    // or a competing exclusive holder on the disk or a partition blocks it.
    let disk = OpenOptions::new()
        .read(true)
        .write(mode == WriteMode::Erase)
        .custom_flags(O_EXCL | O_NONBLOCK)
        .open(path)
        .map_err(|err| {
            io::Error::new(
                err.kind(),
                format!("cannot claim {}: {err}", path.display()),
            )
        })?;
    let opened = disk.metadata()?;
    if !opened.file_type().is_block_device()
        || opened.rdev() != device.id
        || read_u64_ioctl(&disk, BLKGETDISKSEQ)? != device.sequence
    {
        return Err(io::Error::other(
            "the selected disk changed while it was being opened",
        ));
    }

    let capacity = read_u64_ioctl(&disk, BLKGETSIZE64)?;
    Ok(Target {
        file: disk,
        capacity,
        sector_size: device.sector_size,
        description: device.description(capacity),
    })
}

fn identify(path: &Path, allow_fixed: bool) -> io::Result<Device> {
    let metadata = fs::metadata(path)?;
    if !metadata.file_type().is_block_device() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "target must be a block device",
        ));
    }

    let device = metadata.rdev();
    // Linux dev_t, as decoded by glibc's major() and minor().
    let major = ((device >> 8) & 0xfff) | ((device >> 32) & 0xffff_f000);
    let minor = (device & 0xff) | ((device >> 12) & 0xffff_ff00);
    let sysfs = fs::canonicalize(format!("/sys/dev/block/{major}:{minor}"))?;
    inspect(device, sysfs, allow_fixed)
}

fn inspect(id: u64, sysfs: PathBuf, allow_fixed: bool) -> io::Result<Device> {
    if sysfs.join("partition").try_exists()? {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "select a whole removable USB disk instead of a partition",
        ));
    }
    // Capture the identity before checking attributes. We compare it with
    // the opened disk again before allowing any writes.
    let sequence = read_number(&sysfs.join("diskseq"))?;
    let is_usb = sysfs.ancestors().any(|ancestor| {
        fs::read_link(ancestor.join("subsystem"))
            .is_ok_and(|subsystem| subsystem.file_name() == Some("usb".as_ref()))
    });
    let removable = read_number(&sysfs.join("removable"))?;
    if !is_usb
        || !matches!((removable, allow_fixed), (1, _) | (0, true))
        || read_number(&sysfs.join("ro"))? != 0
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "target must be a writable, whole removable USB disk",
        ));
    }

    let sector_size = read_number(&sysfs.join("queue/logical_block_size"))?;
    let fixed = removable == 0;
    Ok(Device {
        id,
        sequence,
        sysfs,
        sector_size,
        fixed,
    })
}

fn read_number(path: &Path) -> io::Result<u64> {
    fs::read_to_string(path)?
        .trim()
        .parse()
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}

fn read_u64_ioctl(disk: &File, request: u32) -> io::Result<u64> {
    let mut output = 0_u64;
    // SAFETY: The fd is owned by disk and the supported requests write
    // exactly one u64 to a valid, aligned pointer.
    let result = unsafe { ioctl(disk.as_raw_fd(), request.into(), &mut output as *mut u64) };
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::staging::Staging;
    use std::os::unix::fs::symlink;

    #[test]
    fn checks_usb_attributes_and_pins_the_selected_disk() -> io::Result<()> {
        let work = Staging::new(&std::env::temp_dir())?;
        let path = work.path().join("block/sdx");
        fs::create_dir_all(path.join("queue"))?;
        fs::create_dir(path.join("device"))?;
        fs::write(path.join("diskseq"), "27\n")?;
        fs::write(path.join("queue/logical_block_size"), "512\n")?;
        fs::write(path.join("removable"), "1")?;
        fs::write(path.join("ro"), "0")?;
        fs::write(path.join("device/model"), "Flash\x1b[1m\n")?;
        let probe = || inspect(1, path.clone(), false);
        assert!(probe().is_err(), "a non-USB disk must be rejected");
        symlink("/sys/bus/usb", work.path().join("subsystem"))?;
        let device = probe()?;
        device.check_sequence(None)?;
        device.check_sequence(Some(27))?;
        assert!(device.check_sequence(Some(26)).is_err());
        let description = device.description(1024);
        assert!(description.contains("512 B/sector\tdiskseq=27\tFlash"));
        assert!(!description.contains('\x1b'));

        for (attribute, rejected, original) in [("removable", "0", "1"), ("ro", "1", "0")] {
            fs::write(path.join(attribute), rejected)?;
            assert!(probe().is_err(), "invalid {attribute} must be rejected");
            fs::write(path.join(attribute), original)?;
        }
        fs::write(path.join("partition"), "1")?;
        assert!(probe().is_err(), "a partition must be rejected");
        Ok(())
    }
}
