use std::{
    collections::{BTreeMap, HashSet},
    env, fs, io,
    io::{BufRead, BufReader, BufWriter, Read, Write},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

use chrono::Local;
use jimi_serial_prototype::{agent, storage};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use serialport::{SerialPortInfo, SerialPortType};
use wry::http::{Request, Response};

use crate::{
    capture::{Session, Status},
    maintenance, studio_http,
};

const MAX_IMAGE: usize = 50 * 1024 * 1024;
const FLASH_COUNTS_FILE: &str = "firmware-flash-counts.json";
type FlashRecords = BTreeMap<String, FlashRecord>;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(untagged)]
enum FlashRecord {
    Detailed {
        count: u64,
        port: String,
        verified_at: String,
    },
    Count(u64),
}

#[derive(Default)]
struct AgentGrant {
    targets: BTreeMap<String, String>,
    revoked_ports: HashSet<String>,
}

impl AgentGrant {
    fn legacy_target(&self) -> Option<(&String, &String)> {
        (self.targets.len() == 1)
            .then(|| self.targets.first_key_value())
            .flatten()
    }

    fn reply(&self) -> Value {
        json!({"target": self.legacy_target(), "targets": self.targets})
    }
}

#[derive(Default)]
struct FlashJobs {
    next_id: u64,
    jobs: BTreeMap<u64, Value>,
}

impl FlashJobs {
    fn busy(&self) -> bool {
        self.jobs.values().any(flash_in_progress)
    }

    fn check_port(&self, port: &str) -> io::Result<()> {
        if self
            .jobs
            .values()
            .any(|job| flash_in_progress(job) && job["port"] == port)
        {
            return Err(invalid(format!("{port} 已有烧录任务，请等它完成")));
        }
        Ok(())
    }

    fn reserve(&mut self, request: &FlashRequest) -> io::Result<u64> {
        self.check_port(&request.port)?;
        self.next_id += 1;
        let id = self.next_id;
        self.jobs.insert(
            id,
            json!({
                "id": id, "phase": "prepare", "port": request.port, "mac": request.mac,
                "firmwareName": request.firmware_name, "verified": false, "message": "正在准备固件",
            }),
        );
        Ok(id)
    }
}

#[derive(Clone)]
pub struct Backend {
    root: Arc<Mutex<PathBuf>>,
    downloads: Arc<Mutex<PathBuf>>,
    downloaded_update: Arc<Mutex<Option<crate::update::DownloadedUpdate>>>,
    installing_update: Arc<AtomicBool>,
    state_dir: PathBuf,
    mirror: Arc<Mutex<crate::mirror::Mirror>>,
    sessions: Arc<Mutex<BTreeMap<String, Session>>>,
    baud: Arc<Mutex<BTreeMap<String, u32>>>,
    agent_grant: Arc<Mutex<AgentGrant>>,
    flash_jobs: Arc<Mutex<FlashJobs>>,
    flash_records: Arc<Mutex<Option<FlashRecords>>>,
    startup_port: Option<String>,
}

#[derive(Deserialize)]
struct PortRequest {
    port: String,
    baud: Option<u32>,
    #[serde(default)]
    after: u64,
    #[serde(default)]
    session: String,
    #[serde(default, rename = "cursorOnly")]
    cursor_only: bool,
}

#[derive(Deserialize)]
struct LogSearchRequest {
    port: String,
    session: String,
    query: String,
    offset: u64,
    through: Option<u64>,
}

#[derive(Deserialize)]
struct SendRequest {
    port: String,
    session: String,
    text: String,
    format: String,
    ending: String,
}

fn serial_payload(params: &SendRequest) -> io::Result<(Vec<u8>, String)> {
    if params.text.len() > 12_288 {
        return Err(invalid("指令过长"));
    }
    let mut bytes = match params.format.as_str() {
        "text" => params.text.as_bytes().to_vec(),
        "hex" => {
            let digits = params
                .text
                .bytes()
                .filter(|byte| !byte.is_ascii_whitespace())
                .collect::<Vec<_>>();
            if digits.len() % 2 != 0 || !digits.iter().all(u8::is_ascii_hexdigit) {
                return Err(invalid("HEX 指令每个字节需要两位十六进制数字"));
            }
            digits
                .chunks_exact(2)
                .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
                .collect()
        }
        _ => return Err(invalid("请选择文本或 HEX 模式")),
    };
    if bytes.is_empty() {
        return Err(invalid("请输入要发送的指令"));
    }
    bytes.extend_from_slice(match params.ending.as_str() {
        "none" => b"",
        "lf" => b"\n",
        "cr" => b"\r",
        "crlf" => b"\r\n",
        _ => return Err(invalid("未知换行方式")),
    });
    if bytes.len() > 4096 {
        return Err(invalid("单条串口指令不能超过 4 KiB"));
    }
    let label = if params.format == "hex" {
        format!(
            "[TX HEX] {}",
            bytes
                .iter()
                .map(|byte| format!("{byte:02X}"))
                .collect::<Vec<_>>()
                .join(" ")
        )
    } else {
        format!("[TX] {}", String::from_utf8_lossy(&bytes).escape_debug())
    };
    Ok((bytes, label))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flash_jobs_reserve_ports_independently_through_verification_and_restore() {
        let request = |port: &str, image: &str| -> FlashRequest {
            serde_json::from_value(
                json!({"port": port, "mac": "02:00:00:00:00:01", "firmwareName": image}),
            )
            .unwrap()
        };
        let mut jobs = FlashJobs::default();
        let first = jobs.reserve(&request("COM12", "main.bin")).unwrap();
        let second = jobs.reserve(&request("COM56", "comparison.bin")).unwrap();
        assert_ne!(first, second);
        assert!(jobs.reserve(&request("COM12", "third.bin")).is_err());
        assert!(jobs.check_port("COM3").is_ok());
        jobs.jobs.get_mut(&first).unwrap()["phase"] = json!("verify");
        jobs.jobs.get_mut(&second).unwrap()["phase"] = json!("restore");
        assert!(jobs.check_port("COM12").is_err());
        assert!(jobs.check_port("COM56").is_err());
        jobs.jobs.get_mut(&first).unwrap()["phase"] = json!("failed");
        assert!(jobs.check_port("COM12").is_ok());
        assert!(jobs.busy());
        jobs.jobs.get_mut(&second).unwrap()["phase"] = json!("complete");
        assert!(!jobs.busy());
        assert_eq!(jobs.jobs[&first]["firmwareName"], "main.bin");
        assert_eq!(jobs.jobs[&second]["firmwareName"], "comparison.bin");
    }

    #[test]
    fn flash_history_preserves_old_counts_and_records_latest_verified_port() -> io::Result<()> {
        let directory = std::env::current_dir()?
            .join("target")
            .join(format!("flash-counts-test-{}", std::process::id()));
        fs::create_dir(&directory)?;
        let path = directory.join(FLASH_COUNTS_FILE);
        let first = "2026-12-16T12:00:00.000+08:00";
        let latest = "2026-12-16T13:00:00.000+08:00";
        let mut records = Some(load_flash_records(&path)?);
        record_verified_firmware(&path, &mut records, "fw-one", "COM3", None)?;
        record_verified_firmware(&path, &mut records, "", "COM3", Some(first))?;
        assert!(!path.exists());
        storage::write_config(&path, br#"{"fw-one":2,"fw-two":4}"#)?;
        let mut records = Some(load_flash_records(&path)?);
        record_verified_firmware(&path, &mut records, "fw-one", "COM3", Some(first))?;
        let mut records = Some(load_flash_records(&path)?);
        record_verified_firmware(&path, &mut records, "fw-one", "COM56", Some(latest))?;
        record_verified_firmware(&path, &mut records, "fw-one", "COM12", Some(first))?;
        record_verified_firmware(&path, &mut records, "fw-one", "COM5", None)?;
        let history = load_flash_records(&path)?;
        assert_eq!(history["fw-two"], FlashRecord::Count(4));
        assert_eq!(
            history["fw-one"],
            FlashRecord::Detailed {
                count: 5,
                port: "COM56".into(),
                verified_at: latest.into(),
            }
        );
        fs::remove_file(path)?;
        fs::remove_dir(directory)?;
        Ok(())
    }

    #[test]
    fn sends_text_and_hex_with_the_selected_line_ending() {
        let mut request = SendRequest {
            port: "COM12".into(),
            session: "test-session".into(),
            text: "ping".into(),
            format: "text".into(),
            ending: "crlf".into(),
        };
        let (bytes, label) = serial_payload(&request).unwrap();
        assert_eq!(bytes, b"ping\r\n");
        assert_eq!(label, "[TX] ping\\r\\n");

        request.text = "aF 00".into();
        request.format = "hex".into();
        request.ending = "none".into();
        let (bytes, label) = serial_payload(&request).unwrap();
        assert_eq!(bytes, [0xaf, 0]);
        assert_eq!(label, "[TX HEX] AF 00");

        request.text = "AF 0".into();
        assert!(serial_payload(&request).is_err());
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum DirectoryKind {
    Logs,
    Downloads,
}

#[derive(Deserialize)]
struct DirectoryRequest {
    kind: DirectoryKind,
    path: Option<PathBuf>,
}

#[derive(Deserialize)]
struct CleanupRequest {
    days: u32,
    root: Option<PathBuf>,
    #[serde(default)]
    reports: bool,
    #[serde(default)]
    entries: Vec<String>,
}

#[derive(Deserialize)]
struct DownloadRequest {
    id: String,
}

#[derive(Clone, Deserialize)]
struct FlashRequest {
    port: String,
    mac: String,
    #[serde(default, rename = "firmwareName")]
    firmware_name: String,
    #[serde(default)]
    firmware: String,
    #[serde(default)]
    image: String,
    #[serde(default)]
    offset: String,
    #[serde(default)]
    parts: Vec<FlashPart>,
}

#[derive(Deserialize)]
struct AgentTarget {
    port: String,
    mac: String,
}

#[derive(Clone, Deserialize)]
struct FlashPart {
    image: String,
    offset: String,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}

fn port_name(value: &str) -> io::Result<String> {
    agent::normalize_port(value).ok_or_else(|| invalid("无效 COM 口"))
}

fn parse_offset(offset: &str) -> io::Result<u32> {
    offset
        .to_ascii_lowercase()
        .strip_prefix("0x")
        .and_then(|value| u32::from_str_radix(value, 16).ok())
        .filter(|value| value % 4096 == 0)
        .ok_or_else(|| invalid("请填写 4 KiB 对齐的十六进制地址"))
}

fn physical_ports() -> io::Result<Vec<SerialPortInfo>> {
    serialport::available_ports().map_err(io::Error::other)
}

fn usb_identity(info: &SerialPortInfo) -> Option<(u16, u16, String)> {
    let SerialPortType::UsbPort(usb) = &info.port_type else {
        return None;
    };
    let serial = usb.serial_number.as_deref()?.trim();
    (!serial.is_empty()).then(|| (usb.vid, usb.pid, serial.to_ascii_uppercase()))
}

fn mac_of(info: &SerialPortInfo) -> Option<String> {
    let SerialPortType::UsbPort(usb) = &info.port_type else {
        return None;
    };
    if usb.vid != 0x303a {
        return None;
    }
    let serial = usb.serial_number.as_deref()?;
    let compact = serial.replace([':', '-'], "").to_ascii_uppercase();
    if compact.len() != 12 || !compact.bytes().all(|value| value.is_ascii_hexdigit()) {
        return None;
    }
    Some(
        (0..12)
            .step_by(2)
            .map(|index| &compact[index..index + 2])
            .collect::<Vec<_>>()
            .join(":"),
    )
}

fn matches_mac(port: &str, mac: &str) -> io::Result<bool> {
    Ok(physical_ports()?.iter().any(|item| {
        item.port_name.eq_ignore_ascii_case(port)
            && mac_of(item).is_some_and(|actual| actual == mac)
    }))
}

fn python() -> io::Result<PathBuf> {
    if let Some(path) = env::var_os("JIMI_STUDIO_PYTHON").map(PathBuf::from) {
        return path
            .is_file()
            .then_some(path)
            .ok_or_else(|| invalid("JIMI_STUDIO_PYTHON 不存在"));
    }
    let tools = env::var_os("IDF_TOOLS_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Espressif\tools"));
    let configured = env::var_os("IDF_PYTHON_ENV_PATH")
        .map(|path| PathBuf::from(path).join("Scripts/python.exe"));
    if let Some(path) = configured.filter(|path| path.is_file()) {
        return Ok(path);
    }
    [tools.join("python"), tools.join("tools/python")]
        .into_iter()
        .find_map(|directory| {
            fs::read_dir(directory)
                .ok()?
                .filter_map(Result::ok)
                .map(|item| item.path().join("venv/Scripts/python.exe"))
                .filter(|path| path.is_file())
                .max()
        })
        .ok_or_else(|| {
            invalid(
                "未找到 ESP-IDF Python，请用 JIMI_STUDIO_PYTHON 指向含 esptool 4.x 的 python.exe",
            )
        })
}

pub(crate) fn json_response(status: u16, data: Value) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header("Content-Type", "application/json; charset=utf-8")
        .header("Cache-Control", "no-store")
        .body(serde_json::to_vec(&data).unwrap())
        .unwrap()
}

fn flash_in_progress(job: &Value) -> bool {
    matches!(
        job["phase"].as_str(),
        Some("prepare" | "writing" | "verify" | "restore")
    )
}

fn load_flash_records(path: &Path) -> io::Result<FlashRecords> {
    match fs::read(path) {
        Ok(contents) => Ok(serde_json::from_slice(&contents)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(error) => Err(error),
    }
}

fn record_verified_firmware(
    path: &Path,
    records: &mut Option<FlashRecords>,
    firmware: &str,
    port: &str,
    verified_at: Option<&str>,
) -> io::Result<()> {
    let Some(verified_at) = verified_at.filter(|_| !firmware.is_empty()) else {
        return Ok(());
    };
    let mut updated = records
        .as_ref()
        .ok_or_else(|| invalid("无法读取原有烧录次数"))?
        .clone();
    let previous = match updated.get(firmware) {
        Some(FlashRecord::Detailed { count, .. } | FlashRecord::Count(count)) => *count,
        None => 0,
    };
    let (port, verified_at) = match updated.get(firmware) {
        Some(FlashRecord::Detailed {
            port,
            verified_at: previous,
            ..
        }) if chrono::DateTime::parse_from_rfc3339(previous).ok()
            > chrono::DateTime::parse_from_rfc3339(verified_at).ok() =>
        {
            (port.as_str(), previous.as_str())
        }
        _ => (port, verified_at),
    };
    updated.insert(
        firmware.to_owned(),
        FlashRecord::Detailed {
            count: previous.saturating_add(1),
            port: port.to_owned(),
            verified_at: verified_at.to_owned(),
        },
    );
    storage::write_config(path, &serde_json::to_vec(&updated)?)?;
    *records = Some(updated);
    Ok(())
}

impl Backend {
    pub fn new(startup_port: Option<String>) -> io::Result<Self> {
        let settings = storage::settings_path().ok_or_else(|| invalid("请从非 C 盘运行芯工坊"))?;
        let state_dir = settings.parent().unwrap().to_path_buf();
        storage::prepare_directory(&state_dir)?;
        let root = storage::default_log_root(Some(&settings));
        storage::prepare_directory(&root)?;
        let flash_records = load_flash_records(&state_dir.join(FLASH_COUNTS_FILE)).ok();
        let backend = Self {
            root: Arc::new(Mutex::new(root)),
            downloads: Arc::new(Mutex::new(storage::configured_directory(
                &state_dir.join(storage::DOWNLOAD_CONFIG),
                "downloads",
            ))),
            downloaded_update: Arc::new(Mutex::new(None)),
            installing_update: Arc::new(AtomicBool::new(false)),
            state_dir,
            mirror: Arc::default(),
            sessions: Arc::new(Mutex::new(BTreeMap::new())),
            baud: Arc::new(Mutex::new(BTreeMap::new())),
            agent_grant: Arc::default(),
            flash_jobs: Arc::default(),
            flash_records: Arc::new(Mutex::new(flash_records)),
            startup_port,
        };
        if let Some(port) = &backend.startup_port {
            backend.connect(port, None, false)?;
        }
        Ok(backend)
    }

    pub fn busy(&self) -> bool {
        self.flash_jobs.lock().unwrap().busy()
    }

    pub fn installing_update(&self) -> bool {
        self.installing_update.load(Ordering::SeqCst)
    }

    pub fn stop_monitoring(&self) {
        let sessions = std::mem::take(&mut *self.sessions.lock().unwrap());
        for session in sessions.values() {
            session.stop();
        }
        drop(sessions);
    }

    fn download_update(&self, tag: &str) -> io::Result<Value> {
        let mut saved = self
            .downloaded_update
            .try_lock()
            .map_err(|_| invalid("已有软件更新正在下载或准备安装"))?;
        if self.installing_update() {
            return Err(invalid("正在安装更新"));
        }
        let directory = self.downloads.lock().unwrap().clone();
        let package = crate::update::download(tag, &directory)?;
        let result = json!({"path": package.path});
        *saved = Some(package);
        Ok(result)
    }

    pub fn install_update(&self, window: isize) -> io::Result<()> {
        let saved = self
            .downloaded_update
            .try_lock()
            .map_err(|_| invalid("请等待更新下载完成"))?;
        let package = saved.as_ref().ok_or_else(|| invalid("请先下载更新"))?;
        {
            let jobs = self.flash_jobs.lock().unwrap();
            if jobs.busy() {
                return Err(invalid("请等烧录和恢复监控完成后再安装更新"));
            }
            if self.installing_update.swap(true, Ordering::SeqCst) {
                return Err(invalid("正在安装更新"));
            }
        }
        let result = (|| {
            let mut installer = package.launch(&env::current_exe()?)?;
            if let Err(error) = crate::window::close_for_update(window) {
                let _ = installer.kill();
                return Err(error);
            }
            Ok(())
        })();
        if result.is_err() {
            self.installing_update.store(false, Ordering::SeqCst);
        }
        result
    }

    fn check_port_flash_reservation(&self, port: &str) -> io::Result<()> {
        self.flash_jobs.lock().unwrap().check_port(port)
    }

    fn connect(
        &self,
        port: &str,
        requested_baud: Option<u32>,
        restoring_flash: bool,
    ) -> io::Result<()> {
        let physical = physical_ports()?
            .into_iter()
            .find(|item| item.port_name.eq_ignore_ascii_case(port))
            .ok_or_else(|| invalid("串口当前未接入"))?;
        let mut sessions = self.sessions.lock().unwrap();
        if !restoring_flash {
            self.check_port_flash_reservation(port)?;
        }
        if self.installing_update() {
            return Err(invalid("正在安装更新，串口即将关闭"));
        }
        if let Some(session) = sessions
            .get(port)
            .filter(|session| session.view.lock().unwrap().status.is_active())
        {
            if requested_baud.is_some_and(|baud| baud != session.baud) {
                return Err(invalid("切换波特率前请先断开串口"));
            }
            return Ok(());
        }
        let mut rates = self.baud.lock().unwrap();
        let baud = requested_baud
            .or_else(|| rates.get(port).copied())
            .unwrap_or(115200);
        if !(1200..=3_000_000).contains(&baud) {
            return Err(invalid("无效的串口波特率"));
        }
        let session = Session::start(
            port.to_string(),
            baud,
            self.root.lock().unwrap().clone(),
            usb_identity(&physical),
        )?;
        rates.insert(port.to_string(), baud);
        sessions.insert(port.to_string(), session);
        Ok(())
    }

    fn reconnect(&self, port: &str, expected_session: &str) -> io::Result<()> {
        let mut sessions = self.sessions.lock().unwrap();
        self.check_port_flash_reservation(port)?;
        if self.installing_update() {
            return Err(invalid("正在安装更新，串口即将关闭"));
        }
        let session = sessions.get(port).ok_or_else(|| invalid("串口尚未连接"))?;
        {
            let view = session.view.lock().unwrap();
            if view.status != Status::Monitoring
                || view.resetting
                || !view
                    .directory
                    .as_deref()
                    .and_then(Path::file_name)
                    .is_some_and(|name| name == expected_session)
            {
                return Err(invalid("当前会话已变化或正在复位，请稍后重试"));
            }
        }
        let identity = session
            .usb_identity
            .clone()
            .ok_or_else(|| invalid("此串口无法确认 USB 设备身份，请手动重新选择串口"))?;
        let verify_device = || -> io::Result<()> {
            if physical_ports()?.iter().any(|item| {
                item.port_name == port && usb_identity(item).as_ref() == Some(&identity)
            }) {
                Ok(())
            } else {
                Err(invalid("原 USB 设备已断开或身份已变化，重连已停止"))
            }
        };
        verify_device()?;
        let baud = session.baud;
        drop(sessions.remove(port));
        verify_device()?;
        let session = Session::start(
            port.to_string(),
            baud,
            self.root.lock().unwrap().clone(),
            Some(identity),
        )?;
        sessions.insert(port.to_string(), session);
        Ok(())
    }

    fn send_serial(&self, params: SendRequest) -> io::Result<Value> {
        let port = port_name(&params.port)?;
        let (bytes, label) = serial_payload(&params)?;
        let length = bytes.len();
        let receipt = {
            let sessions = self.sessions.lock().unwrap();
            self.check_port_flash_reservation(&port)?;
            let session = sessions.get(&port).ok_or_else(|| invalid("串口尚未连接"))?;
            let same_session = session
                .view
                .lock()
                .unwrap()
                .directory
                .as_deref()
                .and_then(Path::file_name)
                .is_some_and(|name| name == params.session.as_str());
            if !same_session {
                return Err(invalid("串口会话已变化，发送已停止"));
            }
            session.send(bytes, label)?
        };
        receipt
            .recv()
            .map_err(|_| invalid("串口在发送前已断开"))??;
        Ok(json!({"bytes": length}))
    }

    fn state(&self) -> io::Result<Value> {
        let ports = physical_ports()?;
        let sessions = self.sessions.lock().unwrap();
        let mut names: Vec<_> = ports
            .iter()
            .map(|item| item.port_name.clone())
            .chain(sessions.keys().cloned())
            .collect();
        names.sort();
        names.dedup();
        let devices: Vec<_> = names.iter().map(|name| {
            let physical = ports.iter().find(|item| &item.port_name == name);
            let active_session = sessions.get(name);
            let device_identity = match physical {
                Some(port) => usb_identity(port),
                None => active_session.and_then(|session| session.usb_identity.clone()),
            };
            let session = active_session.map(|session| session.view.lock().unwrap());
            let (status, error) = match session.as_ref().map(|view| &view.status) {
                Some(Status::Monitoring) => ("monitoring", None),
                Some(Status::Connecting) => ("connecting", None),
                Some(Status::Stopping) => ("stopping", None),
                Some(Status::Failed(error)) => ("failed", Some(error.as_str())),
                _ => ("idle", None),
            };
            json!({
                "id": name, "present": physical.is_some(), "mac": physical.and_then(mac_of),
                "deviceIdentity": device_identity,
                "status": status, "error": error, "baud": sessions.get(name).map(|session| session.baud).unwrap_or(115200),
                "openIssue": session.as_ref().and_then(|view| view.open_issue),
                "resetting": session.as_ref().is_some_and(|view| view.resetting),
                "resetMessage": session.as_ref().and_then(|view| view.reset_message.as_deref()),
                "lastRxAt": session.as_ref().and_then(|view| view.last_rx_at.as_deref()),
                "awaitingResetRx": session.as_ref().is_some_and(|view| view.awaiting_reset_rx),
                "canReconnect": sessions.get(name).is_some_and(|entry| entry.usb_identity.is_some()),
                "file": session.as_ref().and_then(|view| view.directory.as_ref()).map(|directory| directory.join("serial.jsonl")),
                "session": session.as_ref().and_then(|view| view.directory.as_ref()).and_then(|directory| directory.file_name()).map(|part| part.to_string_lossy()),
                "seq": session.as_ref().map(|view| view.seq).unwrap_or(0),
            })
        }).collect();
        let (job, flash_jobs) = {
            let jobs = self.flash_jobs.lock().unwrap();
            let latest = jobs.jobs.last_key_value().map(|(_, job)| job.clone());
            let mut seen = HashSet::new();
            let recent = jobs
                .jobs
                .values()
                .rev()
                .filter(|job| seen.insert(job["port"].as_str().unwrap()))
                .cloned()
                .collect::<Vec<_>>();
            (latest, recent)
        };
        Ok(json!({
            "devices": devices, "job": job.unwrap_or_else(|| json!({"phase": "idle"})), "flashJobs": flash_jobs,
            "root": self.root.lock().unwrap().clone(), "startup": self.startup_port,
            "firmwareFlashRecords": *self.flash_records.lock().unwrap(),
        }))
    }

    fn logs(&self, params: PortRequest) -> Value {
        let sessions = self.sessions.lock().unwrap();
        let Some(session) = sessions.get(&params.port) else {
            return json!({"lines": []});
        };
        let view = session.view.lock().unwrap();
        let id = view
            .directory
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|part| part.to_string_lossy())
            .unwrap_or_default();
        if params.cursor_only {
            return json!({ "session": id, "seq": view.seq, "time": agent::timestamp() });
        }
        let after = if id == params.session {
            params.after
        } else {
            0
        };
        let lines: Vec<_> = view.lines.iter().filter(|line| line.seq > after).collect();
        json!({ "session": id, "lines": lines })
    }

    fn session_log(&self, port: &str, expected_session: &str) -> io::Result<(PathBuf, u64)> {
        let sessions = self.sessions.lock().unwrap();
        let session = sessions
            .get(port)
            .ok_or_else(|| invalid("这台设备还没有日志会话"))?;
        let view = session.view.lock().unwrap();
        let directory = view
            .directory
            .as_ref()
            .filter(|path| {
                path.file_name().and_then(|name| name.to_str()) == Some(expected_session)
            })
            .ok_or_else(|| invalid("日志会话已变化，请重试"))?;
        Ok((directory.join("serial.jsonl"), view.seq))
    }

    fn search_logs(&self, params: LogSearchRequest) -> io::Result<Value> {
        let port = port_name(&params.port)?;
        let (path, latest) = self.session_log(&port, &params.session)?;
        let query = params.query.trim();
        if query.chars().count() > 256 {
            return Err(invalid("搜索内容不能超过 256 个字符"));
        }
        let through = params.through.unwrap_or(latest).min(latest);
        let file = fs::File::open(path)?;
        let page =
            crate::capture::search_log(&mut BufReader::new(file), query, params.offset, through)?;
        Ok(
            json!({"session": params.session, "through": through, "lines": page.lines, "next": page.next}),
        )
    }

    fn export_log_text(&self, params: PortRequest) -> io::Result<Value> {
        let port = port_name(&params.port)?;
        let (source, through) = self.session_log(&port, &params.session)?;
        let mut reader = BufReader::new(fs::File::open(source)?);
        let directory = self.downloads.lock().unwrap().clone();
        let name = format!("{}-{}.txt", port, params.session);
        let path = maintenance::save_validated_file(&directory, &name, |file| {
            {
                let mut output = BufWriter::new(&mut *file);
                let mut raw = Vec::new();
                while let Some(line) =
                    agent::read_log_record::<agent::LogLine>(&mut reader, &mut raw)?
                {
                    if line.seq > through {
                        break;
                    }
                    agent::write_log_text(&mut output, &line)?;
                    if line.seq == through {
                        break;
                    }
                }
                output.flush()?;
            }
            if file.metadata()?.len() == 0 {
                return Err(invalid("这个会话还没有可导出的文字日志"));
            }
            Ok(())
        })?;
        Ok(json!({"path": path}))
    }

    fn open_log_directory(&self, requested_port: &str) -> io::Result<()> {
        let session_directory = if requested_port.is_empty() {
            None
        } else {
            let port = port_name(requested_port)?;
            self.sessions
                .lock()
                .unwrap()
                .get(&port)
                .and_then(|session| session.view.lock().unwrap().directory.clone())
        };
        let directory = session_directory.unwrap_or_else(|| self.root.lock().unwrap().clone());
        crate::window::open_directory(&directory)
    }

    fn directory_settings(&self) -> Value {
        json!({ "logs": self.root.lock().unwrap().clone(), "downloads": self.downloads.lock().unwrap().clone() })
    }

    fn directory(&self, kind: &DirectoryKind) -> (&Mutex<PathBuf>, &'static str) {
        match kind {
            DirectoryKind::Logs => (&self.root, storage::LOG_CONFIG),
            DirectoryKind::Downloads => (&self.downloads, storage::DOWNLOAD_CONFIG),
        }
    }

    fn save_setting_directory(&self, params: DirectoryRequest) -> io::Result<Value> {
        let path = params.path.ok_or_else(|| invalid("请先选择文件夹"))?;
        let (target, config) = self.directory(&params.kind);
        let mut current = target.lock().unwrap();
        storage::save_directory(Some(&self.state_dir.join(config)), &path)?;
        *current = path;
        drop(current);
        Ok(self.directory_settings())
    }

    fn cleanup(&self, params: CleanupRequest, apply: bool) -> io::Result<Value> {
        let root = if params.reports {
            let reports = self.state_dir.join("flash-reports");
            storage::prepare_directory(&reports)?;
            reports
        } else {
            self.root.lock().unwrap().clone()
        };
        if apply && params.root.as_ref() != Some(&root) {
            return Err(invalid("日志位置已变更，请重新检查清理范围"));
        }
        let eligible = if params.reports {
            maintenance::old_flash_reports(&root, params.days)?
        } else {
            maintenance::old_sessions(&root, params.days)?
        };
        if !apply {
            let keys: Vec<_> = eligible.iter().map(|entry| &entry.key).collect();
            let bytes: u64 = eligible.iter().map(|entry| entry.bytes).sum();
            return Ok(json!({ "root": root, "entries": keys, "bytes": bytes }));
        }
        let requested: HashSet<_> = params.entries.into_iter().collect();
        let mut removed = 0;
        let mut failed = Vec::new();
        for entry in eligible
            .iter()
            .filter(|entry| requested.contains(&entry.key))
        {
            let result = if params.reports {
                maintenance::delete_flash_report(&root, entry)
            } else {
                maintenance::delete_history(&root, entry)
            };
            match result {
                Ok(()) => {
                    removed += 1;
                    if params.reports {
                        let mut jobs = self.flash_jobs.lock().unwrap();
                        let deleted = json!(entry.path);
                        for job in jobs
                            .jobs
                            .values_mut()
                            .filter(|job| job["report"] == deleted)
                        {
                            job["report"] = Value::Null;
                        }
                    }
                }
                Err(error) => failed.push(json!({ "name": entry.key, "error": error.to_string() })),
            }
        }
        Ok(
            json!({ "removed": removed, "skipped": requested.len() - removed - failed.len(), "failed": failed }),
        )
    }

    fn save_download(&self, request: DownloadRequest) -> io::Result<Value> {
        let directory = self.downloads.lock().unwrap().clone();
        let id = request.id;
        let metadata: Value = serde_json::from_slice(&Self::download(&id, "")?)?;
        let filename = maintenance::firmware_filename(
            metadata["name"].as_str().unwrap_or(""),
            metadata["originalName"].as_str().unwrap_or(""),
            &id,
        );
        let path = maintenance::save_artifact(
            &directory,
            &filename,
            &format!("/studio/api/firmwares/{id}/download"),
            metadata["size"].as_u64().filter(|size| *size > 0),
        )?;
        Ok(json!({ "path": path }))
    }

    fn image_dir(&self) -> io::Result<PathBuf> {
        let directory = self.state_dir.join("staging");
        storage::prepare_directory(&directory)?;
        Ok(directory)
    }

    fn stage_image(&self, suffix: &str, data: &[u8]) -> io::Result<String> {
        static NEXT_IMAGE: AtomicU64 = AtomicU64::new(0);
        if !matches!(suffix, "bin" | "zip") || data.is_empty() || data.len() > MAX_IMAGE {
            return Err(invalid("请选择非空的 BIN 或 ZIP，最大 50 MiB"));
        }
        let directory = self.image_dir()?;
        let id = format!(
            "image-{}-{}-{}.{suffix}",
            Local::now().format("%Y%m%d-%H%M%S-%9f"),
            std::process::id(),
            NEXT_IMAGE.fetch_add(1, Ordering::Relaxed)
        );
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(directory.join(&id))?
            .write_all(data)?;
        Ok(id)
    }

    pub fn picked_image(&self, selection: io::Result<Option<PathBuf>>) -> Response<Vec<u8>> {
        use std::io::Read;

        let result = (|| -> io::Result<Value> {
            let Some(path) = selection? else {
                return Ok(json!({ "cancelled": true }));
            };
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("固件");
            let suffix = path
                .extension()
                .and_then(|value| value.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let mut data = Vec::new();
            let file = fs::File::open(&path)?;
            let modified_at = file
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok()
                .map(|time| chrono::DateTime::<Local>::from(time).to_rfc3339());
            file.take(MAX_IMAGE as u64 + 1).read_to_end(&mut data)?;
            Ok(
                json!({ "name": name, "size": data.len(), "modifiedAt": modified_at, "image": self.stage_image(&suffix, &data)? }),
            )
        })();
        match result {
            Ok(data) => json_response(200, data),
            Err(error) => json_response(400, json!({ "error": error.to_string() })),
        }
    }

    fn staged_image(&self, id: &str) -> io::Result<(PathBuf, u64)> {
        if !id.starts_with("image-")
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b))
            || !matches!(id.rsplit('.').next(), Some("bin" | "zip"))
        {
            return Err(invalid("请选择有效的本地固件"));
        }
        let file = self.image_dir()?.join(id);
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_IMAGE as u64 {
            return Err(invalid("本地固件无效"));
        }
        Ok((file, metadata.len()))
    }

    fn staged_parts(&self, parts: &[FlashPart]) -> io::Result<Vec<Value>> {
        if !(2..=64).contains(&parts.len()) {
            return Err(invalid("请添加 2 到 64 个 BIN 分段"));
        }
        let mut files = Vec::with_capacity(parts.len());
        for part in parts {
            let address = parse_offset(&part.offset)?;
            let (path, size) = self.staged_image(&part.image)?;
            if path.extension().and_then(|value| value.to_str()) != Some("bin") {
                return Err(invalid("手动分段只接受 BIN 文件"));
            }
            files.push((u64::from(address), path, size));
        }
        files.sort_by_key(|(address, _, _)| *address);
        let mut end = 0;
        let mut total = 0;
        for (address, _, size) in &files {
            if *address < end {
                return Err(invalid("固件分段的擦除范围重叠"));
            }
            end = *address + size.div_ceil(4096) * 4096;
            total += size;
            if end > 1 << 32 || total > MAX_IMAGE as u64 {
                return Err(invalid("分段地址超出范围，或总大小超过 50 MiB"));
            }
        }
        Ok(files
            .into_iter()
            .map(|(address, path, size)| json!({"offset": address, "image": path, "size": size}))
            .collect())
    }

    fn update_job(&self, id: u64, update: impl FnOnce(&mut Value)) {
        let mut jobs = self.flash_jobs.lock().unwrap();
        update(jobs.jobs.get_mut(&id).expect("registered flash job"));
    }

    fn job_update(&self, id: u64, phase: &str, message: String) {
        self.update_job(id, |job| {
            job["phase"] = json!(phase);
            job["message"] = json!(message);
            if let Some((_, percent)) = message.rsplit_once('(') {
                if let Some(percent) = percent.strip_suffix("%)") {
                    if let Ok(value) = percent.trim().parse::<u8>() {
                        job["progress"] = json!(value.min(100));
                    }
                }
            }
        });
    }

    fn start_flash(&self, mut params: FlashRequest) -> io::Result<Value> {
        params.port = port_name(&params.port)?;
        params.mac = params.mac.to_ascii_uppercase();
        if !matches_mac(&params.port, &params.mac)? {
            return Err(invalid("当前串口无法确认 Base MAC"));
        }
        let python = python()?;
        let id = {
            // Reserve the port in the same lock order as a serial control request.
            let _sessions = self.sessions.lock().unwrap();
            let mut jobs = self.flash_jobs.lock().unwrap();
            if self.installing_update() {
                return Err(invalid("正在安装更新，请重启后再烧录"));
            }
            jobs.reserve(&params)?
        };
        let worker = self.clone();
        let spawned = thread::Builder::new().spawn(move || {
            let port = params.port.clone();
            let firmware = params.firmware.clone();
            let result = worker.flash(id, params, &python);
            let verified_at = worker.flash_jobs.lock().unwrap().jobs[&id]["verifiedAt"]
                .as_str()
                .map(str::to_owned);
            let counted = record_verified_firmware(
                &worker.state_dir.join(FLASH_COUNTS_FILE),
                &mut worker.flash_records.lock().unwrap(),
                &firmware,
                &port,
                verified_at.as_deref(),
            );
            if let Err(error) = counted {
                worker.update_job(id, |job| {
                    job["flashCountWarning"] = json!(format!("烧录次数未保存：{error}"));
                });
            }
            match result {
                Ok(()) => worker.job_update(
                    id,
                    "complete",
                    format!("烧录和校验已完成，已恢复 {port} 监控"),
                ),
                Err(error) => worker.job_update(id, "failed", error.to_string()),
            }
        });
        if let Err(error) = spawned {
            self.job_update(id, "failed", format!("未能启动烧录任务：{error}"));
            return Err(error);
        }
        Ok(json!({ "id": id }))
    }

    fn agent_grant(&self, input: Value) -> io::Result<Value> {
        let mut grant = self.agent_grant.lock().unwrap();
        let port = port_name(input["port"].as_str().unwrap_or_default())?;
        if input["revoke"] == true {
            grant.targets.remove(&port);
            grant.revoked_ports.insert(port);
        } else if input["automatic"] != true || !grant.revoked_ports.contains(&port) {
            let identity: AgentTarget = serde_json::from_value(input)?;
            let mac = identity.mac.to_ascii_uppercase();
            if !matches_mac(&port, &mac)? {
                return Err(invalid("目标设备身份已变化，未授权"));
            }
            grant.targets.insert(port, mac);
        }
        Ok(grant.reply())
    }

    pub fn agent_call(&self, request: Value) -> io::Result<Value> {
        let args = request["arguments"].clone();
        match request["tool"].as_str() {
            Some("devices_list") => {
                let mut state = self.state()?;
                let grant = self.agent_grant.lock().unwrap();
                state["authorized_target"] = json!(grant.legacy_target());
                state["authorized_targets"] = json!(grant.targets);
                Ok(state)
            }
            Some("firmware_import") => {
                let path: PathBuf = serde_json::from_value(args["path"].clone())?;
                if !path.is_absolute() {
                    return Err(invalid("请填写本机固件绝对路径"));
                }
                let suffix = path
                    .extension()
                    .and_then(|part| part.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if !matches!(suffix.as_str(), "zip" | "bin") {
                    return Err(invalid("固件格式必须为 BIN 或 ZIP"));
                }
                let file = fs::File::open(&path)?;
                if !file.metadata()?.is_file() {
                    return Err(invalid("路径须指向实际固件文件"));
                }
                let mut data = Vec::new();
                file.take(MAX_IMAGE as u64 + 1).read_to_end(&mut data)?;
                Ok(json!({
                    "image": self.stage_image(&suffix, &data)?,
                    "size": data.len(),
                    "name": path.file_name().map(|part| part.to_string_lossy()),
                }))
            }
            Some("flash_start") => {
                let params: FlashRequest = serde_json::from_value(args)?;
                if !params.firmware.is_empty()
                    || (params.image.is_empty() && params.parts.is_empty())
                {
                    return Err(invalid("请先导入本机固件"));
                }
                let grant = self.agent_grant.lock().unwrap();
                let port = port_name(&params.port)?;
                let authorized = grant
                    .targets
                    .get(&port)
                    .is_some_and(|mac| mac.eq_ignore_ascii_case(&params.mac));
                if !authorized {
                    return Err(invalid("请先在桌面端为这台设备授权 Agent 烧录"));
                }
                self.start_flash(params)
            }
            Some("flash_status") => {
                let jobs = self.flash_jobs.lock().unwrap();
                args["id"]
                    .as_u64()
                    .and_then(|id| jobs.jobs.get(&id))
                    .cloned()
                    .ok_or_else(|| invalid("本机没有该烧录任务"))
            }
            Some("logs_position") => {
                let port = port_name(args["port"].as_str().unwrap_or_default())?;
                let state = self.state()?;
                state["devices"]
                    .as_array()
                    .and_then(|devices| devices.iter().find(|device| device["id"] == port))
                    .cloned()
                    .ok_or_else(|| invalid("本机没有该串口"))
            }
            _ => Err(invalid("未知 Agent 工具")),
        }
    }

    fn run_flash_worker(
        &self,
        id: u64,
        port: &str,
        python: &Path,
        config: &Path,
        release_monitor: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let reports = self.state_dir.join("flash-reports");
        storage::prepare_directory(&reports)?;
        let report_path = reports.join(format!(
            "{}-{}.log",
            port,
            Local::now().format("%Y%m%d-%H%M%S-%9f")
        ));
        let mut report = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ)
            .open(&report_path)?;
        self.update_job(id, |job| job["report"] = json!(report_path));
        let mut child = Command::new(python)
            .args(["-u", "-X", "utf8", "-c", include_str!("flash_worker.py")])
            .arg(config)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(0x08000000)
            .spawn()?;
        let mut stdin = child.stdin.take();
        let mut release_monitor = Some(release_monitor);
        let mut gate_error = None;
        let mut allowed = false;
        let mut stderr = child.stderr.take().unwrap();
        let errors = thread::spawn(move || {
            let mut content = Vec::new();
            let _ = stderr.read_to_end(&mut content);
            content
        });
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut bytes = Vec::new();
        let mut completed = false;
        let mut last = String::new();
        let mut report_error = None;
        loop {
            bytes.clear();
            match stdout.read_until(b'\n', &mut bytes) {
                Ok(0) => break,
                Ok(_) => {}
                Err(error) => {
                    report_error = Some(error);
                    break;
                }
            }
            let line = String::from_utf8_lossy(&bytes);
            if line.trim() == "JIMI_PREFLIGHT_READY" {
                let opened = (|| {
                    let release = release_monitor
                        .take()
                        .ok_or_else(|| invalid("收到重复的烧录预检信号"))?;
                    let mut ready = stdin.take().ok_or_else(|| invalid("烧录控制通道已关闭"))?;
                    release()?;
                    ready.write_all(b"WRITE\n")
                })();
                match opened {
                    Ok(()) => allowed = true,
                    Err(error) => {
                        gate_error = Some(error);
                        drop(stdin.take());
                    }
                }
                continue;
            }
            if let Err(error) = report.write_all(&bytes) {
                report_error = Some(error);
            }
            for part in line
                .split(['\r', '\n'])
                .map(str::trim)
                .filter(|line| !line.is_empty())
            {
                if allowed && part == "Flash 校验通过" {
                    self.update_job(id, |job| {
                        if job["verified"] != true {
                            job["verified"] = json!(true);
                            job["verifiedAt"] = json!(agent::timestamp());
                        }
                    });
                }
                completed |= part == "校验通过，设备已复位";
                if part.starts_with("正在校验 Flash · ") {
                    self.job_update(id, "verify", part.into());
                } else if part.starts_with("正在")
                    || part.starts_with("开始")
                    || part.starts_with("已核对")
                    || part.starts_with("Writing at")
                {
                    self.job_update(id, if allowed { "writing" } else { "prepare" }, part.into());
                }
                last = part.into();
            }
        }
        drop(stdin);
        drop(stdout);
        let exit = child.wait()?;
        let errors = errors.join().unwrap_or_default();
        if let Err(error) = report.write_all(&errors) {
            report_error = Some(error);
        }
        if let Some(error) = gate_error {
            let _ = writeln!(report, "烧录停止：{error}");
            return Err(error);
        }
        if !exit.success() {
            let stderr = String::from_utf8_lossy(&errors);
            return Err(invalid(if last.starts_with("烧录停止") {
                last
            } else {
                stderr
                    .lines()
                    .rev()
                    .find(|line| !line.trim().is_empty())
                    .unwrap_or(if last.is_empty() {
                        "烧录进程失败"
                    } else {
                        &last
                    })
                    .to_owned()
            }));
        }
        if !allowed || !completed {
            return Err(invalid("烧录结果缺少读回验证"));
        }
        if let Some(error) = report_error {
            self.update_job(id, |job| job["report_warning"] = json!(error.to_string()));
        }
        Ok(())
    }

    fn restore_monitor(&self, port: &str, mac: &str, restoring_flash: bool) -> io::Result<String> {
        for _ in 0..24 {
            thread::sleep(Duration::from_millis(125));
            if matches_mac(port, mac)? {
                self.connect(port, None, restoring_flash)?;
                for _ in 0..20 {
                    thread::sleep(Duration::from_millis(100));
                    let sessions = self.sessions.lock().unwrap();
                    if let Some(session) = sessions.get(port) {
                        let view = session.view.lock().unwrap();
                        if view.status == Status::Monitoring {
                            if let Some(id) = view.directory.as_deref().and_then(Path::file_name) {
                                return Ok(id.to_string_lossy().into_owned());
                            }
                        }
                    }
                }
                break;
            }
        }
        Err(invalid("没有恢复原设备的串口监控"))
    }

    fn download(id: &str, suffix: &str) -> io::Result<Vec<u8>> {
        if id.is_empty()
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
        {
            return Err(invalid("无效固件 ID"));
        }
        let request = Request::builder()
            .uri(format!("/studio/api/firmwares/{id}{suffix}"))
            .body(Vec::new())
            .unwrap();
        let response = studio_http::api(request);
        if !response.status().is_success() {
            return Err(invalid(format!("固件服务 HTTP {}", response.status())));
        }
        Ok(response.into_body())
    }

    fn flash(&self, id: u64, params: FlashRequest, python: &Path) -> io::Result<()> {
        let port = &params.port;
        let (image, offset, mode, sha, parts) = if !params.parts.is_empty() {
            if !params.image.is_empty() || !params.firmware.is_empty() {
                return Err(invalid("一次烧录只能选择一种固件来源"));
            }
            (
                None,
                String::new(),
                String::new(),
                String::new(),
                self.staged_parts(&params.parts)?,
            )
        } else if params.firmware.is_empty() {
            let (file, _) = self.staged_image(&params.image)?;
            (
                Some(file),
                params.offset,
                String::new(),
                String::new(),
                Vec::new(),
            )
        } else {
            let metadata: Value = serde_json::from_slice(&Self::download(&params.firmware, "")?)?;
            let sha = metadata["sha256"]
                .as_str()
                .ok_or_else(|| invalid("云固件缺少 SHA-256"))?;
            if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid("云固件 SHA-256 格式有误"));
            }
            let mode = metadata["mode"].as_str().unwrap_or("");
            let offset = metadata["offset"].as_str().unwrap_or("0x0");
            let suffix = if mode == "多段"
                || metadata["originalName"]
                    .as_str()
                    .is_some_and(|name| name.to_ascii_lowercase().ends_with(".zip"))
            {
                "zip"
            } else {
                "bin"
            };
            let bytes = Self::download(&params.firmware, "/download")?;
            (
                Some(self.image_dir()?.join(self.stage_image(suffix, &bytes)?)),
                offset.to_string(),
                mode.to_string(),
                sha.to_string(),
                Vec::new(),
            )
        };
        if image
            .as_ref()
            .and_then(|file| file.extension())
            .and_then(|value| value.to_str())
            == Some("bin")
        {
            parse_offset(&offset)?;
        }
        if !matches_mac(port, &params.mac)? {
            return Err(invalid("串口身份已变化，未写入"));
        }
        let config = self.image_dir()?.join(format!(
            "job-{}-{}-{id}.json",
            Local::now().format("%Y%m%d-%H%M%S-%9f"),
            std::process::id(),
        ));
        fs::write(
            &config,
            serde_json::to_vec(&json!({
                "port": port, "mac": params.mac, "image": image, "offset": offset, "mode": mode, "sha256": sha, "parts": parts,
            }))?,
        )?;
        let mut was_monitoring = false;
        let result = self.run_flash_worker(id, port, python, &config, || {
            if !matches_mac(port, &params.mac)? {
                return Err(invalid("预检期间串口身份已变化，未写入"));
            }
            let previous_session = self.sessions.lock().unwrap().remove(port);
            was_monitoring = previous_session
                .as_ref()
                .is_some_and(|session| session.view.lock().unwrap().status == Status::Monitoring);
            drop(previous_session);
            self.update_job(id, |job| job["monitorReleased"] = json!(was_monitoring));
            self.job_update(id, "writing", "正在读取目标 Base MAC".into());
            Ok(())
        });
        let _ = fs::remove_file(&config);
        if result.is_ok() || was_monitoring {
            self.job_update(id, "restore", "正在尝试恢复同一设备的串口监控".into());
            match self.restore_monitor(port, &params.mac, true) {
                Ok(session) => self.update_job(id, |job| job["session"] = json!(session)),
                Err(error) if result.is_ok() => {
                    return Err(invalid(format!(
                        "写入和校验已完成，但{error}。可单独恢复监控。"
                    )))
                }
                Err(_) => {}
            }
        }
        result
    }

    pub fn handle(&self, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
        let result: io::Result<Value> = (|| match (request.method().as_str(), request.uri().path())
        {
            ("GET", "/desktop/state") => self.state(),
            (method, path) if path == "/desktop/mirror" || path.starts_with("/desktop/mirror/") => {
                self.mirror
                    .lock()
                    .unwrap()
                    .handle(&self.state_dir, method, path, request.body())
            }
            ("GET", "/desktop/update") => crate::update::check(),
            ("POST", "/desktop/update/download") => {
                let input: Value = serde_json::from_slice(request.body())?;
                self.download_update(input["tag"].as_str().unwrap_or_default())
            }
            ("GET", "/desktop/settings") => Ok(self.directory_settings()),
            ("POST", "/desktop/settings") => {
                self.save_setting_directory(serde_json::from_slice(request.body())?)
            }
            ("POST", "/desktop/open-directory") => {
                let params: DirectoryRequest = serde_json::from_slice(request.body())?;
                let path = self.directory(&params.kind).0.lock().unwrap().clone();
                storage::prepare_directory(&path)?;
                crate::window::open_directory(&path)?;
                Ok(json!({ "ok": true }))
            }
            ("POST", "/desktop/cleanup-preview" | "/desktop/cleanup-logs") => self.cleanup(
                serde_json::from_slice(request.body())?,
                request.uri().path() == "/desktop/cleanup-logs",
            ),
            ("POST", "/desktop/download") => {
                self.save_download(serde_json::from_slice(request.body())?)
            }
            ("POST", "/desktop/logs") => Ok(self.logs(serde_json::from_slice(request.body())?)),
            ("POST", "/desktop/search-logs") => {
                self.search_logs(serde_json::from_slice(request.body())?)
            }
            ("POST", "/desktop/export-log-text") => {
                self.export_log_text(serde_json::from_slice(request.body())?)
            }
            ("POST", "/desktop/send") => self.send_serial(serde_json::from_slice(request.body())?),
            ("POST", "/desktop/open-log-directory") => {
                let params: PortRequest = serde_json::from_slice(request.body())?;
                self.open_log_directory(&params.port)?;
                Ok(json!({ "ok": true }))
            }
            ("POST", "/desktop/flash") => self.start_flash(serde_json::from_slice(request.body())?),
            ("POST", "/desktop/restore-monitor") => {
                let identity: AgentTarget = serde_json::from_slice(request.body())?;
                let port = port_name(&identity.port)?;
                self.check_port_flash_reservation(&port)?;
                let session =
                    self.restore_monitor(&port, &identity.mac.to_ascii_uppercase(), false)?;
                Ok(json!({"session":session}))
            }
            ("GET", "/desktop/agent-grant") => Ok(self.agent_grant.lock().unwrap().reply()),
            ("POST", "/desktop/agent-grant") => {
                self.agent_grant(serde_json::from_slice(request.body())?)
            }
            ("POST", "/desktop/flash-reports") => {
                let params: Value = serde_json::from_slice(request.body())?;
                if let Some(id) = params["id"].as_u64() {
                    let report = self
                        .flash_jobs
                        .lock()
                        .unwrap()
                        .jobs
                        .get(&id)
                        .and_then(|job| job["report"].as_str())
                        .map(PathBuf::from)
                        .ok_or_else(|| invalid("该烧录任务没有可用的报告文件"))?;
                    crate::window::select_file(&report)?;
                } else {
                    let reports = self.state_dir.join("flash-reports");
                    storage::prepare_directory(&reports)?;
                    crate::window::open_directory(&reports)?;
                }
                Ok(json!({"ok":true}))
            }
            ("POST", "/desktop/stage") => {
                let suffix = request
                    .headers()
                    .get("X-Image-Suffix")
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or("");
                Ok(json!({ "image": self.stage_image(suffix, request.body())? }))
            }
            ("POST", "/desktop/reconnect") => {
                let params: PortRequest = serde_json::from_slice(request.body())?;
                self.reconnect(&port_name(&params.port)?, &params.session)?;
                Ok(json!({"ok": true}))
            }
            ("POST", "/desktop/connect" | "/desktop/disconnect" | "/desktop/reset") => {
                let params: PortRequest = serde_json::from_slice(request.body())?;
                let port = port_name(&params.port)?;
                if request.uri().path() == "/desktop/connect" {
                    self.connect(&port, params.baud, false)?;
                } else {
                    let sessions = self.sessions.lock().unwrap();
                    self.check_port_flash_reservation(&port)?;
                    let session = sessions.get(&port).ok_or_else(|| invalid("串口尚未连接"))?;
                    if request.uri().path() == "/desktop/reset" {
                        session.reset()?;
                    } else {
                        session.stop();
                    }
                }
                Ok(json!({"ok": true}))
            }
            _ => Err(invalid("未知桌面接口")),
        })();
        match result {
            Ok(data) => json_response(200, data),
            Err(error) => json_response(400, json!({ "error": error.to_string() })),
        }
    }
}
