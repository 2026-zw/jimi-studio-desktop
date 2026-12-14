use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{self, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use chrono::Local;
use serde::{Deserialize, Serialize};

use jimi_serial_prototype::{agent, storage::prepare_directory};

const MAX_LINES: usize = 400;
const MAX_VIEW_BYTES: usize = 128 * 1024;
const MAX_RECORD_BYTES: usize = 64 * 1024;

#[derive(Serialize)]
struct Entry<'a> {
    port: &'a str,
    seq: u64,
    time: String,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    direction: Option<&'static str>,
}

enum Control {
    Reset,
    Send(Vec<u8>, String, SyncSender<io::Result<()>>),
}

#[derive(Clone, Deserialize, Serialize)]
pub struct LogLine {
    pub seq: u64,
    pub time: String,
    pub text: String,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Status {
    Connecting,
    Monitoring,
    Stopping,
    Stopped,
    Failed(String),
}

impl Status {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Connecting | Self::Monitoring | Self::Stopping)
    }
}

pub struct View {
    pub status: Status,
    pub open_issue: Option<&'static str>,
    pub directory: Option<PathBuf>,
    pub seq: u64,
    pub lines: VecDeque<LogLine>,
    bytes: usize,
    pub resetting: bool,
    pub reset_message: Option<String>,
    pub last_rx_at: Option<String>,
    pub awaiting_reset_rx: bool,
    last_reset: Option<Instant>,
}

fn run_reset(
    mut signal: impl FnMut(bool, bool) -> io::Result<()>,
    hold: impl FnOnce(),
) -> io::Result<()> {
    let asserted = signal(false, false).and_then(|()| signal(true, false));
    if asserted.is_ok() {
        hold();
    }
    let released = signal(false, false);
    asserted.and(released)
}

pub struct Session {
    pub baud: u32,
    pub usb_identity: Option<(u16, u16, String)>,
    pub view: Arc<Mutex<View>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    commands: SyncSender<Control>,
}

fn display_text(text: &str) -> String {
    let mut output = String::new();
    let mut chars = text.trim_end_matches(['\r', '\n']).chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for code in chars.by_ref() {
                if ('@'..='~').contains(&code) {
                    break;
                }
            }
        } else if ch == '\t' || !ch.is_control() {
            output.push(ch);
        }
    }
    output
}

#[derive(Serialize)]
pub struct LogSearchPage {
    pub lines: Vec<LogLine>,
    pub next: Option<u64>,
}

pub fn search_log(
    reader: &mut BufReader<impl Read + Seek>,
    term: &str,
    offset: u64,
    through: u64,
) -> io::Result<LogSearchPage> {
    const PAGE_ROWS: usize = 100;
    const PAGE_BYTES: usize = 256 * 1024;

    // Pagination resumes at the start of a complete JSONL record.
    if offset != 0 {
        reader.seek(SeekFrom::Start(offset - 1))?;
        let mut separator = [0];
        reader.read_exact(&mut separator)?;
        if separator != [b'\n'] {
            return Err(io::Error::other("日志位置已失效，请从头搜索"));
        }
    }
    let mut offset = offset;
    let mut lines = Vec::new();
    let mut bytes = 0;
    let mut raw = Vec::new();
    let term = term.to_lowercase();
    let exact_seq = term.strip_prefix('#').and_then(|seq| seq.parse().ok());
    while let Some(mut line) = agent::read_log_record::<LogLine>(reader, &mut raw)? {
        if line.seq > through {
            break;
        }
        line.text = display_text(&line.text);
        if term.is_empty()
            || exact_seq == Some(line.seq)
            || line.seq.to_string().contains(&term)
            || line.time.to_lowercase().contains(&term)
            || line.text.to_lowercase().contains(&term)
        {
            if lines.len() == PAGE_ROWS || (!lines.is_empty() && bytes + raw.len() > PAGE_BYTES) {
                return Ok(LogSearchPage {
                    lines,
                    next: Some(offset),
                });
            }
            bytes += raw.len();
            lines.push(line);
        }
        offset += raw.len() as u64;
    }
    Ok(LogSearchPage { lines, next: None })
}

fn record(
    port: &str,
    seq: u64,
    bytes: &[u8],
    file: &mut (impl Write + ?Sized),
    view: &Mutex<View>,
    direction: Option<&'static str>,
) -> io::Result<()> {
    let entry = Entry {
        port,
        seq,
        time: agent::timestamp(),
        text: String::from_utf8_lossy(bytes).into_owned(),
        direction,
    };
    let mut json = serde_json::to_vec(&entry)?;
    json.push(b'\n');
    file.write_all(&json)?;
    let text = display_text(&entry.text);

    let mut view = view.lock().unwrap();
    view.seq = seq;
    view.bytes += text.len();
    view.lines.push_back(LogLine {
        seq,
        time: entry.time,
        text,
    });
    while view.lines.len() > MAX_LINES || view.bytes > MAX_VIEW_BYTES {
        view.bytes -= view
            .lines
            .pop_front()
            .expect("nonempty log cache")
            .text
            .len();
    }
    Ok(())
}

fn capture<R: Read>(
    port_name: &str,
    port: &mut R,
    file: &mut impl Write,
    view: &Mutex<View>,
    stop: &AtomicBool,
    mut control: impl FnMut(&mut R, &mut dyn Write, &mut u64) -> io::Result<()>,
) -> io::Result<()> {
    let mut pending = Vec::new();
    let mut bytes = [0; 4096];
    let mut seq = 0;
    let end = loop {
        if stop.load(Ordering::Relaxed) {
            break Ok(());
        }
        control(port, file, &mut seq)?;
        match port.read(&mut bytes) {
            Ok(0) => break Ok(()),
            Ok(count) => {
                {
                    let mut view = view.lock().unwrap();
                    view.last_rx_at = Some(agent::timestamp());
                    if view.awaiting_reset_rx {
                        view.awaiting_reset_rx = false;
                        view.reset_message =
                            Some(format!("复位信号已发送，{port_name} 已收到串口数据"));
                    }
                }
                for &byte in &bytes[..count] {
                    pending.push(byte);
                    if byte == b'\n' || pending.len() >= MAX_RECORD_BYTES {
                        seq += 1;
                        record(port_name, seq, &pending, file, view, None)?;
                        pending.clear();
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::TimedOut => {}
            Err(error) => break Err(error),
        }
    };
    if !pending.is_empty() {
        record(port_name, seq + 1, &pending, file, view, None)?;
    }
    end
}

fn session_file(root: PathBuf, port: &str) -> io::Result<(PathBuf, File)> {
    let port_dir = root.join(port);
    prepare_directory(&port_dir)?;
    let start = Local::now().format("%Y%m%d-%H%M%S").to_string();
    create_session_file(&port_dir, &start)
}

fn create_session_file(port_dir: &Path, start: &str) -> io::Result<(PathBuf, File)> {
    for suffix in 0..100 {
        let directory = if suffix == 0 {
            port_dir.join(start)
        } else {
            port_dir.join(format!("{start}-{suffix:02}"))
        };
        match fs::create_dir(&directory) {
            Ok(()) => {
                let file = OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(directory.join("serial.jsonl"))?;
                return Ok((directory, file));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("无法创建唯一日志会话"))
}

impl Session {
    pub fn start(
        port: String,
        baud: u32,
        root: PathBuf,
        usb_identity: Option<(u16, u16, String)>,
    ) -> io::Result<Self> {
        let view = Arc::new(Mutex::new(View {
            status: Status::Connecting,
            open_issue: None,
            directory: None,
            seq: 0,
            lines: VecDeque::new(),
            bytes: 0,
            resetting: false,
            reset_message: None,
            last_rx_at: None,
            awaiting_reset_rx: false,
            last_reset: None,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (commands, incoming) = mpsc::sync_channel(1);
        let worker_view = Arc::clone(&view);
        let worker_stop = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name(format!("serial-{port}"))
            .spawn(move || {
                let result = (|| -> io::Result<()> {
                    let mut device = serialport::new(&port, baud)
                        .timeout(Duration::from_millis(200))
                        .preserve_dtr_on_open()
                        .open()
                        .map_err(|error| {
                            let in_use =
                                agent::sessions(&root, Some(&port)).is_ok_and(|sessions| {
                                    sessions.iter().any(|entry| {
                                        entry.info.state == agent::SessionState::Monitoring
                                    })
                                });
                            worker_view.lock().unwrap().open_issue =
                                Some(if in_use { "studio_busy" } else { "open_failed" });
                            io::Error::other(format!("打开 {port} 失败：{error}"))
                        })?;
                    let (directory, mut file) = session_file(root, &port)?;
                    let (info, lease) = agent::begin(&directory, &port, baud)?;
                    {
                        let mut view = worker_view.lock().unwrap();
                        view.directory = Some(directory.clone());
                        if view.status != Status::Stopping {
                            view.status = Status::Monitoring;
                        }
                    }
                    let result = capture(
                        &port,
                        &mut device,
                        &mut file,
                        &worker_view,
                        &worker_stop,
                        |device, file, seq| {
                            if let Ok(command) = incoming.try_recv() {
                                match command {
                                    Control::Send(bytes, label, reply) => {
                                        let result = match device.write_all(&bytes) {
                                            Ok(()) => {
                                                *seq += 1;
                                                record(
                                                    &port,
                                                    *seq,
                                                    label.as_bytes(),
                                                    file,
                                                    &worker_view,
                                                    Some("tx"),
                                                )
                                                .map_err(|error| {
                                                    io::Error::other(format!(
                                                        "指令已发送，写入日志失败：{error}"
                                                    ))
                                                })
                                            }
                                            Err(error) => Err(io::Error::other(format!(
                                                "串口发送失败，设备可能已收到部分数据：{error}"
                                            ))),
                                        };
                                        let _ = reply.send(result);
                                    }
                                    Control::Reset => {
                                        let reset = run_reset(
                                            |rts, dtr| {
                                                device.write_request_to_send(rts)?;
                                                // Windows usbser.sys can wait for the DTR write before sending RTS.
                                                device.write_data_terminal_ready(dtr)?;
                                                Ok(())
                                            },
                                            || thread::sleep(Duration::from_millis(100)),
                                        );
                                        let mut view = worker_view.lock().unwrap();
                                        view.resetting = false;
                                        view.last_reset = Some(Instant::now());
                                        view.awaiting_reset_rx = reset.is_ok();
                                        view.reset_message = Some(match reset {
                                            Ok(()) => format!(
                                                "已向 {port} 发送复位信号，尚未收到串口数据"
                                            ),
                                            Err(error) => format!("{port} 复位失败：{error}"),
                                        });
                                    }
                                }
                            }
                            Ok(())
                        },
                    );
                    drop(device);
                    let saved = agent::finish(&directory, info, &result);
                    drop(lease);
                    result.and(saved)
                })();
                let mut view = worker_view.lock().unwrap();
                if view.resetting {
                    view.resetting = false;
                    view.reset_message = Some(format!("{port} 在复位前已断开"));
                }
                view.status = match result {
                    Ok(()) => Status::Stopped,
                    Err(error) => Status::Failed(error.to_string()),
                };
            })?;
        Ok(Self {
            baud,
            usb_identity,
            view,
            stop,
            worker: Some(worker),
            commands,
        })
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        let mut view = self.view.lock().unwrap();
        if view.status.is_active() {
            view.status = Status::Stopping;
        }
    }

    pub fn reset(&self) -> io::Result<()> {
        let mut view = self.view.lock().unwrap();
        if view.status != Status::Monitoring {
            return Err(io::Error::other("设备当前未在监听"));
        }
        if view.resetting
            || view
                .last_reset
                .is_some_and(|time| time.elapsed() < Duration::from_secs(1))
        {
            return Err(io::Error::other("复位已触发，请等待设备启动"));
        }
        self.commands
            .try_send(Control::Reset)
            .map_err(io::Error::other)?;
        view.resetting = true;
        view.reset_message = None;
        Ok(())
    }

    pub fn send(&self, bytes: Vec<u8>, label: String) -> io::Result<Receiver<io::Result<()>>> {
        if self.view.lock().unwrap().status != Status::Monitoring {
            return Err(io::Error::other("设备当前未在监听"));
        }
        let (reply, result) = mpsc::sync_channel(1);
        self.commands
            .try_send(Control::Send(bytes, label, reply))
            .map_err(|_| io::Error::other("串口正在处理指令，请稍后重试"))?;
        Ok(result)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_saved_rows_beyond_the_live_cache_and_resumes_at_the_next_match() {
        let mut jsonl = Vec::new();
        for seq in 1..=505 {
            let text = if seq % 4 == 1 { "Boot marker" } else { "Idle" };
            writeln!(jsonl, "{}", serde_json::json!({"seq": seq, "text": text, "time": "2026-12-13T09:30:00.000+08:00"})).unwrap();
        }
        jsonl.extend_from_slice(
            br#"{"seq":506,"text":"Boot marker","time":"2026-12-13T09:30:00.000+08:00"}"#,
        );
        let mut reader = BufReader::new(io::Cursor::new(&jsonl));
        let first = search_log(&mut reader, "boot MARKER", 0, 504).unwrap();
        assert_eq!(first.lines.len(), 100);
        assert_eq!(first.lines.first().unwrap().seq, 1);
        assert_eq!(first.lines.last().unwrap().seq, 397);
        let second = search_log(&mut reader, "boot marker", first.next.unwrap(), 504).unwrap();
        assert_eq!(second.lines.first().unwrap().seq, 401);
        assert_eq!(second.lines.last().unwrap().seq, 501);
        assert!(second.next.is_none());
        reader.rewind().unwrap();
        assert!(search_log(&mut reader, "#506", 0, 506)
            .unwrap()
            .lines
            .is_empty());
    }

    #[test]
    fn same_second_sessions_add_suffix_only_when_needed() {
        let root = jimi_serial_prototype::storage::settings_path()
            .unwrap()
            .with_file_name(format!("session-name-test-{}", std::process::id()));
        prepare_directory(&root).unwrap();
        let (first, first_log) = create_session_file(&root, "20261211-142707").unwrap();
        let (second, second_log) = create_session_file(&root, "20261211-142707").unwrap();
        assert_eq!(first.file_name().unwrap(), "20261211-142707");
        assert_eq!(second.file_name().unwrap(), "20261211-142707-01");
        drop((first_log, second_log));
        for folder in [first, second] {
            fs::remove_file(folder.join("serial.jsonl")).unwrap();
            fs::remove_dir(folder).unwrap();
        }
        fs::remove_dir(root).unwrap();
    }

    fn capture_fixture(port: &str, bytes: &[u8]) -> (Vec<u8>, Mutex<View>) {
        let view = Mutex::new(View {
            status: Status::Monitoring,
            open_issue: None,
            directory: None,
            seq: 0,
            lines: VecDeque::new(),
            bytes: 0,
            resetting: false,
            reset_message: None,
            last_rx_at: None,
            awaiting_reset_rx: true,
            last_reset: None,
        });
        let mut file = Vec::new();
        capture(
            port,
            &mut io::Cursor::new(bytes),
            &mut file,
            &view,
            &AtomicBool::new(false),
            |_, _, _| Ok(()),
        )
        .unwrap();
        (file, view)
    }

    #[test]
    fn captures_two_devices_independently_including_continuations_and_partial_lines() {
        thread::scope(|scope| {
            let left =
                scope.spawn(|| capture_fixture("COM41", b"\x1b[32mfirst\r\n detail\npartial"));
            let right = scope.spawn(|| capture_fixture("COM42", b"other\r\n"));
            let (left, view) = left.join().unwrap();
            let (right, _) = right.join().unwrap();
            let records: Vec<serde_json::Value> = String::from_utf8(left)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            assert_eq!(records.len(), 3);
            assert_eq!(records[0]["port"], "COM41");
            assert_eq!(records[0]["text"], "\x1b[32mfirst\r\n");
            assert_eq!(records[1]["text"], " detail\n");
            assert_eq!(records[2]["seq"], 3);
            assert_eq!(records[2]["text"], "partial");
            let view = view.lock().unwrap();
            assert!(view.lines[0].text.contains("first"));
            assert!(view.last_rx_at.is_some());
            assert!(!view.awaiting_reset_rx);
            let right: serde_json::Value = serde_json::from_slice(&right).unwrap();
            assert_eq!(right["port"], "COM42");
            assert_eq!(right["seq"], 1);
        });
    }

    #[test]
    fn no_input_does_not_confirm_a_reset_or_set_a_receive_time() {
        let (file, view) = capture_fixture("COM41", b"");
        assert!(file.is_empty());
        let view = view.lock().unwrap();
        assert!(view.last_rx_at.is_none());
        assert!(view.awaiting_reset_rx);
    }

    #[test]
    fn reset_asserts_rts_once_and_keeps_dtr_deasserted() {
        let mut signals = Vec::new();
        run_reset(
            |rts, dtr| {
                signals.push((rts, dtr));
                Ok(())
            },
            || {},
        )
        .unwrap();
        assert_eq!(signals, [(false, false), (true, false), (false, false)]);
    }

    #[test]
    fn reset_releases_rts_if_asserting_the_signal_fails() {
        let mut signals = Vec::new();
        let result = run_reset(
            |rts, dtr| {
                signals.push((rts, dtr));
                if rts {
                    return Err(io::Error::other("control line unavailable"));
                }
                Ok(())
            },
            || panic!("failed to assert"),
        );
        assert!(result.is_err());
        assert_eq!(signals.last(), Some(&(false, false)));
    }
}
