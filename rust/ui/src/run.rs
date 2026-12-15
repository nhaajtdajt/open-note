//! Windows, their messages as [`Event`]s, and the one loop that runs the app.
//!
//! All state lives in one value, the [`Application`]. It is borrowed while one of its handlers runs;
//! what Windows sends meanwhile waits in a queue and is handled right after. Nothing that runs its own
//! message loop (dialogs, message boxes, dragging out) may be called from a handler: use [`outside`].

use crate::data::Target;
use crate::event::{input, Button, Cursor, Event, Ime, Key, Mods};
use crate::gfx::{self, Canvas, Color, Point, Rect, Size, Surface};
use crate::time::{self, Scheduler};
use crate::tooltip::Tip;
use opennote_core::screen_math::{PixelPoint, PixelRect};
use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{IDropTarget, OleInitialize, RegisterDragDrop, RevokeDragDrop};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::Ime::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub trait Application: Sized + 'static {
    /// Something happened to a window (or, with [`WinId::NONE`], to the whole app). True when it was
    /// dealt with: an unhandled KeyDown goes on to become a Char.
    fn event(&mut self, win: WinId, e: &Event) -> bool;

    /// Draws a whole window. It starts see-through (framed windows: in their background color).
    fn paint(&mut self, win: WinId, c: &Canvas);

    /// One of the app's calls panicked: what it was doing is lost, all else goes on. Called right after, with
    /// the app free again; the panic's text goes to the panic hook. A paint that panicked isn't repeated by
    /// itself. A panic in here is ignored.
    fn panicked(&mut self) {}
}

/// The app with its type forgotten, so the toolkit needn't be generic all through.
trait AnyApp {
    fn event(&mut self, win: WinId, e: &Event) -> bool;
    fn paint(&mut self, win: WinId, c: &Canvas);
    fn panicked(&mut self);
    fn any(&mut self) -> &mut dyn Any;
}

impl<A: Application> AnyApp for A {
    fn event(&mut self, win: WinId, e: &Event) -> bool {
        Application::event(self, win, e)
    }
    fn paint(&mut self, win: WinId, c: &Canvas) {
        Application::paint(self, win, c)
    }
    fn panicked(&mut self) {
        Application::panicked(self)
    }
    fn any(&mut self) -> &mut dyn Any {
        self
    }
}

pub(crate) type AppFn = Box<dyn FnOnce(&mut dyn Any)>;
pub(crate) type AppFnMut = Box<dyn FnMut(&mut dyn Any) -> bool>;
type Posted = Box<dyn FnOnce(&mut dyn Any) + Send>;

const WRONG_APP: &str = "closures take the app that runs";

pub(crate) fn erase<A: Application>(f: impl FnOnce(&mut A) + 'static) -> AppFn {
    Box::new(move |app| f(app.downcast_mut().expect(WRONG_APP)))
}

pub(crate) fn erase_mut<A: Application>(mut f: impl FnMut(&mut A) -> bool + 'static) -> AppFnMut {
    Box::new(move |app| f(app.downcast_mut().expect(WRONG_APP)))
}

enum Job {
    Event(WinId, Event),
    Call(AppFn),
    /// Runs with the app free.
    Outside(Box<dyn FnOnce()>),
    Show(WinId),
    Panicked,
}

/// A toolkit window's own handling (menus, tooltips, drop-down lists): the app never hears of it.
pub(crate) type Handler = Rc<dyn Fn(WinId, &Event) -> bool>;
pub(crate) type Painter = Rc<dyn Fn(&Canvas)>;

pub(crate) struct Ui {
    hub: HWND,
    app: RefCell<Option<Box<dyn AnyApp>>>,
    queue: RefCell<VecDeque<Job>>,
    windows: RefCell<HashMap<isize, Rc<Win>>>,
    pub time: Scheduler,
    /// The last painted window's bitmap: the next paint of the same window may redraw only a part.
    scratch: RefCell<Option<(WinId, Surface)>>,
    /// Open windows that a click elsewhere closes, newest last.
    dismissable: RefCell<Vec<WinId>>,
    /// Takes every key while a menu is open.
    keys: RefCell<Option<Handler>>,
    pub tip: Tip,
    key_handled: Cell<bool>,
    /// First half of a character outside the basic plane.
    surrogate: Cell<u16>,
    app_active: Cell<bool>,
    press: Cell<Press>,
    creating: RefCell<Option<Rc<Win>>>,
    made: Cell<u32>,
}

/// The last press of a mouse button, to count double and triple clicks.
#[derive(Clone, Copy, Default)]
struct Press {
    win: isize,
    button: u32,
    time: i32,
    at: (i32, i32),
    clicks: u32,
}

pub(crate) struct Win {
    hwnd: Cell<HWND>,
    /// Counts the windows made.
    made: u32,
    framed: bool,
    back: Color,
    scale: Cell<f32>,
    min: Cell<Size>,
    border: Cell<f32>,
    click_through: bool,
    no_activate: bool,
    opacity: Cell<f32>,
    layer_at: Cell<Option<PixelPoint>>,
    placing_layer: Cell<bool>,
    keep_layer: Cell<bool>,
    layer: RefCell<Option<(WinId, Surface)>>,
    visible: Cell<bool>,
    show_waits: Cell<bool>,
    paint_waits: Cell<bool>,
    place: Cell<PixelRect>,
    /// What changed since the last paint; None: everything; empty: nothing.
    changed: Cell<Option<Rect>>,
    mouse_inside: Cell<bool>,
    captured: Cell<bool>,
    active: Cell<bool>,
    focused: Cell<bool>,
    cursor: Cell<Cursor>,
    next_cursor: Cell<Cursor>,
    ime_at: Cell<Rect>,
    handler: RefCell<Option<Handler>>,
    painter: RefCell<Option<Painter>>,
}

thread_local! {
    static UI: OnceCell<&'static Ui> = const { OnceCell::new() };
}

/// The toolkit of this thread, made the first time it is needed.
pub(crate) fn ui() -> &'static Ui {
    UI.with(|u| *u.get_or_init(|| Box::leak(Box::new(Ui::new()))))
}

static POSTED: Mutex<Vec<Posted>> = Mutex::new(vec![]);
static HUB: AtomicIsize = AtomicIsize::new(0);

const WM_POSTED: u32 = WM_APP + 1;
/// A see-through window's WM_PAINT: Windows sends it none for parts that are off the screen.
const WM_REPAINT: u32 = WM_APP + 2;
const CLASS: PCWSTR = w!("OpenNoteWindow");

/// Runs the app until [`quit`]. `start` makes its state and opens its first windows.
pub fn run<A: Application>(start: impl FnOnce() -> A) {
    let ui = ui();
    let app = start();
    ui.install(Some(Box::new(app)));
    unsafe {
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            ui.step(&m);
        }
    }
    ui.install(None);
}

/// Ends [`run`] once the current handler has returned.
pub fn quit() {
    unsafe { PostQuitMessage(0) }
}

/// Calls `f` with the app right after the current event.
pub fn later<A: Application>(f: impl FnOnce(&mut A) + 'static) {
    ui().later_raw(erase(f));
}

/// Runs `work` after the current event with the app free, so it may show a dialog or anything else
/// that runs its own loop; `then` gets its result, with the app.
pub fn outside<A: Application, R: 'static>(work: impl FnOnce() -> R + 'static, then: impl FnOnce(&mut A, R) + 'static) {
    ui().push(Job::Outside(Box::new(move || {
        let result = work();
        ui().later_raw(erase(move |app| then(app, result)));
    })));
}

/// From any thread: calls `f` with the app on the UI thread, soon.
pub fn post<A: Application>(f: impl FnOnce(&mut A) + Send + 'static) {
    POSTED.lock().unwrap_or_else(|e| e.into_inner()).push(Box::new(move |app| f(app.downcast_mut().expect(WRONG_APP))));
    let hub = HUB.load(Ordering::Acquire);
    if hub != 0 {
        let _ = unsafe { PostMessageW(Some(HWND(hub as _)), WM_POSTED, WPARAM(0), LPARAM(0)) };
    }
}

/// Puts an app in place and handles what is waiting, without a loop (scripted tests).
#[doc(hidden)]
pub fn install<A: Application>(app: A) {
    ui().install(Some(Box::new(app)));
}

/// Handles the messages that are there now and paints (scripted tests).
#[doc(hidden)]
pub fn pump() {
    unsafe {
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            ui().step(&m);
        }
    }
}

/// Calls `f` with the app now (scripted tests; in the app itself handlers already have it).
#[doc(hidden)]
pub fn with<A: Application, R>(f: impl FnOnce(&mut A) -> R) -> R {
    let r = ui().with_app(|app| f(app.downcast_mut().expect(WRONG_APP))).expect("the app is free");
    ui().drain();
    r
}

/// Like `with`, but None while the app is in the middle of handling something (a hook that Windows calls at any time).
pub fn try_with<A: Application, R>(f: impl FnOnce(&mut A) -> R) -> Option<R> {
    let r = ui().with_app(|app| f(app.downcast_mut().expect(WRONG_APP)))?;
    ui().drain();
    Some(r)
}

/// Paints a window and gives the picture, see-through parts included (scripted tests).
#[doc(hidden)]
pub fn picture(win: WinId) -> gfx::Pixels {
    if let Some(w) = win.get() {
        w.changed.set(None);
    }
    ui().paint(win, None);
    if let Some(w) = win.get() {
        if let Some((_, layer)) = w.layer.borrow().as_ref() {
            return layer.pixels();
        }
    }
    ui().scratch.borrow().as_ref().map_or(gfx::Pixels::new(1, 1), |(_, s)| s.pixels())
}

/// The toolkit's own windows that are open: menus, tips, drop-down lists, oldest first (scripted tests).
#[doc(hidden)]
pub fn popups() -> Vec<WinId> {
    let mut all: Vec<_> = ui().windows.borrow().iter().filter(|(_, w)| w.handler.borrow().is_some()).map(|(h, w)| (w.made, WinId(*h))).collect();
    all.sort_by_key(|(made, _)| *made);
    all.into_iter().map(|(_, id)| id).collect()
}

/// Gives back what drawing keeps between paints: call it when the app goes quiet.
pub fn release_bitmaps() {
    ui().drop_scratch(None);
}

impl Ui {
    fn new() -> Ui {
        unsafe {
            // Already so in the app itself, by its manifest.
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
            let module: HINSTANCE = GetModuleHandleW(None).expect("this program").into();
            let class = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: module,
                hIcon: LoadIconW(Some(module), PCWSTR(1 as _)).unwrap_or_default(),
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassW(&class);
            let hub_class = WNDCLASSW { lpfnWndProc: Some(hub_proc), hInstance: module, lpszClassName: w!("OpenNoteHub"), ..Default::default() };
            RegisterClassW(&hub_class);
            let name = hub_class.lpszClassName;
            let hub = CreateWindowExW(WINDOW_EX_STYLE(0), name, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(module), None)
                .expect("a message window");
            HUB.store(hub.0 as isize, Ordering::Release);
            Ui {
                hub,
                app: RefCell::default(),
                queue: RefCell::default(),
                windows: RefCell::default(),
                time: Scheduler::default(),
                scratch: RefCell::default(),
                dismissable: RefCell::default(),
                keys: RefCell::default(),
                tip: Tip::default(),
                key_handled: Cell::new(false),
                surrogate: Cell::new(0),
                app_active: Cell::new(false),
                press: Cell::default(),
                creating: RefCell::default(),
                made: Cell::default(),
            }
        }
    }

    pub fn hub(&self) -> HWND {
        self.hub
    }

    fn install(&self, app: Option<Box<dyn AnyApp>>) {
        let before = self.app.replace(app);
        drop(before);
        self.take_posted();
        self.drain();
    }

    fn step(&self, m: &MSG) {
        unsafe {
            if m.message == WM_KEYDOWN || m.message == WM_SYSKEYDOWN {
                // First the key, then, only if nobody took it, the character it types.
                self.key_handled.set(false);
                DispatchMessageW(m);
                if !self.key_handled.get() {
                    let _ = TranslateMessage(m);
                }
            } else {
                DispatchMessageW(m);
            }
        }
    }

    fn win(&self, id: WinId) -> Option<Rc<Win>> {
        self.windows.borrow().get(&id.0).cloned()
    }

    /// None while a handler has the app.
    pub fn with_app<R>(&self, f: impl FnOnce(&mut dyn Any) -> R) -> Option<R> {
        let mut app = self.app.try_borrow_mut().ok()?;
        Some(f(app.as_mut()?.any()))
    }

    /// Every call into the app goes through here: a panic ends that call only (Windows can't be unwound, and
    /// the app must stay free). None: it panicked.
    pub fn guard<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        let result = catch_unwind(AssertUnwindSafe(f)).ok();
        if result.is_none() {
            self.queue.borrow_mut().push_front(Job::Panicked);
            let _ = unsafe { PostMessageW(Some(self.hub), WM_POSTED, WPARAM(0), LPARAM(0)) };
        }
        result
    }

    fn app_free(&self) -> bool {
        self.app.try_borrow_mut().is_ok_and(|a| a.is_some())
    }

    fn push(&self, job: Job) {
        self.queue.borrow_mut().push_back(job);
        if self.app_free() {
            // Not in a handler (a toolkit window, a dialog): nothing else would empty the queue.
            let _ = unsafe { PostMessageW(Some(self.hub), WM_POSTED, WPARAM(0), LPARAM(0)) };
        }
    }

    pub fn later_raw(&self, f: AppFn) {
        self.push(Job::Call(f));
    }

    /// Does what had to wait for the app.
    pub fn drain(&self) {
        while self.app_free() {
            let Some(job) = self.queue.borrow_mut().pop_front() else { return };
            match job {
                Job::Event(win, e) => {
                    self.deliver(win, e);
                }
                Job::Call(f) => {
                    self.guard(|| self.with_app(f));
                }
                Job::Outside(f) => {
                    self.guard(f);
                }
                Job::Show(id) => self.show_now(id),
                Job::Panicked => {
                    let _ = catch_unwind(AssertUnwindSafe(|| {
                        if let Some(app) = self.app.borrow_mut().as_mut() {
                            app.panicked();
                        }
                    }));
                }
            }
        }
    }

    fn take_posted(&self) {
        for f in std::mem::take(&mut *POSTED.lock().unwrap_or_else(|e| e.into_inner())) {
            self.queue.borrow_mut().push_back(Job::Call(f));
        }
    }

    /// An event for a window: to whoever it belongs to, now or as soon as the app is free.
    pub fn dispatch(&self, id: WinId, e: Event) -> bool {
        let handled = self.deliver(id, e);
        self.drain();
        handled
    }

    fn deliver(&self, id: WinId, e: Event) -> bool {
        let is_key = matches!(e, Event::KeyDown { .. } | Event::KeyUp { .. } | Event::Char(_) | Event::Ime(_) | Event::ContextMenu);
        let keys = self.keys.borrow().clone();
        if let Some(keys) = keys.filter(|_| is_key) {
            return self.guard(|| keys(id, &e)).unwrap_or(true);
        }
        let win = self.win(id);
        let own = win.as_ref().and_then(|w| w.handler.borrow().clone());
        if own.is_none() && !self.app_free() {
            self.queue.borrow_mut().push_back(Job::Event(id, e));
            return false;
        }
        self.tip.before(id, &e);
        if let Some(win) = &win {
            win.next_cursor.set(Cursor::Arrow);
        }
        let handled = self.guard(|| match own {
            Some(handler) => handler(id, &e),
            None => self.app.borrow_mut().as_mut().is_some_and(|app| app.event(id, &e)),
        });
        let handled = handled.unwrap_or(true);
        if let (Some(win), Event::MouseMove { .. }) = (&win, &e) {
            let next = win.next_cursor.get();
            if win.cursor.replace(next) != next && !input::testing() {
                set_cursor(next);
            }
            self.tip.after(id);
        }
        handled
    }

    // ---------- Painting ----------

    fn paint(&self, id: WinId, to: Option<HDC>) {
        let Some(win) = self.win(id) else { return };
        let (w, h) = win.pixels();
        let only = win.changed.replace(Some(Rect::default()));
        if w <= 0 || h <= 0 || only.is_some_and(|r| r.w <= 0.0) {
            return;
        }
        let storage = if win.keep_layer.get() { &win.layer } else { &self.scratch };
        let Ok(mut scratch) = storage.try_borrow_mut() else { return };
        let same = scratch.as_ref().is_some_and(|(of, s)| *of == id && s.w == w && s.h == h);
        if !same {
            let fits = scratch.take().filter(|(_, s)| s.w == w && s.h == h).map(|(_, s)| s);
            *scratch = fits.or_else(|| Surface::new(w, h)).map(|s| (id, s));
        }
        let Some((_, surface)) = scratch.as_ref() else { return };
        let only = only.filter(|_| same).map(|r| grow_to_pixels(r, win.scale.get()));
        let painter = win.painter.borrow().clone();
        let mut whole = true;
        surface.draw(win.scale.get(), only, |c| {
            if win.framed {
                c.fill_rect(Rect::at(Point::default(), c.size()), win.back);
            }
            let paint = || match painter {
                Some(paint) => paint(c),
                None => {
                    if let Some(app) = self.app.borrow_mut().as_mut() {
                        app.paint(id, c);
                    }
                }
            };
            whole = self.guard(|| time::painting(id, paint)).is_some();
        });
        match to {
            Some(dc) => surface.blit(dc),
            None => win.present(surface),
        }
        if !whole {
            *scratch = None; // nothing to add a part to
        }
    }

    /// Paints now, or once the app is free.
    fn paint_soon(&self, id: WinId, win: &Win, to: Option<HDC>) {
        if win.painter.borrow().is_some() || self.app_free() {
            self.paint(id, to);
        } else {
            win.changed.set(None);
            self.later_raw(Box::new(move |_| id.invalidate()));
        }
    }

    fn show_now(&self, id: WinId) {
        let Some(win) = self.win(id) else { return };
        if !win.show_waits.replace(false) {
            return; // hidden again meanwhile
        }
        if !win.framed {
            self.paint(id, None); // shown with its content, not empty for a moment
        }
        let _ = unsafe { ShowWindow(win.hwnd.get(), SW_SHOWNOACTIVATE) };
        self.deliver(id, Event::Shown);
    }

    // ---------- Closing on a click elsewhere ----------

    /// Is `inner` the window `outer` or owned by it (a submenu, a tooltip of it)?
    fn belongs(&self, inner: WinId, outer: WinId) -> bool {
        let mut at = inner.hwnd();
        while !at.is_invalid() {
            if at == outer.hwnd() {
                return true;
            }
            at = unsafe { GetWindow(at, GW_OWNER) }.unwrap_or_default();
        }
        false
    }

    /// A press on `on` (none: on another app). True when it closed something: that click does nothing else.
    fn dismiss(&self, on: Option<WinId>) -> bool {
        let mut any = false;
        loop {
            let Some(top) = self.dismissable.borrow().last().copied() else { return any };
            if on.is_some_and(|on| self.belongs(on, top)) {
                return any;
            }
            self.dismissable.borrow_mut().pop();
            any = true;
            self.dispatch(top, Event::Dismissed);
        }
    }

    pub fn grab_keys(&self, keys: Option<Handler>) {
        *self.keys.borrow_mut() = keys;
    }

    fn drop_scratch(&self, of: Option<WinId>) {
        if let Ok(mut scratch) = self.scratch.try_borrow_mut() {
            if of.is_none() || scratch.as_ref().map(|(id, _)| *id) == of {
                *scratch = None;
            }
        }
    }

    /// `activate` while a script plays the user: the same events, but nothing is taken from the real one.
    fn pretend_active(&self, id: WinId) {
        let all: Vec<_> = self.windows.borrow().iter().map(|(h, w)| (WinId(*h), w.clone())).collect();
        for (other, w) in all {
            let now = other == id;
            if w.active.replace(now) != now {
                self.push(Job::Event(other, if now { Event::Activated } else { Event::Deactivated }));
            }
        }
        if !self.app_active.replace(true) {
            self.push(Job::Event(WinId::NONE, Event::AppActive(true)));
        }
        self.pretend_focus(id);
    }

    fn pretend_focus(&self, id: WinId) {
        let all: Vec<_> = self.windows.borrow().iter().map(|(h, w)| (WinId(*h), w.clone())).collect();
        for (other, w) in all {
            if w.focused.replace(other == id) != (other == id) {
                other.invalidate();
            }
        }
    }
}

/// Parts are drawn on whole pixels, or their edges would be blended twice.
fn grow_to_pixels(r: Rect, scale: f32) -> Rect {
    let (x, y) = ((r.x * scale).floor() / scale, (r.y * scale).floor() / scale);
    Rect::new(x, y, (r.right() * scale).ceil() / scale - x, (r.bottom() * scale).ceil() / scale - y)
}

// ---------- Windows ----------

/// A window of the app. Cheap to copy; using one that is gone does nothing.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct WinId(pub isize);

/// Where a new window goes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    /// Exactly here, in pixels.
    At(PixelRect),
    /// With its top left corner here (pixels), this many DIPs big.
    From(PixelPoint, Size),
    /// In the middle of the screen the mouse is on; the size is in DIPs, with the frame if it has one.
    Center(Size),
    /// The same, the size being what is inside the frame.
    CenterInside(Size),
}

/// How a window is made.
pub struct WindowSpec<'a> {
    pub title: &'a str,
    pub place: Place,
    /// An ordinary window with Windows' own frame, opaque; otherwise a see-through one that is all ours.
    pub framed: bool,
    /// Edges can be dragged.
    pub resizable: bool,
    /// How far in from the edges of a see-through window the resize zone reaches, in DIPs.
    pub resize_border: f32,
    /// Smallest size, in DIPs.
    pub min: Size,
    /// Not in Alt+Tab or on the taskbar.
    pub tool: bool,
    pub topmost: bool,
    /// Never takes the focus.
    pub no_activate: bool,
    /// The mouse goes through it.
    pub click_through: bool,
    /// A click elsewhere sends [`Event::Dismissed`] (and does nothing else), as does another app coming to the front.
    pub light_dismiss: bool,
    /// Files and text can be dropped on it.
    pub drops: bool,
    pub owner: Option<WinId>,
    /// Background of a framed window.
    pub back: Color,
}

impl Default for WindowSpec<'_> {
    /// A see-through tool window of 284 x 264 DIPs: a note without its options.
    fn default() -> Self {
        Self {
            title: "",
            place: Place::Center(Size::new(284.0, 264.0)),
            framed: false,
            resizable: false,
            resize_border: 16.0,
            min: Size::default(),
            tool: true,
            topmost: false,
            no_activate: false,
            click_through: false,
            light_dismiss: false,
            drops: false,
            owner: None,
            back: Color::WHITE,
        }
    }
}

impl WindowSpec<'_> {
    /// Makes the window, hidden. Call [`WinId::show`] when its content is ready.
    pub fn create(&self) -> WinId {
        self.make(None)
    }

    /// One the toolkit handles itself.
    pub(crate) fn create_own(&self, handler: Handler, painter: Painter) -> WinId {
        self.make(Some((handler, painter)))
    }

    fn make(&self, own: Option<(Handler, Painter)>) -> WinId {
        let ui = ui();
        let mut ex = WINDOW_EX_STYLE(0);
        for (on, bit) in [
            (!self.framed, WS_EX_LAYERED),
            (self.tool, WS_EX_TOOLWINDOW),
            (self.topmost, WS_EX_TOPMOST),
            (self.no_activate, WS_EX_NOACTIVATE),
            (self.click_through, WS_EX_TRANSPARENT),
        ] {
            if on {
                ex |= bit;
            }
        }
        let style = match (self.framed, self.resizable) {
            (true, true) => WS_OVERLAPPEDWINDOW,
            (true, false) => WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
            (false, true) => WS_POPUP | WS_THICKFRAME,
            (false, false) => WS_POPUP,
        };
        let (place, scale) = self.resolve(style, ex);
        let (handler, painter) = own.unzip();
        let win = Rc::new(Win {
            hwnd: Cell::default(),
            made: ui.made.replace(ui.made.get() + 1),
            framed: self.framed,
            back: self.back,
            scale: Cell::new(scale),
            min: Cell::new(self.min),
            border: Cell::new(if self.resizable { self.resize_border } else { 0.0 }),
            click_through: self.click_through,
            no_activate: self.no_activate,
            opacity: Cell::new(1.0),
            layer_at: Cell::new(None),
            placing_layer: Cell::new(false),
            keep_layer: Cell::new(false),
            layer: RefCell::default(),
            visible: Cell::new(false),
            show_waits: Cell::new(false),
            paint_waits: Cell::new(false),
            place: Cell::new(place),
            changed: Cell::new(None),
            mouse_inside: Cell::new(false),
            captured: Cell::new(false),
            active: Cell::new(false),
            focused: Cell::new(false),
            cursor: Cell::default(),
            next_cursor: Cell::default(),
            ime_at: Cell::default(),
            handler: RefCell::new(handler),
            painter: RefCell::new(painter),
        });
        let title: Vec<u16> = self.title.encode_utf16().chain([0]).collect();
        *ui.creating.borrow_mut() = Some(win.clone());
        let hwnd = unsafe {
            let module: HINSTANCE = GetModuleHandleW(None).expect("this program").into();
            let title = PCWSTR(title.as_ptr());
            CreateWindowExW(ex, CLASS, title, style, place.x, place.y, place.width, place.height, self.owner.map(WinId::hwnd), None, Some(module), None)
        }
        .expect("a window");
        let id = WinId(hwnd.0 as isize);
        win.scale.set(gfx::window_scale(hwnd));
        if id.bounds() != place {
            id.set_bounds(place); // Windows scaled it for another monitor than the one it is on
        }
        if self.drops {
            let target: IDropTarget = Target { win: id, data: RefCell::default() }.into();
            let _ = unsafe { RegisterDragDrop(hwnd, &target) };
        }
        if self.light_dismiss {
            ui.dismissable.borrow_mut().push(id);
        }
        id
    }

    /// The place in pixels, and the scale of the monitor it is on.
    fn resolve(&self, style: WINDOW_STYLE, ex: WINDOW_EX_STYLE) -> (PixelRect, f32) {
        unsafe {
            let monitor = match self.place {
                Place::At(r) => MonitorFromRect(&RECT { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }, MONITOR_DEFAULTTONEAREST),
                Place::From(p, _) => MonitorFromPoint(POINT { x: p.x, y: p.y }, MONITOR_DEFAULTTONEAREST),
                _ => {
                    let p = input::cursor();
                    MonitorFromPoint(POINT { x: p.x, y: p.y }, MONITOR_DEFAULTTONEAREST)
                }
            };
            let (mut dpi, mut same) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
            let scale = dpi as f32 / 96.0;
            let px = |v: f32| (v * scale).round() as i32;
            let place = match self.place {
                Place::At(r) => r,
                Place::From(p, s) => PixelRect::new(p.x, p.y, px(s.w), px(s.h)),
                Place::Center(s) | Place::CenterInside(s) => {
                    let mut r = RECT { left: 0, top: 0, right: px(s.w), bottom: px(s.h) };
                    if matches!(self.place, Place::CenterInside(_)) {
                        let _ = AdjustWindowRectExForDpi(&mut r, style, false, ex, dpi);
                    }
                    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                    let _ = GetMonitorInfoW(monitor, &mut info);
                    let (w, h, area) = (r.right - r.left, r.bottom - r.top, info.rcWork);
                    PixelRect::new(area.left + (area.right - area.left - w) / 2, area.top + (area.bottom - area.top - h) / 2, w, h)
                }
            };
            (place, scale)
        }
    }
}

impl Win {
    /// Size of what is painted.
    fn pixels(&self) -> (i32, i32) {
        if !self.framed {
            let p = self.place.get();
            return (p.width, p.height);
        }
        let mut r = RECT::default();
        let _ = unsafe { GetClientRect(self.hwnd.get(), &mut r) };
        (r.right, r.bottom)
    }

    /// Hands a see-through window's content, opacity and optional new position to Windows together.
    fn present(&self, surface: &Surface) {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (self.opacity.get().clamp(0.0, 1.0) * 255.0).round() as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let b = self.place.get();
        let at = self.layer_at.take().filter(|p| (p.x, p.y) != (b.x, b.y)).map(|p| POINT { x: p.x, y: p.y });
        let (size, from) = (SIZE { cx: surface.w, cy: surface.h }, POINT::default());
        self.placing_layer.set(at.is_some());
        let _ = unsafe {
            UpdateLayeredWindow(self.hwnd.get(), None, at.as_ref().map(|p| p as *const _), Some(&size),
                Some(surface.dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA)
        };
        self.placing_layer.set(false);
    }
}

impl WinId {
    /// Stands for the whole app.
    pub const NONE: WinId = WinId(0);

    pub fn hwnd(self) -> HWND {
        HWND(self.0 as _)
    }

    fn get(self) -> Option<Rc<Win>> {
        ui().win(self)
    }

    pub fn exists(self) -> bool {
        self.get().is_some()
    }

    /// Device pixels per DIP.
    pub fn scale(self) -> f32 {
        self.get().map_or(1.0, |w| w.scale.get())
    }

    /// What there is to draw on, in DIPs.
    pub fn size(self) -> Size {
        let Some(w) = self.get() else { return Size::default() };
        let (px, scale) = (w.pixels(), w.scale.get());
        Size::new(px.0 as f32 / scale, px.1 as f32 / scale)
    }

    /// Its place on the desktop, with the frame if it has one.
    pub fn bounds(self) -> PixelRect {
        let mut r = RECT::default();
        match unsafe { GetWindowRect(self.hwnd(), &mut r) } {
            Ok(()) => PixelRect::new(r.left, r.top, r.right - r.left, r.bottom - r.top),
            Err(_) => PixelRect::new(0, 0, 0, 0),
        }
    }

    /// Moves and sizes it. On the way to a monitor with another scaling Windows resizes it once, so it may take two steps.
    pub fn set_bounds(self, r: PixelRect) {
        if let Some(w) = self.get() {
            w.layer_at.set(None);
        }
        for _ in 0..2 {
            let _ = unsafe { SetWindowPos(self.hwnd(), None, r.x, r.y, r.width, r.height, SWP_NOZORDER | SWP_NOACTIVATE) };
            if self.bounds() == r {
                return;
            }
        }
    }

    pub fn move_to(self, at: PixelPoint) {
        let _ = unsafe { SetWindowPos(self.hwnd(), None, at.x, at.y, 0, 0, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE) };
    }

    /// Puts it right behind another window, here or (None) where it is.
    pub fn place_behind(self, other: WinId, at: Option<PixelRect>) {
        let flags = SWP_NOACTIVATE | if at.is_none() { SWP_NOMOVE | SWP_NOSIZE } else { SET_WINDOW_POS_FLAGS(0) };
        let r = at.unwrap_or(PixelRect::new(0, 0, 0, 0));
        let _ = unsafe { SetWindowPos(self.hwnd(), Some(other.hwnd()), r.x, r.y, r.width, r.height, flags) };
    }

    /// Smallest size the edges can be dragged to, in DIPs.
    pub fn set_min(self, min: Size) {
        if let Some(w) = self.get() {
            w.min.set(min);
        }
    }

    pub fn set_title(self, title: &str) {
        let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
        let _ = unsafe { SetWindowTextW(self.hwnd(), PCWSTR(title.as_ptr())) };
    }

    /// A point of the window, in DIPs, on the desktop.
    pub fn to_screen(self, p: Point) -> PixelPoint {
        let scale = self.scale();
        let mut at = POINT { x: (p.x * scale).round() as i32, y: (p.y * scale).round() as i32 };
        let _ = unsafe { ClientToScreen(self.hwnd(), &mut at) };
        PixelPoint { x: at.x, y: at.y }
    }

    /// A point of the desktop in this window's DIPs.
    pub fn from_screen(self, p: PixelPoint) -> Point {
        let mut at = POINT { x: p.x, y: p.y };
        let _ = unsafe { ScreenToClient(self.hwnd(), &mut at) };
        let scale = self.scale();
        Point::new(at.x as f32 / scale, at.y as f32 / scale)
    }

    /// Shows it without taking the focus, painted first. Happens right after the current handler.
    pub fn show(self) {
        let Some(w) = self.get() else { return };
        if w.visible.replace(true) {
            return;
        }
        w.show_waits.set(true);
        w.changed.set(None);
        ui().push(Job::Show(self));
    }

    pub fn hide(self) {
        let Some(w) = self.get() else { return };
        if !w.visible.replace(false) || w.show_waits.replace(false) {
            return;
        }
        let _ = unsafe { ShowWindow(self.hwnd(), SW_HIDE) };
        w.mouse_inside.set(false);
        if w.active.replace(false) {
            ui().push(Job::Event(self, Event::Deactivated));
        }
        ui().drop_scratch(Some(self));
        self.keep_layer(false);
        ui().push(Job::Event(self, Event::Hidden));
    }

    pub fn visible(self) -> bool {
        self.get().is_some_and(|w| w.visible.get())
    }

    /// Closes it for good. [`Event::Destroyed`] follows; its timers end.
    pub fn destroy(self) {
        if self.get().is_some() {
            let _ = unsafe { DestroyWindow(self.hwnd()) };
        }
    }

    /// Brings it to the front with the keyboard focus.
    pub fn activate(self) {
        let Some(w) = self.get() else { return };
        if w.show_waits.get() {
            return ui().push(Job::Outside(Box::new(move || self.activate())));
        }
        if input::testing() {
            return ui().pretend_active(self);
        }
        unsafe {
            let _ = SetForegroundWindow(self.hwnd());
            let _ = SetFocus(Some(self.hwnd()));
        }
    }

    pub fn active(self) -> bool {
        self.get().is_some_and(|w| w.active.get())
    }

    /// Gives a nonactivating popup the keyboard without bringing another window to the foreground.
    pub fn focus(self) {
        let Some(w) = self.get() else { return };
        if w.show_waits.get() {
            return ui().push(Job::Outside(Box::new(move || self.focus())));
        }
        if input::testing() {
            return ui().pretend_focus(self);
        }
        let _ = unsafe { SetFocus(Some(self.hwnd())) };
    }

    pub fn has_focus(self) -> bool {
        self.get().is_some_and(|w| w.focused.get())
    }

    pub fn set_topmost(self, on: bool) {
        let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
        let _ = unsafe { SetWindowPos(self.hwnd(), Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }

    /// Above the other ordinary windows, without the focus.
    pub fn raise(self) {
        // HWND_NOTOPMOST alone does nothing for a window that isn't topmost.
        self.set_topmost(true);
        self.set_topmost(false);
    }

    /// Paint it again soon.
    pub fn invalidate(self) {
        self.changed(None);
    }

    /// Keeps drawing after the app has let go of its view, until the window destroys itself.
    pub fn set_painter(self, paint: impl Fn(&Canvas) + 'static) {
        if let Some(win) = self.get() {
            *win.painter.borrow_mut() = Some(Rc::new(paint));
        }
        self.invalidate();
    }

    /// Draws a replacement before the next queued action, such as hiding the window underneath it.
    pub fn paint_before_next_job(self) {
        ui().push(Job::Outside(Box::new(move || {
            if self.visible() {
                ui().paint(self, None);
            }
        })));
    }

    /// Presents a transformed layer at a new position in the same update as its new pixels.
    pub fn present_at(self, at: PixelPoint, opacity: f32) {
        if let Some(w) = self.get() {
            w.layer_at.set(Some(at));
            w.opacity.set(opacity);
            self.invalidate();
        }
    }

    /// Retains the painted layer while its whole-window alpha is animated.
    pub fn keep_layer(self, keep: bool) {
        let Some(w) = self.get() else { return };
        if w.keep_layer.replace(keep) == keep {
            return;
        }
        if keep {
            if let Ok(mut scratch) = ui().scratch.try_borrow_mut() {
                if scratch.as_ref().is_some_and(|(id, _)| *id == self) {
                    *w.layer.borrow_mut() = scratch.take();
                }
            }
        } else {
            w.layer.borrow_mut().take();
        }
    }

    /// Copies the current pixels for a short transform that leaves the window's content intact.
    pub fn layer_pixels(self) -> Option<gfx::Pixels> {
        let w = self.get()?;
        for storage in [&w.layer, &ui().scratch] {
            let Ok(painted) = storage.try_borrow() else { continue };
            if let Some((_, surface)) = painted.as_ref().filter(|(id, s)| *id == self && (s.w, s.h) == w.pixels()) {
                return Some(surface.pixels());
            }
        }
        None
    }

    /// Only this part changed (a blinking caret).
    pub fn invalidate_part(self, r: Rect) {
        self.changed(Some(r));
    }

    fn changed(self, part: Option<Rect>) {
        let Some(w) = self.get() else { return };
        w.changed.set(match (w.changed.get(), part) {
            (Some(before), Some(now)) if before.w > 0.0 => Some(before.union(&now)),
            (Some(_), Some(now)) => Some(now),
            _ => None,
        });
        if !w.visible.get() || w.show_waits.get() {
            return;
        }
        if w.framed {
            let _ = unsafe { InvalidateRect(Some(self.hwnd()), None, false) };
        } else if !w.paint_waits.replace(true) {
            let _ = unsafe { PostMessageW(Some(self.hwnd()), WM_REPAINT, WPARAM(0), LPARAM(0)) };
        }
    }

    /// The whole window's opacity, 0 to 1, without painting again. See-through windows only.
    pub fn set_opacity(self, opacity: f32) {
        let Some(w) = self.get() else { return };
        if w.opacity.replace(opacity) != opacity && w.visible.get() && !w.show_waits.get() && !w.framed {
            for storage in [&w.layer, &ui().scratch] {
                if let Ok(s) = storage.try_borrow() {
                    if let Some((_, surface)) = s.as_ref().filter(|(id, s)| *id == self && (s.w, s.h) == w.pixels()) {
                        w.present(surface);
                        return;
                    }
                }
            }
            self.invalidate();
        }
    }

    pub fn opacity(self) -> f32 {
        self.get().map_or(1.0, |w| w.opacity.get())
    }

    /// Keeps getting the mouse while a button is held, also outside the window.
    pub fn capture_mouse(self) {
        if let Some(w) = self.get() {
            w.captured.set(true);
            if !input::testing() {
                unsafe { SetCapture(self.hwnd()) };
            }
        }
    }

    pub fn release_mouse(self) {
        if self.get().is_some_and(|w| w.captured.replace(false)) && !input::testing() {
            let _ = unsafe { ReleaseCapture() };
        }
    }

    pub fn has_mouse(self) -> bool {
        self.get().is_some_and(|w| w.captured.get())
    }

    /// The mouse is over the window.
    pub fn mouse_over(self) -> bool {
        self.get().is_some_and(|w| w.mouse_inside.get())
    }

    /// The pointer for where the mouse is now. Say it in every MouseMove: each starts from the arrow.
    pub fn set_cursor(self, cursor: Cursor) {
        if let Some(w) = self.get() {
            w.next_cursor.set(cursor);
        }
    }

    /// The tip of what is under the mouse, `area` being the part of the window it belongs to.
    /// Say it in every MouseMove over it: where nothing is said there is no tip.
    pub fn tip(self, area: Rect, text: impl Into<String>) {
        ui().tip.offer(area, text.into());
    }

    /// Where the caret is: an input method opens its window there.
    pub fn set_ime_rect(self, r: Rect) {
        if let Some(w) = self.get() {
            w.ime_at.set(r);
        }
    }
}

fn set_cursor(c: Cursor) {
    let name = match c {
        Cursor::Arrow => IDC_ARROW,
        Cursor::Hand => IDC_HAND,
        Cursor::Text => IDC_IBEAM,
        Cursor::SizeWestEast => IDC_SIZEWE,
        Cursor::SizeNorthSouth => IDC_SIZENS,
        Cursor::No => IDC_NO,
    };
    unsafe { SetCursor(LoadCursorW(None, name).ok()) };
}

// ---------- Messages ----------

extern "system" fn hub_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => drop(ui().guard(|| time::on_timer(wp.0))),
        WM_POSTED => {
            ui().take_posted();
            ui().guard(|| ui().drain());
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

fn low(v: isize) -> i32 {
    v as i16 as i32
}

fn high(v: isize) -> i32 {
    (v >> 16) as i16 as i32
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ui = ui();
    let id = WinId(hwnd.0 as isize);
    if msg == WM_NCCREATE {
        if let Some(win) = ui.creating.borrow_mut().take() {
            win.hwnd.set(hwnd);
            ui.windows.borrow_mut().insert(id.0, win);
        }
    }
    ui.win(id)
        .and_then(|win| ui.guard(|| ui.message(id, &win, msg, wp, lp)).unwrap_or(Some(LRESULT(0))))
        .unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wp, lp) })
}

impl Ui {
    /// None: Windows does what it usually does.
    fn message(&self, id: WinId, win: &Rc<Win>, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let done = Some(LRESULT(0));
        let hwnd = win.hwnd.get();
        match msg {
            // ---------- Answered at once, without the app ----------
            WM_NCCALCSIZE if !win.framed => done, // the client and the layered bitmap share an origin
            WM_NCPAINT if !win.framed => done,
            WM_NCACTIVATE if !win.framed => Some(LRESULT(1)),
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_NCHITTEST if !win.framed => Some(LRESULT(hit_test(win, low(lp.0), high(lp.0)) as isize)),
            WM_GETMINMAXINFO => {
                let (min, scale) = (win.min.get(), win.scale.get());
                if let Some(info) = unsafe { (lp.0 as *mut MINMAXINFO).as_mut() } {
                    if min.w > 0.0 || !win.framed {
                        info.ptMinTrackSize = POINT { x: (min.w * scale).round() as i32, y: (min.h * scale).round() as i32 };
                    }
                }
                done
            }
            WM_MOUSEACTIVATE if win.no_activate => Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_SETCURSOR if low(lp.0) as u32 == HTCLIENT => {
                set_cursor(win.cursor.get());
                Some(LRESULT(1))
            }
            // The Alt key alone would stop everything, waiting for a menu bar there isn't.
            WM_SYSCOMMAND if wp.0 as u32 & 0xFFF0 == SC_KEYMENU && lp.0 == 0 => done,
            WM_REPAINT => {
                win.paint_waits.set(false);
                if win.visible.get() && !win.show_waits.get() {
                    self.paint_soon(id, win, None);
                }
                done
            }
            WM_PAINT => {
                let mut p = PAINTSTRUCT::default();
                let dc = unsafe { BeginPaint(hwnd, &mut p) };
                if win.framed && win.visible.get() && !win.show_waits.get() {
                    win.changed.set(None); // what was uncovered is copied from a whole new picture
                    self.paint_soon(id, win, Some(dc));
                }
                let _ = unsafe { EndPaint(hwnd, &p) };
                done
            }

            // ---------- The window itself ----------
            WM_WINDOWPOSCHANGED => {
                let now = if unsafe { IsIconic(hwnd) }.as_bool() { win.place.get() } else { id.bounds() };
                let before = win.place.replace(now);
                if (before.width, before.height) != (now.width, now.height) {
                    id.invalidate();
                    self.dispatch(id, Event::Resized);
                }
                if (before.x, before.y) != (now.x, now.y) {
                    if win.placing_layer.get() {
                        self.push(Job::Event(id, Event::Moved));
                    } else {
                        self.dispatch(id, Event::Moved);
                    }
                }
                done
            }
            WM_DPICHANGED => {
                win.scale.set(low(wp.0 as isize) as f32 / 96.0);
                if let Some(r) = unsafe { (lp.0 as *const RECT).as_ref() } {
                    let (w, h) = (r.right - r.left, r.bottom - r.top);
                    let _ = unsafe { SetWindowPos(hwnd, None, r.left, r.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
                }
                id.invalidate();
                self.dispatch(id, Event::ScaleChanged);
                done
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                win.focused.set(msg == WM_SETFOCUS);
                id.invalidate();
                done
            }
            WM_ACTIVATE => {
                let on = low(wp.0 as isize) as u32 != WA_INACTIVE;
                if win.active.replace(on) != on {
                    self.dispatch(id, if on { Event::Activated } else { Event::Deactivated });
                }
                if on {
                    let _ = unsafe { SetFocus(Some(hwnd)) };
                }
                done
            }
            WM_ACTIVATEAPP => {
                let on = wp.0 != 0;
                if self.app_active.replace(on) != on {
                    if !on {
                        self.dismiss(None);
                    }
                    self.dispatch(WinId::NONE, Event::AppActive(on));
                }
                done
            }
            WM_CLOSE => {
                self.dispatch(id, Event::CloseRequested);
                done
            }
            WM_NCDESTROY => {
                let _ = unsafe { RevokeDragDrop(hwnd) };
                self.windows.borrow_mut().remove(&id.0);
                self.dismissable.borrow_mut().retain(|w| *w != id);
                time::window_gone(id);
                self.drop_scratch(Some(id));
                self.tip.window_gone(id);
                if win.handler.borrow().is_none() {
                    self.dispatch(id, Event::Destroyed);
                }
                None
            }
            WM_DISPLAYCHANGE => self.for_app(id, Event::DisplaysChanged),
            WM_SETTINGCHANGE => {
                time::settings_changed();
                self.for_app(id, Event::SettingsChanged)
            }
            WM_ENDSESSION if wp.0 != 0 => self.for_app(id, Event::SessionEnding),

            // ---------- Mouse ----------
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                self.mouse(id, win, msg, wp, (low(lp.0), high(lp.0)));
                done
            }
            WM_MOUSELEAVE => {
                win.mouse_inside.set(false);
                self.dispatch(id, Event::MouseLeave);
                done
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                let at = PixelPoint { x: low(lp.0), y: high(lp.0) };
                input::moved(at);
                let notches = high(wp.0 as isize) as f32 / WHEEL_DELTA as f32;
                let horizontal = msg == WM_MOUSEHWHEEL;
                self.dispatch(id, Event::Wheel { at: id.from_screen(at), notches, horizontal, mods: mouse_mods(wp) });
                done
            }
            WM_CAPTURECHANGED => {
                if lp.0 != id.0 && win.captured.replace(false) {
                    self.dispatch(id, Event::CaptureLost);
                }
                done
            }

            // ---------- Keyboard ----------
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let key = Key(wp.0 as u16);
                input::key(key, true);
                if key.0 == VK_PROCESSKEY.0 || key.0 == VK_PACKET.0 {
                    return None; // an input method's, or a character that comes as it is
                }
                let repeat = lp.0 & (1 << 30) != 0;
                if self.dispatch(id, Event::KeyDown { key, mods: input::mods(), repeat }) {
                    self.key_handled.set(true);
                    return done;
                }
                None // Alt+F4 and the like
            }
            WM_KEYUP | WM_SYSKEYUP => {
                let key = Key(wp.0 as u16);
                input::key(key, false);
                self.dispatch(id, Event::KeyUp { key, mods: input::mods() });
                None
            }
            WM_CHAR => {
                self.character(id, wp.0 as u16);
                done
            }
            WM_CONTEXTMENU => {
                if lp.0 == -1 {
                    self.dispatch(id, Event::ContextMenu);
                }
                done
            }

            // ---------- Input methods ----------
            WM_IME_SETCONTEXT => {
                // The text being composed is drawn in place, not in a window of its own.
                let shown = LPARAM(lp.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize));
                Some(unsafe { DefWindowProcW(hwnd, msg, wp, shown) })
            }
            WM_IME_STARTCOMPOSITION => {
                place_ime(win);
                done
            }
            WM_IME_COMPOSITION => {
                place_ime(win);
                let what = lp.0 as u32;
                if what & GCS_RESULTSTR.0 != 0 {
                    self.dispatch(id, Event::Ime(Ime::Commit(ime_text(hwnd, GCS_RESULTSTR))));
                }
                if what & GCS_COMPSTR.0 != 0 || what == 0 {
                    let text = ime_text(hwnd, GCS_COMPSTR);
                    let caret = if what & GCS_CURSORPOS.0 != 0 { ime_caret(hwnd) } else { text.encode_utf16().count() };
                    self.dispatch(id, Event::Ime(Ime::Compose { text, caret }));
                }
                done
            }
            WM_IME_ENDCOMPOSITION => {
                self.dispatch(id, Event::Ime(Ime::End));
                None
            }
            _ => None,
        }
    }

    /// Messages for the whole app arrive at every window: the first one passes them on.
    fn for_app(&self, id: WinId, e: Event) -> Option<LRESULT> {
        let first = self.windows.borrow().keys().min().copied();
        if first == Some(id.0) {
            self.dispatch(WinId::NONE, e);
        }
        None
    }

    fn character(&self, id: WinId, unit: u16) {
        if (0xD800..0xDC00).contains(&unit) {
            self.surrogate.set(unit);
            return;
        }
        let first = self.surrogate.take();
        let units = [first, unit];
        // A script's Ctrl isn't really down, so Windows makes a letter where it would make a control character.
        let shortcut = input::testing() && input::mods().ctrl && !input::mods().alt;
        for c in char::decode_utf16(units.into_iter().skip((first == 0) as usize)).flatten() {
            // A handled Backspace key is never translated by step(). Input methods can post
            // a Backspace character on its own to replace text they already entered.
            if (!c.is_control() || c == '\u{8}') && !shortcut {
                self.dispatch(id, Event::Char(c));
            }
        }
    }

    fn mouse(&self, id: WinId, win: &Win, msg: u32, wp: WPARAM, (x, y): (i32, i32)) {
        let at = Point::new(x as f32 / win.scale.get(), y as f32 / win.scale.get());
        let mods = mouse_mods(wp);
        let mut on_screen = POINT { x, y };
        let _ = unsafe { ClientToScreen(win.hwnd.get(), &mut on_screen) };
        input::moved(PixelPoint { x: on_screen.x, y: on_screen.y });
        if !win.mouse_inside.replace(true) && !input::testing() {
            // (A script's mouse isn't really there: Windows would say at once that it left.)
            let cb = size_of::<TRACKMOUSEEVENT>() as u32;
            let _ = unsafe { TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: cb, dwFlags: TME_LEAVE, hwndTrack: win.hwnd.get(), dwHoverTime: 0 }) };
        }
        let button = match msg {
            WM_MOUSEMOVE => {
                self.dispatch(id, Event::MouseMove { at, mods });
                return;
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP => Button::Left,
            WM_RBUTTONDOWN | WM_RBUTTONUP => Button::Right,
            _ => Button::Middle,
        };
        if matches!(msg, WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP) {
            self.dispatch(id, Event::MouseUp { at, button, mods });
            return;
        }
        if self.dismiss(Some(id)) {
            return;
        }
        if input::testing() && !win.no_activate {
            // Windows does it for a real click, before the click arrives.
            self.pretend_active(id);
            self.drain();
        }
        let (before, time) = (self.press.get(), unsafe { GetMessageTime() });
        let near = |a: i32, b: i32, span| (a - b).abs() <= unsafe { GetSystemMetrics(span) } / 2;
        let again = before.win == id.0
            && before.button == msg
            && time.wrapping_sub(before.time) as u32 <= unsafe { GetDoubleClickTime() }
            && near(x, before.at.0, SM_CXDOUBLECLK)
            && near(y, before.at.1, SM_CYDOUBLECLK);
        let clicks = if again { before.clicks + 1 } else { 1 };
        self.press.set(Press { win: id.0, button: msg, time, at: (x, y), clicks });
        self.dispatch(id, Event::MouseDown { at, button, clicks, mods });
    }
}

/// Resize zones along the edges of a see-through window; everything else is content.
fn hit_test(win: &Win, x: i32, y: i32) -> u32 {
    if win.click_through {
        return HTTRANSPARENT as u32;
    }
    let (p, b) = (win.place.get(), (win.border.get() * win.scale.get()).round() as i32);
    if b == 0 {
        return HTCLIENT;
    }
    let side = |v: i32, from: i32, to: i32| if v < from + b { 0 } else if v >= to - b { 2 } else { 1 };
    match (side(y, p.y, p.bottom()), side(x, p.x, p.right())) {
        (0, 0) => HTTOPLEFT,
        (0, 1) => HTTOP,
        (0, _) => HTTOPRIGHT,
        (1, 0) => HTLEFT,
        (1, 1) => HTCLIENT,
        (1, _) => HTRIGHT,
        (_, 0) => HTBOTTOMLEFT,
        (_, 1) => HTBOTTOM,
        _ => HTBOTTOMRIGHT,
    }
}

fn mouse_mods(wp: WPARAM) -> Mods {
    use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT};
    let held = input::mods();
    Mods { ctrl: held.ctrl || wp.0 as u32 & MK_CONTROL.0 != 0, shift: held.shift || wp.0 as u32 & MK_SHIFT.0 != 0, ..held }
}

fn with_ime<T>(hwnd: HWND, f: impl FnOnce(HIMC) -> T) -> Option<T> {
    unsafe {
        let context = ImmGetContext(hwnd);
        if context.is_invalid() {
            return None;
        }
        let r = f(context);
        let _ = ImmReleaseContext(hwnd, context);
        Some(r)
    }
}

fn ime_text(hwnd: HWND, which: IME_COMPOSITION_STRING) -> String {
    with_ime(hwnd, |c| unsafe {
        let bytes = ImmGetCompositionStringW(c, which, None, 0).max(0) as usize;
        let mut text = vec![0u16; bytes / 2];
        ImmGetCompositionStringW(c, which, Some(text.as_mut_ptr().cast()), bytes as u32);
        String::from_utf16_lossy(&text)
    })
    .unwrap_or_default()
}

fn ime_caret(hwnd: HWND) -> usize {
    with_ime(hwnd, |c| unsafe { ImmGetCompositionStringW(c, GCS_CURSORPOS, None, 0) }.max(0) as usize).unwrap_or(0)
}

/// The input method's window goes under the caret.
fn place_ime(win: &Win) {
    let (r, scale) = (win.ime_at.get(), win.scale.get());
    let px = |v: f32| (v * scale).round() as i32;
    let area = RECT { left: px(r.x), top: px(r.y), right: px(r.right()), bottom: px(r.bottom()) };
    let at = POINT { x: area.left, y: area.top };
    with_ime(win.hwnd.get(), |c| unsafe {
        let _ = ImmSetCompositionWindow(c, &COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: at, rcArea: area });
        let _ = ImmSetCandidateWindow(c, &CANDIDATEFORM { dwIndex: 0, dwStyle: CFS_EXCLUDE, ptCurrentPos: at, rcArea: area });
    });
}
