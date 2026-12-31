//! hosts 读写：与上游 cf_pin.py 完全兼容的标记段、备份与编码规则。
//! - 标记：CLOUDFLARE-PIN BEGIN/END
//! - 备份只在首次写入前创建一次（hosts.bak），之后永不覆盖
//! - 标记段不配对（broken）时拒绝删除/写入，避免误删用户条目
//! - 标记段之外的原始字节逐字节保留，编码与 BOM 原样保留

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

pub const BEGIN_MARK: &str = "# >>> CLOUDFLARE-PIN BEGIN (managed by cf_pin.py) >>>";
pub const END_MARK: &str = "# <<< CLOUDFLARE-PIN END <<<";

pub const DEFAULT_DOMAINS: [&str; 5] = [
    "cloudflare.com",
    "www.cloudflare.com",
    "open-design.ai",
    "www.open-design.ai",
    "amr-link.open-design.ai",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockState {
    None,
    Ok,
    Broken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8Bom,
    Utf8,
    Utf16Le,
    Utf16Be,
}

fn detect_encoding(raw: &[u8]) -> Encoding {
    if raw.starts_with(&[0xef, 0xbb, 0xbf]) {
        Encoding::Utf8Bom
    } else if raw.starts_with(&[0xff, 0xfe]) {
        Encoding::Utf16Le
    } else if raw.starts_with(&[0xfe, 0xff]) {
        Encoding::Utf16Be
    } else {
        Encoding::Utf8
    }
}

fn strip_bom(raw: &[u8], enc: Encoding) -> &[u8] {
    match enc {
        Encoding::Utf8Bom if raw.len() >= 3 => &raw[3..],
        Encoding::Utf16Le | Encoding::Utf16Be if raw.len() >= 2 => &raw[2..],
        Encoding::Utf8Bom | Encoding::Utf16Le | Encoding::Utf16Be => raw,
        Encoding::Utf8 => raw,
    }
}

fn decode_units(raw: &[u8], enc: Encoding) -> String {
    let body = strip_bom(raw, enc);
    match enc {
        Encoding::Utf16Le => {
            let mut u = Vec::with_capacity(body.len() / 2);
            for chunk in body.chunks_exact(2) {
                u.push(u16::from_le_bytes([chunk[0], chunk[1]]));
            }
            String::from_utf16_lossy(&u)
        }
        Encoding::Utf16Be => {
            let mut u = Vec::with_capacity(body.len() / 2);
            for chunk in body.chunks_exact(2) {
                u.push(u16::from_be_bytes([chunk[0], chunk[1]]));
            }
            String::from_utf16_lossy(&u)
        }
        Encoding::Utf8Bom | Encoding::Utf8 => String::from_utf8_lossy(body).into_owned(),
    }
}

fn line_eq(line: &[u8], enc: Encoding, mark: &str) -> bool {
    match enc {
        Encoding::Utf8Bom | Encoding::Utf8 => std::str::from_utf8(line)
            .map(|s| s.trim() == mark)
            .unwrap_or(false),
        Encoding::Utf16Le | Encoding::Utf16Be => decode_units(line, enc).trim() == mark,
    }
}

fn decode_text(raw: &[u8], enc: Encoding) -> String {
    decode_units(raw, enc)
}

/// 把纯文本按编码编码（自动带 BOM）。供写回托管段与 UTF-16 换行使用。
fn encode_text(text: &str, enc: Encoding) -> Vec<u8> {
    match enc {
        Encoding::Utf8Bom => {
            let mut out = vec![0xef, 0xbb, 0xbf];
            out.extend_from_slice(text.as_bytes());
            out
        }
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf16Le => {
            let mut out = vec![0xff, 0xfe];
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            out
        }
        Encoding::Utf16Be => {
            let mut out = vec![0xfe, 0xff];
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_be_bytes());
            }
            out
        }
    }
}

fn encode_fragment(text: &str, enc: Encoding) -> Vec<u8> {
    match enc {
        Encoding::Utf8Bom | Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf16Le => {
            let mut out = Vec::with_capacity(text.len() * 2);
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            out
        }
        Encoding::Utf16Be => {
            let mut out = Vec::with_capacity(text.len() * 2);
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_be_bytes());
            }
            out
        }
    }
}

fn detect_eol(text: &str) -> &'static str {
    if text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

/// 按字节切行并保留行尾；最后一行若无换行也返回。
fn raw_lines(raw: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, b) in raw.iter().enumerate() {
        if *b == b'\n' {
            out.push(&raw[start..=i]);
            start = i + 1;
        }
    }
    if start < raw.len() {
        out.push(&raw[start..]);
    }
    out
}

pub fn block_state(text: &str) -> BlockState {
    let mut inside = false;
    let mut pairs = 0usize;
    for line in text.lines() {
        let s = line.trim();
        if s == BEGIN_MARK {
            if inside {
                return BlockState::Broken;
            }
            inside = true;
        } else if s == END_MARK {
            if !inside {
                return BlockState::Broken;
            }
            inside = false;
            pairs += 1;
        }
    }
    if inside {
        BlockState::Broken
    } else if pairs > 0 {
        BlockState::Ok
    } else {
        BlockState::None
    }
}

/// 在原始字节上删除托管段；UTF-8 编码时标记外的字节（含 BOM/换行/混合字节）完全不动，
/// UTF-16 编码时按文本删除后用 UTF-16 + BOM 写回（避免按字节 \n 切断 UTF-16 码元）。
fn strip_block_raw(raw: &[u8], enc: Encoding, force: bool) -> Result<Vec<u8>, String> {
    if !force && block_state(&decode_text(raw, enc)) == BlockState::Broken {
        return Err(
            "hosts 里的 CLOUDFLARE-PIN 标记段不完整（BEGIN/END 不成对），已中止写入以保护原内容。"
                .into(),
        );
    }
    if matches!(enc, Encoding::Utf16Le | Encoding::Utf16Be) {
        let text = decode_text(raw, enc);
        let mut out = String::with_capacity(text.len());
        let mut skipping = false;
        for chunk in text.split_inclusive('\n') {
            let trimmed = chunk.trim();
            if trimmed == BEGIN_MARK {
                skipping = true;
                continue;
            }
            if trimmed == END_MARK {
                skipping = false;
                continue;
            }
            if !skipping {
                out.push_str(chunk);
            }
        }
        if !skipping && !out.ends_with('\n') && !text.ends_with('\n') {
            // split_inclusive 最后一行无换行时已包含在 out 中
        }
        return Ok(encode_text(&out, enc));
    }

    let mut out = Vec::with_capacity(raw.len());
    let mut skipping = false;
    for line in raw_lines(raw) {
        if line_eq(line, enc, BEGIN_MARK) {
            skipping = true;
            continue;
        }
        if line_eq(line, enc, END_MARK) {
            skipping = false;
            continue;
        }
        if !skipping {
            out.extend_from_slice(line);
        }
    }
    Ok(out)
}

pub fn render_block(ips: &[String], domains: &[String], eol: &str) -> String {
    let mut lines = vec![BEGIN_MARK.to_string()];
    for d in domains {
        for ip in ips {
            lines.push(format!("{ip} {d}"));
        }
    }
    lines.push(END_MARK.to_string());
    format!("{}{}", lines.join(eol), eol)
}

pub fn apply_block(raw: &[u8], ips: &[String], domains: &[String]) -> Result<Vec<u8>, String> {
    let enc = detect_encoding(raw);
    let mut base = strip_block_raw(raw, enc, false)?;
    let eol = detect_eol(&decode_text(raw, enc));
    if !base.is_empty() {
        let text = decode_text(&base, enc);
        if !text.ends_with('\n') && !text.ends_with('\r') {
            base.extend_from_slice(&encode_fragment(eol, enc));
        }
    }
    base.extend_from_slice(&encode_fragment(&render_block(ips, domains, eol), enc));
    Ok(base)
}

pub fn revert_block(raw: &[u8]) -> Result<(Vec<u8>, bool), String> {
    let enc = detect_encoding(raw);
    let text = decode_text(raw, enc);
    if !text.contains(BEGIN_MARK) {
        return Ok((raw.to_vec(), false));
    }
    let stripped = strip_block_raw(raw, enc, false)?;
    Ok((stripped, true))
}

pub fn current_pin_from_text(text: &str) -> Vec<String> {
    let mut ips = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let s = line.trim();
        if s == BEGIN_MARK {
            inside = true;
            continue;
        }
        if s == END_MARK {
            inside = false;
            continue;
        }
        if inside && !s.is_empty() && !s.starts_with('#') {
            if let Some(ip) = s.split_whitespace().next() {
                if !ips.iter().any(|x| x == ip) {
                    ips.push(ip.to_string());
                }
            }
        }
    }
    ips
}

/// 取当前 hosts 中托管段的 IP 列表（按在 hosts 中出现的顺序，第一个即主用）。
pub fn current_pin_ordered(path: &Path) -> Vec<String> {
    match fs::read(path) {
        Ok(raw) => {
            let enc = detect_encoding(&raw);
            let mut out = Vec::new();
            let mut inside = false;
            for line in decode_text(&raw, enc).lines() {
                let s = line.trim();
                if s == BEGIN_MARK {
                    inside = true;
                    continue;
                }
                if s == END_MARK {
                    inside = false;
                    continue;
                }
                if inside && !s.is_empty() && !s.starts_with('#') {
                    if let Some(ip) = s.split_whitespace().next() {
                        if !out.iter().any(|x| x == ip) {
                            out.push(ip.to_string());
                        }
                    }
                }
            }
            out
        }
        Err(_) => Vec::new(),
    }
}

pub fn system_hosts_path() -> PathBuf {
    if let Ok(p) = std::env::var("CFPIN_HOSTS_FILE") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    PathBuf::from(root).join("System32").join("drivers").join("etc").join("hosts")
}

fn write_all_bytes(path: &Path, data: &[u8], backup: bool) -> Result<String, String> {
    if backup && path.exists() {
        let bak = PathBuf::from(format!("{}.bak", path.display()));
        if !bak.exists() {
            fs::copy(path, &bak).map_err(|e| format!("创建备份 {} 失败：{e}", bak.display()))?;
        }
    }

    let tmp = PathBuf::from(format!("{}.cfpin.tmp", path.display()));
    fs::write(&tmp, data).map_err(|e| format!("写入临时文件失败：{e}"))?;

    // 一级：原子替换，撞占用时按 0.15 / 0.4 / 0.8 / 1.5s 退避重试
    for delay in [150u64, 400, 800, 1500] {
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok("atomic".into()),
            Err(e) => {
                if !is_transient_lock(&e) {
                    let _ = fs::remove_file(&tmp);
                    return Err(format!("替换 hosts 失败：{e}"));
                }
                thread::sleep(Duration::from_millis(delay));
            }
        }
    }

    // 二级：原地重写（保留 ACL / 属性）
    fs::write(path, data).map_err(|e| format!("写入 hosts 失败：{e}"))?;
    let _ = fs::remove_file(&tmp);
    Ok("in-place".into())
}

fn is_transient_lock(e: &io::Error) -> bool {
    #[cfg(target_os = "windows")]
    {
        matches!(e.raw_os_error(), Some(5 | 32 | 33))
    }
    #[cfg(not(target_os = "windows"))]
    {
        e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::PermissionDenied
    }
}

pub fn apply_to_file(path: &Path, ips: &[String], domains: &[String]) -> Result<String, String> {
    let raw = fs::read(path).map_err(|e| format!("读取 hosts 失败：{e}"))?;
    let new_raw = apply_block(&raw, ips, domains)?;
    write_all_bytes(path, &new_raw, true)
}

pub fn revert_in_file(path: &Path) -> Result<bool, String> {
    let raw = fs::read(path).map_err(|e| format!("读取 hosts 失败：{e}"))?;
    let (new_raw, changed) = revert_block(&raw)?;
    if changed {
        write_all_bytes(path, &new_raw, false)?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_state_cases() {
        assert_eq!(block_state("a\n"), BlockState::None);
        assert_eq!(
            block_state(&format!("{BEGIN_MARK}\n1.2.3.4 x\n{END_MARK}\n")),
            BlockState::Ok
        );
        assert_eq!(block_state(&format!("{BEGIN_MARK}\n1.2.3.4 x\n")), BlockState::Broken);
        assert_eq!(block_state(&format!("{END_MARK}\n")), BlockState::Broken);
        assert_eq!(
            block_state(&format!("{BEGIN_MARK}\n{BEGIN_MARK}\n{END_MARK}\n")),
            BlockState::Broken
        );
    }

    #[test]
    fn render_matches_python_order() {
        let ips = vec!["1.1.1.1".to_string(), "2.2.2.2".to_string()];
        let domains = vec!["a.com".to_string(), "b.com".to_string()];
        let expected = format!(
            "{BEGIN_MARK}\r\n1.1.1.1 a.com\r\n2.2.2.2 a.com\r\n1.1.1.1 b.com\r\n2.2.2.2 b.com\r\n{END_MARK}\r\n"
        );
        assert_eq!(render_block(&ips, &domains, "\r\n"), expected);
    }

    #[test]
    fn quirky_hosts_prefix_roundtrips_byte_identical() {
        // 与用户机器 hosts 类似：行内带 BOM 字节的 UTF-8 文本
        let raw = b"#\xef\xbb\xbf# Copyright\r\n# test\r\n127.0.0.1 localhost\r\n".to_vec();
        let ips = vec!["104.26.1.1".to_string()];
        let domains = vec!["open-design.ai".to_string()];
        let out = apply_block(&raw, &ips, &domains).unwrap();
        assert!(out.starts_with(&raw));
        assert!(block_state(&decode_text(&out, Encoding::Utf8)) == BlockState::Ok);
        let (rev, changed) = revert_block(&out).unwrap();
        assert!(changed);
        assert_eq!(rev, raw);
    }

    #[test]
    fn broken_block_fails_closed() {
        let raw = format!("# head\r\n{BEGIN_MARK}\r\n# user-important-entry\r\n").into_bytes();
        assert!(apply_block(&raw, &["1.1.1.1".into()], &["x.com".into()]).is_err());
        assert!(revert_block(&raw).is_err());
    }

    #[test]
    fn utf16le_with_bom_preserved() {
        let text = "# 中文注释\r\n127.0.0.1 localhost\r\n";
        let raw = encode_text(text, Encoding::Utf16Le);
        let out = apply_block(&raw, &["104.16.1.1".into()], &["x.com".into()]).unwrap();
        assert_eq!(&out[..2], &[0xff, 0xfe]);
        let decoded = decode_text(&out, Encoding::Utf16Le);
        assert!(decoded.starts_with("# 中文注释\r\n127.0.0.1 localhost\r\n"));
        assert_eq!(block_state(&decoded), BlockState::Ok);
        assert_eq!(current_pin_from_text(&decoded), vec!["104.16.1.1".to_string()]);
        let (rev, _) = revert_block(&out).unwrap();
        assert_eq!(rev, raw);
    }

    #[test]
    fn file_apply_backup_once_and_revert() {
        let dir = std::env::temp_dir().join(format!("cfpin-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("hosts");
        fs::write(&path, b"# original\n127.0.0.1 localhost\n").unwrap();

        apply_to_file(&path, &["104.16.1.1".into()], &["open-design.ai".into()]).unwrap();
        apply_to_file(&path, &["104.16.2.2".into()], &["open-design.ai".into()]).unwrap();

        let bak = fs::read(format!("{}.bak", path.display())).unwrap();
        assert_eq!(bak, b"# original\n127.0.0.1 localhost\n");
        assert_eq!(current_pin_ordered(&path), vec!["104.16.2.2".to_string()]);

        assert!(revert_in_file(&path).unwrap());
        assert_eq!(fs::read(&path).unwrap(), b"# original\n127.0.0.1 localhost\n");
        assert!(!revert_in_file(&path).unwrap());

        let _ = fs::remove_dir_all(&dir);
    }
}
