# SPDX-License-Identifier: GPL-3.0-or-later
"""Run in a virtual X server. No privileges or USB devices required."""
import hashlib
import os
import sys
import time
import tkinter as tk
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, "src")
from gui import Window, gui_language

for env, expected in (
    ({}, "en"),
    ({"LANG": "C.UTF-8", "LANGUAGE": "ru"}, "en"),
    ({"LANG": "ru_RU.UTF-8"}, "ru"),
    ({"LANG": "en_US.UTF-8", "LC_MESSAGES": "ru_RU.UTF-8"}, "ru"),
    ({"LANG": "ru_RU.UTF-8", "LC_ALL": "POSIX"}, "en"),
    ({"LANG": "es_ES.UTF-8", "LANGUAGE": "es:ru_RU:en"}, "ru"),
    ({"LANG": "fr_FR.UTF-8"}, "en"),
):
    assert gui_language(env) == expected, env

root = tk.Tk()
binary = str(Path("target/release/rufus-linux").resolve())
app = Window(root, binary)
for tab in range(3):
    app.tabs.select(tab)
    root.update()
    assert app.tabs.index("current") == tab
app.mode.current(5)
app.options()
root.update()
assert app.size.winfo_manager() and not app.choices.winfo_manager()
app.mode.current(0)
app.options()
app.image.set("Cargo.toml")
app.hash("SHA-256")
for _ in range(100):
    root.update()
    if not app.process:
        break
    time.sleep(0.03)
assert app.digest.get() == hashlib.sha256(Path("Cargo.toml").read_bytes()).hexdigest()
root.destroy()

# Test both widget trees and reject simulated destructive operations. Never
# invoke disk commands, even if this test is run on a machine with real USBs.
for locale, expected in (
    ("C.UTF-8", ("en", "Rufus for Linux", "Write USB", "Confirm erasure", "Continue?", "MiB/s")),
    ("ru_RU.UTF-8", ("ru", "Rufus для Linux", "Записать USB", "Подтвердите стирание", "Продолжить?", "МиБ/с")),
):
    language, title, first_tab, confirm, question, rate_unit = expected
    with patch.dict(os.environ, {"LC_ALL": locale, "LANGUAGE": ""}):
        root = tk.Tk()
        try:
            app = Window(root, binary)
            assert root.title() == title
            assert app.tabs.tab(0, "text") == first_tab
            assert root.tk.call("::msgcat::mclocale") == language
            app.devices = [{"path": "/dev/mock-usb", "description": "diskseq=23"}]
            app.target["values"] = ["/dev/mock-usb   diskseq=23"]
            app.target.current(0)
            app.image.set("Cargo.toml")
            with patch("gui.messagebox.askyesno", return_value=False) as ask, patch.object(app, "start") as start:
                for operation in ("write", "capacity"):
                    app.io(operation)
                    prompt_title, prompt_body = ask.call_args.args
                    assert prompt_title == confirm
                    assert "/dev/mock-usb" in prompt_body and prompt_body.endswith(question)
                    assert ask.call_args.kwargs["default"] == "no"
                assert ask.call_count == 2
                start.assert_not_called()
            app.recent = []
            app.messages.put('{"event":"progress","phase":"verify","bytes":1,"total":2,'
                             '"bytes_per_second":1048576,"eta_seconds":3}')
            app.poll()
            assert "50.0%" in app.status.get() and ("1.0 " + rate_unit) in app.status.get()
        finally:
            root.destroy()
