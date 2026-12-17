# SPDX-License-Identifier: GPL-3.0-or-later
import hashlib
import os
import subprocess
from pathlib import Path
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET

sys.path.insert(0, "src")
import media


class MediaTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.addCleanup(os.chdir, Path.cwd())
        os.chdir(self.tmp.name)

    def test_names(self):
        for name in ("../bad", "CON:in", "file.", ".", "..", "c\\d", "\0"):
            with self.assertRaises(ValueError):
                media.safe_name(name)

    def test_url_and_digest(self):
        for url in ("http://ubuntu.com/file", "https://ubuntu.com.example.org/x",
                    "https://debian.org@example.org/file", "file:///etc/hosts"):
            with self.assertRaises(ValueError):
                media.download(url, Path("bad"), hashlib.sha256().hexdigest())
        self.assertFalse(Path("bad").exists())

    def test_options_have_no_embedded_password(self):
        media.ROOT.mkdir()
        media.answer_file(["--relax-win11", "--oobe"], {"files/efi/boot/bootx64.efi"})
        tree = ET.parse(media.ROOT / "Autounattend.xml")
        self.assertEqual(len(tree.findall(".//{*}RunSynchronousCommand")), 3)
        self.assertIsNone(tree.find(".//{*}Password"))
        self.assertEqual(tree.find(".//{*}ProtectYourPC").text, "3")

    def test_space_check(self):
        with self.assertRaisesRegex(ValueError, "Insufficient"):
            media.space(".", 1 << 62)

    def test_persistence(self):
        mbr = bytearray(512)
        mbr[510:] = b"\x55\xaa"
        mbr[450] = 0x17
        source, output = Path("live.iso"), Path("live.img")
        content = mbr + bytes(1024 * 1024 - 512)
        content[32769:32774] = b"CD001"
        source.write_bytes(content)
        media.persistence(source, output, 64, "persistence")
        self.assertEqual(output.stat().st_size, 65 * media.MIB)
        with output.open("rb") as f:
            self.assertEqual(f.read(462), mbr[:462])
            f.seek(media.MIB + 1024 + 56)
            self.assertEqual(f.read(2), b"\x53\xef")
        with self.assertRaisesRegex(ValueError, "Output already exists"):
            media.persistence(source, output, 64, "persistence")

    def test_portable_partition_layout(self):
        # A small synthetic WIM exercises NTFS deployment and the WinPE
        # handoff without redistributing Microsoft binaries or booting Windows.
        os.environ["MTOOLSRC"] = "/dev/null"
        Path("input").mkdir()
        Path("input/example.txt").write_bytes(b"fixture")
        Path("files/sources").mkdir(parents=True)
        Path("files/sources/boot.wim").write_bytes(b"boot")
        source = Path("files/sources/install.wim")
        media.run("wimlib-imagex", "capture", "input", source, "Test", "--quiet")
        media.deploy_portable({"sources/boot.wim":Path("files/sources/boot.wim")}, source, 1, 1153)
        script = subprocess.check_output(["mtype", "-i", "windows.img@@1048576", "::/Finalize.cmd"])
        self.assertIn(b"bcdboot", script)
        self.assertEqual(subprocess.check_output(["ntfscat", "volume", "/example.txt"]), b"fixture")
        self.assertEqual(media.DISK.stat().st_size, 1153 * media.MIB)

    def test_no_output_for_invalid_media(self):
        media.ROOT.mkdir()
        source = Path("bad.iso")
        source.write_bytes(b"invalid")
        with self.assertRaises(ValueError):
            media.extract(source, [])
        self.assertFalse(list(media.ROOT.iterdir()))


if __name__ == "__main__":
    unittest.main()
