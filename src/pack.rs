//! Resident PCM patches. Disk access is confined to preparation and diagnostics.
use crate::model::SampleSpec;
use serde::Deserialize;
use std::{
    fs,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

pub fn locate(name: &str) -> Option<PathBuf> {
    // Unit tests use synthetic PCM and always exercise missing-pack playback.
    if cfg!(test)
        || name.is_empty()
        || !Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return None;
    }
    [
        std::env::var_os("RT_SAMPLES").map(PathBuf::from),
        Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("samples")),
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("rt-tracker/samples")),
    ]
    .into_iter()
    .flatten()
    .map(|p| p.join(name))
    .find(|p| p.is_file())
}
#[derive(Clone, Debug, Default)]
pub struct Pcm {
    pub rate: u32,
    pub frames: Arc<[[f32; 2]]>,
}
pub fn wav(data: &[u8]) -> Result<Pcm, String> {
    if data.get(..4) != Some(b"RIFF") || data.get(8..12) != Some(b"WAVE") {
        return Err("not RIFF WAVE".into());
    }
    let u32at = |b: &[u8]| u32::from_le_bytes(b[..4].try_into().unwrap());
    let u16at = |b: &[u8]| u16::from_le_bytes(b[..2].try_into().unwrap());
    let mut pos = 12;
    let mut fmt = None;
    let mut samples = None;
    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        let n = u32at(&data[pos + 4..]) as usize;
        pos += 8;
        let chunk = data.get(pos..pos + n).ok_or("truncated WAV")?;
        match id {
            b"fmt " if n >= 16 => fmt = Some(chunk),
            b"data" => samples = Some(chunk),
            _ => {}
        }
        pos += n + (n & 1);
    }
    let f = fmt.ok_or("missing fmt")?;
    let ch = u16at(&f[2..]) as usize;
    let rate = u32at(&f[4..]);
    let bits = u16at(&f[14..]);
    if u16at(f) != 1
        || !(1..=2).contains(&ch)
        || !matches!(bits, 16 | 24)
        || !(8000..=192000).contains(&rate)
    {
        return Err("expected mono/stereo PCM16 or PCM24".into());
    }
    let width = bits as usize / 8;
    let read = |b: &[u8]| {
        if width == 2 {
            i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.
        } else {
            i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / 2147483648.
        }
    };
    let raw = samples.ok_or("missing data")?;
    if raw.is_empty() || !raw.len().is_multiple_of(ch * width) {
        return Err("incomplete PCM frame".into());
    }
    Ok(Pcm {
        rate,
        frames: raw
            .chunks_exact(width * ch)
            .map(|b| [read(b), read(&b[(ch - 1) * width..])])
            .collect(),
    })
}
pub fn read(path: &Path) -> Result<Pcm, String> {
    wav(&fs::read(path).map_err(|e| e.to_string())?).map_err(|e| format!("{}: {e}", path.display()))
}
#[derive(Clone, Debug, Deserialize)]
pub struct Zone {
    pub id: String,
    pub art: String,
    pub root: i32,
    pub lo: i32,
    pub hi: i32,
    pub file: String,
    pub mode: String,
    pub xfade: String,
    #[serde(default)]
    pub layer: usize,
    #[serde(default)]
    pub tune_cents: f32,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub onset_ms: f32,
    pub release_ms: f32,
    #[serde(rename = "loop")]
    pub points: Option<[usize; 2]>,
    #[serde(default)]
    pub unpitched: bool,
    /// The frame where the player lets go. The recorded ending follows.
    #[serde(default)]
    pub tail: Option<usize>,
    #[serde(skip)]
    pub pcm: Pcm,
}
#[derive(Deserialize)]
pub struct Manifest {
    version: u32,
    pub zone: Vec<Zone>,
}
impl Manifest {
    pub fn open(pack: &str) -> Result<(PathBuf, Self), String> {
        let path = locate(&format!("{pack}/pack.toml"))
            .ok_or_else(|| format!("missing {pack}/pack.toml"))?;
        let m: Self = toml::from_str(&fs::read_to_string(&path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if m.version != 1 {
            return Err("unsupported pack version".into());
        }
        Ok((path.parent().unwrap().to_owned(), m))
    }
    pub fn load(&self, dir: &Path, s: &SampleSpec) -> Result<Arc<[Zone]>, String> {
        let mut zones = vec![];
        for z in self.zone.iter().filter(|z| z.id == s.id) {
            if !Path::new(&z.file)
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
                || !(z.lo..=z.hi).contains(&z.root)
                || z.lo < 0
                || z.hi > 127
                || !(0.0..=120.0).contains(&z.onset_ms)
                || !(0.0..=30000.0).contains(&z.release_ms)
                || !(-120.0..=24.0).contains(&z.gain_db)
                || !(-1200.0..=1200.0).contains(&z.tune_cents)
                || z.layer > 15
                || !matches!(z.mode.as_str(), "loop" | "oneshot" | "ring")
                || !matches!(z.xfade.as_str(), "dyn" | "pick")
                || ![z.gain_db, z.tune_cents, z.release_ms, z.onset_ms]
                    .iter()
                    .all(|x| x.is_finite())
            {
                return Err(format!("invalid zone {}", z.file));
            }
            let mut z = z.clone();
            z.pcm = read(&dir.join(&z.file))?;
            if z.points
                .is_some_and(|[a, b]| a.saturating_add(3) >= b || b > z.pcm.frames.len())
                || z.mode == "loop" && z.points.is_none()
                || z.tail.is_some_and(|t| {
                    t >= z.pcm.frames.len() || z.points.is_none_or(|[_, b]| t < b)
                })
            {
                return Err(format!("invalid loop {}", z.file));
            }
            zones.push(z)
        }
        if zones.is_empty() {
            return Err(format!("missing patch {}", s.id));
        }
        for art in &s.arts {
            if !zones.iter().any(|z| z.art == *art) {
                return Err(format!("{} missing @{art}", s.id));
            }
        }
        Ok(zones.into())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pcm_formats() {
        for bits in [16u16, 24] {
            for ch in [1u16, 2] {
                let mut b = b"RIFF....WAVEfmt \x10\0\0\0\x01\0".to_vec();
                b.extend(ch.to_le_bytes());
                b.extend(48000u32.to_le_bytes());
                b.extend([0; 6]);
                b.extend(bits.to_le_bytes());
                b.extend(b"data");
                b.extend((u32::from(ch * bits) / 8).to_le_bytes());
                for _ in 0..ch {
                    b.extend(vec![0; bits as usize / 8 - 1]);
                    b.push(128)
                }
                assert_eq!(wav(&b).unwrap().frames[0], [-1.; 2]);
                b.pop();
                assert!(wav(&b).is_err())
            }
        }
    }
}
