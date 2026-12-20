use std::{ffi::OsString, io, num::NonZeroIsize, os::windows::ffi::OsStringExt, path::PathBuf};

use windows_sys::Win32::{
    Foundation::HWND,
    System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED},
    UI::{
        Controls::Dialogs::*,
        Shell::{
            SHBrowseForFolderW, SHGetPathFromIDListEx, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS,
            BROWSEINFOW,
        },
    },
};
use wry::{
    raw_window_handle::{
        HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
    },
    Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows,
};

use crate::{backend::Backend, http_tester, studio_http};

const ORIGIN: &str = "https://jimidesktop.localhost";

fn pick_image(owner: HWND, bins_only: bool) -> io::Result<Option<PathBuf>> {
    let filter = crate::window::wide(if bins_only {
        "BIN 固件 (*.bin)\0*.bin\0"
    } else {
        "固件文件 (*.bin;*.zip)\0*.bin;*.zip\0"
    });
    let mut path = vec![0u16; 32_768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } != 0 {
        let end = path
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(path.len());
        return Ok(Some(PathBuf::from(OsString::from_wide(&path[..end]))));
    }
    let code = unsafe { CommDlgExtendedError() };
    if code != 0 {
        return Err(io::Error::other(format!("无法打开固件选择器 ({code:#x})")));
    }
    Ok(None)
}

fn pick_directory(owner: HWND) -> io::Result<Option<PathBuf>> {
    let initialized = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    if initialized < 0 {
        return Err(io::Error::other("无法初始化文件夹选择器"));
    }
    let title = crate::window::wide("选择文件夹");
    let mut name = [0u16; 260];
    let browse = BROWSEINFOW {
        hwndOwner: owner,
        pszDisplayName: name.as_mut_ptr(),
        lpszTitle: title.as_ptr(),
        ulFlags: BIF_NEWDIALOGSTYLE | BIF_RETURNONLYFSDIRS,
        ..Default::default()
    };
    let item = unsafe { SHBrowseForFolderW(&browse) };
    let mut path = vec![0u16; 32_768];
    let result = if item.is_null() {
        Ok(None)
    } else {
        let success =
            unsafe { SHGetPathFromIDListEx(item, path.as_mut_ptr(), path.len() as u32, 0) };
        unsafe { CoTaskMemFree(item.cast()) };
        if success == 0 {
            Err(io::Error::other("请选择本地磁盘上的文件夹"))
        } else {
            let end = path
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(path.len());
            Ok(Some(PathBuf::from(OsString::from_wide(&path[..end]))))
        }
    };
    unsafe { CoUninitialize() };
    result
}

struct Handle(HWND);

impl HasWindowHandle for Handle {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let hwnd = NonZeroIsize::new(self.0 as isize).ok_or(HandleError::Unavailable)?;
        Ok(unsafe {
            WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(hwnd)))
        })
    }
}

pub struct Studio {
    web: WebView,
    _context: WebContext,
}

impl Studio {
    pub fn open(
        window: HWND,
        profile: PathBuf,
        backend: Backend,
        bounds: Rect,
    ) -> io::Result<Self> {
        let assets = std::env::current_exe()?.with_file_name("studio-ui");
        if !assets.join("index.html").is_file() {
            return Err(io::Error::other(
                "缺少桌面界面资源，请运行 build.ps1 重新构建",
            ));
        }
        let mut context = WebContext::new(Some(profile));
        let owner = window as isize;
        let web = WebViewBuilder::new_with_web_context(&mut context)
            .with_url(format!("{ORIGIN}/"))
            .with_bounds(bounds)
            .with_https_scheme(true)
            .with_asynchronous_custom_protocol(
                "jimidesktop".into(),
                move |_, request, responder| {
                    let route = request.uri().path();
                    if studio_http::is_api(route) {
                        std::thread::spawn(move || responder.respond(studio_http::api(request)));
                    } else if route == "/desktop/http-request" && request.method() == "POST" {
                        std::thread::spawn(move || {
                            responder.respond(http_tester::run(request.into_body()))
                        });
                    } else if route == "/desktop/pick-image" && request.method() == "POST" {
                        let backend = backend.clone();
                        let bins_only = request.uri().query() == Some("bins=1");
                        std::thread::spawn(move || {
                            responder.respond(
                                backend.picked_image(pick_image(owner as HWND, bins_only)),
                            );
                        });
                    } else if route == "/desktop/pick-directory" && request.method() == "POST" {
                        std::thread::spawn(move || {
                            use crate::backend::json_response;
                            use serde_json::json;

                            responder.respond(match pick_directory(owner as HWND) {
                                Ok(path) => json_response(200, json!({ "path": path })),
                                Err(error) => {
                                    json_response(400, json!({ "error": error.to_string() }))
                                }
                            });
                        });
                    } else if route == "/desktop/update/install" && request.method() == "POST" {
                        let backend = backend.clone();
                        std::thread::spawn(move || {
                            use crate::backend::json_response;
                            use serde_json::json;
                            responder.respond(match backend.install_update(owner) {
                                Ok(()) => json_response(200, json!({ "ok": true })),
                                Err(error) => {
                                    json_response(400, json!({ "error": error.to_string() }))
                                }
                            });
                        });
                    } else if route == "/desktop/mirror"
                        || route.starts_with("/desktop/mirror/")
                        || matches!(
                            route,
                            "/desktop/download"
                                | "/desktop/cleanup-preview"
                                | "/desktop/cleanup-logs"
                                | "/desktop/send"
                                | "/desktop/restore-monitor"
                                | "/desktop/reconnect"
                                | "/desktop/search-logs"
                                | "/desktop/export-log-text"
                                | "/desktop/update"
                                | "/desktop/update/download"
                        )
                    {
                        let backend = backend.clone();
                        std::thread::spawn(move || responder.respond(backend.handle(request)));
                    } else if route.starts_with("/desktop/") {
                        responder.respond(backend.handle(request));
                    } else {
                        responder.respond(studio_http::asset(&assets, route));
                    }
                },
            )
            .with_navigation_handler(|url| {
                url == ORIGIN || url.starts_with("https://jimidesktop.localhost/")
            })
            .build_as_child(&Handle(window))
            .map_err(|error| io::Error::other(error.to_string()))?;
        Ok(Self {
            web,
            _context: context,
        })
    }

    pub fn resize(&self, bounds: Rect) {
        let _ = self.web.set_bounds(bounds);
    }
}
