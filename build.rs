//! Gives the .exe its icon and the name Task Manager shows. Written by hand, because the usual
//! resource compiler is part of Visual Studio.

#![allow(dead_code)]
#[path = "src/art.rs"]
mod art;
#[path = "src/settings.rs"]
mod settings;
#[path = "src/sim.rs"]
mod sim;

fn bytes16(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|n| n.to_le_bytes()).collect()
}

fn bytes32(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|n| n.to_le_bytes()).collect()
}

fn text(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn pad(v: &mut Vec<u8>) {
    v.resize(v.len().next_multiple_of(4), 0);
}

fn resource(out: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    out.extend(bytes32(&[data.len() as u32, 32]));
    out.extend(bytes16(&[0xFFFF, kind, 0xFFFF, name]));
    out.extend(bytes32(&[0, 0, 0, 0]));
    out.extend(data);
    pad(out);
}

/// One picture of an icon: a bitmap from the bottom row up, then an unused mask.
fn picture(size: i32) -> Vec<u8> {
    let mut px = vec![0u32; (size * size) as usize];
    sim::draw_icon(&mut px, size);
    let s = size as u32;
    let mut data = bytes32(&[40, s, 2 * s, 1 | 32 << 16, 0, 0, 0, 0, 0, 0]);
    px.chunks(size as usize).rev().for_each(|row| data.extend(bytes32(row)));
    data.resize(data.len() + (s.div_ceil(32) * 4 * s) as usize, 0);
    data
}

/// A block of the version information. `length` counts characters for text and bytes for anything else.
fn block(key: &str, is_text: u16, length: usize, value: &[u8], inner: &[Vec<u8>]) -> Vec<u8> {
    let mut b = bytes16(&[0, length as u16, is_text]);
    b.extend(bytes16(&text(key)));
    pad(&mut b);
    b.extend(value);
    for i in inner {
        pad(&mut b);
        b.extend(i);
    }
    let len = b.len() as u16;
    b[..2].copy_from_slice(&len.to_le_bytes());
    b
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/sim.rs");
    let mut out = Vec::new();
    resource(&mut out, 0, 0, &[]);
    let sizes = [16, 20, 24, 32, 48, 64];
    let mut group = bytes16(&[0, 1, sizes.len() as u16]);
    for (i, size) in sizes.iter().enumerate() {
        let (data, id) = (picture(*size), i as u16 + 1);
        resource(&mut out, 3, id, &data);
        group.extend([*size as u8, *size as u8, 0, 0]);
        group.extend(bytes16(&[1, 32, data.len() as u16, (data.len() >> 16) as u16, id]));
    }
    resource(&mut out, 14, 1, &group);

    let version = env!("CARGO_PKG_VERSION");
    let n: Vec<u32> = version.split('.').map(|n| n.parse().unwrap()).collect();
    let (high, low) = (n[0] << 16 | n[1], n[2] << 16);
    let fixed = bytes32(&[0xFEEF04BD, 0x10000, high, low, high, low, 0x3F, 0, 0x40004, 1, 0, 0, 0]);
    let strings: Vec<_> = [("FileDescription", "Snow Desktop"), ("ProductName", "Snow Desktop"), ("FileVersion", version)]
        .map(|(k, v)| block(k, 1, text(v).len(), &bytes16(&text(v)), &[]))
        .into();
    let table = block("040904B0", 1, 0, &[], &strings);
    let info = block("StringFileInfo", 1, 0, &[], &[table]);
    let language = block("Translation", 0, 4, &bytes16(&[0x409, 1200]), &[]);
    let languages = block("VarFileInfo", 1, 0, &[], &[language]);
    resource(&mut out, 16, 1, &block("VS_VERSION_INFO", 0, 52, &fixed, &[info, languages]));

    let file = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("app.res");
    std::fs::write(&file, out).unwrap();
    println!("cargo:rustc-link-arg-bins={}", file.display());
}
