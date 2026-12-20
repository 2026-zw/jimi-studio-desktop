use std::{
    env, fs, io,
    io::Write,
    path::{Component, Path, PathBuf, Prefix},
};

pub const LOG_CONFIG: &str = "log-directory.txt";
pub const DOWNLOAD_CONFIG: &str = "download-directory.txt";

pub fn settings_path() -> Option<PathBuf> {
    let executable = env::current_exe().ok()?;
    let parent = executable.parent()?;
    let project = parent
        .ancestors()
        .find(|path| path.join("Cargo.toml").is_file());
    let state_dir = project.unwrap_or(parent).join(".jimi-serial");
    validate_location(&state_dir).ok()?;
    Some(state_dir.join(LOG_CONFIG))
}

pub fn default_log_root(settings: Option<&Path>) -> PathBuf {
    settings
        .map(|path| configured_directory(path, "logs"))
        .unwrap_or_default()
}

pub fn configured_directory(config: &Path, fallback: &str) -> PathBuf {
    fs::read_to_string(config)
        .ok()
        .map(|text| PathBuf::from(text.trim()))
        .filter(|path| validate_location(path).is_ok())
        .unwrap_or_else(|| config.with_file_name(fallback))
}

fn require_non_c_drive(path: &Path) -> io::Result<()> {
    if path.is_absolute() {
        if let Some(Component::Prefix(prefix)) = path.components().next() {
            if let Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) = prefix.kind() {
                if !drive.eq_ignore_ascii_case(&b'C') {
                    return Ok(());
                }
            }
        }
    }
    Err(io::Error::other(
        "请选择非 C 盘的绝对路径，例如 E:\\设备日志",
    ))
}

fn validate_location(path: &Path) -> io::Result<()> {
    require_non_c_drive(path)?;
    if path.components().any(|part| part == Component::ParentDir) {
        return Err(io::Error::other("路径不能包含 .."));
    }
    for ancestor in path.ancestors() {
        match ancestor.canonicalize() {
            Ok(resolved) => return require_non_c_drive(&resolved),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("日志盘不可用"))
}

pub fn prepare_directory(path: &Path) -> io::Result<()> {
    validate_location(path)?;
    fs::create_dir_all(path)?;
    require_non_c_drive(&path.canonicalize()?)
}

pub fn save_directory(settings: Option<&Path>, root: &Path) -> io::Result<()> {
    prepare_directory(root)?;
    if let Some(settings) = settings {
        write_config(settings, root.as_os_str().to_string_lossy().as_bytes())?;
    }
    Ok(())
}

pub fn write_config(settings: &Path, contents: &[u8]) -> io::Result<()> {
    prepare_directory(settings.parent().expect("settings directory"))?;
    let temporary = settings.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        chrono::Local::now().format("%Y%m%d%H%M%S%9f")
    ));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let written = file.write_all(contents).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| fs::rename(&temporary, settings));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_c_drive_paths() {
        assert!(prepare_directory(Path::new(r"C:\jimi-serial-test")).is_err());
        assert!(prepare_directory(Path::new(r"\\?\c:\jimi-serial-test")).is_err());
    }

    #[test]
    fn restores_configured_non_c_directory() {
        let Some(state) = settings_path() else {
            return;
        };
        let directory = state.with_file_name(format!("test-{}", std::process::id()));
        let config = directory.join("settings.txt");
        let custom_logs = directory.join("custom");
        save_directory(Some(&config), &custom_logs).unwrap();
        assert_eq!(default_log_root(Some(&config)), custom_logs);
        fs::remove_file(&config).unwrap();
        fs::remove_dir(&custom_logs).unwrap();
        fs::remove_dir(&directory).unwrap();
    }
}
