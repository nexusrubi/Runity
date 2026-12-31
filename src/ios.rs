//! Opens the window on iPhone and iPad and draws into it with OpenGL ES.
use crate::{app::App, storage};
use egui_glow::{
    Painter,
    egui_winit::{self, winit},
    glow::{self, HasContext},
};
use objc2::{MainThreadOnly, class, define_class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{MainThreadMarker, NSArray, NSObject, NSRect, NSString, NSURL};
use std::{
    ffi::{CString, c_char, c_void},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    platform::ios::{ScreenEdge, ValidOrientations, WindowAttributesExtIOS},
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{Window, WindowId},
};

#[link(name = "OpenGLES", kind = "framework")]
#[link(name = "QuartzCore", kind = "framework")]
#[link(name = "UIKit", kind = "framework")]
#[link(name = "UniformTypeIdentifiers", kind = "framework")]
unsafe extern "C" {
    fn dlsym(lib: *mut c_void, name: *const c_char) -> *const c_void;
}
/// Searches everything the app is linked with.
const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;

/// Sends log messages to the device log, where Xcode and Console show them.
struct Log;
impl log::Log for Log {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Warn
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("{} {}: {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}

pub fn copy(text: &str) {
    unsafe {
        let board: Retained<AnyObject> = msg_send![class!(UIPasteboard), generalPasteboard];
        let _: () = msg_send![&board, setString: &*NSString::from_str(text)];
    }
}

define_class!(
    /// Told by the system what was picked in the file picker.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SnakePicked"]
    struct Picked;

    impl Picked {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn picked(&self, _: &AnyObject, urls: &NSArray<NSURL>) {
            keep(urls.iter().filter_map(|u| u.path()).map(|p| PathBuf::from(p.to_string())).collect());
        }
        #[unsafe(method(documentPickerWasCancelled:))]
        fn cancelled(&self, _: &AnyObject) {
            keep(vec![]);
        }
    }
);

/// Moves the picker's copies to the inbox folder. An empty folder means nothing was picked.
fn keep(files: Vec<PathBuf>) {
    let inbox = storage::dir().join("inbox");
    let tmp = inbox.join(".new");
    let _ = std::fs::create_dir_all(&tmp);
    for f in files {
        if let Some(n) = f.file_name() {
            let to = tmp.join(n);
            if std::fs::rename(&f, &to).is_err() && let Err(e) = std::fs::copy(&f, &to) {
                log::warn!("{e}");
            }
        }
    }
    let _ = std::fs::rename(tmp, inbox.join("new"));
}

/// Opens the Files app's picker over the app.
pub fn pick() -> Result<(), String> {
    thread_local!(static PICKED: std::cell::RefCell<Option<Retained<Picked>>> = const { std::cell::RefCell::new(None) });
    let no = || "The file picker did not open.".to_string();
    let mt = MainThreadMarker::new().ok_or_else(no)?;
    unsafe {
        let told = PICKED.with_borrow_mut(|p| p.get_or_insert_with(|| msg_send![Picked::alloc(mt), init]).clone());
        let any: Option<Retained<AnyObject>> = msg_send![class!(UTType), typeWithIdentifier: &*NSString::from_str("public.item")];
        let types = NSArray::from_retained_slice(&[any.ok_or_else(no)?]);
        let picker: Retained<AnyObject> = msg_send![msg_send![class!(UIDocumentPickerViewController), alloc], initForOpeningContentTypes: &*types, asCopy: true];
        // The picker does not keep its delegate alive, so this module does.
        let _: () = msg_send![&picker, setDelegate: &*told];
        let _: () = msg_send![&picker, setAllowsMultipleSelection: true];
        let app: Retained<AnyObject> = msg_send![class!(UIApplication), sharedApplication];
        let windows: Retained<NSArray<AnyObject>> = msg_send![&app, windows];
        let root: Option<Retained<AnyObject>> = windows.iter().find_map(|w| msg_send![&w, rootViewController]);
        let _: () = msg_send![&root.ok_or_else(no)?, presentViewController: &*picker, animated: true, completion: std::ptr::null::<AnyObject>()];
    }
    Ok(())
}

/// The OpenGL surface: a layer on top of the window's view, and the framebuffer that shows on it.
struct Surface {
    context: Retained<AnyObject>,
    layer: Retained<AnyObject>,
    view: *mut AnyObject,
    fbo: glow::Framebuffer,
    color: glow::Renderbuffer,
    depth: glow::Renderbuffer,
    size: [u32; 2],
}

impl Surface {
    fn new(window: &Window) -> Result<(Self, Arc<glow::Context>), String> {
        let RawWindowHandle::UiKit(h) = window.window_handle().map_err(|e| e.to_string())?.as_raw() else {
            return Err("not a UIKit window".into());
        };
        let view = h.ui_view.as_ptr() as *mut AnyObject;
        unsafe {
            let context: Option<Retained<AnyObject>> = msg_send![msg_send![class!(EAGLContext), alloc], initWithAPI: 3usize];
            let context = context.ok_or("OpenGL ES 3 is not available")?;
            let _: bool = msg_send![class!(EAGLContext), setCurrentContext: &*context];
            let layer: Retained<AnyObject> = msg_send![class!(CAEAGLLayer), layer];
            let _: () = msg_send![&layer, setOpaque: true];
            let parent: Retained<AnyObject> = msg_send![view, layer];
            let _: () = msg_send![&parent, addSublayer: &*layer];
            let gl = glow::Context::from_loader_function(|n| CString::new(n).map_or(std::ptr::null(), |n| dlsym(RTLD_DEFAULT, n.as_ptr())));
            let fbo = gl.create_framebuffer()?;
            let (color, depth) = (gl.create_renderbuffer()?, gl.create_renderbuffer()?);
            let mut s = Self { context, layer, view, fbo, color, depth, size: [0; 2] };
            s.fit(&gl, window)?;
            Ok((s, Arc::new(gl)))
        }
    }

    /// Makes this the place to draw, with the size the window has now.
    fn fit(&mut self, gl: &glow::Context, window: &Window) -> Result<(), String> {
        let want: [u32; 2] = window.outer_size().into();
        unsafe {
            let _: bool = msg_send![class!(EAGLContext), setCurrentContext: &*self.context];
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            if want == self.size || want.contains(&0) {
                return Ok(());
            }
            let bounds: NSRect = msg_send![self.view, bounds];
            let _: () = msg_send![class!(CATransaction), begin];
            let _: () = msg_send![class!(CATransaction), setDisableActions: true];
            let _: () = msg_send![&self.layer, setFrame: bounds];
            let _: () = msg_send![&self.layer, setContentsScale: window.scale_factor()];
            let _: () = msg_send![class!(CATransaction), commit];
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(self.color));
            let ok: bool = msg_send![&self.context, renderbufferStorage: glow::RENDERBUFFER as usize, fromDrawable: &*self.layer];
            let w = gl.get_renderbuffer_parameter_i32(glow::RENDERBUFFER, glow::RENDERBUFFER_WIDTH);
            let h = gl.get_renderbuffer_parameter_i32(glow::RENDERBUFFER, glow::RENDERBUFFER_HEIGHT);
            gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::RENDERBUFFER, Some(self.color));
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(self.depth));
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT24, w, h);
            gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, glow::DEPTH_ATTACHMENT, glow::RENDERBUFFER, Some(self.depth));
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            if !ok || status != glow::FRAMEBUFFER_COMPLETE {
                return Err(format!("no drawing surface: {w}x{h}, status {status:#x}"));
            }
            self.size = want;
        }
        Ok(())
    }

    fn show(&self, gl: &glow::Context) {
        unsafe {
            // The depth is not needed any more, and dropping it saves a lot of memory traffic.
            gl.invalidate_framebuffer(glow::FRAMEBUFFER, &[glow::DEPTH_ATTACHMENT]);
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(self.color));
            let _: bool = msg_send![&self.context, presentRenderbuffer: glow::RENDERBUFFER as usize];
        }
    }
}

struct Live {
    window: Arc<Window>,
    surface: Surface,
    gl: Arc<glow::Context>,
    ctx: egui::Context,
    state: egui_winit::State,
    painter: Painter,
    /// Shows beside the app, next to the notch.
    back: [f32; 4],
    app: App,
    #[cfg(feature = "taps")]
    taps: taps::Taps,
}

struct Host {
    live: Option<Live>,
    proxy: EventLoopProxy<Instant>,
    /// When the next frame is due, if anything asked for one.
    due: Option<Instant>,
    /// Drawing in the background is not allowed and would end the app.
    awake: bool,
}

impl Live {
    fn new(el: &ActiveEventLoop, proxy: EventLoopProxy<Instant>) -> Result<Self, String> {
        let attr = Window::default_attributes()
            .with_title("Snake Engine")
            .with_valid_orientations(ValidOrientations::Landscape)
            .with_prefers_status_bar_hidden(true)
            .with_prefers_home_indicator_hidden(true)
            .with_preferred_screen_edges_deferring_system_gestures(ScreenEdge::ALL);
        let window = Arc::new(el.create_window(attr).map_err(|e| e.to_string())?);
        let (surface, gl) = Surface::new(&window)?;
        let painter = Painter::new(gl.clone(), "", None, true).map_err(|e| e.to_string())?;
        let ctx = egui::Context::default();
        ctx.set_request_repaint_callback(move |i| {
            let _ = proxy.send_event(Instant::now() + i.delay.min(Duration::from_secs(3600)));
        });
        let state = egui_winit::State::new(ctx.clone(), egui::ViewportId::ROOT, el, Some(window.scale_factor() as f32), None, Some(painter.max_texture_side()));
        let app = App::new(&ctx, Some(gl.clone()));
        Ok(Self {
            window,
            surface,
            gl,
            ctx,
            state,
            painter,
            back: crate::style::LINE.to_array().map(|c| c as f32 / 255.0),
            app,
            #[cfg(feature = "taps")]
            taps: Default::default(),
        })
    }

    /// The space the notch takes from each side. The home bar at the bottom is hidden, so the full height is used.
    fn notch(&self) -> egui::SafeAreaInsets {
        let (outer, inner) = (self.window.outer_size().width as f32, self.window.inner_size().width as f32);
        let at = |p: Result<winit::dpi::PhysicalPosition<i32>, _>| p.map_or(0.0, |p: winit::dpi::PhysicalPosition<i32>| p.x as f32);
        let left = at(self.window.inner_position()) - at(self.window.outer_position());
        let px = egui_winit::pixels_per_point(&self.ctx, &self.window);
        let mut m = egui::epaint::MarginF32::ZERO;
        (m.left, m.right) = (left.max(0.0) / px, (outer - inner - left).max(0.0) / px);
        egui::SafeAreaInsets(m)
    }

    fn draw(&mut self) {
        if let Err(e) = self.surface.fit(&self.gl, &self.window) {
            return log::error!("{e}");
        }
        let mut raw = self.state.take_egui_input(&self.window);
        raw.safe_area_insets = Some(self.notch());
        #[cfg(feature = "taps")]
        self.taps.press(&self.ctx, &mut raw);
        self.app.before(&self.ctx, &mut raw);
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(raw, |ui| app.frame(ui));
        self.app.after(&mut out);
        // Asked for before the frame, this could be dropped.
        #[cfg(feature = "taps")]
        self.ctx.request_repaint_after(Duration::from_millis(100));
        self.state.handle_platform_output(&self.window, out.platform_output);
        let shapes = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        self.painter.clear(self.surface.size, self.back);
        self.painter.paint_and_update_textures(self.surface.size, out.pixels_per_point, &shapes, &mut out.textures_delta);
        self.surface.show(&self.gl);
    }
}

impl ApplicationHandler<Instant> for Host {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        self.awake = true;
        if self.live.is_none() {
            match Live::new(el, self.proxy.clone()) {
                Ok(l) => self.live = Some(l),
                Err(e) => log::error!("{e}"),
            }
        }
        self.due = Some(Instant::now());
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.awake = false;
        if let Some(l) = &mut self.live {
            l.app.pause();
            unsafe { l.gl.finish() }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, at: Instant) {
        self.due = Some(self.due.map_or(at, |d| d.min(at)));
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(l) = &mut self.live else { return };
        if l.state.on_window_event(&l.window, &event).repaint || matches!(event, WindowEvent::Resized(_) | WindowEvent::RedrawRequested) {
            self.due = Some(Instant::now());
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let Some(l) = self.live.as_mut().filter(|_| self.awake) else {
            return el.set_control_flow(ControlFlow::Wait);
        };
        // Draw here, without a detour through the system's own redraw requests.
        if self.due.is_some_and(|t| t <= Instant::now() + Duration::from_millis(2)) {
            self.due = None;
            l.draw();
        }
        el.set_control_flow(self.due.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

pub fn run() {
    let _ = log::set_logger(&Log);
    log::set_max_level(log::LevelFilter::Warn);
    // The top of the app's own folder is read-only.
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let _ = storage::DIR.set(home.join("Library/Application Support/SnakeEngine"));
    let el = match EventLoop::<Instant>::with_user_event().build() {
        Ok(e) => e,
        Err(e) => return log::error!("{e}"),
    };
    let proxy = el.create_proxy();
    let mut host = Host { live: None, proxy, due: None, awake: true };
    if let Err(e) = el.run_app(&mut host) {
        log::error!("{e}");
    }
}

/// Presses the places listed in SNAKE_TAPS ("seconds,x,y;…", in the app's own units), for the simulator test.
#[cfg(feature = "taps")]
mod taps {
    use egui::{Event, Modifiers, PointerButton, RawInput, TouchDeviceId, TouchId, TouchPhase, pos2};

    pub struct Taps(Vec<(f64, f32, f32, u8)>);
    impl Default for Taps {
        fn default() -> Self {
            let s = std::env::var("SNAKE_TAPS").unwrap_or_default();
            Self(s.split(';').filter_map(|t| {
                let v: Vec<f64> = t.split(',').filter_map(|n| n.parse().ok()).collect();
                (v.len() == 3).then(|| (v[0], v[1] as f32, v[2] as f32, 0))
            }).collect())
        }
    }
    impl Taps {
        pub fn press(&mut self, ctx: &egui::Context, raw: &mut RawInput) {
            let now = raw.time.unwrap_or_default();
            let Some(t) = self.0.iter_mut().find(|t| t.3 < 2 && now >= t.0 + t.3 as f64 * 0.12) else { return };
            let (pos, down) = (pos2(t.1, t.2), t.3 == 0);
            t.3 += 1;
            raw.events.push(Event::Touch { device_id: TouchDeviceId(1), id: TouchId(1), phase: if down { TouchPhase::Start } else { TouchPhase::End }, pos, force: None });
            raw.events.push(Event::PointerMoved(pos));
            raw.events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: down, modifiers: Modifiers::NONE });
            if !down {
                raw.events.push(Event::PointerGone);
            }
            eprintln!("tap {pos:?} {down} safe {:?} of {:?}", ctx.content_rect(), ctx.viewport_rect());
        }
    }
}
