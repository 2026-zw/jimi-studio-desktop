use std::{io, mem, ptr};

use windows_sys::Win32::{
    Foundation::{GlobalFree, HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::*,
    System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT},
    UI::{
        Controls::{DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED},
        WindowsAndMessaging::*,
    },
};

use crate::window::{
    wide, CONNECT, COPY_AGENT, DEVICES, HEADER, HEADER_STATUS, LOG, LOG_TITLE, META, PATH_BOX,
};

const BASE: u32 = rgb(238, 243, 247);
const WHITE: u32 = rgb(255, 255, 255);
const INK: u32 = rgb(18, 35, 50);
const MUTED: u32 = rgb(71, 92, 110);
const CONSOLE: u32 = rgb(16, 29, 41);
const CONSOLE_TEXT: u32 = rgb(215, 232, 244);
const TEAL: u32 = rgb(0, 110, 102);
const RULE: u32 = rgb(207, 220, 230);

const fn rgb(red: u8, green: u8, blue: u8) -> u32 {
    red as u32 | (green as u32) << 8 | (blue as u32) << 16
}

pub struct Theme {
    base: HBRUSH,
    white: HBRUSH,
    console: HBRUSH,
    teal: HBRUSH,
    rule: HBRUSH,
    normal: HFONT,
    title: HFONT,
    heading: HFONT,
    mono: HFONT,
}

thread_local! {
    pub static THEME: Theme = Theme::new();
}

impl Theme {
    fn new() -> Self {
        fn font(name: &str, size: i32, weight: i32) -> HFONT {
            unsafe {
                CreateFontW(
                    -size,
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as u32,
                    0,
                    0,
                    CLEARTYPE_QUALITY as u32,
                    0,
                    wide(name).as_ptr(),
                )
            }
        }
        unsafe {
            Self {
                base: CreateSolidBrush(BASE),
                white: CreateSolidBrush(WHITE),
                console: CreateSolidBrush(CONSOLE),
                teal: CreateSolidBrush(TEAL),
                rule: CreateSolidBrush(RULE),
                normal: font("Microsoft YaHei UI", 13, 400),
                heading: font("Microsoft YaHei UI", 15, 600),
                title: font("Microsoft YaHei UI", 25, 700),
                mono: font("Consolas", 15, 400),
            }
        }
    }

    pub fn apply_font(&self, handle: HWND, id: usize) {
        let font = match id {
            HEADER => self.title,
            LOG_TITLE => self.heading,
            LOG => self.mono,
            _ => self.normal,
        };
        unsafe { SendMessageW(handle, WM_SETFONT, font as usize, 1) };
    }

    pub fn controls(&self, dc: HDC, child: HWND) -> LRESULT {
        unsafe {
            let id = GetDlgCtrlID(child) as usize;
            let (background, foreground, brush) = match id {
                LOG => (CONSOLE, CONSOLE_TEXT, self.console),
                HEADER => (CONSOLE, WHITE, self.console),
                HEADER_STATUS => (CONSOLE, CONSOLE_TEXT, self.console),
                LOG_TITLE => (BASE, INK, self.base),
                META => (BASE, MUTED, self.base),
                DEVICES | PATH_BOX => (WHITE, INK, self.white),
                _ => (BASE, INK, self.base),
            };
            SetBkColor(dc, background);
            SetTextColor(dc, foreground);
            brush as LRESULT
        }
    }

    pub fn edit(&self, dc: HDC, child: HWND) -> LRESULT {
        if unsafe { GetDlgCtrlID(child) as usize } == LOG {
            return self.controls(dc, child);
        }
        unsafe {
            SetBkColor(dc, WHITE);
            SetTextColor(dc, INK);
        }
        self.white as LRESULT
    }

    pub fn paint(&self, window: HWND) {
        let mut paint: PAINTSTRUCT = unsafe { mem::zeroed() };
        let mut client: RECT = unsafe { mem::zeroed() };
        unsafe {
            let dc = BeginPaint(window, &mut paint);
            GetClientRect(window, &mut client);
            FillRect(dc, &client, self.base);
            FillRect(
                dc,
                &RECT {
                    bottom: 65,
                    ..client
                },
                self.console,
            );
            FillRect(
                dc,
                &RECT {
                    top: 65,
                    bottom: 68,
                    ..client
                },
                self.teal,
            );
            for y in [124, client.bottom - 119] {
                FillRect(
                    dc,
                    &RECT {
                        left: 20,
                        right: client.right - 20,
                        top: y,
                        bottom: y + 1,
                    },
                    self.rule,
                );
            }
            EndPaint(window, &paint);
        }
    }

    pub fn button(&self, item: &DRAWITEMSTRUCT, label: &str) {
        let disabled = item.itemState & ODS_DISABLED != 0;
        let selected =
            !unsafe { GetPropW(item.hwndItem, wide("JimiSelectedPage").as_ptr()) }.is_null();
        let primary =
            (selected || matches!(item.CtlID as usize, CONNECT | COPY_AGENT)) && !disabled;
        let mut rectangle = item.rcItem;
        unsafe {
            FillRect(
                item.hDC,
                &rectangle,
                if primary { self.teal } else { self.white },
            );
            FrameRect(
                item.hDC,
                &rectangle,
                if primary { self.teal } else { self.rule },
            );
            if item.itemState & ODS_SELECTED != 0 {
                rectangle.top += 1;
            }
            let original = SelectObject(item.hDC, self.normal);
            SetTextColor(
                item.hDC,
                if primary {
                    WHITE
                } else if disabled {
                    MUTED
                } else {
                    INK
                },
            );
            SetBkMode(item.hDC, TRANSPARENT as i32);
            DrawTextW(
                item.hDC,
                wide(label).as_ptr(),
                -1,
                &mut rectangle,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            SelectObject(item.hDC, original);
            if item.itemState & ODS_FOCUS != 0 {
                InflateRect(&mut rectangle, -3, -3);
                DrawFocusRect(item.hDC, &rectangle);
            }
        }
    }
}

impl Drop for Theme {
    fn drop(&mut self) {
        for object in [
            self.base,
            self.white,
            self.console,
            self.teal,
            self.rule,
            self.normal,
            self.title,
            self.heading,
            self.mono,
        ] {
            unsafe { DeleteObject(object) };
        }
    }
}

pub fn draw_button(lparam: LPARAM) -> LRESULT {
    let item = unsafe { &*(lparam as *const DRAWITEMSTRUCT) };
    THEME.with(|theme| theme.button(item, &crate::window::text(item.hwndItem)));
    1
}

pub fn paint_control(wparam: WPARAM, lparam: LPARAM, edit: bool) -> LRESULT {
    THEME.with(|theme| {
        if edit {
            theme.edit(wparam as HDC, lparam as HWND)
        } else {
            theme.controls(wparam as HDC, lparam as HWND)
        }
    })
}

pub fn copy_text(window: HWND, value: &str) -> io::Result<()> {
    let value = wide(value);
    unsafe {
        if OpenClipboard(window) == 0 {
            return Err(io::Error::last_os_error());
        }
        let result = (|| {
            let memory = GlobalAlloc(GMEM_MOVEABLE, value.len() * 2);
            if memory.is_null() {
                return Err(io::Error::last_os_error());
            }
            let destination = GlobalLock(memory);
            if destination.is_null() {
                let error = io::Error::last_os_error();
                GlobalFree(memory);
                return Err(error);
            }
            ptr::copy_nonoverlapping(value.as_ptr(), destination.cast::<u16>(), value.len());
            GlobalUnlock(memory);
            if EmptyClipboard() == 0 || SetClipboardData(CF_UNICODETEXT as u32, memory).is_null() {
                let error = io::Error::last_os_error();
                GlobalFree(memory);
                return Err(error);
            }
            Ok(())
        })();
        CloseClipboard();
        result
    }
}
