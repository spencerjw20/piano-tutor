//! Trace the detector frame by frame. Args: MIDI numbers (synthetic notes),
//! or one or more 48 kHz mono WAV files played 0.35 s apart (legato, damped).
use piano_core::pitch::synth::{render_note, ToneParams};
use piano_core::pitch::{Detector, DetectorConfig};
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let sr = 48_000.0;
    let step = std::env::var("STEP").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.35);
    let mut sig = vec![0.0; 4800];
    for (i, a) in args.iter().enumerate() {
        let off = 4800 + (i as f32 * step * sr) as usize;
        if a.ends_with(".wav") {
            let mut r = hound::WavReader::open(a).unwrap();
            let x: Vec<f32> = r.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
            let hold = if i + 1 < args.len() { (step * sr) as usize } else { x.len() };
            if sig.len() < off + x.len() {
                sig.resize(off + x.len(), 0.0);
            }
            for (k, v) in x.iter().enumerate() {
                let damp = if k > hold {
                    (-((k - hold) as f32) / (0.08 * sr)).exp()
                } else {
                    1.0
                };
                sig[off + k] += v * damp;
            }
        } else {
            let m: u8 = a.parse().unwrap();
            render_note(&mut sig, off, m, 0.6, sr, &ToneParams::default());
        }
    }
    sig.extend(vec![0.0; 24000]);
    let mut d = Detector::new(DetectorConfig::default());
    let mut ev = Vec::new();
    d.process(&sig, &mut ev);
    for e in ev {
        println!("{e:?}");
    }
}
