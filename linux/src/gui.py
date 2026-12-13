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


class Window:
    def __init__(self, root, binary):
        self.root, self.binary = root, binary
        self.process = None
        self.messages = queue.Queue()
        self.devices = []
        root.title("Rufus для Linux")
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
        tk.Label(top, text="для Linux", font=(FONT, 14), bg=INK, fg="#bdcdf0").pack(side="left", padx=10)
        version = subprocess.check_output([binary, "--version"], text=True).split()[-1]
        tk.Label(top, text=version + "   •   Preview", font=(FONT, 10), bg=INK, fg="#bcd5ff").pack(side="right")
        self.tabs = ttk.Notebook(root)
        self.tabs.pack(fill="both", expand=True, padx=22, pady=(16, 10))
        self.write, self.build, self.check = [ttk.Frame(self.tabs, padding=20) for _ in range(3)]
        for page, title in zip((self.write, self.build, self.check), ("Записать USB", "Создать образ", "Проверить")):
            self.tabs.add(page, text=title)
        self.image = tk.StringVar()
        self.destination = tk.StringVar()
        self.fixed = tk.BooleanVar()
        self.compat = tk.BooleanVar()
        self.oobe = tk.BooleanVar()
        self.picker(self.write, "Исходный образ  ·  IMG или гибридный ISO", self.image)
        self.label(self.write, "USB-накопитель")
        row = self.row(self.write)
        self.target = ttk.Combobox(row, state="readonly", width=60)
        self.target.pack(side="left", fill="x", expand=True)
        ttk.Button(row, text="Обновить", command=self.refresh).pack(side="right", padx=(10, 0))
        ttk.Checkbutton(self.write, text="Показать также внешние USB-SSD", variable=self.fixed,
                        command=self.refresh).pack(anchor="w", pady=(8, 12))
        self.label(self.write, "Размонтируйте все разделы флешки. Запись уничтожит её данные.", "#9a450e")
        row = self.row(self.write)
        self.pre = ttk.Button(row, text="Проверить без записи", command=lambda: self.io("dry"))
        self.pre.pack(side="left")
        self.go = ttk.Button(row, text="Записать образ", style="Accent.TButton", command=lambda: self.io("write"))
        self.go.pack(side="right")
        self.picker(self.build, "Исходный ISO", self.image)
        self.picker(self.build, "Новый файл образа", self.destination, save=True)
        row = self.row(self.build)
        self.mode = ttk.Combobox(row, state="readonly", width=38, values=(
            "Windows · UEFI / MBR / FAT32", "Windows · UEFI / GPT / FAT32",
            "Windows · BIOS + UEFI / MBR / FAT32", "Windows · UEFI:NTFS / MBR",
            "Windows · UEFI:NTFS / GPT", "Debian Live · persistence / ext4",
            "Ubuntu Live · writable / ext4"))
        self.mode.current(0)
        self.mode.pack(side="left", expand=True, fill="x")
        self.mode.bind("<<ComboboxSelected>>", self.options)
        self.size = ttk.Spinbox(row, from_=64, to=1048576, width=9)
        self.size.set("4096")
        self.size_unit = ttk.Label(row, text=" МиБ")
        self.choices = self.row(self.build)
        ttk.Checkbutton(self.choices, text="Windows 11 без проверки TPM, Secure Boot и RAM",
                        variable=self.compat).pack(side="left")
        ttk.Checkbutton(self.choices, text="Упростить OOBE", variable=self.oobe).pack(side="right")
        self.make = ttk.Button(self.build, text="Создать образ", style="Accent.TButton", command=self.prepare)
        self.make.pack(anchor="e", pady=(10, 0))
        self.picker(self.check, "Файл для вычисления контрольной суммы", self.image)
        row = self.row(self.check)
        for algorithm in ("SHA-256", "SHA-512"):
            ttk.Button(row, text=algorithm, command=lambda a=algorithm: self.hash(a)).pack(side="left", padx=(0, 8))
        self.digest = tk.StringVar()
        ttk.Entry(self.check, textvariable=self.digest, state="readonly").pack(fill="x", pady=(8, 14))
        self.label(self.check, "Для теста диска выберите накопитель на вкладке «Записать USB».")
        row = self.row(self.check)
        ttk.Button(row, text="Прочитать все блоки", command=lambda: self.io("scan")).pack(side="left")
        ttk.Button(row, text="Проверить ёмкость со стиранием…",
                   command=lambda: self.io("capacity")).pack(side="right")
        footer = ttk.Frame(root, padding=(20, 12))
        footer.pack(fill="x", padx=22, pady=(0, 18))
        self.status = tk.StringVar(value="Готово к работе")
        self.bar = ttk.Progressbar(footer, maximum=100)
        self.bar.pack(fill="x", pady=(2, 10))
        row = self.row(footer)
        self.stop = ttk.Button(row, text="Остановить", state="disabled", command=self.cancel)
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
        self.label(parent, title)
        row = self.row(parent)
        ttk.Entry(row, textvariable=value).pack(side="left", fill="x", expand=True)

        def browse():
            name = (filedialog.asksaveasfilename(defaultextension=".img") if save
                    else filedialog.askopenfilename())
            if name:
                value.set(name)
        ttk.Button(row, text="Обзор…", command=browse).pack(side="right", padx=(10, 0))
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
        args = [self.binary, "--json", "list"] + (["--allow-fixed-usb"] if self.fixed.get() else [])
        try:
            rows = subprocess.check_output(args, text=True, stderr=subprocess.PIPE)
            self.devices = [json.loads(line) for line in rows.splitlines()]
        except (OSError, ValueError, subprocess.CalledProcessError) as err:
            self.devices = []
            self.status.set(str(err))
        self.target["values"] = [d["path"] + "   " + d["description"].replace("\t", "  ") for d in self.devices]
        self.target.set("Выберите накопитель" if self.devices else "Нет доступных USB-накопителей")
        for button in (self.pre, self.go):
            button.configure(state="normal" if self.devices else "disabled")

    def io(self, action):
        index = self.target.current()
        if index < 0:
            return messagebox.showwarning("Rufus", "Сначала выберите USB-накопитель.")
        dev = self.devices[index]
        seq = re.search(r"diskseq=(\d+)", dev["description"])[1]
        if action in ("dry", "write"):
            if not Path(self.image.get()).is_file():
                return messagebox.showwarning("Rufus", "Выберите существующий файл образа.")
            args = ["write", os.path.abspath(self.image.get()), dev["path"],
                    "--dry-run" if action == "dry" else "--erase"]
        else:
            args = ["scan", dev["path"]] if action == "scan" else ["capacity-test", dev["path"], "--erase"]
        args += ["--diskseq", seq]
        if self.fixed.get():
            args.append("--allow-fixed-usb")
        if "--erase" in args:
            warning = ("Тест перезапишет каждый блок" if action == "capacity" else "Запись уничтожит данные")
            if not messagebox.askyesno("Подтвердите стирание", warning + " на диске\n\n" +
                                       self.target.get() + "\n\nПродолжить?", default="no", icon="warning"):
                return
        if not shutil.which("pkexec"):
            return messagebox.showerror("Rufus", "Для доступа к диску установите pkexec и агент Polkit.")
        # FUSE AppImage mounts may be private to the desktop user.
        binary = self.binary
        if os.environ.get("APPIMAGE") and not os.access(self.binary, os.W_OK):
            installed = Path("/usr/bin/rufus-linux")
            if not installed.is_file() or installed.stat().st_uid != 0:
                return messagebox.showerror("Rufus", "Для записи установите пакет или запустите AppImage с --appimage-extract-and-run.")
            binary = str(installed)
        self.start(["pkexec", binary, "--json", "--cancel-stdin", *args], disk=True)

    def prepare(self):
        if not self.image.get() or not self.destination.get():
            return messagebox.showwarning("Rufus", "Укажите исходный ISO и новый файл образа.")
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
        if Path(self.image.get()).is_file():
            self.digest.set("")
            self.start([self.binary, "checksum", self.image.get()] + (["--sha512"] if algorithm == "SHA-512" else []))
        else:
            messagebox.showwarning("Rufus", "Выберите файл.")

    def start(self, args, disk=False):
        if self.process:
            return
        try:
            process = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                       stderr=subprocess.STDOUT, text=True, errors="replace")
        except OSError as error:
            return messagebox.showerror("Rufus", str(error))
        self.process = process
        self.status.set("Выполняется…")
        self.bar.configure(value=0)
        self.stop.configure(state="normal" if disk else "disabled")
        self.recent = []

        def reader():
            for line in process.stdout:
                self.messages.put(line.strip())
            self.messages.put(process.wait())
        threading.Thread(target=reader, daemon=True).start()

    def poll(self):
        while not self.messages.empty():
            data = self.messages.get()
            if isinstance(data, int):
                self.process = None
                self.stop.configure(state="disabled")
                if data:
                    self.status.set("Остановлено" if data == 130 else "Операция завершилась с ошибкой")
                    messagebox.showerror("Rufus", "\n".join(self.recent[-5:]) or f"Код {data}")
                else:
                    self.status.set("Готово")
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
                    data = (f"{item['phase']}   {progress:.1f}%    {item['bytes_per_second']/1048576:.1f} МиБ/с"
                            f"    Осталось {item['eta_seconds']} с")
                else:
                    data = item["message"]
            except (ValueError, TypeError, KeyError):
                pass
            self.recent = self.recent[-4:] + [data]
            self.status.set(data[:140])
        self.root.after(100, self.poll)

    def cancel(self):
        if self.process and self.process.stdin:
            self.process.stdin.close()
            self.stop.configure(state="disabled")
            self.status.set("Остановка и синхронизация…")

    def close(self):
        if self.process:
            return messagebox.showinfo("Rufus", "Дождитесь окончания операции или остановите запись.")
        self.root.destroy()


if __name__ == "__main__":
    if os.geteuid() == 0:
        sys.exit("Start the GUI as your regular user.")
    main = tk.Tk()
    Window(main, sys.argv[1])
    main.mainloop()
