//! Piano sample banks embedded in the executable.

use serde::Deserialize;
use std::io::Cursor;

#[allow(clippy::type_complexity)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/samples.rs"));
}
use generated::SAMPLE_SETS;

#[derive(Deserialize)]
struct Manifest {
    name: String,
    description: String,
    #[allow(dead_code)]
    license: String,
    gain_db: f32,
    sample: Vec<ManifestSample>,
}

#[derive(Deserialize)]
struct ManifestSample {
    file: String,
    midi: u8,
    level: f32,
}

pub struct Sample {
    pub midi: u8,
    pub level: f32,
    pub rate: u32,
    /// Interleaved stereo.
    pub data: Vec<i16>,
}

pub struct Bank {
    pub id: String,
    pub gain: f32,
    pub samples: Vec<Sample>,
}

#[derive(Clone)]
pub struct BankInfo {
    pub id: String,
    pub name: String,
    pub description: String,
}

pub fn bank_infos() -> Vec<BankInfo> {
    SAMPLE_SETS
        .iter()
        .filter_map(|(id, manifest, _)| {
            let m: Manifest = toml::from_str(manifest).ok()?;
            Some(BankInfo {
                id: id.to_string(),
                name: m.name,
                description: m.description,
            })
        })
        .collect()
}

fn decode_ogg(bytes: &[u8]) -> anyhow::Result<(u32, Vec<i16>)> {
    let mut r = lewton::inside_ogg::OggStreamReader::new(Cursor::new(bytes))?;
    let rate = r.ident_hdr.audio_sample_rate;
    let ch = r.ident_hdr.audio_channels as usize;
    let mut out = Vec::new();
    while let Some(pkt) = r.read_dec_packet_itl()? {
        if ch == 2 {
            out.extend_from_slice(&pkt);
        } else {
            for s in pkt {
                out.push(s);
                out.push(s);
            }
        }
    }
    Ok((rate, out))
}

impl Bank {
    pub fn load(id: &str) -> anyhow::Result<Bank> {
        let (_, manifest, files) = SAMPLE_SETS
            .iter()
            .find(|(i, _, _)| *i == id)
            .ok_or_else(|| anyhow::anyhow!("unknown piano sound '{id}'"))?;
        let m: Manifest = toml::from_str(manifest)?;
        // Decode in parallel: this is the slow part of start-up.
        let samples: Vec<Sample> = std::thread::scope(|s| {
            let handles: Vec<_> = m
                .sample
                .chunks(m.sample.len().div_ceil(8).max(1))
                .map(|chunk| {
                    s.spawn(move || {
                        chunk
                            .iter()
                            .filter_map(|ms| {
                                let (_, bytes) = files.iter().find(|(n, _)| *n == ms.file)?;
                                let (rate, data) = decode_ogg(bytes).ok()?;
                                Some(Sample {
                                    midi: ms.midi,
                                    level: ms.level,
                                    rate,
                                    data,
                                })
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles.into_iter().flat_map(|h| h.join().unwrap()).collect()
        });
        Ok(Bank {
            id: id.to_string(),
            gain: 10f32.powf(m.gain_db / 20.0),
            samples,
        })
    }

    /// Pick the recording for a key and velocity: the nearest key, then the
    /// closest dynamic layer.
    pub fn pick(&self, midi: u8, velocity: f32) -> Option<usize> {
        let nearest = self.samples.iter().map(|s| (s.midi as i32 - midi as i32).abs()).min()?;
        // Prefer sampling from below (pitching up sounds more natural) on ties.
        let cands: Vec<usize> = (0..self.samples.len())
            .filter(|&i| (self.samples[i].midi as i32 - midi as i32).abs() == nearest)
            .collect();
        let key = cands.iter().map(|&i| self.samples[i].midi).min()?;
        cands.into_iter().filter(|&i| self.samples[i].midi == key).min_by(|&a, &b| {
            let da = (self.samples[a].level - velocity).abs();
            let db = (self.samples[b].level - velocity).abs();
            da.total_cmp(&db)
        })
    }
}
