//! Read-only ZIP archives (#152): an audio album stored as `.zip` appears as a
//! virtual folder in local/USB sources. Members are listed from the central
//! directory (no extraction) and streamed through [`ZipMemberReader`]
//! (decompressed on the fly, `Read + Seek` over the *decompressed* bytes), so
//! playback stays bit-perfect (DSD) without writing anything to disk.
//!
//! Only the classic methods are supported: stored (0) and deflate (8).
//! Encrypted or exotic members (bzip2/lzma/zstd/ppmd/aes…) are rejected with
//! a clear error. `.7z`/`.rar` are detected as archives but not supported yet.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};

use auris_core::{create_below, require_folder};
use flate2::{Decompress, FlushDecompress};
use zip::CompressionMethod;
use zip::read::ZipArchive;

use crate::new_file::NewFile;

/// Extensions recognized as archives (virtual folders when they hold audio).
pub fn is_archive_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".zip") || lower.ends_with(".7z") || lower.ends_with(".rar")
}

/// Archives we can actually read today (.zip only).
pub fn is_supported_archive(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".zip")
}

#[derive(Debug, Clone)]
pub struct ArchiveMember {
    /// Inner path with `/` separators (e.g. `CD1/01 - Song.dsf`).
    pub name: String,
    /// Uncompressed size in bytes.
    pub size: u64,
    pub is_dir: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ExtractReport {
    pub archive: String,
    pub dest: String,
    pub files: usize,
    pub bytes: u64,
}

/// Lists the members of the ZIP at `path` (central directory only — no
/// decompression, nothing written to disk).
pub fn list_archive(path: &Path) -> Result<Vec<ArchiveMember>, String> {
    let file = File::open(path).map_err(|e| format!("ouverture {}: {e}", path.display()))?;
    let za =
        ZipArchive::new(file).map_err(|e| format!("archive invalide {}: {e}", path.display()))?;
    let mut out = Vec::new();
    for i in 0..za.len() {
        let entry = za
            .by_index_data(i)
            .map_err(|e| format!("entree {i}: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("nom entree {i}: {e}"))?
            .into_owned();
        out.push(ArchiveMember {
            name,
            size: entry.size(),
            is_dir: entry.is_dir(),
        });
    }
    Ok(out)
}

/// True if the archive contains at least one audio file.
pub fn archive_has_audio(path: &Path) -> bool {
    list_archive(path)
        .map(|ms| {
            ms.iter()
                .any(|m| !m.is_dir && auris_core::is_audio_file(&m.name))
        })
        .unwrap_or(false)
}

/// Absolute offset of a member's compressed data: local header (30 bytes)
/// + name + extra fields, starting at `header_start` (central directory).
fn member_data_offset(file: &mut File, header_start: u64) -> Result<u64, String> {
    file.seek(SeekFrom::Start(header_start))
        .map_err(|e| format!("seek header: {e}"))?;
    let mut hdr = [0u8; 30];
    file.read_exact(&mut hdr)
        .map_err(|e| format!("lecture header local: {e}"))?;
    if u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) != 0x0403_4b50 {
        return Err("signature d'header local invalide".to_string());
    }
    let name_len = u16::from_le_bytes([hdr[26], hdr[27]]) as u64;
    let extra_len = u16::from_le_bytes([hdr[28], hdr[29]]) as u64;
    Ok(header_start + 30 + name_len + extra_len)
}

/// Opens `member` of the ZIP at `path` for streaming: the returned reader
/// yields the *decompressed* bytes and supports seeking (a backward seek
/// restarts the inflate stream and skips forward — correct, just not free).
pub fn open_member(path: &Path, member: &str) -> Result<ZipMemberReader, String> {
    let file = File::open(path).map_err(|e| format!("ouverture {}: {e}", path.display()))?;
    let za =
        ZipArchive::new(file).map_err(|e| format!("archive invalide {}: {e}", path.display()))?;
    let idx = za
        .index_for_name(member)
        .ok_or_else(|| format!("membre introuvable dans {}: {member}", path.display()))?;
    let entry = za
        .by_index_data(idx)
        .map_err(|e| format!("membre {member}: {e}"))?;
    if entry.encrypted() {
        return Err(format!("membre chiffre non supporte: {member}"));
    }
    let method = match entry.compression() {
        CompressionMethod::Stored => 0u16,
        CompressionMethod::Deflated => 8,
        other => {
            return Err(format!(
                "methode de compression non supportee ({other:?}): {member}"
            ));
        }
    };
    let size = entry.size();
    let comp_size = entry.compressed_size();
    let header_start = entry.header_start();
    drop(za);

    let mut data_file =
        File::open(path).map_err(|e| format!("ouverture {}: {e}", path.display()))?;
    let data_start = member_data_offset(&mut data_file, header_start)?;

    Ok(ZipMemberReader {
        file: data_file,
        data_start,
        comp_size,
        comp_left: comp_size,
        method,
        size,
        pos: 0,
        decomp: Decompress::new(false), // raw deflate (ZIP)
        in_buf: [0u8; 16 * 1024],
        in_len: 0,
        in_pos: 0,
    })
}

/// `Read + Seek` over the decompressed bytes of one ZIP member. Owns its file
/// handle, so it is `'static` and usable as a `SeekRead` for the player.
pub struct ZipMemberReader {
    file: File,
    data_start: u64,
    comp_size: u64,
    comp_left: u64,
    method: u16,
    size: u64,
    pos: u64,
    decomp: Decompress,
    in_buf: [u8; 16 * 1024],
    in_len: usize,
    in_pos: usize,
}

impl ZipMemberReader {
    fn refill(&mut self) -> io::Result<usize> {
        if self.comp_left == 0 {
            self.in_len = 0;
            self.in_pos = 0;
            return Ok(0);
        }
        let want = self.in_buf.len().min(self.comp_left as usize);
        let at = self.data_start + (self.comp_size - self.comp_left);
        self.file.seek(SeekFrom::Start(at))?;
        let n = self.file.read(&mut self.in_buf[..want])?;
        self.comp_left -= n as u64;
        self.in_len = n;
        self.in_pos = 0;
        Ok(n)
    }
}

impl Read for ZipMemberReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() || self.pos >= self.size {
            return Ok(0);
        }
        if self.method == 0 {
            // stored: compressed == uncompressed, direct read at data_start + pos
            let want = (out.len() as u64)
                .min(self.size - self.pos)
                .min(self.comp_left) as usize;
            if want == 0 {
                return Ok(0);
            }
            self.file
                .seek(SeekFrom::Start(self.data_start + self.pos))?;
            let n = self.file.read(&mut out[..want])?;
            self.pos += n as u64;
            self.comp_left -= n as u64;
            return Ok(n);
        }
        // deflate (8): inflate chunks until `out` is full or the member ends
        let mut written = 0usize;
        while written < out.len() && self.pos < self.size {
            // with no input left, the decompressor may still hold output
            if self.in_pos >= self.in_len {
                self.refill()?;
            }
            let in0 = self.decomp.total_in();
            let out0 = self.decomp.total_out();
            let r = self.decomp.decompress(
                &self.in_buf[self.in_pos..self.in_len],
                &mut out[written..],
                FlushDecompress::None,
            )?;
            let d_in = self.decomp.total_in() - in0;
            let d_out = self.decomp.total_out() - out0;
            self.in_pos += d_in as usize;
            written += d_out as usize;
            self.pos += d_out;
            if r == flate2::Status::BufError || (d_in == 0 && d_out == 0) {
                break; // no progress possible
            }
        }
        Ok(written)
    }
}

impl Seek for ZipMemberReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target: i128 = match pos {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(n) => self.size as i128 + n as i128,
            SeekFrom::Current(n) => self.pos as i128 + n as i128,
        };
        if target < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek negatif"));
        }
        let target = target as u64;
        if self.method == 0 {
            // stored: random access is free
            self.pos = target;
            self.comp_left = self.comp_size.saturating_sub(target);
            return Ok(self.pos);
        }
        if target < self.pos {
            // backward seek: restart the inflate stream from the member start
            self.file.seek(SeekFrom::Start(self.data_start))?;
            self.decomp.reset(false);
            self.comp_left = self.comp_size;
            self.in_len = 0;
            self.in_pos = 0;
            self.pos = 0;
        }
        // skip forward by decoding and discarding
        let mut scratch = [0u8; 8 * 1024];
        while self.pos < target {
            let want = scratch.len().min((target - self.pos) as usize);
            let n = self.read(&mut scratch[..want])?;
            if n == 0 {
                break;
            }
        }
        Ok(self.pos)
    }
}

/// Extracts every file member of the ZIP at `path` under `dest` (member
/// sub-paths preserved, `..`/absolute components dropped). `on_progress`
/// receives (bytes_done, bytes_total) after each 256 KiB chunk.
///
/// The folder that holds `dest` is never created: if the disk goes away, the
/// extraction stops and names that folder (#1031).
pub fn extract_archive(
    path: &Path,
    dest: &Path,
    on_progress: impl FnMut(u64, u64),
) -> Result<ExtractReport, String> {
    let (Some(folder), Some(name)) = (dest.parent(), dest.file_name()) else {
        return Err(format!("destination invalide: {}", dest.display()));
    };
    let result = extract_into(path, folder, Path::new(name), on_progress);
    // a missing folder is the reason of any failure, and no success is one
    // without it
    require_folder(folder)?;
    result
}

/// [`extract_archive`] into the folder `name` of `folder`.
fn extract_into(
    path: &Path,
    folder: &Path,
    name: &Path,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<ExtractReport, String> {
    let members = list_archive(path)?;
    let files: Vec<&ArchiveMember> = members.iter().filter(|m| !m.is_dir).collect();
    let total: u64 = files.iter().map(|m| m.size).sum();
    let dest = create_below(folder, name)?;
    let mut done = 0u64;
    let mut count = 0usize;
    for m in files {
        // reject hostile inner paths (.., absolute, prefixes) entirely
        let mut rel = PathBuf::new();
        let mut hostile = false;
        for c in Path::new(&m.name).components() {
            match c {
                Component::Normal(s) => rel.push(s),
                Component::CurDir => {}
                _ => hostile = true,
            }
        }
        if hostile || rel.as_os_str().is_empty() {
            continue;
        }
        // first: the archive goes away with its disk, even when an empty mount
        // point stays, and nothing must be made there then
        let mut r = open_member(path, &m.name)?;
        let below = name.join(&rel);
        if let Some(parent) = below.parent() {
            create_below(folder, parent)?;
        }
        let out_path = folder.join(below);
        let mut w = NewFile::create(&out_path)
            .map_err(|e| format!("creation {}: {e}", out_path.display()))?;
        let failed = |e: io::Error| format!("ecriture {}: {e}", out_path.display());
        let before = done;
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let n = r
                .read(&mut buf)
                .map_err(|e| format!("lecture {}: {e}", m.name))?;
            if n == 0 {
                break;
            }
            w.file.write_all(&buf[..n]).map_err(failed)?;
            done += n as u64;
            on_progress(done, total);
        }
        if done - before != m.size {
            return Err(format!("lecture {}: membre incomplet", m.name));
        }
        w.file.sync_all().map_err(failed)?;
        w.finish().map_err(failed)?;
        count += 1;
    }
    on_progress(done, total);
    Ok(ExtractReport {
        archive: path.display().to_string(),
        dest: dest.display().to_string(),
        files: count,
        bytes: done,
    })
}

#[cfg(test)]
mod tests;
