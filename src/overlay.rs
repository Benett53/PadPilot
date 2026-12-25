//! Draws the on-screen keyboard in a layer-shell surface that never takes the
//! keyboard focus, so typed keys reach the window underneath.

use crate::{
    config,
    layout::{self, Labels},
    osk::{self, Osk, Sticky},
};
use anyhow::{bail, Context, Result};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{
            channel::{channel, Event, Sender},
            EventLoop,
        },
        calloop_wayland_source::WaylandSource,
        client::{
            globals::registry_queue_init,
            protocol::{wl_output, wl_shm, wl_surface},
            Connection, QueueHandle,
        },
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Transform};

const UNIT: f32 = 62.0;
const GAP: f32 = 6.0;
const PADDING: f32 = 12.0;
const HINT_HEIGHT: f32 = 24.0;
const HINT: &str = "A type   B close   X ⌫   Y space   LB shift   RB AltGr   \
                    Start enter   Back move   RT click";

/// Keyboard window as long as the controller has it open. Dropping closes it.
pub struct Overlay {
    sender: Sender<Option<Osk>>,
}

impl Overlay {
    pub fn open(state: Osk, settings: config::Keyboard) -> Overlay {
        let (sender, receiver) = channel();
        let first = state.clone();
        std::thread::spawn(move || {
            if let Err(e) = run(first, settings, receiver) {
                eprintln!("padpilot: on-screen keyboard: {e:#}");
            }
        });
        Overlay { sender }
    }

    pub fn update(&self, state: Osk) {
        let _ = self.sender.send(Some(state));
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        let _ = self.sender.send(None);
    }
}

struct Fonts(Vec<fontdue::Font>);

impl Fonts {
    fn load() -> Result<Fonts> {
        let mut paths: Vec<String> = Vec::new();
        for pattern in ["Noto Sans:style=Regular", "DejaVu Sans:style=Book", "sans"] {
            if let Ok(out) = std::process::Command::new("fc-match")
                .args(["-f", "%{file}", pattern])
                .output()
            {
                let path = String::from_utf8_lossy(&out.stdout).into_owned();
                if !path.is_empty() && !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
        paths.extend(
            [
                "/usr/share/fonts/noto/NotoSans-Regular.ttf",
                "/usr/share/fonts/TTF/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            ]
            .map(String::from),
        );
        let fonts: Vec<fontdue::Font> = paths
            .iter()
            .filter_map(|p| std::fs::read(p).ok())
            .filter_map(|bytes| {
                fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()).ok()
            })
            .collect();
        if fonts.is_empty() {
            bail!("no usable font found");
        }
        Ok(Fonts(fonts))
    }

    /// The first font that has the character.
    fn font_for(&self, c: char) -> &fontdue::Font {
        self.0
            .iter()
            .find(|f| f.lookup_glyph_index(c) != 0)
            .unwrap_or(&self.0[0])
    }

    fn width(&self, text: &str, size: f32) -> f32 {
        text.chars()
            .map(|c| self.font_for(c).metrics(c, size).advance_width)
            .sum()
    }

    /// Draws `text` centred on (x, y).
    fn draw(&self, pixmap: &mut Pixmap, text: &str, x: f32, y: f32, size: f32, color: [u8; 3]) {
        let mut pen = x - self.width(text, size) / 2.0;
        let baseline = y + size * 0.36;
        let (width, height) = (pixmap.width() as i32, pixmap.height() as i32);
        for c in text.chars() {
            let (metrics, coverage) = self.font_for(c).rasterize(c, size);
            let left = (pen + metrics.xmin as f32).round() as i32;
            let top = (baseline - metrics.ymin as f32 - metrics.height as f32).round() as i32;
            let data = pixmap.data_mut();
            for gy in 0..metrics.height {
                for gx in 0..metrics.width {
                    let (px, py) = (left + gx as i32, top + gy as i32);
                    let alpha = u32::from(coverage[gy * metrics.width + gx]);
                    if alpha == 0 || px < 0 || py < 0 || px >= width || py >= height {
                        continue;
                    }
                    let i = (py * width + px) as usize * 4;
                    for channel in 0..3 {
                        let under = u32::from(data[i + channel]);
                        data[i + channel] = ((u32::from(color[channel]) * alpha
                            + under * (255 - alpha))
                            / 255) as u8;
                    }
                    data[i + 3] = (alpha + u32::from(data[i + 3]) * (255 - alpha) / 255) as u8;
                }
            }
            pen += metrics.advance_width;
        }
    }
}

fn rounded_rect(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color) {
    let mut path = PathBuilder::new();
    path.move_to(x + r, y);
    path.line_to(x + w - r, y);
    path.quad_to(x + w, y, x + w, y + r);
    path.line_to(x + w, y + h - r);
    path.quad_to(x + w, y + h, x + w - r, y + h);
    path.line_to(x + r, y + h);
    path.quad_to(x, y + h, x, y + h - r);
    path.line_to(x, y + r);
    path.quad_to(x, y, x + r, y);
    path.close();
    if let Some(path) = path.finish() {
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// Size of the keyboard in logical pixels.
fn size(scale: f32) -> (u32, u32) {
    let unit = UNIT * scale;
    let width = osk::UNITS_WIDE * unit + 2.0 * PADDING * scale;
    let height = osk::ROWS.len() as f32 * unit + (2.0 * PADDING + HINT_HEIGHT) * scale;
    (width.ceil() as u32, height.ceil() as u32)
}

fn render(
    state: &Osk,
    labels: &Labels,
    fonts: &Fonts,
    settings: &config::Keyboard,
    scale: f32,
    pixel: u32,
) -> Option<Pixmap> {
    let (width, height) = size(scale);
    let mut pixmap = Pixmap::new(width * pixel, height * pixel)?;
    let s = scale * pixel as f32;
    let unit = UNIT * s;
    let alpha = settings.opacity.clamp(0.2, 1.0);
    let background = Color::from_rgba(0.09, 0.10, 0.12, alpha)?;
    rounded_rect(
        &mut pixmap,
        0.0,
        0.0,
        (width * pixel) as f32,
        (height * pixel) as f32,
        14.0 * s,
        background,
    );
    for (r, row) in osk::ROWS.iter().enumerate() {
        let mut x = PADDING * s;
        let y = PADDING * s + r as f32 * unit;
        for (c, key) in row.iter().enumerate() {
            let w = key.width * unit;
            let selected = r == state.row && c == state.col;
            let sticky = state.sticky(key.code);
            let fill = if selected {
                Color::from_rgba8(61, 174, 233, 255)
            } else if sticky == Sticky::Locked {
                Color::from_rgba8(150, 100, 40, 255)
            } else if sticky == Sticky::Once {
                Color::from_rgba8(90, 100, 120, 255)
            } else {
                Color::from_rgba8(44, 48, 55, 255)
            };
            let gap = GAP * s;
            rounded_rect(
                &mut pixmap,
                x + gap / 2.0,
                y + gap / 2.0,
                w - gap,
                unit - gap,
                7.0 * s,
                fill,
            );
            let label = labels.label(key.code, state.level());
            let text_size = if label.chars().count() > 1 {
                17.0 * s
            } else {
                24.0 * s
            };
            let color = if selected {
                [10, 12, 16]
            } else {
                [235, 237, 240]
            };
            fonts.draw(
                &mut pixmap,
                &label,
                x + w / 2.0,
                y + unit / 2.0,
                text_size,
                color,
            );
            x += w;
        }
    }
    fonts.draw(
        &mut pixmap,
        HINT,
        (width * pixel) as f32 / 2.0,
        (height * pixel) as f32 - (PADDING + HINT_HEIGHT / 2.0) * s,
        14.0 * s,
        [150, 156, 166],
    );
    Some(pixmap)
}

struct Window {
    registry_state: RegistryState,
    output_state: OutputState,
    shm: Shm,
    pool: SlotPool,
    layer: LayerSurface,
    state: Osk,
    labels: Labels,
    fonts: Fonts,
    settings: config::Keyboard,
    /// Size factor, reduced if the screen is narrower than the keyboard.
    scale: f32,
    buffer_scale: u32,
    configured: bool,
    exit: bool,
}

impl Window {
    fn anchor(&mut self) {
        self.layer.set_anchor(if self.state.at_top {
            Anchor::TOP
        } else {
            Anchor::BOTTOM
        });
    }

    fn draw(&mut self) {
        if !self.configured {
            return;
        }
        let Some(pixmap) = render(
            &self.state,
            &self.labels,
            &self.fonts,
            &self.settings,
            self.scale,
            self.buffer_scale,
        ) else {
            return;
        };
        let (width, height) = (pixmap.width() as i32, pixmap.height() as i32);
        let Ok((buffer, canvas)) =
            self.pool
                .create_buffer(width, height, width * 4, wl_shm::Format::Argb8888)
        else {
            return;
        };
        // Both are premultiplied; only the channel order differs.
        let source = pixmap.data().as_chunks::<4>().0;
        for (to, from) in canvas.as_chunks_mut::<4>().0.iter_mut().zip(source) {
            *to = [from[2], from[1], from[0], from[3]];
        }
        let surface = self.layer.wl_surface();
        surface.set_buffer_scale(self.buffer_scale as i32);
        surface.damage_buffer(0, 0, width, height);
        if buffer.attach_to(surface).is_ok() {
            self.layer.commit();
        }
    }
}

fn run(
    state: Osk,
    settings: config::Keyboard,
    receiver: smithay_client_toolkit::reexports::calloop::channel::Channel<Option<Osk>>,
) -> Result<()> {
    let (layout, variant) = layout::active_layout();
    let labels = Labels::load(&layout, &variant);
    let fonts = Fonts::load()?;

    let connection = Connection::connect_to_env().context("no Wayland display")?;
    let (globals, mut queue) = registry_queue_init::<Window>(&connection)?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh)?;
    let layer_shell = LayerShell::bind(&globals, &qh).context("layer shell is not available")?;
    let shm = Shm::bind(&globals, &qh)?;

    let surface = compositor.create_surface(&qh);
    let layer = layer_shell.create_layer_surface(
        &qh,
        surface,
        Layer::Overlay,
        Some("padpilot-keyboard"),
        None,
    );
    let scale = settings.scale.clamp(0.5, 2.0);
    let (width, height) = size(scale);
    let pool = SlotPool::new((width * height * 4) as usize, &shm)?;
    let mut window = Window {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        shm,
        pool,
        layer,
        state,
        labels,
        fonts,
        settings,
        scale,
        buffer_scale: 1,
        configured: false,
        exit: false,
    };
    // Learn the screen sizes before asking for a surface size.
    queue.roundtrip(&mut window)?;
    let narrowest = window
        .output_state
        .outputs()
        .filter_map(|o| window.output_state.info(&o)?.logical_size)
        .map(|(w, _)| w as f32)
        .fold(f32::INFINITY, f32::min);
    let full = size(window.scale).0 as f32;
    if full > narrowest {
        window.scale *= (narrowest - 8.0) / full;
    }
    let (width, height) = size(window.scale);

    window.anchor();
    window.layer.set_margin(16, 0, 16, 0);
    window
        .layer
        .set_keyboard_interactivity(KeyboardInteractivity::None);
    window.layer.set_size(width, height);
    // Let pointer clicks pass through to the windows below.
    let region = Region::new(&compositor)?;
    window.layer.set_input_region(Some(region.wl_region()));
    window.layer.commit();

    let mut event_loop: EventLoop<Window> = EventLoop::try_new()?;
    let handle = event_loop.handle();
    WaylandSource::new(connection, queue)
        .insert(handle.clone())
        .map_err(|e| anyhow::anyhow!("{}", e.error))?;
    handle
        .insert_source(receiver, |event, _, window| match event {
            Event::Msg(Some(state)) => {
                let moved = state.at_top != window.state.at_top;
                window.state = state;
                if moved {
                    window.anchor();
                }
                window.draw();
            }
            Event::Msg(None) | Event::Closed => window.exit = true,
        })
        .map_err(|e| anyhow::anyhow!("{}", e.error))?;

    while !window.exit {
        event_loop.dispatch(None, &mut window)?;
    }
    Ok(())
}

impl CompositorHandler for Window {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        factor: i32,
    ) {
        self.buffer_scale = factor.clamp(1, 4) as u32;
        self.draw();
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for Window {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for Window {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.exit = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &LayerSurface,
        _: LayerSurfaceConfigure,
        _: u32,
    ) {
        self.configured = true;
        self.draw();
    }
}

impl ShmHandler for Window {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Window {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState];
}

delegate_registry!(Window);
smithay_client_toolkit::delegate_dispatch2!(Window);
