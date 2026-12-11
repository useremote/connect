#![windows_subsystem = "windows"]

mod backend;

use std::cell::{Cell, RefCell};
use std::mem::zeroed;
use std::ptr::{null, null_mut};

use backend::{Backend, Readiness, wide};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::{SS_CENTER, SS_CENTERIMAGE};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TITLE: &str = "Remote Desktop";
const CLASS: &str = "RemoteDesktopLauncherWindow";
const TRAY_EVENT: u32 = WM_APP + 1;
const OPEN_WINDOW: u32 = WM_APP + 2;
const TOGGLE: usize = 101;
const OPEN: u32 = 102;
const QUIT: u32 = 103;
const ONLINE: COLORREF = 0x286618;
const OFFLINE: COLORREF = 0x221db4;
const SERVICES: [&str; 4] = [
    "cloudflared",
    "MeshCentral",
    "LuminalShine",
    "Caddy gateway",
];

struct State {
    backend: RefCell<Backend>,
    toggle: Cell<HWND>,
    labels: [Cell<HWND>; SERVICES.len()],
    status: Cell<Readiness>,
    tray: Cell<bool>,
    taskbar_created: u32,
    icon: HICON,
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

fn tray_menu(hwnd: HWND) -> u32 {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return 0;
        }
        AppendMenuW(menu, MF_STRING, OPEN as usize, wide("Open").as_ptr());
        AppendMenuW(menu, MF_STRING, QUIT as usize, wide("Quit").as_ptr());
        let mut position = POINT::default();
        GetCursorPos(&mut position);
        SetForegroundWindow(hwnd);
        let selection = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            position.x,
            position.y,
            0,
            hwnd,
            null(),
        ) as u32;
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        selection
    }
}

fn redraw(hwnd: HWND, state: &State) {
    let checked = if state.backend.borrow().active() {
        BST_CHECKED
    } else {
        BST_UNCHECKED
    };
    unsafe {
        SendMessageW(state.toggle.get(), BM_SETCHECK, checked as usize, 0);
        RedrawWindow(hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
    }
}

fn stop(hwnd: HWND, state: &State) {
    let stopped = state.backend.borrow_mut().disconnect();
    if stopped {
        state.status.set(Readiness::default());
        redraw(hwnd, state);
    } else {
        quit(hwnd, state);
    }
}

fn quit(hwnd: HWND, state: &State) {
    unsafe { ShowWindow(hwnd, SW_HIDE) };
    state.backend.borrow_mut().disconnect();
    unsafe { DestroyWindow(hwnd) };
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
        let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
        let Some(state) = state.as_ref() else {
            return DefWindowProcW(hwnd, message, wparam, lparam);
        };

        match message {
            WM_COMMAND if wparam & 0xffff == TOGGLE => {
                let active = state.backend.borrow().active();
                if active {
                    stop(hwnd, state);
                } else {
                    let result = state.backend.borrow_mut().connect();
                    if let Err(error) = result {
                        notice(hwnd, &error, MB_ICONWARNING);
                    }
                    redraw(hwnd, state);
                }
            }
            WM_COMMAND if wparam & 0xffff == QUIT as usize => quit(hwnd, state),
            WM_TIMER => {
                let result = state.backend.borrow_mut().poll();
                match result {
                    Ok(status) if state.status.replace(status) != status => redraw(hwnd, state),
                    Ok(_) => (),
                    Err(error) => {
                        stop(hwnd, state);
                        notice(hwnd, &error, MB_ICONWARNING);
                    }
                }
            }
            WM_CTLCOLORSTATIC => {
                let label = lparam as HWND;
                let status = state.status.get();
                let ready = state
                    .labels
                    .iter()
                    .zip([
                        status.cloudflared,
                        status.meshcentral,
                        status.luminalshine,
                        status.gateway,
                    ])
                    .any(|(control, online)| label == control.get() && online);
                SetTextColor(wparam as HDC, if ready { ONLINE } else { OFFLINE });
                SetBkColor(wparam as HDC, GetSysColor(COLOR_WINDOW));
                return GetSysColorBrush(COLOR_WINDOW) as isize;
            }
            WM_CLOSE => {
                if state.tray.get() {
                    ShowWindow(hwnd, SW_HIDE);
                } else {
                    ShowWindow(hwnd, SW_MINIMIZE);
                }
            }
            OPEN_WINDOW => show(hwnd),
            TRAY_EVENT => match lparam as u32 {
                WM_LBUTTONUP => show(hwnd),
                WM_RBUTTONUP | WM_CONTEXTMENU => match tray_menu(hwnd) {
                    OPEN => show(hwnd),
                    QUIT => {
                        PostMessageW(hwnd, WM_COMMAND, QUIT as usize, 0);
                    }
                    _ => (),
                },
                _ => (),
            },
            WM_ENDSESSION if wparam != 0 => quit(hwnd, state),
            WM_DESTROY => {
                KillTimer(hwnd, 1);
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
            hbrBackground: GetSysColorBrush(COLOR_WINDOW),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        if RegisterClassW(&window_class) == 0 {
            return Err("Could not register the launcher window.".into());
        }
        let state = State {
            backend: RefCell::new(
                Backend::new()
                    .map_err(|error| format!("Could not set up process cleanup. {error}"))?,
            ),
            toggle: Cell::new(null_mut()),
            labels: std::array::from_fn(|_| Cell::new(null_mut())),
            status: Cell::new(Readiness::default()),
            tray: Cell::new(false),
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            icon,
        };
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut area = RECT {
            left: 0,
            top: 0,
            right: 252,
            bottom: 182,
        };
        AdjustWindowRect(&mut area, style, 0);
        let width = area.right - area.left;
        let height = area.bottom - area.top;
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            wide(TITLE).as_ptr(),
            style,
            (GetSystemMetrics(SM_CXSCREEN) - width).max(0) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - height).max(0) / 2,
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
        let font = CreateFontW(
            -16,
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            DEFAULT_PITCH as u32,
            wide("Segoe UI").as_ptr(),
        );
        let button = CreateWindowExW(
            0,
            wide("BUTTON").as_ptr(),
            wide("Toggle On/Off").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_CHECKBOX | BS_PUSHLIKE) as u32,
            54,
            23,
            144,
            38,
            hwnd,
            TOGGLE as HMENU,
            instance,
            null(),
        );
        state.toggle.set(button);
        let label = |text: &str, y| {
            CreateWindowExW(
                0,
                wide("STATIC").as_ptr(),
                wide(text).as_ptr(),
                WS_CHILD | WS_VISIBLE | SS_CENTER | SS_CENTERIMAGE,
                0,
                y,
                252,
                24,
                hwnd,
                null_mut(),
                instance,
                null(),
            )
        };
        for (index, (control, name)) in state.labels.iter().zip(SERVICES).enumerate() {
            control.set(label(name, 69 + index as i32 * 24));
        }
        for control in std::iter::once(button).chain(state.labels.iter().map(Cell::get)) {
            SendMessageW(control, WM_SETFONT, font as usize, 0);
        }
        state.tray.set(tray(hwnd, &state, NIM_ADD));
        SetTimer(hwnd, 1, 500, None);
        ShowWindow(hwnd, SW_SHOW);
        SetFocus(button);
        let mut message: MSG = zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        DeleteObject(font);
        CloseHandle(mutex);
        Ok(())
    }
}

fn main() {
    if let Err(error) = run() {
        notice(null_mut(), &error, MB_ICONERROR);
    }
}
