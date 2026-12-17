# SPDX-License-Identifier: GPL-3.0-or-later
"""Desktop client. Keep the UI unprivileged and send arguments without a shell."""
import json
import os
from pathlib import Path
import queue
import re
import shutil
import subprocess
import sys
import threading
import tkinter as tk
from tkinter import filedialog, messagebox, ttk

BG, INK, BLUE = "#f2f5fa", "#132840", "#1854c4"
MUTED, WHITE = "#486078", "#ffffff"
FONT = "DejaVu Sans"

PROGRESS_PHASES = {"write": "Writing", "verify": "Verifying", "fill": "Filling", "scan": "Scanning"}
RUSSIAN = {
    "Rufus for Linux": "Rufus для Linux",
    "for Linux": "для Linux",
    "Write USB": "Записать USB",
    "Create image": "Создать образ",
    "Check": "Проверить",
    "Source image  ·  IMG or hybrid ISO": "Исходный образ  ·  IMG или гибридный ISO",
    "USB drive": "USB-накопитель",
    "Refresh": "Обновить",
    "Also show external USB SSDs": "Показать также внешние USB-SSD",
    "Unmount all partitions on the USB drive. Writing will erase its data.": "Размонтируйте все разделы флешки. Запись уничтожит её данные.",
    "Check without writing": "Проверить без записи",
    "Write image": "Записать образ",
    "Source ISO": "Исходный ISO",
    "New image file": "Новый файл образа",
    " MiB": " МиБ",
    "Skip Windows 11 TPM, Secure Boot and RAM checks": "Windows 11 без проверки TPM, Secure Boot и RAM",
    "Simplify OOBE": "Упростить OOBE",
    "File to checksum": "Файл для вычисления контрольной суммы",
    "To test a drive, select it on the Write USB tab.": "Для теста диска выберите накопитель на вкладке «Записать USB».",
    "Read all blocks": "Прочитать все блоки",
    "Test capacity (erases drive)…": "Проверить ёмкость со стиранием…",
    "Ready to start": "Готово к работе",
    "Stop": "Остановить",
    "Browse…": "Обзор…",
    "Select a drive": "Выберите накопитель",
    "No USB drives available": "Нет доступных USB-накопителей",
    "Select a USB drive first.": "Сначала выберите USB-накопитель.",
    "Select an existing image file.": "Выберите существующий файл образа.",
    "Confirm erasure": "Подтвердите стирание",
    "Install pkexec and a Polkit authentication agent to access the drive.": "Для доступа к диску установите pkexec и агент Polkit.",
    "To write a drive, install the package or launch the AppImage with --appimage-extract-and-run.": "Для записи установите пакет или запустите AppImage с --appimage-extract-and-run.",
    "Select a source ISO and a new image file.": "Укажите исходный ISO и новый файл образа.",
    "Select a file.": "Выберите файл.",
    "Working…": "Выполняется…",
    "Stopped": "Остановлено",
    "Operation failed": "Операция завершилась с ошибкой",
    "Done": "Готово",
    "Stopping and syncing…": "Остановка и синхронизация…",
    "Wait for the operation to finish or stop writing.": "Дождитесь окончания операции или остановите запись.",
    "The test will overwrite every block on this drive.": "Тест перезапишет каждый блок на диске.",
    "Writing will erase the data on this drive.": "Запись уничтожит данные на диске.",
    "{}\n\n{}\n\nContinue?": "{}\n\n{}\n\nПродолжить?",
    "Exit code {}": "Код {}",
    "{phase}   {progress:.1f}%    {rate:.1f} MiB/s    {eta} s remaining": "{phase}   {progress:.1f}%    {rate:.1f} МиБ/с    Осталось {eta} с",
    "Start the GUI as your regular user.": "Запустите графический интерфейс от обычного пользователя.",
    "Save image": "Сохранить образ",
    "Open file": "Открыть файл",
    "Preview": "Предварительная версия",
    "Debian Live · persistence / ext4": "Debian Live · сохранение изменений / ext4",
    "Ubuntu Live · writable / ext4": "Ubuntu Live · сохранение изменений / ext4",
    "Writing": "Запись",
    "Verifying": "Проверка",
    "Filling": "Заполнение",
    "Scanning": "Чтение",
}


def gui_language(environ):
    """Select Russian from the user's message locale, without requiring locale data."""
    locale = next((environ[key] for key in ("LC_ALL", "LC_MESSAGES", "LANG") if environ.get(key)), "C")
    locale_name = re.split(r"[.@]", locale.lower(), 1)[0]
    if locale_name in ("c", "posix"):
        return "en"
    # GNU/Linux desktops can set a colon-separated preferred language list.
    for preference in environ.get("LANGUAGE", "").split(":") + [locale]:
        language = re.split(r"[-_.@]", preference.lower(), 1)[0]
        if language in ("en", "ru"):
            return language
    return "en"


class Window:
    def __init__(self, root, binary):
        language = gui_language(os.environ)
        catalog = RUSSIAN if language == "ru" else {}
        def translate(text):
            return catalog.get(text, text)
        self._ = _ = translate
        # Set the locale of Tk's own file pickers and message-box buttons too.
        root.tk.call("::msgcat::mclocale", language)
        self.root, self.binary = root, binary
        self.process = None
        self.messages = queue.Queue()
        self.devices = []
        root.title(_("Rufus for Linux"))
        root.configure(bg=BG)
        root.minsize(740, 600)
        root.option_add("*Font", (FONT, 10))
        style = ttk.Style(root)
        style.theme_use("clam")
        style.configure(".", font=(FONT, 10), background=WHITE, foreground=INK)
        style.configure("TButton", padding=(12, 9), background="#e7efff", foreground=BLUE, borderwidth=0)
        style.map("TButton", background=[("active", "#d6e5ff")])
        style.configure("Accent.TButton", background=BLUE, foreground=WHITE, font=(FONT, 10, "bold"))
        style.map("Accent.TButton", foreground=[("disabled", "#425978")], background=[("disabled", "#dce5f1"), ("active", "#123d94")])
        style.configure("TEntry", padding=8, bordercolor="#c4cfde")
        style.configure("TCombobox", padding=7, bordercolor="#c4cfde")
        style.map("TCombobox", fieldbackground=[("readonly", WHITE)])
        style.configure("TNotebook", borderwidth=0, background=BG)
        style.configure("TNotebook.Tab", padding=(20, 11), background=BG, foreground=MUTED)
        style.map("TNotebook.Tab", background=[("selected", WHITE)], foreground=[("selected", BLUE)])
        style.configure("TProgressbar", background=BLUE, troughcolor="#e1e8f2", thickness=8)
        top = tk.Frame(root, bg=INK, padx=26, pady=17)
        top.pack(fill="x")
        tk.Label(top, text="Rufus", font=(FONT, 21, "bold"), bg=INK, fg=WHITE).pack(side="left")
        tk.Label(top, text=_("for Linux"), font=(FONT, 14), bg=INK, fg="#bdcdf0").pack(side="left", padx=10)
        version = subprocess.check_output([binary, "--version"], text=True).split()[-1]
        tk.Label(top, text=version + "   •   " + _("Preview"), font=(FONT, 10), bg=INK, fg="#bcd5ff").pack(side="right")
        self.tabs = ttk.Notebook(root)
        self.tabs.pack(fill="both", expand=True, padx=22, pady=(16, 10))
        self.write, self.build, self.check = [ttk.Frame(self.tabs, padding=20) for _ in range(3)]
        for page, title in zip((self.write, self.build, self.check), (_("Write USB"), _("Create image"), _("Check"))):
            self.tabs.add(page, text=title)
        self.image = tk.StringVar()
        self.destination = tk.StringVar()
        self.fixed = tk.BooleanVar()
        self.compat = tk.BooleanVar()
        self.oobe = tk.BooleanVar()
        self.picker(self.write, _("Source image  ·  IMG or hybrid ISO"), self.image)
        self.label(self.write, _("USB drive"))
        row = self.row(self.write)
        self.target = ttk.Combobox(row, state="readonly", width=60)
        self.target.pack(side="left", fill="x", expand=True)
        ttk.Button(row, text=_("Refresh"), command=self.refresh).pack(side="right", padx=(10, 0))
        ttk.Checkbutton(self.write, text=_("Also show external USB SSDs"), variable=self.fixed,
                        command=self.refresh).pack(anchor="w", pady=(8, 12))
        self.label(self.write, _("Unmount all partitions on the USB drive. Writing will erase its data."), "#9a450e")
        row = self.row(self.write)
        self.pre = ttk.Button(row, text=_("Check without writing"), command=lambda: self.io("dry"))
        self.pre.pack(side="left")
        self.go = ttk.Button(row, text=_("Write image"), style="Accent.TButton", command=lambda: self.io("write"))
        self.go.pack(side="right")
        self.picker(self.build, _("Source ISO"), self.image)
        self.picker(self.build, _("New image file"), self.destination, save=True)
        row = self.row(self.build)
        self.mode = ttk.Combobox(row, state="readonly", width=38, values=(
            "Windows · UEFI / MBR / FAT32", "Windows · UEFI / GPT / FAT32",
            "Windows · BIOS + UEFI / MBR / FAT32", "Windows · UEFI:NTFS / MBR",
            "Windows · UEFI:NTFS / GPT", _("Debian Live · persistence / ext4"),
            _("Ubuntu Live · writable / ext4")))
        self.mode.current(0)
        self.mode.pack(side="left", expand=True, fill="x")
        self.mode.bind("<<ComboboxSelected>>", self.options)
        self.size = ttk.Spinbox(row, from_=64, to=1048576, width=9)
        self.size.set("4096")
        self.size_unit = ttk.Label(row, text=_(" MiB"))
        self.choices = self.row(self.build)
        ttk.Checkbutton(self.choices, text=_("Skip Windows 11 TPM, Secure Boot and RAM checks"),
                        variable=self.compat).pack(side="left")
        ttk.Checkbutton(self.choices, text=_("Simplify OOBE"), variable=self.oobe).pack(side="right")
        self.make = ttk.Button(self.build, text=_("Create image"), style="Accent.TButton", command=self.prepare)
        self.make.pack(anchor="e", pady=(10, 0))
        self.picker(self.check, _("File to checksum"), self.image)
        row = self.row(self.check)
        for algorithm in ("SHA-256", "SHA-512"):
            ttk.Button(row, text=algorithm, command=lambda a=algorithm: self.hash(a)).pack(side="left", padx=(0, 8))
        self.digest = tk.StringVar()
        ttk.Entry(self.check, textvariable=self.digest, state="readonly").pack(fill="x", pady=(8, 14))
        self.label(self.check, _("To test a drive, select it on the Write USB tab."))
        row = self.row(self.check)
        ttk.Button(row, text=_("Read all blocks"), command=lambda: self.io("scan")).pack(side="left")
        ttk.Button(row, text=_("Test capacity (erases drive)…"),
                   command=lambda: self.io("capacity")).pack(side="right")
        footer = ttk.Frame(root, padding=(20, 12))
        footer.pack(fill="x", padx=22, pady=(0, 18))
        self.status = tk.StringVar(value=_("Ready to start"))
        self.bar = ttk.Progressbar(footer, maximum=100)
        self.bar.pack(fill="x", pady=(2, 10))
        row = self.row(footer)
        self.stop = ttk.Button(row, text=_("Stop"), state="disabled", command=self.cancel)
        self.stop.pack(side="right")
        ttk.Label(row, textvariable=self.status, wraplength=550).pack(side="left")
        root.protocol("WM_DELETE_WINDOW", self.close)
        self.refresh()
        self.poll()

    @staticmethod
    def row(parent):
        row = ttk.Frame(parent)
        row.pack(fill="x", pady=4)
        return row

    @staticmethod
    def label(parent, text, color=INK):
        ttk.Label(parent, text=text, foreground=color, wraplength=660).pack(anchor="w", pady=(0, 4))

    def picker(self, parent, title, value, save=False):
        _ = self._
        self.label(parent, title)
        row = self.row(parent)
        ttk.Entry(row, textvariable=value).pack(side="left", fill="x", expand=True)

        def browse():
            name = (filedialog.asksaveasfilename(title=_("Save image"), defaultextension=".img") if save
                    else filedialog.askopenfilename(title=_("Open file")))
            if name:
                value.set(name)
        ttk.Button(row, text=_("Browse…"), command=browse).pack(side="right", padx=(10, 0))
        ttk.Frame(parent, height=9).pack()

    def options(self, *_):
        if self.mode.current() >= 5:
            self.choices.pack_forget()
            self.size.pack(side="left", padx=(10, 0))
            self.size_unit.pack(side="left")
        else:
            self.size.pack_forget()
            self.size_unit.pack_forget()
            self.choices.pack(fill="x", before=self.make)

    def refresh(self):
        _ = self._
        args = [self.binary, "--json", "list"] + (["--allow-fixed-usb"] if self.fixed.get() else [])
        try:
            rows = subprocess.check_output(args, text=True, stderr=subprocess.PIPE)
            self.devices = [json.loads(line) for line in rows.splitlines()]
        except (OSError, ValueError, subprocess.CalledProcessError) as err:
            self.devices = []
            self.status.set(str(err))
        self.target["values"] = [d["path"] + "   " + d["description"].replace("\t", "  ") for d in self.devices]
        self.target.set(_("Select a drive") if self.devices else _("No USB drives available"))
        for button in (self.pre, self.go):
            button.configure(state="normal" if self.devices else "disabled")

    def io(self, action):
        _ = self._
        index = self.target.current()
        if index < 0:
            return messagebox.showwarning("Rufus", _("Select a USB drive first."))
        dev = self.devices[index]
        seq = re.search(r"diskseq=(\d+)", dev["description"])[1]
        if action in ("dry", "write"):
            if not Path(self.image.get()).is_file():
                return messagebox.showwarning("Rufus", _("Select an existing image file."))
            args = ["write", os.path.abspath(self.image.get()), dev["path"],
                    "--dry-run" if action == "dry" else "--erase"]
        else:
            args = ["scan", dev["path"]] if action == "scan" else ["capacity-test", dev["path"], "--erase"]
        args += ["--diskseq", seq]
        if self.fixed.get():
            args.append("--allow-fixed-usb")
        if "--erase" in args:
            warning = _("The test will overwrite every block on this drive." if action == "capacity"
                        else "Writing will erase the data on this drive.")
            body = _("{}\n\n{}\n\nContinue?").format(warning, self.target.get())
            if not messagebox.askyesno(_("Confirm erasure"), body, default="no", icon="warning"):
                return
        if not shutil.which("pkexec"):
            return messagebox.showerror("Rufus", _("Install pkexec and a Polkit authentication agent to access the drive."))
        # FUSE AppImage mounts may be private to the desktop user.
        binary = self.binary
        if os.environ.get("APPIMAGE") and not os.access(self.binary, os.W_OK):
            installed = Path("/usr/bin/rufus-linux")
            if not installed.is_file() or installed.stat().st_uid != 0:
                return messagebox.showerror("Rufus", _("To write a drive, install the package or launch the AppImage with --appimage-extract-and-run."))
            binary = str(installed)
        self.start(["pkexec", binary, "--json", "--cancel-stdin", *args], disk=True)

    def prepare(self):
        _ = self._
        if not self.image.get() or not self.destination.get():
            return messagebox.showwarning("Rufus", _("Select a source ISO and a new image file."))
        mode = self.mode.current()
        if mode >= 5:
            args = ["persistence", self.image.get(), self.destination.get(), self.size.get(),
                    "persistence" if mode == 5 else "writable"]
        else:
            flags = [[], ["--gpt"], ["--bios"], ["--ntfs"], ["--ntfs", "--gpt"]][mode]
            args = ["windows-image", self.image.get(), self.destination.get(), *flags]
            if self.compat.get():
                args.append("--relax-win11")
            if self.oobe.get():
                args.append("--oobe")
        self.start([self.binary, *args])

    def hash(self, algorithm):
        _ = self._
        if Path(self.image.get()).is_file():
            self.digest.set("")
            self.start([self.binary, "checksum", self.image.get()] + (["--sha512"] if algorithm == "SHA-512" else []))
        else:
            messagebox.showwarning("Rufus", _("Select a file."))

    def start(self, args, disk=False):
        _ = self._
        if self.process:
            return
        try:
            process = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                       stderr=subprocess.STDOUT, text=True, errors="replace")
        except OSError as error:
            return messagebox.showerror("Rufus", str(error))
        self.process = process
        self.status.set(_("Working…"))
        self.bar.configure(value=0)
        self.stop.configure(state="normal" if disk else "disabled")
        self.recent = []

        def reader():
            for line in process.stdout:
                self.messages.put(line.strip())
            self.messages.put(process.wait())
        threading.Thread(target=reader, daemon=True).start()

    def poll(self):
        _ = self._
        while not self.messages.empty():
            data = self.messages.get()
            if isinstance(data, int):
                self.process = None
                self.stop.configure(state="disabled")
                if data:
                    self.status.set(_("Stopped") if data == 130 else _("Operation failed"))
                    messagebox.showerror("Rufus", "\n".join(self.recent[-5:]) or _("Exit code {}").format(data))
                else:
                    self.status.set(_("Done"))
                    self.bar.configure(value=100)
                continue
            if re.fullmatch("[a-f0-9]{64}|[a-f0-9]{128}", data):
                self.digest.set(data)
                continue
            try:
                item = json.loads(data)
                if item["event"] == "progress":
                    progress = 100 * item["bytes"] / item["total"]
                    self.bar.configure(value=progress)
                    phase = PROGRESS_PHASES.get(item["phase"], item["phase"])
                    data = _("{phase}   {progress:.1f}%    {rate:.1f} MiB/s    {eta} s remaining").format(
                        phase=_(phase), progress=progress, rate=item["bytes_per_second"] / 1048576,
                        eta=item["eta_seconds"])
                else:
                    data = item["message"]
            except (ValueError, TypeError, KeyError):
                pass
            self.recent = self.recent[-4:] + [data]
            self.status.set(data[:140])
        self.root.after(100, self.poll)

    def cancel(self):
        _ = self._
        if self.process and self.process.stdin:
            self.process.stdin.close()
            self.stop.configure(state="disabled")
            self.status.set(_("Stopping and syncing…"))

    def close(self):
        _ = self._
        if self.process:
            return messagebox.showinfo("Rufus", _("Wait for the operation to finish or stop writing."))
        self.root.destroy()


if __name__ == "__main__":
    if os.geteuid() == 0:
        text = "Start the GUI as your regular user."
        sys.exit(RUSSIAN[text] if gui_language(os.environ) == "ru" else text)
    main = tk.Tk()
    Window(main, sys.argv[1])
    main.mainloop()
