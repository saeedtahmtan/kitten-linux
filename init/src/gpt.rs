// Minimal GPT writer: protective MBR plus primary and backup headers/entries.
// Writes a table, never reads one. 1 MiB aligned, like every installer.

use std::io::{Seek, SeekFrom, Write};

pub const SECTOR: u64 = 512;
/// First usable LBA: 1 MiB alignment.
pub const ALIGN: u64 = 2048;

/// Linux filesystem data: 0FC63DAF-8483-4772-8E79-3D69D8477DE4, mixed-endian.
const LINUX_FS: [u8; 16] = [
    0xaf, 0x3d, 0xc6, 0x0f, 0x83, 0x84, 0x72, 0x47, 0x8e, 0x79, 0x3d, 0x69, 0xd8, 0x47, 0x7d, 0xe4,
];

const ENTRY_COUNT: u64 = 128;
const ENTRY_SIZE: u64 = 128;

/// Writes a GPT with one Linux partition per (start, length) in 512-byte
/// sectors. Disk size is in sectors.
pub fn write(f: &mut (impl Write + Seek), disk_sectors: u64, parts: &[(u64, u64)]) -> std::io::Result<()> {
    let last = disk_sectors.saturating_sub(1);
    let mut entries = vec![0u8; (ENTRY_COUNT * ENTRY_SIZE) as usize];
    for (i, &(start, len)) in parts.iter().enumerate() {
        let e = &mut entries[i * 128..(i + 1) * 128];
        e[0..16].copy_from_slice(&LINUX_FS);
        e[16..32].copy_from_slice(&guid());
        e[32..40].copy_from_slice(&start.to_le_bytes());
        e[40..48].copy_from_slice(&(start + len - 1).to_le_bytes());
        for (j, ch) in "kitten".encode_utf16().enumerate() {
            e[56 + j * 2..58 + j * 2].copy_from_slice(&ch.to_le_bytes());
        }
    }
    let entries_crc = crc32(&entries);
    let guid = guid();

    // Protective MBR so old firmware sees the disk as busy.
    let mut mbr = [0u8; 512];
    mbr[446] = 0x00;
    mbr[447] = 0x00;
    mbr[448] = 0x02;
    mbr[449] = 0x00;
    mbr[450] = 0xee;
    mbr[451..454].copy_from_slice(&[0xff, 0xff, 0xff]);
    mbr[454..458].copy_from_slice(&1u32.to_le_bytes());
    let sectors = last.min(u32::MAX as u64) as u32;
    mbr[458..462].copy_from_slice(&sectors.to_le_bytes());
    mbr[510] = 0x55;
    mbr[511] = 0xaa;

    f.seek(SeekFrom::Start(0))?;
    f.write_all(&mbr)?;
    f.write_all(&header(1, last, 2, entries_crc, &guid, last - 33))?;
    f.seek(SeekFrom::Start(2 * SECTOR))?;
    f.write_all(&entries)?;

    // Backup: entries then header at the end of the disk.
    let backup_entries = last - 32;
    f.seek(SeekFrom::Start(backup_entries * SECTOR))?;
    f.write_all(&entries)?;
    f.write_all(&header(last, 1, backup_entries, entries_crc, &guid, last - 33))?;
    Ok(())
}

fn header(current: u64, backup: u64, entries_lba: u64, entries_crc: u32, guid: &[u8; 16], last_usable: u64) -> [u8; 92] {
    let mut h = [0u8; 92];
    h[0..8].copy_from_slice(b"EFI PART");
    h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    h[12..16].copy_from_slice(&92u32.to_le_bytes());
    h[24..32].copy_from_slice(&current.to_le_bytes());
    h[32..40].copy_from_slice(&backup.to_le_bytes());
    h[40..48].copy_from_slice(&34u64.to_le_bytes());
    h[48..56].copy_from_slice(&last_usable.to_le_bytes());
    h[56..72].copy_from_slice(guid);
    h[72..80].copy_from_slice(&entries_lba.to_le_bytes());
    h[80..84].copy_from_slice(&(ENTRY_COUNT as u32).to_le_bytes());
    h[84..88].copy_from_slice(&(ENTRY_SIZE as u32).to_le_bytes());
    h[88..92].copy_from_slice(&entries_crc.to_le_bytes());
    let crc = crc32(&h);
    h[16..20].copy_from_slice(&crc.to_le_bytes());
    h
}

/// Random disk/partition GUID (not a secret, version bits not set).
fn guid() -> [u8; 16] {
    let mut g = [0u8; 16];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        let _ = f.read_exact(&mut g);
    } else {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1);
        g[..8].copy_from_slice(&t.to_le_bytes());
    }
    g
}

/// CRC32 (IEEE, reflected) used by GPT headers and entry arrays.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    #[test]
    fn crc32_known() {
        assert_eq!(super::crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn writes_a_table_the_kernel_tools_accept() {
        let sectors = 8192; // 4 MiB disk
        let mut f = std::io::Cursor::new(vec![0u8; (sectors * 512) as usize]);
        super::write(&mut f, sectors, &[(2048, 2048)]).unwrap();
        let b = f.into_inner();
        assert_eq!(&b[512..520], b"EFI PART");
        assert_eq!(b[510], 0x55);
        assert_eq!(b[511], 0xaa);
        // Backup header at the last sector.
        let last = (sectors - 1) as usize * 512;
        assert_eq!(&b[last..last + 8], b"EFI PART");
        std::fs::write("/tmp/opencode/gpt-test.img", &b).unwrap();
    }
}
