use std::{
    fs, io,
    io::{Read, Seek, SeekFrom},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use jimi_serial_prototype::{agent, storage};
use serde::Serialize;
use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, FILE_ATTRIBUTE_REPARSE_POINT};

use crate::{studio_http, window::wide};

pub fn save_artifact(
    directory: &Path,
    name: &str,
    route: &str,
    expected_size: Option<u64>,
) -> io::Result<PathBuf> {
    save_validated_file(directory, name, |file| {
        studio_http::save_download(route, file)?;
        let actual_size = file.metadata()?.len();
        if actual_size == 0 || expected_size.is_some_and(|expected| actual_size != expected) {
            return Err(io::Error::other("下载内容不完整"));
        }
        if name.ends_with(".zip") {
            let mut signature = [0; 4];
            file.seek(SeekFrom::Start(0))?;
            file.read_exact(&mut signature)?;
            if signature != *b"PK\x03\x04" {
                return Err(io::Error::other("服务器返回的文件不是 ZIP"));
            }
        }
        Ok(())
    })
}

pub fn save_validated_file(
    directory: &Path,
    name: &str,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> io::Result<PathBuf> {
    storage::prepare_directory(directory)?;
    let temporary = directory.join(format!(
        ".jimi-download-{}-{}.part",
        std::process::id(),
        chrono::Local::now().format("%Y%m%d%H%M%S%9f")
    ));
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let download = write(&mut file).and_then(|()| file.sync_all());
    drop(file);
    let result = download.and_then(|()| install_download(&temporary, directory, name));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn install_download(temporary: &Path, directory: &Path, name: &str) -> io::Result<PathBuf> {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, "bin"));
    for index in 0..100 {
        let candidate = if index == 0 {
            name.to_owned()
        } else {
            format!("{stem} ({index}).{extension}")
        };
        let destination = directory.join(candidate);
        if unsafe { MoveFileExW(wide(temporary).as_ptr(), wide(&destination).as_ptr(), 0) } != 0 {
            return Ok(destination);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error);
        }
    }
    Err(io::Error::other("下载目录中同名文件过多"))
}

pub fn firmware_filename(name: &str, original: &str, id: &str) -> String {
    let extension = original
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .filter(|ext| matches!(ext.as_str(), "bin" | "zip" | "fw" | "ufw"))
        .unwrap_or_else(|| "bin".into());
    let stem = name
        .rsplit_once('.')
        .filter(|(_, ext)| ext.eq_ignore_ascii_case(&extension))
        .map_or(name, |(stem, _)| stem);
    let normalized: String = stem
        .chars()
        .take(120)
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let stem = normalized.trim_matches([' ', '.']);
    let first = stem.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || first.starts_with("COM")
        || first.starts_with("LPT");
    if stem.is_empty() || reserved {
        return format!("firmware-{id}.{extension}");
    }
    format!("{stem}.{extension}")
}

#[derive(Serialize)]
pub struct HistoryEntry {
    pub key: String,
    pub bytes: u64,
    #[serde(skip)]
    pub path: PathBuf,
}

const SESSION_FILES: [&str; 4] = [
    "serial.jsonl",
    "session.json.tmp",
    ".recording",
    "session.json",
];

fn has_recording_layout(directory: &Path) -> io::Result<bool> {
    let metadata = fs::symlink_metadata(directory)?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Ok(false);
    }
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let metadata = entry.metadata()?;
        if !metadata.is_file()
            || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || !SESSION_FILES.iter().any(|name| entry.file_name() == *name)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn session_id_is_generated(id: &str) -> bool {
    let lengths: Vec<_> = id.split('-').map(str::len).collect();
    matches!(
        lengths.as_slice(),
        [8, 6] | [8, 6, 2] | [8, 6, 6, 1..=10, 2]
    ) && id.bytes().all(|byte| byte.is_ascii_digit() || byte == b'-')
}

fn recording_still_open(directory: &Path) -> bool {
    matches!(fs::File::open(directory.join(".recording")), Err(error) if error.kind() != io::ErrorKind::NotFound)
}

fn retention_cutoff(retention_days: u32) -> io::Result<SystemTime> {
    if !(1..=3650).contains(&retention_days) {
        return Err(io::Error::other("保留天数须在 1 到 3650 之间"));
    }
    Ok(SystemTime::now() - Duration::from_secs(u64::from(retention_days) * 86_400))
}

pub fn old_sessions(root: &Path, retention_days: u32) -> io::Result<Vec<HistoryEntry>> {
    let cutoff = retention_cutoff(retention_days)?;
    let canonical_root = root.canonicalize()?;
    let mut found = Vec::new();
    for session in agent::sessions(root, None)? {
        if session.info.state == agent::SessionState::Monitoring
            || !session_id_is_generated(&session.session_id)
        {
            continue;
        }
        let Some(directory) = session.log_file.parent() else {
            continue;
        };
        let Some(port_directory) = directory.parent() else {
            continue;
        };
        if port_directory.file_name().and_then(|value| value.to_str())
            != Some(session.info.port.as_str())
            || !directory.canonicalize().is_ok_and(|path| {
                path.parent().and_then(Path::parent) == Some(canonical_root.as_path())
            })
            || !has_recording_layout(directory).unwrap_or(false)
            || recording_still_open(directory)
        {
            continue;
        }
        let Ok(metadata) = fs::metadata(&session.log_file) else {
            continue;
        };
        if metadata.modified().is_ok_and(|mtime| mtime < cutoff) {
            found.push(HistoryEntry {
                key: format!("{}/{}", session.info.port, session.session_id),
                bytes: metadata.len(),
                path: directory.to_path_buf(),
            });
        }
    }
    Ok(found)
}

pub fn delete_history(root: &Path, entry: &HistoryEntry) -> io::Result<()> {
    let canonical_root = root.canonicalize()?;
    if entry.path.canonicalize()?.parent().and_then(Path::parent) != Some(canonical_root.as_path())
        || !has_recording_layout(&entry.path)?
        || recording_still_open(&entry.path)
    {
        return Err(io::Error::other("会话目录已变化，请重新检查"));
    }
    for name in SESSION_FILES {
        match fs::remove_file(entry.path.join(name)) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    fs::remove_dir(&entry.path)
}

fn flash_report_metadata(path: &Path) -> io::Result<fs::Metadata> {
    let valid_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(".log"))
        .and_then(|stem| stem.split_once('-'))
        .is_some_and(|(port, time)| {
            agent::normalize_port(port).as_deref() == Some(port)
                && time.split('-').map(str::len).eq([8, 6, 9])
                && time
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || byte == b'-')
        });
    let metadata = fs::symlink_metadata(path)?;
    if !valid_name
        || !metadata.is_file()
        || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    {
        return Err(io::Error::other("不是可清理的烧录报告"));
    }
    Ok(metadata)
}

pub fn old_flash_reports(root: &Path, retention_days: u32) -> io::Result<Vec<HistoryEntry>> {
    let cutoff = retention_cutoff(retention_days)?;
    let mut found = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        let Ok(metadata) = flash_report_metadata(&path) else {
            continue;
        };
        if metadata.modified().is_ok_and(|mtime| mtime < cutoff) {
            found.push(HistoryEntry {
                key: entry.file_name().to_string_lossy().into_owned(),
                bytes: metadata.len(),
                path,
            });
        }
    }
    Ok(found)
}

pub fn delete_flash_report(root: &Path, entry: &HistoryEntry) -> io::Result<()> {
    flash_report_metadata(&entry.path)?;
    if entry.path.canonicalize()?.parent() != Some(root.canonicalize()?.as_path()) {
        return Err(io::Error::other("报告路径已变化，请重新检查"));
    }
    fs::remove_file(&entry.path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_cleanup_keeps_recent_and_unrecognized_files() -> io::Result<()> {
        let root = std::env::current_dir()?
            .join("target")
            .join(format!("report-cleanup-test-{}", std::process::id()));
        fs::create_dir(&root)?;
        let old = root.join("COM12-20261213-132031-000123456.log");
        let fresh = root.join("COM56-20261216-132031-000123456.log");
        let manual = root.join("manual.log");
        for path in [&old, &manual] {
            fs::File::create(path)?
                .set_modified(SystemTime::now() - Duration::from_secs(32 * 86_400))?;
        }
        fs::File::create(&fresh)?;
        let entries = old_flash_reports(&root, 30)?;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, old);
        delete_flash_report(&root, &entries[0])?;
        assert!(!old.exists() && fresh.is_file() && manual.is_file());
        for path in [fresh, manual] {
            fs::remove_file(path)?;
        }
        fs::remove_dir(root)
    }

    #[test]
    fn cleanup_keeps_active_and_unrecognized_files() {
        let root = storage::settings_path()
            .unwrap()
            .with_file_name(format!("maintenance-test-{}", std::process::id()));
        let port = root.join("COM12");
        let old = port.join("20261201-142707");
        let active = port.join("20261201-142707-01");
        let custom = port.join("20261201-142707-429673-3020-02");
        for directory in [&old, &active, &custom] {
            fs::create_dir_all(directory).unwrap();
            let log = fs::File::create(directory.join("serial.jsonl")).unwrap();
            log.set_times(
                fs::FileTimes::new()
                    .set_modified(SystemTime::now() - Duration::from_secs(8 * 86_400)),
            )
            .unwrap();
        }
        let (info, old_lease) = agent::begin(&old, "COM12", 115200).unwrap();
        agent::finish(&old, info, &Ok(())).unwrap();
        drop(old_lease);
        let (active_info, active_lease) = agent::begin(&active, "COM12", 115200).unwrap();
        let (custom_info, custom_lease) = agent::begin(&custom, "COM12", 115200).unwrap();
        agent::finish(&custom, custom_info, &Ok(())).unwrap();
        drop(custom_lease);
        fs::write(custom.join("keep.txt"), b"user notes").unwrap();

        let eligible = old_sessions(&root, 7).unwrap();
        assert_eq!(eligible.len(), 1);
        assert_eq!(eligible[0].path, old);
        delete_history(&root, &eligible[0]).unwrap();
        assert!(!old.exists());
        assert!(active.join("serial.jsonl").is_file());
        assert!(custom.join("keep.txt").is_file());

        agent::finish(&active, active_info, &Ok(())).unwrap();
        drop(active_lease);
        fs::remove_file(custom.join("keep.txt")).unwrap();
        for entry in old_sessions(&root, 7).unwrap() {
            delete_history(&root, &entry).unwrap();
        }
        fs::remove_dir(port).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn firmware_names_never_resolve_as_paths_or_windows_devices() {
        assert_eq!(
            firmware_filename("CON.bin", "actual.bin", "fw-01"),
            "firmware-fw-01.bin"
        );
        assert_eq!(
            firmware_filename("..\\unsafe", "actual.zip", "fw-01"),
            "_unsafe.zip"
        );
    }
}
