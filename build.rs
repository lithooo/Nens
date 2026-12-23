use std::env;
use std::fs;
use std::path::PathBuf;

fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_wstr_nul(buf: &mut Vec<u8>, s: &str) {
    for u in s.encode_utf16() {
        push_u16(buf, u);
    }
    push_u16(buf, 0);
}

fn align4(buf: &mut Vec<u8>) {
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

fn build_string_entry(key: &str, value: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let wvalue_len = (value.encode_utf16().count() + 1) as u16;
    push_u16(&mut out, 0); // wLength placeholder
    push_u16(&mut out, wvalue_len); // wValueLength (in WCHARs incl NUL)
    push_u16(&mut out, 1); // wType = 1 (text)
    push_wstr_nul(&mut out, key);
    align4(&mut out);
    push_wstr_nul(&mut out, value);
    align4(&mut out);
    let len = out.len() as u16;
    out[0..2].copy_from_slice(&len.to_le_bytes());
    out
}

fn build_string_table(lang_cp: &str, entries: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    push_u16(&mut out, 0); // wLength placeholder
    push_u16(&mut out, 0); // wValueLength = 0
    push_u16(&mut out, 1); // wType = 1
    push_wstr_nul(&mut out, lang_cp);
    align4(&mut out);
    for &(k, v) in entries {
        let child = build_string_entry(k, v);
        out.extend_from_slice(&child);
        align4(&mut out);
    }
    let len = out.len() as u16;
    out[0..2].copy_from_slice(&len.to_le_bytes());
    out
}

fn build_string_file_info(lang_cp: &str, entries: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    push_u16(&mut out, 0);
    push_u16(&mut out, 0);
    push_u16(&mut out, 1);
    push_wstr_nul(&mut out, "StringFileInfo");
    align4(&mut out);
    let tbl = build_string_table(lang_cp, entries);
    out.extend_from_slice(&tbl);
    align4(&mut out);
    let len = out.len() as u16;
    out[0..2].copy_from_slice(&len.to_le_bytes());
    out
}

fn build_var_file_info(lang_id: u16, codepage: u16) -> Vec<u8> {
    let mut var = Vec::new();
    push_u16(&mut var, 0);
    push_u16(&mut var, 4); // 4 bytes: WORD lang + WORD codepage
    push_u16(&mut var, 0); // wType = 0 (binary)
    push_wstr_nul(&mut var, "Translation");
    align4(&mut var);
    push_u16(&mut var, lang_id);
    push_u16(&mut var, codepage);
    let vlen = var.len() as u16;
    var[0..2].copy_from_slice(&vlen.to_le_bytes());

    let mut out = Vec::new();
    push_u16(&mut out, 0);
    push_u16(&mut out, 0);
    push_u16(&mut out, 1);
    push_wstr_nul(&mut out, "VarFileInfo");
    align4(&mut out);
    out.extend_from_slice(&var);
    align4(&mut out);
    let len = out.len() as u16;
    out[0..2].copy_from_slice(&len.to_le_bytes());
    out
}

fn build_vs_version_info(
    ver_major: u16,
    ver_minor: u16,
    ver_patch: u16,
    ver_build: u16,
    strings: &[(&str, &str)],
) -> Vec<u8> {
    let mut out = Vec::new();
    push_u16(&mut out, 0); // wLength placeholder
    push_u16(&mut out, 52); // wValueLength = sizeof(VS_FIXEDFILEINFO)
    push_u16(&mut out, 0); // wType = 0 (binary fixed info)
    push_wstr_nul(&mut out, "VS_VERSION_INFO");
    align4(&mut out);

    let ver_ms = ((ver_major as u32) << 16) | (ver_minor as u32);
    let ver_ls = ((ver_patch as u32) << 16) | (ver_build as u32);
    // VS_FIXEDFILEINFO (13 * u32 = 52 bytes)
    push_u32(&mut out, 0xFEEF_04BD); // dwSignature
    push_u32(&mut out, 0x0001_0000); // dwStrucVersion
    push_u32(&mut out, ver_ms); // dwFileVersionMS
    push_u32(&mut out, ver_ls); // dwFileVersionLS
    push_u32(&mut out, ver_ms); // dwProductVersionMS
    push_u32(&mut out, ver_ls); // dwProductVersionLS
    push_u32(&mut out, 0x0000_003F); // dwFileFlagsMask
    push_u32(&mut out, 0); // dwFileFlags
    push_u32(&mut out, 0x0004_0004); // dwFileOS = VOS_NT_WINDOWS32
    push_u32(&mut out, 0x0000_0001); // dwFileType = VFT_APP
    push_u32(&mut out, 0); // dwFileSubtype
    push_u32(&mut out, 0); // dwFileDateMS
    push_u32(&mut out, 0); // dwFileDateLS
    align4(&mut out);

    let sfi = build_string_file_info("040904B0", strings);
    out.extend_from_slice(&sfi);
    align4(&mut out);

    let vfi = build_var_file_info(0x0409, 0x04B0);
    out.extend_from_slice(&vfi);
    align4(&mut out);

    let len = out.len() as u16;
    out[0..2].copy_from_slice(&len.to_le_bytes());
    out
}

fn start_win32_res() -> Vec<u8> {
    let mut res = Vec::new();
    // Standard 32-byte Win32 .res empty sentinel header
    push_u32(&mut res, 0); // DataSize = 0
    push_u32(&mut res, 32); // HeaderSize = 32
    push_u16(&mut res, 0xFFFF);
    push_u16(&mut res, 0);
    push_u16(&mut res, 0xFFFF);
    push_u16(&mut res, 0);
    push_u32(&mut res, 0); // DataVersion
    push_u16(&mut res, 0); // MemoryFlags
    push_u16(&mut res, 0); // LanguageId
    push_u32(&mut res, 0); // Version
    push_u32(&mut res, 0); // Characteristics
    res
}

fn append_win32_res_entry(res: &mut Vec<u8>, res_type: u16, res_id: u16, mem_flags: u16, payload: &[u8]) {
    // Resource entry header (32 bytes for integer Type + integer Name)
    push_u32(res, payload.len() as u32);
    push_u32(res, 32);
    push_u16(res, 0xFFFF);
    push_u16(res, res_type);
    push_u16(res, 0xFFFF);
    push_u16(res, res_id);
    push_u32(res, 0); // DataVersion
    push_u16(res, mem_flags);
    push_u16(res, 0x0409); // LanguageId: en-US
    push_u32(res, 0); // Version
    push_u32(res, 0); // Characteristics
    res.extend_from_slice(payload);
    align4(res);
}

fn append_ico_resources(res: &mut Vec<u8>, ico_bytes: &[u8]) {
    if ico_bytes.len() < 6 {
        return;
    }
    let reserved = u16::from_le_bytes([ico_bytes[0], ico_bytes[1]]);
    let ico_type = u16::from_le_bytes([ico_bytes[2], ico_bytes[3]]);
    let count = u16::from_le_bytes([ico_bytes[4], ico_bytes[5]]);
    if reserved != 0 || ico_type != 1 || count == 0 {
        return;
    }
    let dir_end = 6usize + count as usize * 16;
    if ico_bytes.len() < dir_end {
        return;
    }

    let mut group = Vec::with_capacity(6 + count as usize * 14);
    push_u16(&mut group, 0); // idReserved
    push_u16(&mut group, 1); // idType = RES_ICON
    push_u16(&mut group, count);

    for i in 0..count as usize {
        let off = 6 + i * 16;
        let bytes_in_res = u32::from_le_bytes([
            ico_bytes[off + 8],
            ico_bytes[off + 9],
            ico_bytes[off + 10],
            ico_bytes[off + 11],
        ]) as usize;
        let img_offset = u32::from_le_bytes([
            ico_bytes[off + 12],
            ico_bytes[off + 13],
            ico_bytes[off + 14],
            ico_bytes[off + 15],
        ]) as usize;
        if img_offset + bytes_in_res > ico_bytes.len() {
            return;
        }
        let icon_id = (i + 1) as u16;
        // RT_ICON = 3
        append_win32_res_entry(res, 3, icon_id, 0x1010, &ico_bytes[img_offset..img_offset + bytes_in_res]);
        // GRPICONDIRENTRY (14 bytes = first 12 bytes of ICONDIRENTRY + nId u16)
        group.extend_from_slice(&ico_bytes[off..off + 12]);
        push_u16(&mut group, icon_id);
    }
    // RT_GROUP_ICON = 14, ID = 1
    append_win32_res_entry(res, 14, 1, 0x1030, &group);
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/nens.ico");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let pkg_ver = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "1.6.0".to_string());
    let mut parts = pkg_ver.split('.').map(|p| p.parse::<u16>().unwrap_or(0));
    let maj = parts.next().unwrap_or(1);
    let min = parts.next().unwrap_or(0);
    let pat = parts.next().unwrap_or(0);
    let ver_quad = format!("{maj}.{min}.{pat}.0");

    let vs_info = build_vs_version_info(
        maj,
        min,
        pat,
        0,
        &[
            ("CompanyName", "Lithooo"),
            ("FileDescription", "Nens"),
            ("FileVersion", &ver_quad),
            ("InternalName", "Nens"),
            ("OriginalFilename", "Nens.exe"),
            ("ProductName", "Nens"),
            ("ProductVersion", &ver_quad),
        ],
    );
    let mut res_bytes = start_win32_res();
    append_win32_res_entry(&mut res_bytes, 16, 1, 0x0030, &vs_info); // RT_VERSION = 16, ID = 1

    if let Ok(ico_bytes) = fs::read("assets/nens.ico") {
        append_ico_resources(&mut res_bytes, &ico_bytes);
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let res_path = out_dir.join("nens_version.res");
    fs::write(&res_path, &res_bytes).expect("failed to write nens_version.res");
    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}
