use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufRead, Seek, SeekFrom},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use chrono::Local;
use serde::{Deserialize, Serialize};

pub fn read_log_record<T: serde::de::DeserializeOwned>(
    reader: &mut (impl BufRead + Seek),
    line: &mut Vec<u8>,
) -> io::Result<Option<T>> {
    line.clear();
    reader.read_until(b'\n', line)?;
    if line.last() != Some(&b'\n') {
        reader.seek(SeekFrom::Current(-(line.len() as i64)))?;
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(line)?))
}

pub fn timestamp() -> String {
    Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false)
}

pub fn normalize_port(port: &str) -> Option<String> {
    let port = port.trim().to_ascii_uppercase();
    let number = port.strip_prefix("COM")?;
    if number.starts_with('0') || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    number.parse::<u32>().ok()?;
    Some(port)
}

#[derive(Serialize, Deserialize)]
pub struct SessionInfo {
    pub port: String,
    pub baud: u32,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub state: SessionState,
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Monitoring,
    Stopped,
    Failed,
    Interrupted,
}

pub fn begin(directory: &Path, port: &str, baud: u32) -> io::Result<(SessionInfo, File)> {
    let lock = OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(directory.join(".recording"))?;
    let info = SessionInfo {
        port: port.into(),
        baud,
        started_at: timestamp(),
        ended_at: None,
        state: SessionState::Monitoring,
        error: None,
    };
    save(directory, &info)?;
    Ok((info, lock))
}

pub fn finish(directory: &Path, mut info: SessionInfo, result: &io::Result<()>) -> io::Result<()> {
    info.ended_at = Some(timestamp());
    info.state = match result {
        Ok(()) => SessionState::Stopped,
        Err(error) => {
            info.error = Some(error.to_string());
            SessionState::Failed
        }
    };
    save(directory, &info)
}

fn save(directory: &Path, info: &SessionInfo) -> io::Result<()> {
    let temp = directory.join("session.json.tmp");
    fs::write(&temp, serde_json::to_vec(info)?)?;
    fs::rename(temp, directory.join("session.json"))
}

#[derive(Serialize)]
pub struct SessionDetails {
    pub session_id: String,
    pub log_file: PathBuf,
    #[serde(flatten)]
    pub info: SessionInfo,
}

pub fn sessions(root: &Path, selected: Option<&str>) -> io::Result<Vec<SessionDetails>> {
    let ports = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut result = Vec::new();
    for port in ports {
        let port = port?;
        if !port.file_type()?.is_dir() {
            continue;
        }
        let Some(name) = normalize_port(&port.file_name().to_string_lossy()) else {
            continue;
        };
        if selected.is_some_and(|selected| selected != name) {
            continue;
        }
        for session in fs::read_dir(port.path())? {
            let session = session?;
            if !session.file_type()?.is_dir() {
                continue;
            }
            let directory = session.path();
            let data = match fs::read(directory.join("session.json")) {
                Ok(data) => data,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            let mut info: SessionInfo = serde_json::from_slice(&data)?;
            if info.state == SessionState::Monitoring {
                // A stale marker after a crash is readable because the OS released the handle.
                let locked = File::open(directory.join(".recording"))
                    .err()
                    .is_some_and(|error| error.raw_os_error() == Some(32));
                if !locked {
                    info = serde_json::from_slice(&fs::read(directory.join("session.json"))?)?;
                    if info.state == SessionState::Monitoring {
                        info.state = SessionState::Interrupted;
                    }
                }
            }
            result.push(SessionDetails {
                session_id: session.file_name().to_string_lossy().into_owned(),
                log_file: directory.join("serial.jsonl"),
                info,
            });
        }
    }
    result.sort_by(|a, b| b.session_id.cmp(&a.session_id));
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_active_stopped_and_interrupted_sessions_without_opening_ports() {
        let state = crate::storage::settings_path().expect("project on non-C drive");
        let root = state.with_file_name(format!("agent-test-{}", std::process::id()));
        let first = root.join("COM41").join("a");
        let second = root.join("COM42").join("b");
        crate::storage::prepare_directory(&first).unwrap();
        crate::storage::prepare_directory(&second).unwrap();
        let (first_info, first_lock) = begin(&first, "COM41", 115200).unwrap();
        let (_, second_lock) = begin(&second, "COM42", 921600).unwrap();
        let live = sessions(&root, Some("COM41")).unwrap();
        assert_eq!(live.len(), 1);
        assert!(live[0].info.state == SessionState::Monitoring);
        assert_eq!(live[0].info.baud, 115200);
        assert_eq!(live[0].log_file, first.join("serial.jsonl"));
        drop(second_lock);
        finish(&first, first_info, &Ok(())).unwrap();
        drop(first_lock);
        let ended = sessions(&root, None).unwrap();
        assert!(ended[0].info.state == SessionState::Interrupted);
        assert!(ended[1].info.state == SessionState::Stopped);
        for directory in [first, second] {
            fs::remove_file(directory.join("session.json")).unwrap();
            fs::remove_file(directory.join(".recording")).unwrap();
            fs::remove_dir(&directory).unwrap();
            fs::remove_dir(directory.parent().unwrap()).unwrap();
        }
        fs::remove_dir(&root).unwrap();
    }
}
