//! Voice recordings: 16 kHz mono 16-bit WAV (plays everywhere, about 2 MB a minute).

use std::io::{self, Read, Seek, SeekFrom};
use std::time::Duration;

pub const SAMPLE_RATE: usize = 16000;
pub const BYTES_PER_SECOND: usize = SAMPLE_RATE * 2;
pub const HEADER_SIZE: usize = 44;

/// The 44-byte header for `data_bytes` bytes of samples.
pub fn header(data_bytes: i32) -> [u8; HEADER_SIZE] {
    let mut h = [0; HEADER_SIZE];
    h[..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&36i32.wrapping_add(data_bytes).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16..20].copy_from_slice(&16i32.to_le_bytes());
    h[20..22].copy_from_slice(&1i16.to_le_bytes()); // PCM
    h[22..24].copy_from_slice(&1i16.to_le_bytes()); // mono
    h[24..28].copy_from_slice(&(SAMPLE_RATE as i32).to_le_bytes());
    h[28..32].copy_from_slice(&(BYTES_PER_SECOND as i32).to_le_bytes());
    h[32..34].copy_from_slice(&2i16.to_le_bytes());
    h[34..36].copy_from_slice(&16i16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..].copy_from_slice(&data_bytes.to_le_bytes());
    h
}

/// The loudest sample in a block of 16-bit samples, 0 to 1.
pub fn peak(samples: &[u8]) -> f64 {
    let max = samples.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs()).max().unwrap_or(0);
    max as f64 / 32768.0
}

/// How long a recording lasts and its waveform: `bars` heights from 0 to 1, the loudest at 1.
/// Reads 16-bit PCM WAV files (also ones made elsewhere); an `InvalidData` error for anything else.
pub fn read_waveform(wav: &mut (impl Read + Seek), bars: usize) -> io::Result<(Duration, Vec<f64>)> {
    let bad = |message: &str| Err(io::Error::new(io::ErrorKind::InvalidData, message));
    let length = wav.seek(SeekFrom::End(0))? as i64;
    wav.rewind()?;
    let mut head = [0; 12];
    if read_at_least(wav, &mut head)? < 12 || &head[..4] != b"RIFF" || &head[8..] != b"WAVE" {
        return bad("Not a WAV file.");
    }
    let (mut bytes_per_second, mut block_align) = (0i32, 0i16);
    let mut chunk = [0; 8];
    while read_at_least(wav, &mut chunk)? == 8 {
        let position = wav.stream_position()? as i64;
        let mut size = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as i64;
        let next = position + size + (size & 1);
        if &chunk[..4] == b"fmt " && size >= 16 {
            let mut format = [0; 16];
            wav.read_exact(&mut format)?;
            if format[14..] != [16, 0] {
                return bad("Not a 16-bit WAV file.");
            }
            bytes_per_second = i32::from_le_bytes([format[8], format[9], format[10], format[11]]);
            block_align = i16::from_le_bytes([format[12], format[13]]);
        } else if &chunk[..4] == b"data" && bytes_per_second > 0 && block_align > 0 {
            size = size.min(length - position); // a recording cut short
            let (count, align) = (bars as i64, block_align as i64);
            let mut buffer = vec![0; align.max((size / count / align * align).min(1 << 20)) as usize];
            let mut heights = Vec::with_capacity(bars);
            for i in 0..count {
                let at = size * i / count / align * align;
                wav.seek(SeekFrom::Start((position + at) as u64))?;
                let wanted = if size > at { buffer.len() } else { 0 };
                let read = read_at_least(wav, &mut buffer[..wanted])?;
                heights.push(peak(&buffer[..read]));
            }
            let loudest = heights.iter().fold(0.02, |a: f64, &b| a.max(b)); // silence stays flat instead of being blown up
            heights.iter_mut().for_each(|h| *h = (*h / loudest).min(1.0));
            let ticks = size as f64 / bytes_per_second as f64 * 10_000_000.0;
            return Ok((Duration::from_nanos(ticks as u64 * 100), heights));
        }
        wav.seek(SeekFrom::Start(next.min(length) as u64))?;
    }
    bad("No sound in the WAV file.")
}

/// Fills the buffer as far as the file goes; returns how much that was.
fn read_at_least(wav: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match wav.read(&mut buffer[filled..])? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(filled)
}
