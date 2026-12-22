//! A winit window that shows a [`Ui`]: softbuffer presents tiny-skia frames, and window input becomes [`Input`].

use crate::ui::{set_clipboard, App, Button, Cursor, Effect, Input, Key, KeyPress, ResizeEdge, Ui};
use kumo::Mode;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Instant;
use tiny_skia::Pixmap;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, ModifiersState, NamedKey};
use winit::window::{CursorIcon, ResizeDirection, Window, WindowAttributes, WindowId};

/// How the window starts.
#[derive(Clone, Debug)]
pub struct WindowConfig {
    pub title: String,
    pub size: (f32, f32),
    pub min_size: (f32, f32),
    pub visible: bool,
    /// The system title bar and border. Without them the app draws its own title bar.
    pub decorated: bool,
    /// RGBA pixels, width, height.
    pub icon: Option<(Vec<u8>, u32, u32)>,
    pub mode: Mode,
    /// The Windows app id, for notifications and taskbar grouping.
    pub app_id: Option<String>,
}

impl Default for WindowConfig {
    fn default() -> Self {
        WindowConfig { title: String::new(), size: (960.0, 680.0), min_size: (560.0, 420.0), visible: true, decorated: false, icon: None, mode: Mode::Dark, app_id: None }
    }
}

/// Events from outside the window: an app message or a window change.
pub enum Event<M> {
    Msg(M),
    Effect(Effect),
    /// Code that must run on the window's thread, such as Win32 calls that need the thread owning a window.
    Call(Box<dyn FnOnce() + Send>),
}

/// Sends messages and window changes to the window from any thread.
pub struct Proxy<M: 'static>(EventLoopProxy<Event<M>>);

impl<M: 'static> Clone for Proxy<M> {
    fn clone(&self) -> Self {
        Proxy(self.0.clone())
    }
}

impl<M: 'static> Proxy<M> {
    /// Deliver a message to the app. False once the window has closed.
    pub fn send(&self, msg: M) -> bool {
        self.0.send_event(Event::Msg(msg)).is_ok()
    }
    pub fn effect(&self, e: Effect) -> bool {
        self.0.send_event(Event::Effect(e)).is_ok()
    }
    /// Run `f` on the window's thread. False once the window has closed (`f` is then dropped unrun).
    pub fn run(&self, f: impl FnOnce() + Send + 'static) -> bool {
        self.0.send_event(Event::Call(Box::new(f))).is_ok()
    }
}

struct Shell<A: App> {
    config: WindowConfig,
    ui: Ui<A>,
    window: Option<Arc<Window>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    pixmap: Option<Pixmap>,
    modifiers: ModifiersState,
    pointer: Option<(f32, f32)>,
    on_window: Option<Box<dyn FnOnce(&Arc<Window>)>>,
    cursor: Cursor,
    /// The caret the input method was last told about; none while it is off.
    ime: Option<(f32, f32, f32, f32)>,
}

/// Open the window and run until the app exits. `on_window` gets the window once it exists (for native handles).
pub fn run<A>(config: WindowConfig, app: A, on_proxy: impl FnOnce(Proxy<A::Msg>), on_window: impl FnOnce(&Arc<Window>) + 'static) -> Result<(), String>
where
    A: App,
    A::Msg: Send,
{
    let event_loop = EventLoop::<Event<A::Msg>>::with_user_event().build().map_err(|e| e.to_string())?;
    on_proxy(Proxy(event_loop.create_proxy()));
    let mut ui = Ui::new(app, config.mode, config.size, 1.0);
    ui.set_reduced_motion(!animations_enabled());
    ui.set_visible(config.visible);
    let mut shell = Shell { config, ui, window: None, surface: None, pixmap: None, modifiers: ModifiersState::empty(), pointer: None, on_window: Some(Box::new(on_window)), cursor: Cursor::Default, ime: None };
    event_loop.run_app(&mut shell).map_err(|e| e.to_string())
}

impl<A: App> Shell<A> {
    fn logical(&self, p: PhysicalPosition<f64>) -> (f32, f32) {
        let s = self.ui.scale();
        (p.x as f32 / s, p.y as f32 / s)
    }

    /// Whether a frame could be seen: not minimized, hidden or zero-sized.
    fn drawable(&self) -> bool {
        self.window.as_ref().is_some_and(|w| {
            let size = w.inner_size();
            size.width > 0 && size.height > 0 && w.is_minimized() != Some(true) && w.is_visible() != Some(false)
        }) && self.surface.is_some()
    }

    /// Ask for a frame when there is something new to show. Never while it could not be seen, so a change that
    /// cannot be painted cannot keep the loop busy.
    fn schedule(&mut self) {
        self.sync_ime();
        let drawable = self.drawable();
        self.ui.set_suspended(!drawable);
        if drawable && self.ui.needs_redraw() && self.ui.prepare() {
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
    }

    /// Input methods are on only in a text field, so they do not take shortcuts elsewhere, and show their
    /// candidates at its caret.
    fn sync_ime(&mut self) {
        let area = self.ui.ime_area();
        let Some(w) = &self.window else { return };
        if area == self.ime {
            return;
        }
        if area.is_some() != self.ime.is_some() {
            w.set_ime_allowed(area.is_some());
        }
        if let Some((x, y, width, height)) = area {
            let s = self.ui.scale();
            w.set_ime_cursor_area(PhysicalPosition::new(x * s, y * s), PhysicalSize::new(width * s, height * s));
        }
        self.ime = area;
    }

    fn sync_size(&mut self) {
        let Some(w) = &self.window else { return };
        let s = w.scale_factor() as f32;
        let p = w.inner_size();
        // Minimizing reports no size: keep the last layout.
        if p.width == 0 || p.height == 0 {
            return;
        }
        self.ui.resize((p.width as f32 / s, p.height as f32 / s), s);
        self.ui.set_maximized(w.is_maximized());
    }

    fn apply_effects(&mut self, event_loop: &ActiveEventLoop) {
        let effects = self.ui.take_effects();
        let Some(w) = self.window.clone() else { return };
        for e in effects {
            match e {
                Effect::DragWindow => {
                    let _ = w.drag_window();
                }
                Effect::Resize(edge) => {
                    let _ = w.drag_resize_window(direction(edge));
                }
                Effect::Minimize => w.set_minimized(true),
                Effect::ToggleMaximize => w.set_maximized(!w.is_maximized()),
                Effect::Close => {
                    if self.ui.close_requested() {
                        event_loop.exit();
                    }
                }
                Effect::Hide => {
                    w.set_visible(false);
                    self.ui.set_visible(false);
                }
                Effect::Show => {
                    w.set_visible(true);
                    w.set_minimized(false);
                    w.focus_window();
                    self.ui.set_visible(true);
                    self.ui.invalidate();
                }
                Effect::Exit => event_loop.exit(),
                Effect::Attention(critical) => w.request_user_attention(Some(if critical {
                    winit::window::UserAttentionType::Critical
                } else {
                    winit::window::UserAttentionType::Informational
                })),
                Effect::Title(t) => w.set_title(&t),
                Effect::Copy(t) => set_clipboard(&t),
            }
        }
    }

    fn present(&mut self) {
        let (Some(w), Some(surface)) = (&self.window, &mut self.surface) else { return };
        let size = w.inner_size();
        let (Some(pw), Some(ph)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return };
        let fresh = self.pixmap.as_ref().is_none_or(|p| p.width() != size.width || p.height() != size.height);
        if fresh {
            self.pixmap = Pixmap::new(size.width, size.height);
        }
        let Some(pixmap) = &mut self.pixmap else { return };
        // The pixmap keeps the last frame: an unchanged view is only copied to the window again.
        if fresh {
            self.ui.render(pixmap);
        } else {
            self.ui.render_if_changed(pixmap);
        }
        if surface.resize(pw, ph).is_err() {
            return;
        }
        let Ok(mut buf) = surface.buffer_mut() else { return };
        for (dst, src) in buf.iter_mut().zip(pixmap.data().chunks_exact(4)) {
            // The canvas is opaque, so premultiplied and straight color agree.
            *dst = (src[0] as u32) << 16 | (src[1] as u32) << 8 | src[2] as u32;
        }
        let _ = buf.present();
    }

    fn feed(&mut self, ev: Input) {
        self.ui.input(ev);
        let c = self.ui.cursor();
        if c != self.cursor {
            self.cursor = c;
            if let Some(w) = &self.window {
                w.set_cursor(icon(c));
            }
        }
    }
}

impl<A: App> ApplicationHandler<Event<A::Msg>> for Shell<A> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let c = &self.config;
        let mut attrs = WindowAttributes::default()
            .with_title(c.title.clone())
            .with_inner_size(LogicalSize::new(c.size.0 as f64, c.size.1 as f64))
            .with_min_inner_size(LogicalSize::new(c.min_size.0 as f64, c.min_size.1 as f64))
            .with_decorations(c.decorated)
            .with_visible(false);
        if let Some((rgba, w, h)) = &c.icon {
            attrs = attrs.with_window_icon(winit::window::Icon::from_rgba(rgba.clone(), *w, *h).ok());
        }
        #[cfg(windows)]
        {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs = attrs.with_undecorated_shadow(true);
            if let Some((rgba, w, h)) = &c.icon {
                attrs = attrs.with_taskbar_icon(winit::window::Icon::from_rgba(rgba.clone(), *w, *h).ok());
            }
        }
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                eprintln!("window: {e}");
                event_loop.exit();
                return;
            }
        };
        // Centered on its monitor, as Tauri's `center` did.
        if let Some(m) = window.current_monitor() {
            let (ms, mp, ws) = (m.size(), m.position(), window.outer_size());
            window.set_outer_position(PhysicalPosition::new(mp.x + (ms.width as i32 - ws.width as i32) / 2, mp.y + (ms.height as i32 - ws.height as i32) / 2));
        }
        let context = softbuffer::Context::new(window.clone()).ok();
        self.surface = context.and_then(|ctx| softbuffer::Surface::new(&ctx, window.clone()).ok());
        self.window = Some(window.clone());
        self.sync_size();
        if let Some(f) = self.on_window.take() {
            f(&window);
        }
        // First frame before showing, so the window never flashes empty.
        self.present();
        if self.config.visible {
            window.set_visible(true);
            window.focus_window();
        }
        self.ui.set_visible(self.config.visible);
    }

    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            self.ui.tick();
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event<A::Msg>) {
        match event {
            Event::Msg(m) => self.ui.send(m),
            Event::Effect(Effect::Close) => {
                if self.ui.close_requested() {
                    event_loop.exit();
                }
            }
            Event::Effect(e) => self.ui.push_effect(e),
            Event::Call(f) => f(),
        }
        self.apply_effects(event_loop);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                if self.ui.close_requested() {
                    event_loop.exit();
                }
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.sync_size();
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => self.present(),
            WindowEvent::Focused(f) => self.feed(Input::Focus(f)),
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                let p = self.logical(position);
                self.pointer = Some(p);
                self.feed(Input::Move(p.0, p.1));
            }
            WindowEvent::CursorLeft { .. } => {
                self.pointer = None;
                self.feed(Input::Leave);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let b = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Right => Button::Right,
                    MouseButton::Middle => Button::Middle,
                    _ => return,
                };
                let (x, y) = self.pointer.unwrap_or((-1.0, -1.0));
                self.feed(if state == ElementState::Pressed { Input::Down(b, x, y) } else { Input::Up(b, x, y) });
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    // One notch scrolls 100px, as Chromium does on Windows.
                    MouseScrollDelta::LineDelta(x, y) => (-x * 100.0, -y * 100.0),
                    MouseScrollDelta::PixelDelta(p) => (-(p.x as f32) / self.ui.scale(), -(p.y as f32) / self.ui.scale()),
                };
                self.feed(Input::Wheel(dx, dy));
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } if event.state == ElementState::Pressed => {
                let m = self.modifiers;
                let (ctrl, alt, shift) = (m.control_key(), m.alt_key(), m.shift_key());
                let key = match &event.logical_key {
                    WKey::Named(n) => match n {
                        NamedKey::Tab => Key::Tab,
                        NamedKey::Enter => Key::Enter,
                        NamedKey::Escape => Key::Escape,
                        NamedKey::Space => Key::Space,
                        NamedKey::Backspace => Key::Backspace,
                        NamedKey::Delete => Key::Delete,
                        NamedKey::ArrowLeft => Key::Left,
                        NamedKey::ArrowRight => Key::Right,
                        NamedKey::ArrowUp => Key::Up,
                        NamedKey::ArrowDown => Key::Down,
                        NamedKey::Home => Key::Home,
                        NamedKey::End => Key::End,
                        NamedKey::PageUp => Key::PageUp,
                        NamedKey::PageDown => Key::PageDown,
                        _ => Key::Other,
                    },
                    WKey::Character(c) => Key::Char(c.to_lowercase()),
                    _ => Key::Other,
                };
                self.feed(Input::Key(KeyPress { key, ctrl, shift, alt }));
                // While composing, text arrives from the input method.
                if !ctrl && !alt && !self.ui.composing() {
                    if let Some(t) = &event.text {
                        self.feed(Input::Text(t.to_string()));
                    }
                }
            }
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => self.feed(Input::Preedit(text, cursor)),
            WindowEvent::Ime(Ime::Commit(t)) => self.feed(Input::Text(t)),
            WindowEvent::Ime(Ime::Disabled) => self.feed(Input::Preedit(String::new(), None)),
            _ => {}
        }
        self.apply_effects(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.apply_effects(event_loop);
        self.schedule();
        event_loop.set_control_flow(match self.ui.next_wake() {
            Some(t) => ControlFlow::WaitUntil(t.max(Instant::now())),
            None => ControlFlow::Wait,
        });
    }
}

fn direction(e: ResizeEdge) -> ResizeDirection {
    match e {
        ResizeEdge::N => ResizeDirection::North,
        ResizeEdge::S => ResizeDirection::South,
        ResizeEdge::E => ResizeDirection::East,
        ResizeEdge::W => ResizeDirection::West,
        ResizeEdge::NE => ResizeDirection::NorthEast,
        ResizeEdge::NW => ResizeDirection::NorthWest,
        ResizeEdge::SE => ResizeDirection::SouthEast,
        ResizeEdge::SW => ResizeDirection::SouthWest,
    }
}

fn icon(c: Cursor) -> CursorIcon {
    match c {
        Cursor::Default => CursorIcon::Default,
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::Text => CursorIcon::Text,
        Cursor::NotAllowed => CursorIcon::NotAllowed,
        Cursor::Resize(e) => match e {
            ResizeEdge::N | ResizeEdge::S => CursorIcon::NsResize,
            ResizeEdge::E | ResizeEdge::W => CursorIcon::EwResize,
            ResizeEdge::NE | ResizeEdge::SW => CursorIcon::NeswResize,
            ResizeEdge::NW | ResizeEdge::SE => CursorIcon::NwseResize,
        },
    }
}

/// Windows' "Animation effects" setting: off means reduced motion.
#[cfg(windows)]
pub fn animations_enabled() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, pv: *mut core::ffi::c_void, win_ini: u32) -> i32;
    }
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    let mut on: i32 = 1;
    // SAFETY: the action writes one BOOL into `on`, which lives through the call.
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut on as *mut i32).cast(), 0) };
    on != 0
}

#[cfg(not(windows))]
pub fn animations_enabled() -> bool {
    true
}
