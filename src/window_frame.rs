use egui::{Pos2, Rect};
use std::{
    ffi::c_void,
    mem::size_of,
    sync::{Mutex, MutexGuard, PoisonError},
};
use wgpu::rwh::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::{
            DWMWA_BORDER_COLOR, DWMWA_CLOAK, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE,
            DWMWCP_ROUND, DwmFlush, DwmSetWindowAttribute,
        },
        Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, GetMonitorInfoW,
            MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect, ReleaseDC, ScreenToClient,
            SetDIBitsToDevice,
        },
    },
    UI::{
        Controls::WM_MOUSELEAVE,
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{
            GetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
        },
        Shell::{
            ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, APPBARDATA,
            DefSubclassProc, SHAppBarMessage, SetWindowSubclass,
        },
        WindowsAndMessaging::*,
    },
};

const WM_POPUPSYSTEMMENU: u32 = 0x313;

#[derive(Clone, Default)]
pub struct Zones {
    pub caption: Option<Rect>,
    pub controls: Vec<Rect>,
    pub maximize: Option<Rect>,
}

struct State {
    zones: Zones,
    over_maximize: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    zones: Zones {
        caption: None,
        controls: Vec::new(),
        maximize: None,
    },
    over_maximize: false,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn set_zones(zones: Zones) {
    state().zones = zones;
}

pub fn install(handle: &impl HasWindowHandle) -> isize {
    let Ok(RawWindowHandle::Win32(handle)) = handle.window_handle().map(|h| h.as_raw()) else {
        return 0;
    };
    let hwnd = handle.hwnd.get() as HWND;
    unsafe {
        SetWindowSubclass(hwnd, Some(window_proc), 1, 0);
        set_attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32);
        set_attribute(hwnd, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
        let flags = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, 0, 0, flags);
        let module = GetWindowLongPtrW(hwnd, GWLP_HINSTANCE) as _;
        for (kind, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
            let size = GetSystemMetrics(metric);
            let icon = LoadImageW(module, 1 as _, IMAGE_ICON, size, size, LR_DEFAULTCOLOR);
            SendMessageW(hwnd, WM_SETICON, kind as usize, icon as isize);
        }
    }
    handle.hwnd.get()
}

pub fn center(handle: isize) {
    let hwnd = handle as HWND;
    unsafe {
        let mut window = RECT::default();
        GetWindowRect(hwnd, &mut window);
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let nearest = MonitorFromRect(&window, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(nearest, &mut monitor) != 0 {
            let work = monitor.rcWork;
            let (room_x, room_y) = (work.right - work.left, work.bottom - work.top);
            let width = (window.right - window.left).min(room_x);
            let height = (window.bottom - window.top).min(room_y);
            let left = work.left + (room_x - width) / 2;
            let top = work.top + (room_y - height) / 2;
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            SetWindowPos(hwnd, std::ptr::null_mut(), left, top, width, height, flags);
        }
    }
}

pub fn cloak(handle: isize, on: bool) {
    unsafe { set_attribute(handle as HWND, DWMWA_CLOAK, on.into()) };
}

pub fn show_pixels(handle: isize, pixels: &[u8], stride: u32, [width, height]: [u32; 2]) {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: (stride / 4) as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let device = GetDC(handle as HWND);
        SetDIBitsToDevice(
            device,
            0,
            0,
            width,
            height,
            0,
            0,
            0,
            height,
            pixels.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(handle as HWND, device);
    }
}

pub fn wait_for_display() {
    if unsafe { DwmFlush() } < 0 {
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
}

unsafe fn set_attribute(hwnd: HWND, attribute: i32, value: u32) {
    let value = (&raw const value).cast::<c_void>();
    unsafe { DwmSetWindowAttribute(hwnd, attribute as _, value, 4) };
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        match message {
            WM_NCCALCSIZE if wparam != 0 => {
                if IsZoomed(hwnd) != 0 {
                    let params = &mut *(lparam as *mut NCCALCSIZE_PARAMS);
                    params.rgrc[0] = maximized_client(&params.rgrc[0]);
                }
                0
            }
            WM_NCHITTEST => {
                let hit = hit_test(hwnd, lparam);
                let over = hit == HTMAXBUTTON;
                let was_over = std::mem::replace(&mut state().over_maximize, over);
                if was_over && !over {
                    DefSubclassProc(hwnd, WM_MOUSELEAVE, 0, 0);
                }
                hit as LRESULT
            }
            WM_NCMOUSEMOVE | WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK | WM_NCLBUTTONUP
                if wparam == HTMAXBUTTON as usize =>
            {
                if message == WM_NCMOUSEMOVE {
                    TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE | TME_NONCLIENT,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    });
                }
                let point = client_point(hwnd, lparam);
                let position = (point.y << 16 | point.x & 0xFFFF) as LPARAM;
                let message = match message {
                    WM_NCMOUSEMOVE => WM_MOUSEMOVE,
                    WM_NCLBUTTONUP => WM_LBUTTONUP,
                    _ => WM_LBUTTONDOWN,
                };
                DefSubclassProc(hwnd, message, 0, position);
                0
            }
            WM_MOUSELEAVE if state().over_maximize => 0,
            WM_NCMOUSELEAVE if GetCapture() == hwnd => 0,
            WM_NCMOUSELEAVE => {
                if std::mem::take(&mut state().over_maximize) {
                    DefSubclassProc(hwnd, WM_MOUSELEAVE, 0, 0);
                }
                DefSubclassProc(hwnd, message, wparam, lparam)
            }
            WM_NCRBUTTONUP if wparam == HTCAPTION as usize => {
                DefSubclassProc(hwnd, WM_POPUPSYSTEMMENU, 0, lparam)
            }
            WM_STYLECHANGING if wparam as i32 == GWL_STYLE && IsZoomed(hwnd) != 0 => {
                (*(lparam as *mut STYLESTRUCT)).styleNew |= WS_MAXIMIZE;
                0
            }
            _ => DefSubclassProc(hwnd, message, wparam, lparam),
        }
    }
}

unsafe fn hit_test(hwnd: HWND, lparam: LPARAM) -> u32 {
    let point = unsafe { client_point(hwnd, lparam) };
    let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    let mut client = RECT::default();
    unsafe { GetClientRect(hwnd, &mut client) };
    if unsafe { IsZoomed(hwnd) } == 0 {
        let edge = (6.0 * scale) as i32;
        let corner = (14.0 * scale) as i32;
        let near = |distance: i32| (distance < edge, distance < corner);
        let (left, left_corner) = near(point.x);
        let (right, right_corner) = near(client.right - 1 - point.x);
        let (top, top_corner) = near(point.y);
        let (bottom, bottom_corner) = near(client.bottom - 1 - point.y);
        if left || right || top || bottom {
            return match () {
                _ if top_corner && left_corner => HTTOPLEFT,
                _ if top_corner && right_corner => HTTOPRIGHT,
                _ if bottom_corner && left_corner => HTBOTTOMLEFT,
                _ if bottom_corner && right_corner => HTBOTTOMRIGHT,
                _ if left => HTLEFT,
                _ if right => HTRIGHT,
                _ if top => HTTOP,
                _ => HTBOTTOM,
            };
        }
    }
    let position = Pos2::new(point.x as f32 + 0.5, point.y as f32 + 0.5);
    let state = state();
    let inside = |rect: &Rect| rect.contains(position);
    if state.zones.maximize.as_ref().is_some_and(inside) {
        HTMAXBUTTON
    } else if state.zones.caption.as_ref().is_some_and(inside)
        && !state.zones.controls.iter().any(inside)
    {
        HTCAPTION
    } else {
        HTCLIENT
    }
}

unsafe fn client_point(hwnd: HWND, lparam: LPARAM) -> POINT {
    let mut point = POINT {
        x: lparam as i16 as i32,
        y: (lparam >> 16) as i16 as i32,
    };
    unsafe { ScreenToClient(hwnd, &mut point) };
    point
}

fn maximized_client(window: &RECT) -> RECT {
    let info = monitor_info(window);
    let mut client = info.rcWork;
    for edge in [ABE_LEFT, ABE_TOP, ABE_RIGHT, ABE_BOTTOM] {
        let mut data = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            uEdge: edge,
            rc: info.rcMonitor,
            ..Default::default()
        };
        if unsafe { SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &mut data) } != 0 {
            match edge {
                ABE_LEFT => client.left += 1,
                ABE_TOP => client.top += 1,
                ABE_RIGHT => client.right -= 1,
                _ => client.bottom -= 1,
            }
        }
    }
    client
}

fn monitor_info(rect: &RECT) -> MONITORINFO {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST), &mut info) };
    info
}
