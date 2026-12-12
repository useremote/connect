#![windows_subsystem = "windows"]

mod backend;
mod painting;
mod view;
mod worker;

use std::cell::Cell;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

use backend::wide;
use view::{Control, SERVICES, Status, View, black_brush, center};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::{SS_CENTERIMAGE, SS_OWNERDRAW};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use worker::{Event, Phase, Request, SERVICE_COUNT, Snapshot};

const TITLE: &str = "Remote";
const CLASS: &str = "RemoteLauncherWindow";
const TRAY_EVENT: u32 = WM_APP + 1;
const OPEN_WINDOW: u32 = WM_APP + 2;
const ACTION: u16 = 101;
const MINIMIZE: u16 = 102;
const CLOSE: u16 = 103;
const QUIT: u16 = 104;
const FIRST_SERVICE: u16 = 110;
const SERVICE_TIMER: usize = 1;
const ANIMATION_TIMER: usize = 2;
const WIDTH: i32 = 264;
const PADDING: i32 = 16;
const HEADER_TOP: i32 = 12;
const WINDOW_BUTTON_SIZE: i32 = 28;
const MINIMIZE_X: i32 = WIDTH - PADDING - 2 * WINDOW_BUTTON_SIZE - 2;
const SERVICES_TOP: i32 = HEADER_TOP + WINDOW_BUTTON_SIZE + 8;
const SERVICE_ROW_HEIGHT: i32 = 24;
const ACTION_TOP: i32 = SERVICES_TOP + SERVICE_COUNT as i32 * SERVICE_ROW_HEIGHT + 16;
const ACTION_HEIGHT: i32 = 38;
const HEIGHT: i32 = ACTION_TOP + ACTION_HEIGHT + PADDING;

struct State {
    request: Sender<Request>,
    events: Receiver<Event>,
    snapshot: Cell<Snapshot>,
    animation_start: Cell<Instant>,
    animate: Cell<bool>,
    hover: Cell<HWND>,
    tray: Cell<bool>,
    taskbar_created: u32,
    icon: HICON,
    view: View,
}

impl State {
    fn status(&self, index: usize) -> Status {
        let snapshot = self.snapshot.get();
        let ready = snapshot.ready;
        Status::new(
            snapshot.phase,
            [
                ready.cloudflared,
                ready.meshcentral,
                ready.luminalshine,
                ready.gateway,
            ][index],
        )
    }

    fn apply(&self, hwnd: HWND, snapshot: Snapshot) {
        let previous = self.snapshot.replace(snapshot);
        if previous.phase.busy() != snapshot.phase.busy() {
            self.animation_start.set(Instant::now());
            self.update_animation(hwnd);
        }
        unsafe {
            let action = GetDlgItem(hwnd, ACTION.into());
            let busy = snapshot.phase.busy();
            SetWindowTextW(action, wide(snapshot.phase.label()).as_ptr());
            if busy && GetFocus() == action {
                SetFocus(GetDlgItem(hwnd, MINIMIZE.into()));
            }
            EnableWindow(action, (!busy).into());
            for (index, name) in SERVICES.iter().enumerate() {
                let description = format!("{name}, {}", self.status(index).label());
                SetWindowTextW(
                    GetDlgItem(hwnd, i32::from(FIRST_SERVICE) + index as i32),
                    wide(description).as_ptr(),
                );
            }
            redraw(hwnd);
        }
    }

    fn toggle(&self, hwnd: HWND) {
        let (request, phase) = match self.snapshot.get().phase {
            Phase::Stopped => (Request::Start, Phase::Starting),
            Phase::Running => (Request::Stop, Phase::Stopping),
            _ => return,
        };
        if self.request.send(request).is_ok() {
            self.apply(hwnd, Snapshot::new(phase));
        } else {
            notice(hwnd, "The service controller has stopped.", MB_ICONERROR);
            hard_quit(hwnd);
        }
    }

    fn tick(&self, hwnd: HWND) {
        for event in self.events.try_iter() {
            match event {
                Event::State(snapshot)
                    if self.snapshot.get().phase == Phase::Stopping
                        && snapshot.phase == Phase::Running => {}
                Event::State(snapshot) => self.apply(hwnd, snapshot),
                Event::Error(error) => notice(hwnd, &error, MB_ICONWARNING),
                Event::Fatal(error) => {
                    notice(hwnd, &error, MB_ICONERROR);
                    hard_quit(hwnd);
                }
            }
        }
    }

    fn update_animation(&self, hwnd: HWND) {
        unsafe {
            if self.snapshot.get().phase.busy() && self.animate.get() {
                SetTimer(hwnd, ANIMATION_TIMER, 16, None);
            } else {
                KillTimer(hwnd, ANIMATION_TIMER);
            }
        }
    }

    fn animate(&self, hwnd: HWND) {
        unsafe {
            if IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 {
                InvalidateRect(GetDlgItem(hwnd, ACTION.into()), null(), 0);
                let dot_area = RECT {
                    right: self.view.px(12),
                    bottom: self.view.px(SERVICE_ROW_HEIGHT),
                    ..Default::default()
                };
                for index in 0..SERVICE_COUNT {
                    if self.status(index).is_transitioning() {
                        let row = GetDlgItem(hwnd, i32::from(FIRST_SERVICE) + index as i32);
                        InvalidateRect(row, &dot_area, 0);
                    }
                }
            }
        }
    }
}

fn redraw(hwnd: HWND) {
    unsafe { RedrawWindow(hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN) };
}

fn notice(owner: HWND, message: &str, flags: u32) {
    unsafe {
        MessageBoxW(
            owner,
            wide(message).as_ptr(),
            wide(TITLE).as_ptr(),
            MB_OK | flags,
        )
    };
}

fn tray(hwnd: HWND, state: &State, operation: u32) -> bool {
    unsafe {
        let mut item: NOTIFYICONDATAW = zeroed();
        item.cbSize = size_of_val(&item) as u32;
        item.hWnd = hwnd;
        item.uID = 1;
        item.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        item.uCallbackMessage = TRAY_EVENT;
        item.hIcon = state.icon;
        let tip = wide(TITLE);
        item.szTip[..tip.len()].copy_from_slice(&tip);
        Shell_NotifyIconW(operation, &item) != 0
    }
}

fn show(hwnd: HWND) {
    unsafe {
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
}

fn tray_menu(hwnd: HWND, phase: Phase) -> u16 {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return 0;
        }
        let flags = MF_STRING | if phase.busy() { MF_GRAYED } else { 0 };
        AppendMenuW(menu, flags, ACTION.into(), wide(phase.label()).as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, QUIT.into(), wide("Quit").as_ptr());
        let mut position = POINT::default();
        GetCursorPos(&mut position);
        // A hidden or minimized launcher cannot own foreground menu input.
        let popup_owner = if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                wide("STATIC").as_ptr(),
                null(),
                WS_POPUP,
                position.x,
                position.y,
                1,
                1,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            )
        } else {
            null_mut()
        };
        let owner = if popup_owner.is_null() {
            hwnd
        } else {
            SetLayeredWindowAttributes(popup_owner, 0, 0, LWA_ALPHA);
            ShowWindow(popup_owner, SW_SHOWNOACTIVATE);
            popup_owner
        };
        SetForegroundWindow(owner);
        let selection = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            position.x,
            position.y,
            0,
            owner,
            null(),
        ) as u16;
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        if !popup_owner.is_null() {
            DestroyWindow(popup_owner);
        }
        selection
    }
}

fn hard_quit(hwnd: HWND) -> ! {
    unsafe { DestroyWindow(hwnd) };
    // Exiting releases the kill-on-close job even if the worker is blocked.
    std::process::exit(0);
}

unsafe fn state(hwnd: HWND) -> Option<&'static State> {
    unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State).as_ref() }
}

unsafe extern "system" fn button_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    unsafe {
        if let Some(state) = state(GetParent(hwnd)) {
            match message {
                WM_MOUSEMOVE if state.hover.get() != hwnd => {
                    let old = state.hover.replace(hwnd);
                    if !old.is_null() {
                        InvalidateRect(old, null(), 0);
                    }
                    let mut tracking = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut tracking);
                    InvalidateRect(hwnd, null(), 0);
                }
                WM_MOUSELEAVE if state.hover.get() == hwnd => {
                    state.hover.set(null_mut());
                    InvalidateRect(hwnd, null(), 0);
                }
                _ => (),
            }
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if message == WM_NCCREATE {
            let create = &*(lparam as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        let Some(state) = state(hwnd) else {
            return DefWindowProcW(hwnd, message, wparam, lparam);
        };
        match message {
            WM_COMMAND => match wparam as u16 {
                ACTION => state.toggle(hwnd),
                MINIMIZE => {
                    ShowWindow(hwnd, SW_MINIMIZE);
                }
                CLOSE => {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
                QUIT => hard_quit(hwnd),
                _ => (),
            },
            WM_DRAWITEM => {
                let item = &*(lparam as *const DRAWITEMSTRUCT);
                let control = match item.CtlID as u16 {
                    ACTION => Control::Action(state.snapshot.get().phase),
                    MINIMIZE => Control::Minimize,
                    CLOSE => Control::Close,
                    id if (FIRST_SERVICE..FIRST_SERVICE + SERVICE_COUNT as u16).contains(&id) => {
                        let index = usize::from(id - FIRST_SERVICE);
                        Control::Service(index, state.status(index))
                    }
                    _ => return DefWindowProcW(hwnd, message, wparam, lparam),
                };
                state.view.draw(
                    item,
                    control,
                    state.hover.get() == item.hwndItem,
                    state.animation_start.get().elapsed(),
                    state.animate.get(),
                );
                return 1;
            }
            WM_CTLCOLORSTATIC => {
                SetTextColor(wparam as HDC, view::INK);
                SetBkColor(wparam as HDC, 0);
                return black_brush() as LRESULT;
            }
            WM_NCHITTEST => {
                let mut point = POINT {
                    x: i32::from(lparam as i16),
                    y: i32::from((lparam >> 16) as i16),
                };
                ScreenToClient(hwnd, &mut point);
                if point.y < state.view.px(SERVICES_TOP)
                    && point.y >= 0
                    && point.x >= 0
                    && point.x < state.view.px(MINIMIZE_X)
                {
                    return HTCAPTION as LRESULT;
                }
                return HTCLIENT as LRESULT;
            }
            WM_TIMER if wparam == SERVICE_TIMER => state.tick(hwnd),
            WM_TIMER if wparam == ANIMATION_TIMER => state.animate(hwnd),
            WM_SETTINGCHANGE => {
                state.animate.set(view::animations_enabled());
                state.update_animation(hwnd);
                redraw(hwnd);
            }
            WM_CLOSE => {
                ShowWindow(
                    hwnd,
                    if state.tray.get() {
                        SW_HIDE
                    } else {
                        SW_MINIMIZE
                    },
                );
            }
            OPEN_WINDOW => show(hwnd),
            TRAY_EVENT => match lparam as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => show(hwnd),
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    let item = tray_menu(hwnd, state.snapshot.get().phase);
                    if item != 0 {
                        PostMessageW(hwnd, WM_COMMAND, item.into(), 0);
                    }
                }
                _ => (),
            },
            WM_ENDSESSION if wparam != 0 => hard_quit(hwnd),
            WM_DESTROY => {
                KillTimer(hwnd, ANIMATION_TIMER);
                KillTimer(hwnd, SERVICE_TIMER);
                tray(hwnd, state, NIM_DELETE);
                PostQuitMessage(0);
            }
            _ if state.taskbar_created != 0 && message == state.taskbar_created => {
                state.tray.set(tray(hwnd, state, NIM_ADD));
                if !state.tray.get() {
                    show(hwnd);
                }
            }
            _ => return DefWindowProcW(hwnd, message, wparam, lparam),
        }
        0
    }
}

fn run() -> Result<(), String> {
    unsafe {
        SetProcessDPIAware();
        let class = wide(CLASS);
        let mutex = CreateMutexW(
            null(),
            0,
            wide("Local\\RemoteDesktopLauncherInstance").as_ptr(),
        );
        let already_running = GetLastError() == ERROR_ALREADY_EXISTS;
        if mutex.is_null() {
            return Err("Could not open the launcher instance lock.".into());
        }
        if already_running {
            let hwnd = FindWindowW(class.as_ptr(), null());
            if !hwnd.is_null() {
                PostMessageW(hwnd, OPEN_WINDOW, 0, 0);
            }
            CloseHandle(mutex);
            return Ok(());
        }

        let instance = GetModuleHandleW(null());
        let icon = LoadIconW(null_mut(), IDI_APPLICATION);
        let window_class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hIcon: icon,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: black_brush(),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        if RegisterClassW(&window_class) == 0 {
            return Err("Could not register the launcher window.".into());
        }
        let _painting =
            painting::PaintSession::start().ok_or("Could not initialize the launcher renderer.")?;
        let (request, events) = worker::launch()
            .map_err(|error| format!("Could not start the service controller. {error}"))?;
        let dpi = GetDpiForSystem();
        let state = State {
            request,
            events,
            snapshot: Cell::new(Snapshot::new(Phase::Stopped)),
            animation_start: Cell::new(Instant::now()),
            animate: Cell::new(view::animations_enabled()),
            hover: Cell::new(null_mut()),
            tray: Cell::new(false),
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            icon,
            view: View::new(dpi as i32),
        };
        let p = |value| state.view.px(value);
        let style = WS_POPUP | WS_BORDER | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let extended_style = WS_EX_APPWINDOW;
        let mut bounds = RECT {
            right: p(WIDTH),
            bottom: p(HEIGHT),
            ..Default::default()
        };
        AdjustWindowRectExForDpi(&mut bounds, style, 0, extended_style, dpi);
        let (width, height) = (bounds.right - bounds.left, bounds.bottom - bounds.top);
        let (x, y) = center(width, height);
        let hwnd = CreateWindowExW(
            extended_style,
            class.as_ptr(),
            wide(TITLE).as_ptr(),
            style,
            x,
            y,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            (&state as *const State).cast(),
        );
        if hwnd.is_null() {
            return Err("Could not create the launcher window.".into());
        }
        state.view.frame(hwnd);
        let heading = CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
            wide(TITLE).as_ptr(),
            WS_CHILD | WS_VISIBLE | SS_CENTERIMAGE,
            p(PADDING),
            p(HEADER_TOP),
            p(MINIMIZE_X - PADDING - 8),
            p(WINDOW_BUTTON_SIZE),
            hwnd,
            null_mut(),
            instance,
            null(),
        );
        SendMessageW(heading, WM_SETFONT, state.view.heading as usize, 0);
        for (index, name) in SERVICES.iter().enumerate() {
            CreateWindowExW(
                0,
                wide("STATIC").as_ptr(),
                wide(name).as_ptr(),
                WS_CHILD | WS_VISIBLE | SS_OWNERDRAW,
                p(PADDING),
                p(SERVICES_TOP + index as i32 * SERVICE_ROW_HEIGHT),
                p(WIDTH - 2 * PADDING),
                p(SERVICE_ROW_HEIGHT),
                hwnd,
                usize::from(FIRST_SERVICE + index as u16) as HMENU,
                instance,
                null(),
            );
        }
        let button = |id: u16, name: &str, x, y, width, height| {
            let control = CreateWindowExW(
                0,
                wide("BUTTON").as_ptr(),
                wide(name).as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                p(x),
                p(y),
                p(width),
                p(height),
                hwnd,
                usize::from(id) as HMENU,
                instance,
                null(),
            );
            SetWindowSubclass(control, Some(button_proc), 1, 0);
            control
        };
        let action = button(
            ACTION,
            Phase::Stopped.label(),
            PADDING,
            ACTION_TOP,
            WIDTH - 2 * PADDING,
            ACTION_HEIGHT,
        );
        button(
            MINIMIZE,
            "Minimize",
            MINIMIZE_X,
            HEADER_TOP,
            WINDOW_BUTTON_SIZE,
            WINDOW_BUTTON_SIZE,
        );
        button(
            CLOSE,
            "Close to tray",
            WIDTH - PADDING - WINDOW_BUTTON_SIZE,
            HEADER_TOP,
            WINDOW_BUTTON_SIZE,
            WINDOW_BUTTON_SIZE,
        );

        state.apply(hwnd, state.snapshot.get());
        state.tray.set(tray(hwnd, &state, NIM_ADD));
        SetTimer(hwnd, SERVICE_TIMER, 100, None);
        ShowWindow(hwnd, SW_SHOW);
        SendMessageW(
            hwnd,
            WM_CHANGEUISTATE,
            (UIS_SET | (UISF_HIDEFOCUS << 16)) as usize,
            0,
        );
        SetFocus(action);
        let mut message: MSG = zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(hwnd, &message) == 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        CloseHandle(mutex);
        Ok(())
    }
}

fn main() {
    if let Err(error) = run() {
        notice(null_mut(), &error, MB_ICONERROR);
    }
}
