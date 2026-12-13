# SPDX-License-Identifier: GPL-3.0-or-later
"""Run in a virtual X server. No privileges or USB devices required."""
import hashlib
import sys
import time
import tkinter as tk
from pathlib import Path

sys.path.insert(0, "src")
from gui import Window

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
