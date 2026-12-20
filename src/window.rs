use std::{
    ffi::OsStr,
    io,
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::{null, null_mut},
};

use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{Shell::ShellExecuteW, WindowsAndMessaging::*},
};

use crate::{backend::Backend, studio::Studio};
use jimi_serial_prototype::{agent, storage};

pub fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain([0]).collect()
}

pub fn open_directory(path: &Path) -> io::Result<()> {
    if !path.metadata()?.is_dir() {
        return Err(io::Error::other("日志位置不是文件夹"));
    }
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            wide("open").as_ptr(),
            wide(path).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if result <= 32 {
        return Err(io::Error::other(format!(
            "无法打开日志文件夹（错误 {result}）"
        )));
    }
    Ok(())
}

pub fn select_file(path: &Path) -> io::Result<()> {
    if !path.is_file() {
        return Err(io::Error::other("报告文件不存在，可能已被清理"));
    }
    let mut arguments = wide("/select,\"");
    arguments.pop();
    arguments.extend(path.as_os_str().encode_wide());
    arguments.extend([u16::from(b'"'), 0]);
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            wide("open").as_ptr(),
            wide("explorer.exe").as_ptr(),
            arguments.as_ptr(),
            null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if result <= 32 {
        return Err(io::Error::other(format!(
            "无法定位报告文件（错误 {result}）"
        )));
    }
    Ok(())
}

const WM_CLOSE_FOR_UPDATE: u32 = WM_APP + 1;

pub fn close_for_update(window: isize) -> io::Result<()> {
    if unsafe { PostMessageW(window as HWND, WM_CLOSE_FOR_UPDATE, 0, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn report_error(window: HWND, error: &str) {
    unsafe {
        MessageBoxW(
            window,
            wide(error).as_ptr(),
            wide("芯工坊").as_ptr(),
            MB_OK | MB_ICONERROR,
        )
    };
}

fn bounds(window: HWND) -> wry::Rect {
    let mut client: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(window, &mut client) };
    wry::Rect {
        position: wry::dpi::PhysicalPosition::new(0, 0).into(),
        size: wry::dpi::PhysicalSize::new(client.right.max(1) as u32, client.bottom.max(1) as u32)
            .into(),
    }
}

struct App {
    ui: Studio,
    backend: Backend,
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let state = GetWindowLongPtrW(window, GWLP_USERDATA) as *const App;
        match message {
            WM_GETMINMAXINFO => {
                let limits = &mut *(lparam as *mut MINMAXINFO);
                limits.ptMinTrackSize.x = 650;
                limits.ptMinTrackSize.y = 550;
                return 0;
            }
            WM_CLOSE if state.is_null() => return 0,
            WM_CLOSE if (*state).backend.installing_update() => return 0,
            WM_CLOSE if (*state).backend.busy() => {
                report_error(window, "正在烧录或恢复监控，请等待本次操作结束");
                return 0;
            }
            WM_SIZE if !state.is_null() => {
                (*state).ui.resize(bounds(window));
                return 0;
            }
            WM_CLOSE_FOR_UPDATE if !state.is_null() && (*state).backend.installing_update() => {
                (*state).backend.stop_monitoring();
                DestroyWindow(window);
                return 0;
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                return 0;
            }
            _ => {}
        }
        DefWindowProcW(window, message, wparam, lparam)
    }
}

pub fn run() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let port = match args.as_slice() {
        [] => None,
        [flag, port] if flag == "--port" => Some(
            agent::normalize_port(port).ok_or_else(|| io::Error::other("请指定有效的 COM 口"))?,
        ),
        _ => {
            return Err(io::Error::other(
                "用法：jimi-serial-prototype.exe [--port COM12]",
            ))
        }
    };
    let backend = Backend::new(port)?;
    let bridge = backend.clone();
    jimi_serial_prototype::ipc::serve(move |request| bridge.agent_call(request))?;
    let settings = storage::settings_path().unwrap();
    let profile = settings.with_file_name("desktop-profile");
    storage::prepare_directory(&profile)?;
    unsafe {
        let class = wide("JimiStudioDesktopWindow");
        let instance = GetModuleHandleW(null());
        let config = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: LoadIconW(instance, 1 as *const u16),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        if RegisterClassW(&config) == 0 {
            return Err(io::Error::last_os_error());
        }
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("芯工坊 Studio").as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1140,
            840,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        let ui = Studio::open(window, profile, backend.clone(), bounds(window))?;
        let app = Box::new(App { ui, backend });
        SetWindowLongPtrW(window, GWLP_USERDATA, (&*app as *const App) as isize);
        ShowWindow(window, SW_SHOW);
        let mut message: MSG = std::mem::zeroed();
        loop {
            match GetMessageW(&mut message, null_mut(), 0, 0) {
                -1 => return Err(io::Error::last_os_error()),
                0 => return Ok(()),
                _ => {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
}
