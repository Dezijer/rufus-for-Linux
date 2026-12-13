# SPDX-License-Identifier: GPL-3.0-or-later
"""Unprivileged helpers embedded in the CLI. No device nodes or mounts."""
import hashlib
import os
from pathlib import Path
import resource
import shutil
import struct
import subprocess
import sys
import tempfile
import uuid
import xml.etree.ElementTree as ET

MIB = 1 << 20
ROOT = Path("files")
DISK = Path("windows.img")
BASIC = "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7"
ESP = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def space(directory, needed):
    available = shutil.disk_usage(directory).free
    require(available >= needed, f"Insufficient space. Need {needed:,} bytes, available {available:,}")


def run(*command, data=None):
    subprocess.run(command, input=data, check=True, stdin=subprocess.DEVNULL if data is None else None)


def safe_name(name):
    require(name and name not in (".", "..") and not name.endswith((" ", ".")) and
            len(name.encode("utf-16-le")) <= 510 and
            not any(c in '/\\<>:"|?*' or ord(c) < 32 for c in name),
            f"Unsupported ISO entry {name!r}")
    return name


def extract(source, flags):
    # Parse the directory tree first. Never let an archive tool resolve paths,
    # create symlinks, restore permissions or overwrite another file.
    import pycdlib
    resource.setrlimit(resource.RLIMIT_AS, (1024 * MIB, 1024 * MIB))
    resource.setrlimit(resource.RLIMIT_CPU, (600, 620))
    image = pycdlib.PyCdlib()
    size = source.stat().st_size
    require(0 < size <= 128 * 1024 * MIB and size % 2048 == 0, "Invalid optical image length")
    image.open(str(source))
    field = "udf_path" if image.has_udf() else "joliet_path"
    require(image.has_udf() or image.has_joliet(), "Expected a UDF or Joliet Windows ISO")
    entries = []
    total = 0
    seen = set()
    for base, dirs, files in image.walk(**{field: "/"}):
        components = [] if base == "/" else base.lstrip("/").split("/")
        require(len(components) < 48, "ISO nesting limit exceeded")
        parent = ROOT.joinpath(*(safe_name(c) for c in components))
        for name in dirs + files:
            dest = parent / safe_name(name)
            key = str(dest).casefold()
            require(key not in seen and len(seen) < 100000, f"Duplicate or excessive entries at {dest}")
            seen.add(key)
            path = base.rstrip("/") + "/" + name
            rec = image.get_record(**{field: path})
            require(not rec.is_symlink(), "Links in an ISO are unsupported")
            if rec.is_dir():
                continue
            length = rec.get_data_length()
            require(0 <= length <= size, "Invalid ISO extent length")
            total += length
            require(total <= size * 2, "Excessive expanded size")
            entries.append((path, dest, length))
    for file in ("setup.exe", "sources/boot.wim", "efi/microsoft/boot/bcd"):
        require(f"files/{file}" in seen, f"ISO missing {file}")
    # Allow for the output, split parts or the intermediate NTFS capture.
    extra = max(384 * MIB, total + total // 8 + 64 * MIB)
    if "--ntfs" in flags:
        extra += 2 * total + 512 * MIB
    elif any(n >= 2**32 for _, _, n in entries):
        extra += total
    space(ROOT, total + extra + len(seen) * 8192)
    for path, dest, length in entries:
        dest.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        with dest.open("xb") as output:
            image.get_file_from_iso_fp(output, **{field: path})
            require(output.tell() == length, f"Truncated file {path}")
    image.close()
    if "--relax-win11" in flags or "--oobe" in flags:
        answer_file(flags, seen)


def answer_file(flags, seen):
    require("files/autounattend.xml" not in seen, "Existing answer file in ISO")
    arch = "amd64" if "files/efi/boot/bootx64.efi" in seen else "arm64"
    root = ET.Element("unattend", xmlns="urn:schemas-microsoft-com:unattend",
                      attrib={"xmlns:wcm": "http://schemas.microsoft.com/WMIConfig/2002/State"})

    def component(stage, name):
        settings = ET.SubElement(root, "settings", {"pass": stage})
        return ET.SubElement(settings, "component", name="Microsoft-Windows-" + name,
                             processorArchitecture=arch, publicKeyToken="31bf3856ad364e35",
                             language="neutral", versionScope="nonSxS")

    if "--relax-win11" in flags:
        commands = ET.SubElement(component("windowsPE", "Setup"), "RunSynchronous")
        for order, check in enumerate(("TPM", "SecureBoot", "RAM"), 1):
            cmd = ET.SubElement(commands, "RunSynchronousCommand", {"wcm:action": "add"})
            ET.SubElement(cmd, "Order").text = str(order)
            ET.SubElement(cmd, "Path").text = (
                r"reg add HKLM\SYSTEM\Setup\LabConfig /v Bypass" + check + "Check /t REG_DWORD /d 1 /f")
    if "--oobe" in flags:
        oobe = ET.SubElement(component("oobeSystem", "Shell-Setup"), "OOBE")
        ET.SubElement(oobe, "HideWirelessSetupInOOBE").text = "true"
        ET.SubElement(oobe, "ProtectYourPC").text = "3"
    ET.ElementTree(root).write(ROOT / "Autounattend.xml", encoding="utf-8", xml_declaration=True)


def partition(count, gpt, second=0, portable=False):
    label = "gpt" if gpt else "dos"
    primary = BASIC if gpt else "7"
    fat = ESP if gpt else "ef"
    if portable:
        primary, fat = "c", "7"
    if not second:
        primary = ESP if gpt else "c"
    table = f"label: {label}\nstart=2048,size={count},type={primary}\n"
    if second:
        table += f"start={2048 + count},size={second},type={fat}\n"
    end = 2048 + count + second + (2048 if gpt else 0)
    with DISK.open("ab") as image:
        image.truncate(end * 512)
    run("sfdisk", "--quiet", "--no-reread", "--wipe", "never", "--wipe-partitions", "never",
        DISK, data=table.encode())


def format_ntfs(size, start):
    with open("volume", "xb") as file:
        file.truncate(size)
    run("mkntfs", "-F", "-Q", "-s", "512", "-p", str(start), "-H", "255", "-S", "63",
        "-L", "WINDOWS", "volume")


def copy_volume(offset):
    with DISK.open("r+b") as target, open("volume", "rb") as src:
        target.seek(offset)
        while chunk := src.read(4 * MIB):
            if chunk.count(0) == len(chunk):
                target.seek(len(chunk), 1)
            else:
                target.write(chunk)


def ntfs(gpt):
    size = sum(p.stat().st_size for p in ROOT.rglob("*") if p.is_file())
    size = (size + size // 8 + 256 * MIB) // MIB * MIB
    space(".", size * 3)
    format_ntfs(size, 2048)
    run("wimlib-imagex", "capture", ROOT, "media.wim", "Setup", "--compress=none", "--quiet")
    run("wimlib-imagex", "apply", "media.wim", "1", "volume", "--quiet")
    partition(size // 512, gpt, 2048)
    copy_volume(MIB)
    with DISK.open("r+b") as dst:
        dst.seek(MIB + size)
        driver = Path("uefi-ntfs.img").read_bytes()
        require(len(driver) == MIB, "Invalid UEFI:NTFS image")
        dst.write(driver)


def persistence(source, output, mib, label):
    require(not os.path.lexists(output), "Output already exists")
    require(source.is_file() and 64 <= mib <= 1024 * 1024, "Invalid source or persistence size")
    with source.open("rb") as f:
        mbr = f.read(512)
        f.seek(16 * 2048 + 1)
        require(f.read(5) == b"CD001", "Missing ISO 9660 descriptor")
    require(mbr[510:] == b"\x55\xaa", "Expected an MBR hybrid ISO")
    slots = [mbr[i:i+16] for i in range(446, 510, 16)]
    require(not any(slot[4] == 0xee for slot in slots), "GPT hybrid images are unsupported")
    require(bytes(16) in slots and any(slots[i] != bytes(16) for i in range(4)), "Need a free MBR slot")
    start = (source.stat().st_size + MIB - 1) // MIB * 2048
    for slot in slots:
        lba, length = struct.unpack_from("<II", slot, 8)
        require(lba + length <= start, "Partition extends beyond the ISO")
    require(start + mib * 2048 <= 0xffffffff, "MBR size limit exceeded")
    space(output.parent, (start * 512) + mib * MIB * 2 + 32 * MIB)
    with tempfile.TemporaryDirectory(dir=output.parent) as work:
        tmp = Path(work)
        disk = tmp / "live.img"
        volume = tmp / "ext4"
        tree = tmp / "data"
        tree.mkdir()
        if label == "persistence":
            (tree / "persistence.conf").write_text("/ union\n")
        run("mkfs.ext4", "-q", "-F", "-d", tree, "-L", label, volume, f"{mib}M")
        shutil.copyfile(source, disk)
        with disk.open("r+b") as f, volume.open("rb") as ext4:
            f.seek(446 + slots.index(bytes(16)) * 16)
            f.write(struct.pack("<B3sB3sII", 0, b"\xfe\xff\xff", 0x83, b"\xfe\xff\xff", start, mib * 2048))
            f.seek(start * 512)
            shutil.copyfileobj(ext4, f, MIB)
            f.flush()
            os.fsync(f.fileno())
        os.link(disk, output)


def portable(index, gib):
    # Prepare Windows offline. Microsoft BCDBoot runs later from the WinPE
    # included on this same drive. Drive letters are never guessed.
    require(index > 0 and 32 <= gib <= 1024, "Use a positive WIM index and a 32–1024 GiB disk")
    files = {str(p.relative_to(ROOT)).lower(): p for p in ROOT.rglob("*")}
    source = files.get("sources/install.wim") or files.get("sources/install.esd")
    require(source is not None, "Windows To Go requires install.wim or install.esd")
    run("wimlib-imagex", "info", source, str(index))
    space(".", (2 * gib + 1) * 1024 * MIB)
    deploy_portable(files, source, index, gib * 1024)


def deploy_portable(files, source, index, size_mib):
    boot = max(1024, files["sources/boot.wim"].stat().st_size // MIB + 256)
    sectors = boot * 2048
    windows = (size_mib - boot - 1) * MIB
    require(windows >= 128 * MIB, "Windows partition too small")
    format_ntfs(windows, 2048 + sectors)
    run("wimlib-imagex", "apply", source, str(index), "volume")
    marker = "WTG-" + uuid.uuid4().hex
    Path("marker").write_text(marker)
    run("ntfscp", "-f", "volume", "marker", "/" + marker)
    partition(sectors, False, windows // 512, portable=True)
    copy_volume((boot + 1) * MIB)
    Path("pe/sources").mkdir(parents=True)
    for name in ("efi", "boot", "sources/boot.wim", "bootmgr", "bootmgr.efi"):
        if name in files:
            files[name].rename(Path("pe") / name)
    Path("pe/san.xml").write_text(
        '<unattend xmlns="urn:schemas-microsoft-com:unattend"><settings pass="offlineServicing">'
        '<component name="Microsoft-Windows-PartitionManager" processorArchitecture="amd64" '
        'publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS">'
        '<SanPolicy>4</SanPolicy></component></settings></unattend>')
    script = f"""@echo off
setlocal
set "OSVOL="
for %%D in (C D E F G H I J K L M N O P Q R S T U V W X Y Z) do (
  if exist %%D:\\{marker} (
    if defined OSVOL exit /b 1
    set OSVOL=%%D:
  )
)
if not defined OSVOL exit /b 1
if not exist %OSVOL%\\Windows\\System32\\winload.efi exit /b 1
dism /Image:%OSVOL%\\ /Apply-Unattend:%~dp0san.xml || exit /b 1
bcdboot %OSVOL%\\Windows /s %~d0 /f UEFI /c || exit /b 1
echo Boot files ready. Reboot from this USB drive.
"""
    Path("pe/Finalize.cmd").write_bytes(script.replace("\n", "\r\n").encode("ascii"))
    drive = "windows.img@@1048576"
    run("mformat", "-i", drive, "-F", "-H", "2048", "-T", str(sectors), "-v", "WINPE", "::")
    run("mcopy", "-i", drive, "-s", *Path("pe").iterdir(), "::/")
    print("Manual step required in WinPE: Shift+F10, then run Finalize.cmd from the WINPE volume.")


def download(url, output, digest):
    import urllib.parse
    import urllib.request

    def validate(location):
        u = urllib.parse.urlsplit(location)
        hosts = ("microsoft.com", "ubuntu.com", "debian.org", "fedoraproject.org", "archlinux.org")
        require(u.scheme == "https" and u.hostname and not u.username and u.port in (443, None)
                and any(u.hostname == h or u.hostname.endswith("." + h) for h in hosts),
                "Use an official HTTPS download link")

    class Redirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, req, fp, code, msg, headers, newurl):
            validate(newurl)
            return super().redirect_request(req, fp, code, msg, headers, newurl)

    validate(url)
    require(len(digest) == 64 and all(c in "0123456789abcdef" for c in digest.lower()), "Expected SHA-256")
    require(not os.path.lexists(output), "Output exists")
    with tempfile.TemporaryDirectory(dir=output.parent) as directory:
        tmp = Path(directory) / "download.iso"
        sha = hashlib.sha256()
        with urllib.request.build_opener(Redirect).open(url, timeout=60) as src, tmp.open("xb") as dst:
            total = int(src.headers.get("Content-Length", 0))
            require(0 < total <= 128 * 1024 * MIB and src.status == 200, "Invalid download length")
            space(directory, total + 16 * MIB)
            while block := src.read(2 * MIB):
                require(dst.tell() + len(block) <= total, "Download longer than advertised")
                sha.update(block)
                dst.write(block)
            require(dst.tell() == total and sha.hexdigest() == digest.lower(), "SHA-256 mismatch or incomplete ISO")
            dst.flush()
            os.fsync(dst.fileno())
        os.link(tmp, output)
        print(f"Verified {output}")


def main():
    require(os.geteuid() != 0, "Run image preparation and downloads without sudo")
    os.umask(0o077)
    os.environ["MTOOLSRC"] = "/dev/null"
    action, *args = sys.argv[1:]
    if action == "extract":
        # Use a separate mount and network namespace when the host enables
        # unprivileged user namespaces. Never retry a failed extraction outside it.
        sandbox = shutil.which("bwrap")
        if sandbox and subprocess.run([sandbox, "--unshare-all", "--ro-bind", "/usr", "/usr",
                                      "--ro-bind", "/lib", "/lib", "--ro-bind-try", "/lib64", "/lib64",
                                      "--", "/usr/bin/true"], stderr=subprocess.DEVNULL).returncode == 0:
            cmd = [sandbox, "--die-with-parent", "--unshare-all", "--new-session",
                   "--ro-bind", "/usr", "/usr", "--ro-bind", "/lib", "/lib",
                   "--ro-bind-try", "/lib64", "/lib64", "--dev", "/dev", "--proc", "/proc",
                   "--ro-bind", args[0], "/source.iso", "--bind", str(ROOT.absolute()), "/out/files",
                   "--chdir", "/out"]
            if sys.prefix != sys.base_prefix:
                cmd.extend(["--ro-bind", sys.prefix, sys.prefix])
            # The parent CLI embeds this script with python -c.
            code = sys.orig_argv[sys.orig_argv.index("-c") + 1]
            os.execv(sandbox, cmd + ["--", sys.executable, "-P", "-B", "-c", code, "isolated", "/source.iso", *args[1:]])
        print("Namespace isolation unavailable. Using bounded, path-checked extraction as a regular user.", file=sys.stderr)
        extract(Path(args[0]), args[1:])
    elif action == "isolated":
        extract(Path(args[0]), args[1:])
    elif action == "gpt":
        partition(int(args[0]), True)
    elif action == "ntfs":
        ntfs("--gpt" in args)
    elif action == "portable":
        portable(int(args[0]), int(args[1]))
    elif action == "persistence":
        require(len(args) in (3, 4), "persistence IMAGE OUTPUT MiB [persistence|writable]")
        label = args[3] if len(args) == 4 else "persistence"
        require(label in ("persistence", "writable"), "Unsupported persistence label")
        persistence(Path(args[0]), Path(args[1]), int(args[2]), label)
    elif action == "download":
        require(len(args) == 3, "download URL OUTPUT SHA256")
        download(args[0], Path(args[1]), args[2])
    else:
        raise ValueError("Unknown media command")


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        sys.exit(f"Media preparation failed: {error}")
