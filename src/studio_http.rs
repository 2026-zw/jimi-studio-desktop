use std::{
    ffi::c_void,
    fs, io,
    path::{Component, Path},
    ptr::{null, null_mut},
};

use windows_sys::Win32::Networking::WinHttp::*;
use wry::http::{header, Request, Response, StatusCode};

use crate::window::wide;

const SERVICE: &str = "iot.studio.jimitu.top";
const REMOTE: &str = "https://iot.studio.jimitu.top";
const LIMIT: usize = 64 * 1024 * 1024;
pub const SKILL_PATH: &str = "/skills/jimi-studio.zip";

pub(crate) struct Internet(pub(crate) *mut c_void);

impl Internet {
    pub(crate) fn check(handle: *mut c_void) -> io::Result<Self> {
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Internet {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

pub(crate) fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub fn is_api(path: &str) -> bool {
    path == "/studio/api" || path.starts_with("/studio/api/")
}

pub(crate) fn hop_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "proxy-connection"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
            | "host"
            | "content-length"
    )
}

fn send_api(
    request: Request<Vec<u8>>,
    mut destination: Option<&mut dyn io::Write>,
) -> io::Result<Response<Vec<u8>>> {
    let target = request
        .uri()
        .path_and_query()
        .ok_or_else(|| io::Error::other("无效接口路径"))?;
    let path = target.path();
    let allowed = is_api(path) || (path == SKILL_PATH && request.method() == "GET");
    if !allowed
        || path.contains('\\')
        || path.split('/').any(|segment| {
            segment == ".."
                || segment.to_ascii_lowercase().contains("%2e")
                || segment.to_ascii_lowercase().contains("%2f")
                || segment.to_ascii_lowercase().contains("%5c")
        })
    {
        return Ok(message(StatusCode::BAD_REQUEST, "无效接口路径"));
    }
    if request.body().len() > LIMIT {
        return Ok(message(
            StatusCode::PAYLOAD_TOO_LARGE,
            "上传内容超出 64 MiB",
        ));
    }
    let mut headers = String::new();
    for (name, value) in request.headers() {
        if hop_header(name.as_str())
            || matches!(name.as_str(), "origin" | "referer" | "accept-encoding")
            || name.as_str().starts_with("sec-")
        {
            continue;
        }
        if let Ok(value) = value.to_str() {
            headers.push_str(name.as_str());
            headers.push_str(": ");
            headers.push_str(value);
            headers.push_str("\r\n");
        }
    }
    unsafe {
        let session = Internet::check(WinHttpOpen(
            wide("JimiStudio Desktop").as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        check(WinHttpSetTimeouts(session.0, 7000, 7000, 60_000, 60_000))?;
        let server = Internet::check(WinHttpConnect(session.0, wide(SERVICE).as_ptr(), 443, 0))?;
        let handle = Internet::check(WinHttpOpenRequest(
            server.0,
            wide(request.method().as_str()).as_ptr(),
            wide(target.as_str()).as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let disable = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES;
        check(WinHttpSetOption(
            handle.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&disable as *const u32).cast(),
            4,
        ))?;
        let body = request.body();
        check(WinHttpSendRequest(
            handle.0,
            wide(headers).as_ptr(),
            u32::MAX,
            if body.is_empty() {
                null()
            } else {
                body.as_ptr().cast()
            },
            body.len() as u32,
            body.len() as u32,
            0,
        ))?;
        check(WinHttpReceiveResponse(handle.0, null_mut()))?;
        let mut status: u32 = 0;
        let mut size: u32 = 4;
        check(WinHttpQueryHeaders(
            handle.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut size,
            null_mut(),
        ))?;
        let mut response = Response::builder().status(status as u16);
        if destination.is_some() && status != 200 {
            return Err(io::Error::other(format!("下载服务返回 HTTP {status}")));
        }
        size = 0;
        WinHttpQueryHeaders(
            handle.0,
            WINHTTP_QUERY_RAW_HEADERS_CRLF,
            null(),
            null_mut(),
            &mut size,
            null_mut(),
        );
        if size > 0 && size < 128 * 1024 {
            let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
            check(WinHttpQueryHeaders(
                handle.0,
                WINHTTP_QUERY_RAW_HEADERS_CRLF,
                null(),
                buffer.as_mut_ptr().cast(),
                &mut size,
                null_mut(),
            ))?;
            for line in String::from_utf16_lossy(&buffer)
                .trim_end_matches('\0')
                .lines()
                .skip(1)
            {
                let Some((name, value)) = line.split_once(':') else {
                    continue;
                };
                if hop_header(name) || name.eq_ignore_ascii_case("set-cookie") {
                    continue;
                }
                let value = value.trim();
                let value = if name.eq_ignore_ascii_case("location") {
                    value
                        .strip_prefix(REMOTE)
                        .filter(|location| is_api(location.split('?').next().unwrap_or("")))
                        .unwrap_or(value)
                } else {
                    value
                };
                if let (Ok(name), Ok(value)) = (
                    header::HeaderName::from_bytes(name.as_bytes()),
                    header::HeaderValue::from_str(value),
                ) {
                    response = response.header(name, value);
                }
            }
        }
        let mut bytes = Vec::new();
        let mut total = 0;
        let mut buffer = [0u8; 32 * 1024];
        loop {
            let mut read = 0;
            check(WinHttpReadData(
                handle.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
            ))?;
            if read == 0 {
                break;
            }
            total += read as usize;
            if total > LIMIT {
                return Err(io::Error::other("接口响应超出 64 MiB"));
            }
            let chunk = &buffer[..read as usize];
            if let Some(file) = destination.as_deref_mut() {
                file.write_all(chunk)?;
            } else {
                bytes.extend_from_slice(chunk);
            }
        }
        response.body(bytes).map_err(io::Error::other)
    }
}

pub fn api(request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    send_api(request, None).unwrap_or_else(|error| {
        message(StatusCode::BAD_GATEWAY, &format!("连接正式站失败：{error}"))
    })
}

pub fn save_download(path: &str, file: &mut impl io::Write) -> io::Result<()> {
    let request = Request::builder()
        .uri(path)
        .body(Vec::new())
        .map_err(io::Error::other)?;
    let response = send_api(request, Some(file))?;
    if !response.status().is_success() {
        return Err(io::Error::other(format!(
            "下载服务返回 HTTP {}",
            response.status()
        )));
    }
    Ok(())
}

pub fn asset(root: &Path, path: &str) -> Response<Vec<u8>> {
    let path = Path::new(if path == "/" {
        "index.html"
    } else {
        path.trim_start_matches('/')
    });
    if path
        .components()
        .any(|component| !matches!(component, Component::Normal(_)))
    {
        return message(StatusCode::NOT_FOUND, "未找到本地资源");
    }
    let kind = match path.extension().and_then(|ext| ext.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    };
    match fs::read(root.join(path)) {
        Ok(content) => Response::builder()
            .header(header::CONTENT_TYPE, kind)
            .body(content)
            .unwrap(),
        Err(_) => message(StatusCode::NOT_FOUND, "未找到本地资源"),
    }
}

fn message(status: StatusCode, body: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(body.as_bytes().to_vec())
        .unwrap()
}
