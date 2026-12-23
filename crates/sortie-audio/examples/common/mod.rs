//! Writes what the examples render to a WAV file.

use std::io::Write;

/// Sample rate of the files.
pub const RATE: u32 = 44_100;

/// Appends samples of `-1..=1` as 16-bit numbers.
pub fn push(pcm: &mut Vec<u8>, block: &[f32]) {
    for s in block {
        pcm.extend_from_slice(&((s * 32_767.0) as i16).to_le_bytes());
    }
}

/// Writes a stereo file.
pub fn write(path: &str, pcm: &[u8]) -> std::io::Result<()> {
    let bytes = pcm.len() as u32;
    let mut f = std::fs::File::create(path)?;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + bytes).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16_u32.to_le_bytes())?;
    f.write_all(&[1, 0, 2, 0])?;
    f.write_all(&RATE.to_le_bytes())?;
    f.write_all(&(RATE * 4).to_le_bytes())?;
    f.write_all(&[4, 0, 16, 0])?;
    f.write_all(b"data")?;
    f.write_all(&bytes.to_le_bytes())?;
    f.write_all(pcm)
}
