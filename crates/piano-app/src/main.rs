//! Piano Tutor — learn piano with your microphone.
//!
//! Usage:
//!   piano-tutor
//!   piano-tutor --screenshot out.png --scene play --song fur-elise --mode learn --t 8 --size 1600x900

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod audio;
mod gfx;
mod scene;
mod screens;
mod settings;
mod ui;

use app::{App, Screen};
use gfx::paint::Painter;
use gfx::text::TextSystem;
use gfx::Renderer;
use std::sync::Arc;
use std::time::Instant;
use ui::Key;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key as WKey, NamedKey};
use winit::window::{CursorIcon, Fullscreen, Window, WindowId};

struct Gfx {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    painter: Painter,
}

struct Runner {
    app: Option<App>,
    gfx: Option<Gfx>,
    last: Instant,
    start: Instant,
    mouse_key: Option<u8>,
    ctrl: bool,
}

/// A gold disc with a white eighth note, drawn procedurally for the window icon.
fn app_icon() -> Option<winit::window::Icon> {
    let n = 64u32;
    let mut rgba = vec![0u8; (n * n * 4) as usize];
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let (cx, cy) = (32.0, 32.0);
            let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            let disc = (30.5 - d).clamp(0.0, 1.0);
            if disc <= 0.0 {
                continue;
            }
            let t = fy / n as f32;
            let (r, g, b) = (255.0, 214.0 - 60.0 * t, 120.0 - 80.0 * t);
            // Note: head ellipse, stem, flag.
            let hx = (fx - 27.0) / 8.5;
            let hy = (fy - 42.0) / 6.5;
            let head = hx * hx + hy * hy <= 1.0;
            let stem = (34.0..37.5).contains(&fx) && (17.0..42.0).contains(&fy);
            let flag = (17.0..=30.0).contains(&fy) && fx >= 36.0 && fx <= 36.0 + (fy - 17.0) * 0.8 && fx >= 36.0 + (fy - 17.0) * 0.8 - 4.0;
            let note = head || stem || flag;
            let i = ((y * n + x) * 4) as usize;
            let (r, g, b) = if note { (42.0, 28.0, 5.0) } else { (r, g, b) };
            rgba[i] = r as u8;
            rgba[i + 1] = g as u8;
            rgba[i + 2] = b as u8;
            rgba[i + 3] = (disc * 255.0) as u8;
        }
    }
    winit::window::Icon::from_rgba(rgba, n, n).ok()
}

/// The layouts are designed for at least 1440x900 logical pixels. On smaller
/// windows (e.g. a 1080p laptop at 150% scaling) the whole interface is
/// scaled down to fit, so nothing ever falls off screen.
fn ui_scale(phys_w: u32, phys_h: u32, dpi: f32) -> f32 {
    let lw = phys_w as f32 / dpi;
    let lh = phys_h as f32 / dpi;
    // Scale up gently on big monitors too, so nothing looks tiny.
    let k = (lw / 1440.0).min(lh / 900.0).clamp(0.5, 1.4);
    dpi * k
}

fn pick_format(caps: &wgpu::SurfaceCapabilities) -> wgpu::TextureFormat {
    caps.formats.iter().copied().find(|f| f.is_srgb()).unwrap_or(caps.formats[0])
}

impl Runner {
    fn init(&mut self, el: &ActiveEventLoop) -> anyhow::Result<()> {
        let attrs = Window::default_attributes()
            .with_title("Piano Tutor")
            .with_window_icon(app_icon())
            .with_inner_size(winit::dpi::LogicalSize::new(1600.0, 940.0))
            .with_min_inner_size(winit::dpi::LogicalSize::new(800.0, 520.0));
        let window = Arc::new(el.create_window(attrs)?);
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(
            el.owned_display_handle(),
        )));
        let surface = instance.create_surface(window.clone())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("piano-tutor"),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))?;
        let caps = surface.get_capabilities(&adapter);
        let format = pick_format(&caps);
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
        };
        surface.configure(&device, &config);
        let text = TextSystem::new();
        let renderer = Renderer::new(Arc::new(device), Arc::new(queue), format, text.atlas_size());
        let painter = Painter::new(text);
        let app = App::new(false);
        if app.settings.fullscreen {
            window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        self.app = Some(app);
        self.gfx = Some(Gfx {
            window,
            surface,
            config,
            renderer,
            painter,
        });
        Ok(())
    }

    fn redraw(&mut self) {
        let (Some(app), Some(g)) = (&mut self.app, &mut self.gfx) else {
            return;
        };
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32().min(0.1);
        self.last = now;
        let (pw, ph) = (g.config.width, g.config.height);
        let scale = ui_scale(pw, ph, g.window.scale_factor() as f32);
        // Minimised (or a degenerate size): nothing to draw.
        if pw < 64 || ph < 64 || g.window.is_minimized() == Some(true) {
            return;
        }
        g.painter.begin(
            pw as f32 / scale,
            ph as f32 / scale,
            scale,
            now.duration_since(self.start).as_secs_f32(),
        );
        app.frame(&mut g.painter, dt);
        g.renderer.post.bloom = app.settings.bloom;
        let frame = match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                g.surface.configure(&g.renderer.device, &g.config);
                return;
            }
            _ => return,
        };
        let view = frame.texture.create_view(&Default::default());
        g.renderer.render(&mut g.painter, &view, pw, ph);
        g.renderer.queue.present(frame);
        g.window.set_cursor(if app.ui.hand_cursor {
            CursorIcon::Pointer
        } else {
            CursorIcon::Default
        });
        if let Some(fs) = app.want_fullscreen.take() {
            g.window.set_fullscreen(if fs { Some(Fullscreen::Borderless(None)) } else { None });
        }
    }
}

fn map_key(k: &WKey) -> Option<Key> {
    match k {
        WKey::Named(NamedKey::Escape) => Some(Key::Escape),
        WKey::Named(NamedKey::Enter) => Some(Key::Enter),
        WKey::Named(NamedKey::Space) => Some(Key::Space),
        WKey::Named(NamedKey::ArrowLeft) => Some(Key::Left),
        WKey::Named(NamedKey::ArrowRight) => Some(Key::Right),
        WKey::Named(NamedKey::ArrowUp) => Some(Key::Up),
        WKey::Named(NamedKey::ArrowDown) => Some(Key::Down),
        WKey::Named(NamedKey::Backspace) => Some(Key::Backspace),
        WKey::Named(NamedKey::Tab) => Some(Key::Tab),
        WKey::Named(NamedKey::F11) => Some(Key::F11),
        _ => None,
    }
}

impl ApplicationHandler for Runner {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_none() {
            if let Err(e) = self.init(el) {
                eprintln!("Could not start Piano Tutor: {e:#}");
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let (Some(app), Some(g)) = (&mut self.app, &mut self.gfx) else {
            return;
        };
        let scale = ui_scale(g.config.width, g.config.height, g.window.scale_factor() as f32);
        match event {
            WindowEvent::CloseRequested => {
                app.save();
                el.exit();
            }
            WindowEvent::Resized(s) => {
                g.config.width = s.width.max(1);
                g.config.height = s.height.max(1);
                g.surface.configure(&g.renderer.device, &g.config);
            }
            WindowEvent::CursorMoved { position, .. } => {
                app.ui.input.mouse = (position.x as f32 / scale, position.y as f32 / scale);
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                let down = state == ElementState::Pressed;
                app.ui.input.down = down;
                if down {
                    app.ui.input.pressed = true;
                    // Clicking a piano key plays it.
                    if app.keys_clickable() {
                        let (mx, my) = app.ui.input.mouse;
                        let area = screens::play::stage_area(g.painter.screen());
                        let l = app.stage.layout(area);
                        if let Some(m) = app.stage.key_at(&l, mx, my) {
                            app.manual_note(m);
                            self.mouse_key = Some(m);
                        }
                    }
                } else {
                    app.ui.input.released = true;
                    if let Some(m) = self.mouse_key.take() {
                        app.manual_release(m);
                    }
                }
            }
            WindowEvent::Focused(false) => {
                app.release_all_manual();
                if let Some(m) = self.mouse_key.take() {
                    app.manual_release(m);
                }
                self.ctrl = false;
            }
            WindowEvent::ModifiersChanged(m) => {
                self.ctrl = m.state().control_key() || m.state().super_key();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                app.ui.input.scroll += match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                };
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let pressed = event.state == ElementState::Pressed;
                let typing = app.ui.focus.is_some();
                // Computer keyboard as a piano in play screens.
                if !typing && matches!(app.screen, Screen::Play | Screen::FreePlay) {
                    if let WKey::Character(c) = &event.logical_key {
                        if let Some(ch) = c.chars().next() {
                            if let Some(m) = App::key_to_midi(ch.to_ascii_lowercase()) {
                                if pressed && !event.repeat {
                                    app.manual_held.push(m);
                                    app.manual_note(m);
                                } else if !pressed {
                                    app.manual_held.retain(|x| *x != m);
                                    app.manual_release(m);
                                }
                                return;
                            }
                        }
                    }
                }
                if pressed {
                    if let Some(k) = map_key(&event.logical_key) {
                        app.ui.input.keys.push(k);
                    }
                    if let WKey::Character(c) = &event.logical_key {
                        if !typing {
                            match c.as_str() {
                                "r" | "R" if self.ctrl => app.ui.input.keys.push(Key::R),
                                "p" | "P" => app.ui.input.keys.push(Key::P),
                                _ => {}
                            }
                        }
                    }
                    if let Some(t) = &event.text {
                        if typing {
                            app.ui.input.text.push_str(t);
                        }
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                self.redraw();
                if self.app.as_ref().is_some_and(|a| a.want_quit) {
                    el.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
        if let Some(g) = &self.gfx {
            g.window.request_redraw();
        }
    }
}

// ---------------------------------------------------------------- screenshots

struct ShotArgs {
    path: String,
    scene: String,
    song: String,
    mode: String,
    t: f32,
    w: u32,
    h: u32,
    scale: f32,
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn screenshot(a: ShotArgs) -> anyhow::Result<()> {
    use piano_core::game::session::Mode;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    let device = Arc::new(device);
    let queue = Arc::new(queue);
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let text = TextSystem::new();
    let mut renderer = Renderer::new(device.clone(), queue.clone(), format, text.atlas_size());
    let mut painter = Painter::new(text);
    let mut app = App::new(true);

    let Some(song_idx) = app.songs.iter().position(|s| s.id == a.song) else {
        let ids: Vec<&str> = app.songs.iter().map(|s| s.id.as_str()).collect();
        anyhow::bail!("unknown song '{}'. Available: {}", a.song, ids.join(", "));
    };
    let mode = match a.mode.as_str() {
        "perfect" => Mode::PerfectRun,
        "performance" => Mode::Performance,
        "practice" => Mode::Practice,
        "listen" => Mode::Listen,
        "echo" => Mode::Echo,
        _ => Mode::Learn,
    };
    app.setup.song = song_idx;
    app.setup.mode = mode;
    app.setup.tempo = if mode == Mode::Practice { 0.7 } else { 1.0 };
    app.setup.phrase_to = 1;
    match a.scene.as_str() {
        "setup" => app.go(Screen::Setup),
        "settings" => app.go(Screen::Settings),
        "freeplay" => {
            app.stage.focus_range(48, 84, true);
            app.go(Screen::FreePlay);
        }
        "play" | "results" => {
            app.start_session();
            if let Some(ps) = &mut app.play {
                ps.autoplay = std::env::var_os("PIANO_NO_AUTOPLAY").is_none();
            }
        }
        _ => {}
    }
    let eff = ui_scale(a.w, a.h, a.scale);
    let (lw, lh) = (a.w as f32 / eff, a.h as f32 / eff);
    let fps = 60.0;
    let total = if a.scene == "results" { 400.0 } else { a.t };
    let mut t = 0.0;
    let mut frame = 0u32;
    let mut free_notes = [60u8, 64, 67, 72].iter().cycle();
    loop {
        painter.begin(lw, lh, eff, t);
        if a.scene == "freeplay" && frame.is_multiple_of(30) && t < a.t - 0.2 {
            let m = *free_notes.next().unwrap();
            app.manual_note(m);
        }
        if a.scene == "freeplay" && frame % 30 == 20 {
            for m in [60u8, 64, 67, 72] {
                app.manual_release(m);
            }
        }
        app.frame(&mut painter, 1.0 / fps);
        t += 1.0 / fps;
        frame += 1;
        let done = if a.scene == "results" {
            app.play
                .as_ref()
                .is_none_or(|p| p.session.state == piano_core::game::session::State::Finished && p.results_t > 2.4)
                || t > total
        } else {
            t >= total
        };
        if done {
            break;
        }
    }
    if a.scene == "results" {
        // keep the results card on screen
    }
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("shot"),
        size: wgpu::Extent3d {
            width: a.w,
            height: a.h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    renderer.render(&mut painter, &view, a.w, a.h);
    let bpr = (a.w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: (bpr * a.h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bpr),
                rows_per_image: Some(a.h),
            },
        },
        wgpu::Extent3d {
            width: a.w,
            height: a.h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(enc.finish()));
    let slice = buf.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely())?;
    let data = slice.get_mapped_range()?;
    let mut rgba = Vec::with_capacity((a.w * a.h * 4) as usize);
    for row in 0..a.h {
        let s = (row * bpr) as usize;
        rgba.extend_from_slice(&data[s..s + (a.w * 4) as usize]);
    }
    let file = std::fs::File::create(&a.path)?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), a.w, a.h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&rgba)?;
    println!("wrote {}", a.path);
    Ok(())
}

/// Diagnostic: open the microphone and print every detected note.
fn listen_test(secs: f32) {
    let mut audio = audio::Audio::new();
    audio.start_input("");
    if let Some(e) = &audio.input_error {
        eprintln!("input error: {e}");
        return;
    }
    println!("listening on '{}' for {secs} s", audio.input_name);
    let start = Instant::now();
    while start.elapsed().as_secs_f32() < secs {
        for (_, msg) in audio.rx.try_iter() {
            if let audio::AudioMsg::NoteOn { midi, cents, .. } = msg {
                println!(
                    "{:7.3}  {}  ({:+.0} cents)",
                    start.elapsed().as_secs_f32(),
                    piano_core::note::note_name(midi),
                    cents
                );
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Diagnostic: play a scale with a piano sound through the speakers.
fn play_test(bank: &str) {
    let mut audio = audio::Audio::new();
    audio.start_output("");
    match audio::bank::Bank::load(bank) {
        Ok(b) => audio.set_bank(Arc::new(b)),
        Err(e) => {
            eprintln!("{e}");
            return;
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    for m in [60u8, 62, 64, 65, 67, 69, 71, 72, 76, 79, 84] {
        audio.play(m, 0.7, 0.45);
        std::thread::sleep(std::time::Duration::from_millis(520));
    }
    std::thread::sleep(std::time::Duration::from_millis(800));
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "Piano Tutor {}\n\nUsage: piano-tutor [OPTIONS]\n\nWith no options the app opens normally.\n\nDiagnostics:\n  --list-devices            list audio inputs and outputs\n  --listen-test SECS        print notes heard by the microphone\n  --play-test BANK          play a scale (grand, upright, studio)\n  --screenshot FILE.png     render a screen without a window:\n      --scene library|setup|play|results|freeplay|settings\n      --song ID --mode learn|perfect|performance|practice|listen|echo\n      --t SECONDS --size WxH --scale S",
            env!("CARGO_PKG_VERSION")
        );
        return;
    }
    if args.iter().any(|a| a == "--list-devices") {
        let d = audio::list_devices();
        println!("inputs:");
        for n in d.inputs {
            println!("  {n}");
        }
        println!("outputs:");
        for n in d.outputs {
            println!("  {n}");
        }
        return;
    }
    if let Some(b) = arg(&args, "--play-test") {
        play_test(&b);
        return;
    }
    if let Some(s) = arg(&args, "--listen-test") {
        listen_test(s.parse().unwrap_or(10.0));
        return;
    }
    if let Some(path) = arg(&args, "--screenshot") {
        let size = arg(&args, "--size").unwrap_or_else(|| "1600x900".into());
        let (w, h) = size
            .split_once('x')
            .map(|(a, b)| (a.parse().unwrap_or(1600), b.parse().unwrap_or(900)))
            .unwrap_or((1600, 900));
        let shot = ShotArgs {
            path,
            scene: arg(&args, "--scene").unwrap_or_else(|| "library".into()),
            song: arg(&args, "--song").unwrap_or_else(|| "ode-to-joy".into()),
            mode: arg(&args, "--mode").unwrap_or_else(|| "learn".into()),
            t: arg(&args, "--t").and_then(|v| v.parse().ok()).unwrap_or(3.0),
            w,
            h,
            scale: arg(&args, "--scale").and_then(|v| v.parse().ok()).unwrap_or(1.0),
        };
        if let Err(e) = screenshot(shot) {
            eprintln!("screenshot failed: {e:#}");
            std::process::exit(1);
        }
        return;
    }

    let el = EventLoop::new().expect("event loop");
    el.set_control_flow(ControlFlow::Poll);
    let mut runner = Runner {
        app: None,
        gfx: None,
        last: Instant::now(),
        start: Instant::now(),
        mouse_key: None,
        ctrl: false,
    };
    if let Err(e) = el.run_app(&mut runner) {
        eprintln!("Piano Tutor stopped: {e}");
    }
}
