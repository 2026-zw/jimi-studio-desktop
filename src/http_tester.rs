use std::{
    io::{self, Write},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use url::Url;
use windows_sys::Win32::Networking::WinHttp::*;
use wry::http::{
    header::{HeaderName, HeaderValue},
    Method, Response,
};

use crate::{
    studio_http::{check, hop_header, Internet},
    window::wide,
};

const MAX_PAYLOAD: usize = 50 * 1024 * 1024;
const MAX_METADATA: usize = 64 * 1024;
const MAX_PREVIEW: usize = 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(30);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HttpRequest {
    url: String,
    method: String,
    headers: Vec<(String, String)>,
    follow_redirects: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HttpResponse {
    url: String,
    status: u16,
    status_text: String,
    headers: Vec<(String, String)>,
    body: String,
    size: usize,
    truncated: bool,
    time: u128,
}

struct ActiveRequest {
    handle: Internet,
    _connection: Internet,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn decode(data: &[u8]) -> io::Result<(HttpRequest, &[u8])> {
    let (length, remaining) = data
        .split_first_chunk::<4>()
        .ok_or_else(|| invalid("请求内容不完整"))?;
    let length = u32::from_be_bytes(*length) as usize;
    if length > MAX_METADATA || length > remaining.len() {
        return Err(invalid("请求地址或请求头过长"));
    }
    let (metadata, body) = remaining.split_at(length);
    if body.len() > MAX_PAYLOAD {
        return Err(invalid("请求体超过 50 MiB"));
    }
    Ok((serde_json::from_slice(metadata)?, body))
}

fn validate_url(url: &Url) -> io::Result<()> {
    if matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
    {
        return Ok(());
    }
    Err(invalid("请输入 HTTP 或 HTTPS 地址，凭据请通过请求头填写"))
}

fn set_option(handle: &Internet, option: u32, value: u32) -> io::Result<()> {
    check(unsafe { WinHttpSetOption(handle.0, option, (&value as *const u32).cast(), 4) })
}

fn read_headers(handle: &Internet) -> io::Result<(u16, String, Vec<(String, String)>)> {
    let mut bytes = 0;
    unsafe {
        WinHttpQueryHeaders(
            handle.0,
            WINHTTP_QUERY_RAW_HEADERS_CRLF,
            null(),
            null_mut(),
            &mut bytes,
            null_mut(),
        )
    };
    if bytes == 0 || bytes > 128 * 1024 {
        return Err(io::Error::other("无法读取响应头，或响应头过长"));
    }
    let mut raw = vec![0u16; (bytes as usize).div_ceil(2)];
    check(unsafe {
        WinHttpQueryHeaders(
            handle.0,
            WINHTTP_QUERY_RAW_HEADERS_CRLF,
            null(),
            raw.as_mut_ptr().cast(),
            &mut bytes,
            null_mut(),
        )
    })?;
    let raw = String::from_utf16_lossy(&raw);
    let mut lines = raw.trim_end_matches('\0').lines();
    let mut status_line = lines.next().unwrap_or_default().splitn(3, ' ');
    let _version = status_line.next();
    let status = status_line
        .next()
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| io::Error::other("无法读取响应状态"))?;
    let status_text = status_line.next().unwrap_or_default().trim_end().to_owned();
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.to_owned(), value.trim().to_owned()))
        .collect();
    Ok((status, status_text, headers))
}

fn request_handle(
    session: &Internet,
    url: &Url,
    method: &Method,
    headers: &[(String, String)],
    body: &[u8],
) -> io::Result<ActiveRequest> {
    let host = url.host_str().ok_or_else(|| invalid("请求地址缺少主机"))?;
    let port = url
        .port_or_known_default()
        .ok_or_else(|| invalid("请求地址缺少端口"))?;
    let path = &url[url::Position::BeforePath..url::Position::AfterQuery];
    let flags = WINHTTP_FLAG_ESCAPE_DISABLE
        | if url.scheme() == "https" {
            WINHTTP_FLAG_SECURE
        } else {
            0
        };
    let server =
        Internet::check(unsafe { WinHttpConnect(session.0, wide(host).as_ptr(), port, 0) })?;
    let handle = Internet::check(unsafe {
        WinHttpOpenRequest(
            server.0,
            wide(method.as_str()).as_ptr(),
            wide(path).as_ptr(),
            null(),
            null(),
            null(),
            flags,
        )
    })?;
    set_option(
        &handle,
        WINHTTP_OPTION_DISABLE_FEATURE,
        WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES,
    )?;
    set_option(
        &handle,
        WINHTTP_OPTION_AUTOLOGON_POLICY,
        WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
    )?;
    set_option(
        &handle,
        WINHTTP_OPTION_DECOMPRESSION,
        WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE,
    )?;
    let header_lines: String = headers
        .iter()
        .map(|(key, value)| format!("{key}: {value}\r\n"))
        .collect();
    let header_lines = wide(header_lines);
    let (pointer, length) = if header_lines.len() == 1 {
        (null(), 0)
    } else {
        (header_lines.as_ptr(), u32::MAX)
    };
    check(unsafe {
        WinHttpSendRequest(
            handle.0,
            pointer,
            length,
            if body.is_empty() {
                null()
            } else {
                body.as_ptr().cast()
            },
            body.len() as u32,
            body.len() as u32,
            0,
        )
    })?;
    check(unsafe { WinHttpReceiveResponse(handle.0, null_mut()) })?;
    Ok(ActiveRequest {
        handle,
        _connection: server,
    })
}

fn preview(handle: &Internet, start: Instant) -> io::Result<(String, usize, bool)> {
    let mut data = Vec::new();
    let mut buffer = [0u8; 16 * 1024];
    loop {
        if start.elapsed() >= DEADLINE {
            return Err(io::Error::other("请求超过 30 秒"));
        }
        let mut read = 0;
        let want = buffer.len().min(MAX_PREVIEW + 1 - data.len());
        check(unsafe {
            WinHttpReadData(handle.0, buffer.as_mut_ptr().cast(), want as u32, &mut read)
        })?;
        if read == 0 {
            break;
        }
        data.extend_from_slice(&buffer[..read as usize]);
        if data.len() > MAX_PREVIEW {
            break;
        }
    }
    let truncated = data.len() > MAX_PREVIEW;
    data.truncate(MAX_PREVIEW);
    Ok((
        String::from_utf8_lossy(&data).into_owned(),
        data.len(),
        truncated,
    ))
}

fn open_client() -> io::Result<Internet> {
    let session = Internet::check(unsafe {
        WinHttpOpen(
            wide("JimiStudio Desktop").as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        )
    })?;
    check(unsafe { WinHttpSetTimeouts(session.0, 7000, 7000, 15000, 15000) })?;
    Ok(session)
}

fn send(mut req: HttpRequest, mut body: &[u8]) -> io::Result<HttpResponse> {
    let start = Instant::now();
    let mut url = Url::parse(&req.url).map_err(|_| invalid("无效的请求 URL"))?;
    validate_url(&url)?;
    url.set_fragment(None);
    let mut method =
        Method::from_bytes(req.method.as_bytes()).map_err(|_| invalid("无效的 HTTP 方法"))?;
    if !matches!(
        method.as_str(),
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS"
    ) {
        return Err(invalid("不支持该 HTTP 方法"));
    }
    if !body.is_empty() && matches!(method, Method::GET | Method::HEAD) {
        return Err(invalid("GET 和 HEAD 不发送请求体"));
    }
    for (name, value) in &req.headers {
        if hop_header(name)
            || HeaderName::from_bytes(name.as_bytes()).is_err()
            || HeaderValue::from_str(value).is_err()
            || value.contains(['\r', '\n', '\0'])
        {
            return Err(invalid("请求头格式不正确，或由 HTTP 连接管理"));
        }
    }
    let session = open_client()?;
    for redirects in 0..=10 {
        if start.elapsed() >= DEADLINE {
            return Err(io::Error::other("请求超过 30 秒"));
        }
        let active = request_handle(&session, &url, &method, &req.headers, body)?;
        let (status, status_text, headers) = read_headers(&active.handle)?;
        let location = headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("location"));
        if let Some((_, location)) = location
            .filter(|_| req.follow_redirects && matches!(status, 301 | 302 | 303 | 307 | 308))
        {
            if redirects == 10 {
                return Err(io::Error::other("重定向超过 10 次"));
            }
            let mut next = url.join(location).map_err(|_| invalid("重定向地址无效"))?;
            validate_url(&next)?;
            next.set_fragment(None);
            if url.origin() != next.origin() {
                req.headers.retain(|(name, _)| {
                    !["authorization", "cookie", "cookie2"]
                        .iter()
                        .any(|private| name.eq_ignore_ascii_case(private))
                });
            }
            if matches!(status, 301 | 302) && method == Method::POST
                || status == 303 && method != Method::HEAD
            {
                method = Method::GET;
                body = &[];
                req.headers
                    .retain(|(name, _)| !name.to_ascii_lowercase().starts_with("content-"));
            }
            url = next;
            continue;
        }
        let (body, size, truncated) = preview(&active.handle, start)?;
        return Ok(HttpResponse {
            url: url.into(),
            status,
            status_text,
            headers,
            body,
            size,
            truncated,
            time: start.elapsed().as_millis(),
        });
    }
    unreachable!()
}

pub(crate) fn github_asset(url: &str, limit: u64, output: &mut impl Write) -> io::Result<()> {
    let mut url = Url::parse(url).map_err(|_| invalid("更新下载地址无效"))?;
    let session = open_client()?;
    let deadline = Instant::now() + Duration::from_secs(120);
    for _ in 0..5 {
        validate_url(&url)?;
        if url.scheme() != "https"
            || url.port().is_some()
            || !matches!(
                url.host_str(),
                Some(
                    "github.com"
                        | "release-assets.githubusercontent.com"
                        | "objects.githubusercontent.com"
                )
            )
        {
            return Err(invalid("更新下载地址不属于 GitHub Releases"));
        }
        let active = request_handle(
            &session,
            &url,
            &Method::GET,
            &[("Accept-Encoding".into(), "identity".into())],
            &[],
        )?;
        let (status, _, headers) = read_headers(&active.handle)?;
        let header = |field: &str| {
            headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(field))
                .map(|(_, value)| value.as_str())
        };
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            url = url
                .join(header("location").ok_or_else(|| invalid("更新下载缺少重定向地址"))?)
                .map_err(|_| invalid("更新下载重定向地址无效"))?;
            continue;
        }
        if status != 200 {
            return Err(io::Error::other(format!("更新下载失败（HTTP {status}）")));
        }
        let expected = header("content-length").and_then(|value| value.parse::<u64>().ok());
        if expected.is_some_and(|size| size > limit) {
            return Err(invalid("更新文件超出大小限制"));
        }
        let mut total = 0;
        let mut buffer = [0u8; 32 * 1024];
        loop {
            if Instant::now() >= deadline {
                return Err(io::Error::other("更新下载超时，请重试"));
            }
            let mut read = 0;
            check(unsafe {
                WinHttpReadData(
                    active.handle.0,
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    &mut read,
                )
            })?;
            if read == 0 {
                break;
            }
            total += u64::from(read);
            if total > limit {
                return Err(invalid("更新文件超出大小限制"));
            }
            output.write_all(&buffer[..read as usize])?;
        }
        if total == 0 || expected.is_some_and(|size| size != total) {
            return Err(io::Error::other("更新文件下载不完整"));
        }
        return Ok(());
    }
    Err(invalid("更新下载重定向次数过多"))
}

pub fn run(payload: Vec<u8>) -> Response<Vec<u8>> {
    let (status, body) = match decode(&payload).and_then(|(request, body)| send(request, body)) {
        Ok(response) => (200, serde_json::to_vec(&response)),
        Err(error) => (
            400,
            serde_json::to_vec(&serde_json::json!({ "error": error.to_string() })),
        ),
    };
    Response::builder()
        .status(status)
        .header("Content-Type", "application/json; charset=utf-8")
        .header("Cache-Control", "no-store")
        .body(body.unwrap())
        .unwrap()
}

pub(crate) fn github_release(repo: &str) -> io::Result<(u16, Option<String>)> {
    let response = send(
        HttpRequest {
            method: "HEAD".into(),
            url: format!("https://github.com/{repo}/releases/latest"),
            headers: vec![],
            follow_redirects: false,
        },
        &[],
    )?;
    let location = response
        .headers
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("location"))
        .map(|(_, value)| value);
    Ok((response.status, location))
}

pub(crate) fn github_release_metadata(repo: &str, release: &str) -> io::Result<serde_json::Value> {
    let response = send(
        HttpRequest {
            method: "GET".into(),
            url: format!("https://api.github.com/repos/{repo}/releases/{release}"),
            headers: vec![("Accept".into(), "application/vnd.github+json".into())],
            follow_redirects: false,
        },
        &[],
    )?;
    if response.status != 200 || response.truncated {
        return Err(io::Error::other(format!(
            "无法检查官方组件更新（HTTP {}），请稍后重试",
            response.status
        )));
    }
    Ok(serde_json::from_str(&response.body)?)
}

pub(crate) fn release_notes(release: &serde_json::Value) -> Option<String> {
    let notes = release["body"].as_str()?.trim();
    (!notes.is_empty()).then(|| {
        let mut chars = notes.chars();
        let mut text: String = chars.by_ref().take(12_000).collect();
        if chars.next().is_some() {
            text.push_str("\n…");
        }
        text
    })
}
