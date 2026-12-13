Name: rufus-linux
Version: 0.2.0
Release: 1
Summary: USB image writer and Windows installer builder for Linux
License: GPL-3.0-or-later
URL: https://github.com/Dezijer/rufus-for-Linux-
Source0: rufus-tree.tar
Requires: python3 >= 3.11
Requires: python3-tkinter
Requires: polkit
Recommends: python3-pycdlib
Recommends: mtools
Recommends: ntfs-3g
Recommends: wimlib-utils
Recommends: util-linux
Recommends: e2fsprogs
%global debug_package %{nil}
%global __os_install_post %{nil}

%description
An experimental Linux desktop and CLI for creating USB installer media.

%install
mkdir -p "%{buildroot}"
tar xf "%{SOURCE0}" -C "%{buildroot}"

%files
/usr/bin/rufus-linux
/usr/share/applications/io.github.Dezijer.RufusLinux.desktop
/usr/share/polkit-1/actions/io.github.Dezijer.RufusLinux.policy
/usr/share/icons/hicolor/256x256/apps/rufus-linux.png
/usr/share/doc/rufus-linux
/usr/share/licenses/rufus-linux
