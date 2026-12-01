//! Audio: the sampled piano on the output device and pitch detection on the
//! input device. Both run on their own threads; the UI talks to them through
//! lock-free queues and atomics.

pub mod bank;

use bank::Bank;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use piano_core::game::judge::{Judgement, NoteJudge};
use piano_core::pitch::{Detector, DetectorConfig, NoteEvent};
use ringbuf::traits::{Consumer, Producer, Split};
use ringbuf::HeapRb;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------- output

enum Cmd {
    Play { midi: u8, velocity: f32, hold: f32 },
    Release { midi: u8 },
    AllOff,
    Bank(Arc<Bank>),
    Volume(f32),
}

struct Voice {
    sample: usize,
    midi: u8,
    pos: f64,
    step: f64,
    gain: f32,
    hold: i64,
    env: f32,
    release: f32,
    releasing: bool,
}

struct Mixer {
    bank: Option<Arc<Bank>>,
    /// Old banks are handed back to be freed off the real-time thread.
    trash: ringbuf::HeapProd<Arc<Bank>>,
    voices: Vec<Voice>,
    volume: f32,
    rate: f32,
}

impl Mixer {
    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Bank(b) => {
                self.voices.clear();
                if let Some(old) = self.bank.replace(b) {
                    let _ = self.trash.try_push(old);
                }
            }
            Cmd::Volume(v) => self.volume = v,
            Cmd::AllOff => {
                for v in &mut self.voices {
                    v.releasing = true;
                }
            }
            Cmd::Release { midi } => {
                for v in &mut self.voices {
                    if v.midi == midi {
                        v.releasing = true;
                    }
                }
            }
            Cmd::Play { midi, velocity, hold } => {
                let Some(bank) = &self.bank else { return };
                let Some(idx) = bank.pick(midi, velocity) else { return };
                let s = &bank.samples[idx];
                // Re-striking a key damps its previous voice.
                for v in &mut self.voices {
                    if v.midi == midi {
                        v.releasing = true;
                        v.release = (1.0 / (0.03 * self.rate)).max(v.release);
                    }
                }
                if self.voices.len() >= 48 {
                    // Steal the quietest voice.
                    if let Some((i, _)) = self.voices.iter().enumerate().min_by(|a, b| a.1.env.total_cmp(&b.1.env)) {
                        self.voices.swap_remove(i);
                    }
                }
                let ratio = 2f64.powf((midi as f64 - s.midi as f64) / 12.0) * s.rate as f64 / self.rate as f64;
                let layer_gain = 0.35 + 0.65 * velocity;
                self.voices.push(Voice {
                    sample: idx,
                    midi,
                    pos: 0.0,
                    step: ratio,
                    gain: layer_gain * bank.gain,
                    hold: (hold * self.rate) as i64,
                    env: 1.0,
                    release: 1.0 / (0.35 * self.rate),
                    releasing: false,
                });
            }
        }
    }

    fn render(&mut self, out: &mut [f32], channels: usize) {
        out.fill(0.0);
        let Some(bank) = self.bank.clone() else { return };
        let frames = out.len() / channels;
        let vol = self.volume;
        self.voices.retain_mut(|v| {
            let data = &bank.samples[v.sample].data;
            let n = data.len() / 2;
            for f in 0..frames {
                let i = v.pos as usize;
                if i + 1 >= n {
                    return false;
                }
                if !v.releasing {
                    v.hold -= 1;
                    if v.hold <= 0 {
                        v.releasing = true;
                    }
                } else {
                    v.env -= v.release * v.env.max(0.05) * 4.0;
                    if v.env <= 0.0005 {
                        return false;
                    }
                }
                let fr = (v.pos - i as f64) as f32;
                let l = data[i * 2] as f32 * (1.0 - fr) + data[i * 2 + 2] as f32 * fr;
                let r = data[i * 2 + 1] as f32 * (1.0 - fr) + data[i * 2 + 3] as f32 * fr;
                let g = v.gain * v.env * vol / 32768.0;
                if channels >= 2 {
                    out[f * channels] += l * g;
                    out[f * channels + 1] += r * g;
                } else {
                    out[f] += (l + r) * 0.5 * g;
                }
                v.pos += v.step;
            }
            true
        });
        // Gentle limiter.
        for s in out.iter_mut() {
            *s = (*s * 0.9).tanh();
        }
    }
}

// ---------------------------------------------------------------- input

#[derive(Clone, Debug)]
pub enum AudioMsg {
    NoteOn { midi: u8, cents: f32 },
    NoteOff { midi: u8 },
    Judged { judgement: Judgement, age: f64 },
}

/// State shared with the analysis thread.
pub struct Shared {
    /// MIDI note the game expects (0 = none).
    pub expected: AtomicU32,
    pub muted: AtomicBool,
    pub gate_db: AtomicU32,
    pub a4: AtomicU32,
    pub level_db: AtomicU32,
    pub floor_db: AtomicU32,
    /// Best candidate (midi) and cents, for the tuner display.
    pub best: AtomicU32,
    pub best_cents: AtomicU32,
    pub best_conf: AtomicU32,
    pub frames: AtomicU64,
    pub running: AtomicBool,
}

fn f(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}
fn setf(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Ordering::Relaxed)
}

impl Shared {
    pub fn level_db(&self) -> f32 {
        f(&self.level_db)
    }
    pub fn floor_db(&self) -> f32 {
        f(&self.floor_db)
    }
    pub fn best(&self) -> Option<(u8, f32, f32)> {
        let m = self.best.load(Ordering::Relaxed);
        if m == 0 {
            None
        } else {
            Some((m as u8, f(&self.best_cents), f(&self.best_conf)))
        }
    }
}

pub struct DeviceList {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

pub fn list_devices() -> DeviceList {
    let host = cpal::default_host();
    let names = |it: Result<Vec<cpal::Device>, _>| -> Vec<String> {
        it.map(|v| {
            v.into_iter()
                .filter_map(|d| d.description().ok().map(|n| n.name().to_string()))
                .collect()
        })
        .unwrap_or_default()
    };
    // ALSA lists every plugin and PCM variant; keep the ones a person would pick.
    let clean = |v: Vec<String>| -> Vec<String> {
        let skip = [
            "Plugin",
            "Rate Converter",
            "Discard all samples",
            "JACK Audio",
            "Open Sound System",
            "upmix",
            "downmix",
        ];
        let mut out: Vec<String> = Vec::new();
        for n in v {
            if skip.iter().any(|s| n.contains(s)) || out.contains(&n) {
                continue;
            }
            out.push(n);
        }
        out
    };
    DeviceList {
        inputs: clean(names(host.input_devices().map(|i| i.collect::<Vec<_>>()))),
        outputs: clean(names(host.output_devices().map(|i| i.collect::<Vec<_>>()))),
    }
}

pub struct Audio {
    out_stream: Option<cpal::Stream>,
    in_stream: Option<cpal::Stream>,
    cmd: Option<ringbuf::HeapProd<Cmd>>,
    pub shared: Arc<Shared>,
    pub rx: mpsc::Receiver<(Instant, AudioMsg)>,
    tx: mpsc::Sender<(Instant, AudioMsg)>,
    analysis: Option<std::thread::JoinHandle<()>>,
    pub input_name: String,
    pub output_name: String,
    pub input_error: Option<String>,
    pub output_error: Option<String>,
    pending_bank: Option<Arc<Bank>>,
    volume: f32,
    trash: Option<ringbuf::HeapCons<Arc<Bank>>>,
}

impl Audio {
    pub fn new() -> Audio {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared {
            expected: AtomicU32::new(0),
            muted: AtomicBool::new(false),
            gate_db: AtomicU32::new((-66f32).to_bits()),
            a4: AtomicU32::new(440f32.to_bits()),
            level_db: AtomicU32::new((-120f32).to_bits()),
            floor_db: AtomicU32::new((-120f32).to_bits()),
            best: AtomicU32::new(0),
            best_cents: AtomicU32::new(0),
            best_conf: AtomicU32::new(0),
            frames: AtomicU64::new(0),
            running: AtomicBool::new(true),
        });
        Audio {
            out_stream: None,
            in_stream: None,
            cmd: None,
            shared,
            rx,
            tx,
            analysis: None,
            input_name: String::new(),
            output_name: String::new(),
            input_error: None,
            output_error: None,
            pending_bank: None,
            volume: 0.8,
            trash: None,
        }
    }

    fn find_device(host: &cpal::Host, name: &str, input: bool) -> Option<cpal::Device> {
        if !name.is_empty() {
            let devs: Vec<cpal::Device> = if input {
                host.input_devices().ok()?.collect()
            } else {
                host.output_devices().ok()?.collect()
            };
            for d in devs {
                if d.description().ok().is_some_and(|n| n.name() == name) {
                    return Some(d);
                }
            }
        }
        if input {
            host.default_input_device()
        } else {
            host.default_output_device()
        }
    }

    pub fn start_output(&mut self, name: &str) {
        self.out_stream = None;
        self.cmd = None;
        self.output_error = None;
        let host = cpal::default_host();
        let Some(dev) = Self::find_device(&host, name, false) else {
            self.output_error = Some("No audio output device found".into());
            return;
        };
        self.output_name = dev.description().map(|d| d.name().to_string()).unwrap_or_default();
        let cfg = match dev.default_output_config() {
            Ok(c) => c,
            Err(e) => {
                self.output_error = Some(e.to_string());
                return;
            }
        };
        let channels = cfg.channels() as usize;
        let rate = cfg.sample_rate() as f32;
        let fmt = cfg.sample_format();
        let mut config: cpal::StreamConfig = cfg.into();
        config.buffer_size = cpal::BufferSize::Default;
        let rb = HeapRb::<Cmd>::new(1024);
        let (prod, mut cons) = rb.split();
        let (trash_prod, trash_cons) = HeapRb::<Arc<Bank>>::new(8).split();
        self.trash = Some(trash_cons);
        let mut mixer = Mixer {
            bank: None,
            trash: trash_prod,
            voices: Vec::with_capacity(64),
            volume: self.volume,
            rate,
        };
        let mut scratch: Vec<f32> = vec![0.0; 1 << 16];
        let err = |e| eprintln!("audio output error: {e}");
        let stream = match fmt {
            cpal::SampleFormat::F32 => dev.build_output_stream(
                config,
                move |data: &mut [f32], _| {
                    while let Some(c) = cons.try_pop() {
                        mixer.handle(c);
                    }
                    mixer.render(data, channels);
                },
                err,
                None,
            ),
            cpal::SampleFormat::I16 => dev.build_output_stream(
                config,
                move |data: &mut [i16], _| {
                    while let Some(c) = cons.try_pop() {
                        mixer.handle(c);
                    }
                    if scratch.len() < data.len() {
                        scratch.resize(data.len(), 0.0);
                    }
                    let buf = &mut scratch[..data.len()];
                    mixer.render(buf, channels);
                    for (d, s) in data.iter_mut().zip(buf.iter()) {
                        *d = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                    }
                },
                err,
                None,
            ),
            cpal::SampleFormat::I32 => dev.build_output_stream(
                config,
                move |data: &mut [i32], _| {
                    while let Some(c) = cons.try_pop() {
                        mixer.handle(c);
                    }
                    if scratch.len() < data.len() {
                        scratch.resize(data.len(), 0.0);
                    }
                    let buf = &mut scratch[..data.len()];
                    mixer.render(buf, channels);
                    for (d, s) in data.iter_mut().zip(buf.iter()) {
                        *d = (s.clamp(-1.0, 1.0) * 2147483000.0) as i32;
                    }
                },
                err,
                None,
            ),
            other => {
                self.output_error = Some(format!("Unsupported output format {other:?}"));
                return;
            }
        };
        match stream {
            Ok(s) => {
                if let Err(e) = s.play() {
                    self.output_error = Some(e.to_string());
                }
                self.out_stream = Some(s);
                self.cmd = Some(prod);
                if let Some(b) = self.pending_bank.clone() {
                    self.send(Cmd::Bank(b));
                }
            }
            Err(e) => self.output_error = Some(e.to_string()),
        }
    }

    pub fn start_input(&mut self, name: &str) {
        self.stop_input();
        self.input_error = None;
        let host = cpal::default_host();
        let Some(dev) = Self::find_device(&host, name, true) else {
            self.input_error = Some("No microphone found".into());
            return;
        };
        self.input_name = dev.description().map(|d| d.name().to_string()).unwrap_or_default();
        let cfg = match dev.default_input_config() {
            Ok(c) => c,
            Err(e) => {
                self.input_error = Some(e.to_string());
                return;
            }
        };
        let channels = cfg.channels() as usize;
        let rate = cfg.sample_rate() as f32;
        let fmt = cfg.sample_format();
        let config: cpal::StreamConfig = cfg.into();
        let rb = HeapRb::<f32>::new((rate as usize) * 2);
        let (mut prod, mut cons) = rb.split();
        let err = |e| eprintln!("audio input error: {e}");
        macro_rules! input_stream {
            ($t:ty, $conv:expr) => {
                dev.build_input_stream(
                    config,
                    move |data: &[$t], _| {
                        for frame in data.chunks(channels) {
                            let mut acc = 0.0f32;
                            for s in frame {
                                acc += $conv(*s);
                            }
                            let _ = prod.try_push(acc / channels as f32);
                        }
                    },
                    err,
                    None,
                )
            };
        }
        let stream = match fmt {
            cpal::SampleFormat::F32 => input_stream!(f32, |s: f32| s),
            cpal::SampleFormat::I16 => input_stream!(i16, |s: i16| s as f32 / 32768.0),
            cpal::SampleFormat::I32 => input_stream!(i32, |s: i32| s as f32 / 2147483648.0),
            cpal::SampleFormat::U16 => input_stream!(u16, |s: u16| (s as f32 - 32768.0) / 32768.0),
            other => {
                self.input_error = Some(format!("Unsupported microphone format {other:?}"));
                return;
            }
        };
        let stream = match stream {
            Ok(s) => s,
            Err(e) => {
                self.input_error = Some(e.to_string());
                return;
            }
        };
        if let Err(e) = stream.play() {
            self.input_error = Some(e.to_string());
            return;
        }
        self.in_stream = Some(stream);

        // Analysis thread.
        let shared = self.shared.clone();
        shared.running.store(true, Ordering::SeqCst);
        let tx = self.tx.clone();
        self.analysis = Some(std::thread::spawn(move || {
            let mut det = Detector::new(DetectorConfig {
                sample_rate: rate,
                a4: f(&shared.a4),
                gate_db: f(&shared.gate_db),
            });
            let mut judge = NoteJudge::new();
            let mut buf = vec![0.0f32; 512];
            let mut events = Vec::new();
            let mut judged = Vec::new();
            while shared.running.load(Ordering::SeqCst) {
                let n = cons.pop_slice(&mut buf);
                if n == 0 {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                }
                det.set_gate_db(f(&shared.gate_db));
                det.set_a4(f(&shared.a4));
                det.set_muted(shared.muted.load(Ordering::Relaxed));
                events.clear();
                det.process(&buf[..n], &mut events);
                let exp = shared.expected.load(Ordering::Relaxed);
                let expected = if exp == 0 { None } else { Some(exp as u8) };
                judged.clear();
                if !shared.muted.load(Ordering::Relaxed) {
                    judge.update(&det, &events, expected, &mut judged);
                }
                let now_t = det.time();
                let stamp = Instant::now();
                for e in &events {
                    let msg = match *e {
                        NoteEvent::On { midi, cents, .. } => AudioMsg::NoteOn { midi, cents },
                        NoteEvent::Off { midi, .. } => AudioMsg::NoteOff { midi },
                    };
                    let _ = tx.send((stamp, msg));
                }
                for j in &judged {
                    let t = match *j {
                        Judgement::Hit { time, .. } => time,
                        Judgement::Wrong { time, .. } => time,
                    };
                    let _ = tx.send((
                        stamp,
                        AudioMsg::Judged {
                            judgement: *j,
                            age: now_t - t,
                        },
                    ));
                }
                setf(&shared.level_db, det.level_db());
                setf(&shared.floor_db, det.effective_gate_db() - 6.0);
                match det.best() {
                    Some((m, s)) if s.score > 0.5 && det.level_db() > det.effective_gate_db() => {
                        shared.best.store(m as u32, Ordering::Relaxed);
                        setf(&shared.best_cents, s.cents);
                        setf(&shared.best_conf, s.score);
                    }
                    _ => shared.best.store(0, Ordering::Relaxed),
                }
                shared.frames.fetch_add(1, Ordering::Relaxed);
            }
        }));
    }

    pub fn stop_input(&mut self) {
        self.shared.running.store(false, Ordering::SeqCst);
        if let Some(h) = self.analysis.take() {
            let _ = h.join();
        }
        self.in_stream = None;
    }

    fn send(&mut self, c: Cmd) {
        if let Some(p) = &mut self.cmd {
            let _ = p.try_push(c);
        }
    }

    /// Free sample banks the audio thread has finished with.
    pub fn collect_garbage(&mut self) {
        if let Some(t) = &mut self.trash {
            while t.try_pop().is_some() {}
        }
    }

    pub fn set_bank(&mut self, bank: Arc<Bank>) {
        self.collect_garbage();
        self.pending_bank = Some(bank.clone());
        self.send(Cmd::Bank(bank));
    }

    pub fn set_volume(&mut self, v: f32) {
        self.volume = v;
        self.send(Cmd::Volume(v));
    }

    pub fn play(&mut self, midi: u8, velocity: f32, hold: f32) {
        self.send(Cmd::Play { midi, velocity, hold });
    }

    pub fn release(&mut self, midi: u8) {
        self.send(Cmd::Release { midi });
    }

    pub fn all_off(&mut self) {
        self.send(Cmd::AllOff);
    }

    pub fn set_expected(&self, midi: Option<u8>) {
        self.shared.expected.store(midi.map_or(0, |m| m as u32), Ordering::Relaxed);
    }

    pub fn set_muted(&self, m: bool) {
        self.shared.muted.store(m, Ordering::Relaxed);
    }

    pub fn set_gate(&self, db: f32) {
        setf(&self.shared.gate_db, db);
    }

    pub fn set_a4(&self, hz: f32) {
        setf(&self.shared.a4, hz);
    }

    pub fn has_input(&self) -> bool {
        self.in_stream.is_some()
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.stop_input();
    }
}
