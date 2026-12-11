use std::{
    fs::{File, OpenOptions},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::io::FromRawHandle,
    ptr::null_mut,
};

use serde_json::{json, Value};
use windows_sys::Win32::{
    Foundation::{LocalFree, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE},
    Security::{
        Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
    System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_REJECT_REMOTE_CLIENTS,
    },
};

const MAX_FRAME: u64 = 1024 * 1024;

fn pipe_name() -> io::Result<String> {
    let settings = crate::storage::settings_path()
        .ok_or_else(|| io::Error::other("找不到芯工坊本地配置目录"))?;
    let mut key = DefaultHasher::new();
    settings
        .to_string_lossy()
        .to_ascii_lowercase()
        .hash(&mut key);
    Ok(format!(r"\\.\pipe\JimiStudio-{:016x}", key.finish()))
}

fn read_frame(file: &File) -> io::Result<Value> {
    let mut frame = Vec::new();
    BufReader::new(file)
        .take(MAX_FRAME)
        .read_until(b'\n', &mut frame)?;
    if frame.last() != Some(&b'\n') {
        return Err(io::Error::other("本机接口消息为空或超出上限"));
    }
    serde_json::from_slice(&frame).map_err(io::Error::other)
}

fn write_frame(mut file: &File, frame: &Value) -> io::Result<()> {
    let mut encoded = serde_json::to_vec(frame)?;
    encoded.push(b'\n');
    if encoded.len() > MAX_FRAME as usize {
        return Err(io::Error::other("本机接口响应超出上限"));
    }
    file.write_all(&encoded)
}

pub fn call(payload: &Value) -> io::Result<Value> {
    let pipe = OpenOptions::new()
        .read(true)
        .write(true)
        .open(pipe_name()?)
        .map_err(|error| {
            io::Error::other(format!("无法连接本机芯工坊，请确认桌面端正在运行：{error}"))
        })?;
    write_frame(&pipe, payload)?;
    let response = read_frame(&pipe)?;
    match response.get("error").and_then(Value::as_str) {
        Some(error) => Err(io::Error::other(error)),
        None => Ok(response),
    }
}

pub fn serve(handle: impl Fn(Value) -> io::Result<Value> + Send + 'static) -> io::Result<()> {
    let name: Vec<u16> = pipe_name()?.encode_utf16().chain([0]).collect();
    let acl: Vec<u16> = "D:P(A;;GA;;;OW)".encode_utf16().chain([0]).collect();
    let mut descriptor = null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            acl.as_ptr(),
            1,
            &mut descriptor,
            null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let security = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let raw = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_REJECT_REMOTE_CLIENTS,
            1,
            65536,
            65536,
            5000,
            &security,
        )
    };
    unsafe { LocalFree(descriptor) };
    if raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::other(format!(
            "无法启动本机 Agent 接口，请检查是否已打开同一目录的芯工坊：{}",
            io::Error::last_os_error()
        )));
    }
    let pipe = unsafe { File::from_raw_handle(raw.cast()) };
    std::thread::Builder::new()
        .name("studio-local-agent".into())
        .spawn(move || {
            use std::os::windows::io::AsRawHandle;
            loop {
                let raw = pipe.as_raw_handle().cast();
                let connected = unsafe { ConnectNamedPipe(raw, null_mut()) };
                if connected == 0
                    && io::Error::last_os_error().raw_os_error()
                        != Some(ERROR_PIPE_CONNECTED as i32)
                {
                    break;
                }
                let result = read_frame(&pipe)
                    .and_then(&handle)
                    .unwrap_or_else(|error| json!({ "error": error.to_string() }));
                let _ = write_frame(&pipe, &result);
                // Flush until the connected reader receives the written frame before reusing the instance.
                unsafe {
                    windows_sys::Win32::Storage::FileSystem::FlushFileBuffers(raw);
                    DisconnectNamedPipe(raw);
                }
            }
        })?;
    Ok(())
}
