# SPDX-License-Identifier: GPL-3.0-or-later
import hashlib
import os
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
        source.write_bytes(mbr + bytes(1024 * 1024 - 512))
        media.persistence(source, output, 64, "persistence")
        self.assertEqual(output.stat().st_size, 65 * media.MIB)
        with output.open("rb") as f:
            self.assertEqual(f.read(462), mbr[:462])
            f.seek(media.MIB + 1024 + 56)
            self.assertEqual(f.read(2), b"\x53\xef")
        with self.assertRaises(FileExistsError):
            media.persistence(source, output, 64, "persistence")

    def test_no_output_for_invalid_media(self):
        media.ROOT.mkdir()
        source = Path("bad.iso")
        source.write_bytes(b"invalid")
        with self.assertRaises(ValueError):
            media.extract(source, [])
        self.assertFalse(list(media.ROOT.iterdir()))


if __name__ == "__main__":
    unittest.main()
