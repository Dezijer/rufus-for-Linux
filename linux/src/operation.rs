// SPDX-License-Identifier: GPL-3.0-or-later
use crate::{BUFFER_SIZE, WriteMode, device};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileExt, FileTypeExt};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

static CANCEL: OnceLock<Arc<AtomicBool>> = OnceLock::new();
pub static JSON: AtomicBool = AtomicBool::new(false);

pub fn watch_stdin() {
    let flag = CANCEL
        .get_or_init(|| Arc::new(AtomicBool::new(false)))
        .clone();
    std::thread::spawn(move || {
        let _ = io::stdin().read(&mut [0u8; 1]);
        flag.store(true, Ordering::Relaxed);
    });
}

pub fn signals() -> io::Result<()> {
    let flag = CANCEL.get_or_init(|| Arc::new(AtomicBool::new(false)));
    for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        signal_hook::flag::register(sig, flag.clone())?;
    }
    Ok(())
}

pub fn check() -> io::Result<()> {
    if CANCEL.get().is_some_and(|v| v.load(Ordering::Relaxed)) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "cancelled by user",
        ));
    }
    Ok(())
}

pub fn event(kind: &str, message: &str) {
    if JSON.load(Ordering::Relaxed) {
        eprintln!("{}", json!({"event":kind,"message":message}));
    } else {
        eprintln!("{message}");
    }
}

pub struct Progress {
    phase: &'static str,
    total: u64,
    start: Instant,
    last: Option<Instant>,
}

impl Progress {
    pub fn new(phase: &'static str, total: u64) -> Self {
        Self {
            phase,
            total,
            start: Instant::now(),
            last: None,
        }
    }
    pub fn update(&mut self, done: u64) {
        if done != self.total
            && self
                .last
                .is_some_and(|last| last.elapsed() < Duration::from_millis(750))
        {
            return;
        }
        self.last = Some(Instant::now());
        let rate = (done as f64 / self.start.elapsed().as_secs_f64().max(0.001)) as u64;
        let eta = (self.total - done).div_ceil(rate.max(1));
        let percent = done as f64 * 100.0 / self.total as f64;
        let phase = self.phase;
        if JSON.load(Ordering::Relaxed) {
            eprintln!(
                "{}",
                json!({"event":"progress","phase":phase,"bytes":done,"total":self.total,"bytes_per_second":rate,"eta_seconds":eta})
            );
        } else {
            eprintln!(
                "{phase}: {percent:.1}%  {:.1} MiB/s  ETA {}:{:02}",
                rate as f64 / 1048576.0,
                eta / 60,
                eta % 60
            );
        }
    }
}

// Linux requires aligned buffers, offsets and lengths for direct block I/O.
// Keep the exclusive handle throughout. Never silently fall back to cached reads.
fn direct(file: &File, enable: bool) -> io::Result<()> {
    if !file.metadata()?.file_type().is_block_device() {
        return Ok(());
    }
    let fd = file.as_raw_fd();
    // SAFETY: file owns fd and F_GETFL has no third argument.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    let flags = if enable {
        flags | libc::O_DIRECT
    } else {
        flags & !libc::O_DIRECT
    };
    // SAFETY: F_SETFL accepts an integer flag mask on this live fd.
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags) } < 0 {
        return Err(io::Error::other(format!(
            "cannot set direct I/O: {}",
            io::Error::last_os_error()
        )));
    }
    Ok(())
}

fn read_range(
    file: &File,
    offset: u64,
    bytes: usize,
    sector: usize,
    storage: &mut [u8],
) -> io::Result<()> {
    let size = bytes.next_multiple_of(sector);
    file.read_exact_at(&mut storage[..size], offset)
        .map_err(|err| io::Error::new(err.kind(), format!("read failed near byte {offset}: {err}")))
}

fn aligned(storage: &mut [u8]) -> &mut [u8] {
    let start = storage.as_ptr().align_offset(4096);
    &mut storage[start..start + BUFFER_SIZE]
}

pub fn preflight(target: &device::Target) -> io::Result<()> {
    if !target.file.metadata()?.file_type().is_block_device() {
        return Ok(());
    }
    let sector = target.sector_size;
    if !matches!(sector, 512 | 1024 | 2048 | 4096)
        || target.capacity == 0
        || target.capacity % sector != 0
    {
        return Err(io::Error::other(
            "unsupported logical sector size or capacity",
        ));
    }
    direct(&target.file, true)?;
    let mut buf = vec![0; BUFFER_SIZE + 4096];
    let mut check_sector = |offset| {
        read_range(
            &target.file,
            offset,
            sector as usize,
            sector as usize,
            aligned(&mut buf),
        )
    };
    check_sector(0)?;
    check_sector(target.capacity - sector)?;
    direct(&target.file, false)
}

fn clear_old_gpt(target: &device::Target, length: u64) -> io::Result<()> {
    let sector = target.sector_size;
    if target.capacity < 3 * sector {
        return Ok(());
    }
    for offset in [sector, target.capacity - sector] {
        if offset < length {
            continue;
        }
        let mut signature = [0; 8];
        target.file.read_exact_at(&mut signature, offset)?;
        if &signature == b"EFI PART" {
            target.file.write_all_at(&[0; 8], offset)?;
            event(
                "gpt",
                &format!("Removed stale GPT signature at byte {offset}"),
            );
        }
    }
    Ok(())
}

pub fn write_verify(image: &mut File, target: &mut device::Target, length: u64) -> io::Result<()> {
    check()?;
    let disk = &mut target.file;
    let mut buf = vec![0; BUFFER_SIZE];
    let mut progress = Progress::new("write", length);
    let mut offset = 0;
    while offset < length {
        check()?;
        let n = (length - offset).min(BUFFER_SIZE as u64) as usize;
        image.read_exact(&mut buf[..n])?;
        disk.write_all(&buf[..n])?;
        offset += n as u64;
        progress.update(offset);
    }
    clear_old_gpt(target, length)?;
    target.file.sync_all()?;
    direct(&target.file, true)?;
    verify(image, target, length)
}

fn verify(image: &mut File, target: &device::Target, length: u64) -> io::Result<()> {
    image.rewind()?;
    let mut scratch = vec![0; BUFFER_SIZE + 4096];
    let actual = aligned(&mut scratch);
    let sector = if target.file.metadata()?.file_type().is_block_device() {
        target.sector_size as usize
    } else {
        1
    };
    let mut progress = Progress::new("verify", length);
    let mut offset = 0;
    let mut buf = vec![0; BUFFER_SIZE];
    while offset < length {
        check()?;
        let n = (length - offset).min(BUFFER_SIZE as u64) as usize;
        image.read_exact(&mut buf[..n])?;
        read_range(&target.file, offset, n, sector, actual)?;
        if let Some(i) = buf[..n].iter().zip(&actual[..n]).position(|(a, b)| a != b) {
            return Err(io::Error::other(format!(
                "verification failed at byte {}",
                offset + i as u64
            )));
        }
        offset += n as u64;
        progress.update(offset);
    }
    check()
}

// An address-specific pattern exposes disks that alias high LBAs onto earlier
// storage. Complete the write pass before reading any block back.
fn pattern(bytes: &mut [u8], seed: &[u8], offset: u64) {
    for (i, chunk) in bytes.chunks_mut(4096).enumerate() {
        let key = Sha256::new()
            .chain_update(seed)
            .chain_update((offset + 4096 * i as u64).to_le_bytes())
            .finalize();
        for word in chunk.chunks_mut(key.len()) {
            word.copy_from_slice(&key[..word.len()])
        }
    }
}

pub fn scan(mut target: device::Target, mode: WriteMode) -> io::Result<()> {
    preflight(&target)?;
    let full = mode == WriteMode::Erase;
    let total = target.capacity;
    let mut seed = [0; 32];
    let mut scratch = vec![0; BUFFER_SIZE + 4096];
    let actual = aligned(&mut scratch);
    if full {
        File::open("/dev/urandom")?.read_exact(&mut seed)?;
        let mut progress = Progress::new("fill", total);
        let mut offset = 0;
        while offset < total {
            if let Err(err) = check() {
                target.file.sync_all()?;
                return Err(err);
            }
            let n = (total - offset).min(BUFFER_SIZE as u64) as usize;
            pattern(&mut actual[..n], &seed, offset);
            target.file.write_all(&actual[..n])?;
            offset += n as u64;
            progress.update(offset);
        }
        target.file.sync_all()?;
    }
    direct(&target.file, true)?;
    let mut expected = vec![0; BUFFER_SIZE];
    let mut progress = Progress::new("scan", total);
    let mut offset = 0;
    while offset < total {
        check()?;
        let n = (total - offset).min(BUFFER_SIZE as u64) as usize;
        read_range(&target.file, offset, n, target.sector_size as usize, actual)?;
        if full {
            pattern(&mut expected[..n], &seed, offset);
            if let Some(i) = expected[..n]
                .iter()
                .zip(&actual[..n])
                .position(|(a, b)| a != b)
            {
                return Err(io::Error::other(format!(
                    "capacity test failed at byte {} (aliased or faulty storage)",
                    offset + i as u64
                )));
            }
        }
        offset += n as u64;
        progress.update(offset);
    }
    check()?;
    event("complete", &format!("Checked {total} bytes"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::staging::Staging;
    #[test]
    fn gpt_cleanup_preserves_image_and_other_tail_bytes() -> io::Result<()> {
        let dir = Staging::new(&std::env::temp_dir())?;
        let file = File::create_new(dir.path().join("disk"))?;
        file.set_len(4096)?;
        file.write_all_at(b"EFI PART", 512)?;
        file.write_all_at(b"EFI PART!", 3584)?;
        let disk = device::Target {
            file,
            capacity: 4096,
            sector_size: 512,
            description: String::new(),
        };
        clear_old_gpt(&disk, 1024)?;
        let mut buf = [0; 9];
        disk.file.read_exact_at(&mut buf, 3584)?;
        assert_eq!(buf, *b"\0\0\0\0\0\0\0\0!");
        disk.file.read_exact_at(&mut buf[..8], 512)?;
        assert_eq!(&buf[..8], b"EFI PART");
        Ok(())
    }
    fn fixture(source: usize, dest: usize) -> io::Result<(File, device::Target)> {
        let dir = Staging::new(&std::env::temp_dir())?;
        let mut input = File::create_new(dir.path().join("input"))?;
        input.write_all(&vec![0xa5; source])?;
        input.rewind()?;
        let mut file = File::create_new(dir.path().join("disk"))?;
        file.write_all(&vec![0x5a; dest])?;
        file.rewind()?;
        Ok((
            input,
            device::Target {
                file,
                capacity: dest as u64,
                sector_size: 512,
                description: String::new(),
            },
        ))
    }
    #[test]
    fn compares_unaligned_last_chunk_and_preserves_tail() -> io::Result<()> {
        let size = BUFFER_SIZE + 17;
        let (mut input, mut disk) = fixture(size, size + 1)?;
        write_verify(&mut input, &mut disk, size as u64)?;
        let mut tail = [0];
        disk.file.read_exact_at(&mut tail, size as u64)?;
        assert_eq!(tail, [0x5a]);
        Ok(())
    }
    #[test]
    fn detects_corruption_in_last_chunk() -> io::Result<()> {
        let size = BUFFER_SIZE + 1;
        let (mut input, mut disk) = fixture(size, size)?;
        write_verify(&mut input, &mut disk, size as u64)?;
        disk.file.write_all_at(&[0], BUFFER_SIZE as u64)?;
        let err = verify(&mut input, &disk, size as u64).unwrap_err();
        assert_eq!(
            err.to_string(),
            format!("verification failed at byte {BUFFER_SIZE}")
        );
        Ok(())
    }
    #[test]
    fn rejects_short_source() -> io::Result<()> {
        let (mut input, mut disk) = fixture(1, 2)?;
        assert_eq!(
            write_verify(&mut input, &mut disk, 2).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        Ok(())
    }
    #[test]
    fn rejects_short_readback() -> io::Result<()> {
        let (mut input, disk) = fixture(3, 2)?;
        assert_eq!(
            verify(&mut input, &disk, 3).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        Ok(())
    }
    #[test]
    fn capacity_patterns_detect_wrapping() {
        let mut a = [0; 512];
        let mut b = a;
        pattern(&mut a, b"test", 0);
        pattern(&mut b, b"test", 1024 * 1024);
        assert_ne!(a, b);
    }
}
