//! 最小 ZIP 读写器：导出写 stored 条目，导入支持 stored 与 deflate（兼容系统工具打的 zip）。
//! 只用 crc32fast + flate2，避免引入体积大的额外依赖。

use std::io::Read;

const LOCAL_SIG: u32 = 0x0403_4b50;
const CENTRAL_SIG: u32 = 0x0201_4b50;
const EOCD_SIG: u32 = 0x0605_4b50;
const FLAG_UTF8: u16 = 0x0800;
const DOS_DATE: u16 = 0x5C21; // 2026-01-01
const DOS_TIME: u16 = 0;

fn rd_u16(b: &[u8], o: usize) -> Option<u16> {
    b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}
fn rd_u32(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

pub fn write_zip(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    if entries.len() > 60_000 {
        return Err("文件数量过多".into());
    }
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        if name_bytes.len() > u16::MAX as usize || data.len() > u32::MAX as usize {
            return Err("条目过大".into());
        }
        let crc = crc32fast::hash(data);
        let offset = out.len() as u32;

        out.extend_from_slice(&LOCAL_SIG.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&FLAG_UTF8.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&DOS_TIME.to_le_bytes());
        out.extend_from_slice(&DOS_DATE.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        central.extend_from_slice(&CENTRAL_SIG.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&FLAG_UTF8.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&DOS_TIME.to_le_bytes());
        central.extend_from_slice(&DOS_DATE.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal
        central.extend_from_slice(&0u32.to_le_bytes()); // external
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);

    let count = entries.len() as u16;
    out.extend_from_slice(&EOCD_SIG.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

pub fn read_zip(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    if bytes.len() < 22 {
        return Err("zip 文件太小".into());
    }
    // 从末尾找 EOCD（允许最多 64KB 注释）
    let start = bytes.len().saturating_sub(22 + 65535);
    let mut eocd = None;
    for i in (start..=bytes.len() - 22).rev() {
        if rd_u32(bytes, i) == Some(EOCD_SIG) {
            eocd = Some(i);
            break;
        }
    }
    let eocd = eocd.ok_or_else(|| "不是有效的 zip（缺少目录结尾）".to_string())?;
    let count = rd_u16(bytes, eocd + 10).ok_or("zip 损坏")? as usize;
    let cd_offset = rd_u32(bytes, eocd + 16).ok_or("zip 损坏")? as usize;
    let mut pos = cd_offset;
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for _ in 0..count {
        if rd_u32(bytes, pos) != Some(CENTRAL_SIG) {
            return Err("zip 中央目录损坏".into());
        }
        let flags = rd_u16(bytes, pos + 8).ok_or("zip 损坏")?;
        let method = rd_u16(bytes, pos + 10).ok_or("zip 损坏")?;
        let crc = rd_u32(bytes, pos + 16).ok_or("zip 损坏")?;
        let csize = rd_u32(bytes, pos + 20).ok_or("zip 损坏")? as usize;
        let usize_ = rd_u32(bytes, pos + 24).ok_or("zip 损坏")? as usize;
        let nlen = rd_u16(bytes, pos + 28).ok_or("zip 损坏")? as usize;
        let elen = rd_u16(bytes, pos + 30).ok_or("zip 损坏")? as usize;
        let clen = rd_u16(bytes, pos + 32).ok_or("zip 损坏")? as usize;
        let local_off = rd_u32(bytes, pos + 42).ok_or("zip 损坏")? as usize;
        if csize == u32::MAX as usize || usize_ == u32::MAX as usize {
            return Err("不支持 zip64".into());
        }
        let name_bytes = bytes
            .get(pos + 46..pos + 46 + nlen)
            .ok_or("zip 文件名越界")?;
        let name = String::from_utf8_lossy(name_bytes).to_string();
        pos = pos + 46 + nlen + elen + clen;
        if (flags & 0x0001) != 0 {
            return Err("不支持加密 zip".into());
        }
        if rd_u32(bytes, local_off) != Some(LOCAL_SIG) {
            return Err("zip 本地文件头损坏".into());
        }
        let lnlen = rd_u16(bytes, local_off + 26).ok_or("zip 损坏")? as usize;
        let lelen = rd_u16(bytes, local_off + 28).ok_or("zip 损坏")? as usize;
        let data_start = local_off + 30 + lnlen + lelen;
        let raw = bytes
            .get(data_start..data_start + csize)
            .ok_or("zip 数据越界")?;
        let data = match method {
            0 => raw.to_vec(),
            8 => {
                let mut d = flate2::read::DeflateDecoder::new(raw);
                let mut buf = Vec::with_capacity(usize_);
                d.read_to_end(&mut buf).map_err(|e| format!("解压失败：{}", e))?;
                buf
            }
            m => return Err(format!("不支持的压缩方式：{}", m)),
        };
        if data.len() != usize_ {
            return Err("zip 解压后大小不符".into());
        }
        if crc32fast::hash(&data) != crc {
            return Err(format!("zip 校验失败：{}", name));
        }
        out.push((name, data));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_roundtrip_and_safe_reject() {
        let entries = vec![
            ("manifest.json".to_string(), b"{\"format\":\"sparky-export\"}".to_vec()),
            ("logs/围棋.md".to_string(), "# forge - 围棋\n".as_bytes().to_vec()),
        ];
        let bytes = write_zip(&entries).unwrap();
        let got = read_zip(&bytes).unwrap();
        assert_eq!(got, entries);
        assert!(read_zip(b"not a zip").is_err());
    }
}
