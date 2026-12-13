// SPDX-License-Identifier: GPL-3.0-or-later
// Use the same boot records as the Windows implementation, without compiling C.
use std::{env, fs, path::PathBuf};
fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for name in [
        "mbr_win7",
        "br_fat32_0x0",
        "br_fat32pe_0x52",
        "br_fat32pe_0x3f0",
        "br_fat32pe_0x1800",
    ] {
        let path = format!("../src/ms-sys/inc/{name}.h");
        println!("cargo:rerun-if-changed={path}");
        let header = fs::read_to_string(path).unwrap();
        let body = header.split_once('{').unwrap().1.split_once('}').unwrap().0;
        let data = body
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| u8::from_str_radix(s.strip_prefix("0x").unwrap(), 16).unwrap())
            .collect::<Vec<_>>();
        fs::write(out.join(name), data).unwrap();
    }
}
