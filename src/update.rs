use std::{
    ffi::OsString,
    fs::OpenOptions,
    io::{self, Read, Seek},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command},
};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

const REPO: &str = "2026-zw/jimi-studio-desktop";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MAX_INSTALLER_BYTES: u64 = 64 * 1024 * 1024;

pub struct DownloadedUpdate {
    pub path: PathBuf,
    digest: [u8; 32],
}

fn version(value: &str) -> Option<[u64; 3]> {
    let components: Vec<_> = value
        .strip_prefix('v')
        .unwrap_or(value)
        .split('.')
        .map(|part| {
            if part.bytes().all(|byte| byte.is_ascii_digit()) {
                part.parse::<u64>().ok()
            } else {
                None
            }
        })
        .collect::<Option<_>>()?;
    components.try_into().ok()
}

fn evaluate(location: &str) -> io::Result<Value> {
    let release_root = format!("https://github.com/{REPO}/releases");
    if location == release_root {
        return Ok(json!({"current":CURRENT,"available":false,"unpublished":true}));
    }
    let prefix = format!("{release_root}/tag/");
    let tag = location
        .strip_prefix(&prefix)
        .ok_or_else(|| io::Error::other("GitHub 返回了意外的更新地址"))?;
    let latest = version(tag).ok_or_else(|| io::Error::other("GitHub 返回了无法识别的版本号"))?;
    Ok(json!({"current":CURRENT,"latest":tag,"available":latest > version(CURRENT).unwrap()}))
}

pub fn check() -> io::Result<Value> {
    let (status, location) = crate::http_tester::github_release(REPO)?;
    match (status, location) {
        (301 | 302 | 303 | 307 | 308, Some(location)) => {
            let mut update = evaluate(&location)?;
            if let Some(tag) = update["latest"]
                .as_str()
                .filter(|_| update["available"] == true)
            {
                if let Ok(release) =
                    crate::http_tester::github_release_metadata(REPO, &format!("tags/{tag}"))
                {
                    if release["tag_name"] == tag
                        && release["draft"] == false
                        && release["prerelease"] == false
                    {
                        update["notes"] = json!(crate::http_tester::release_notes(&release));
                    }
                }
            }
            Ok(update)
        }
        (404, _) => Ok(json!({"current":CURRENT,"available":false,"unpublished":true})),
        _ => Err(io::Error::other(format!(
            "GitHub 检查更新失败（HTTP {status}）"
        ))),
    }
}

fn parse_checksum(content: &[u8], filename: &str) -> io::Result<[u8; 32]> {
    let line =
        std::str::from_utf8(content).map_err(|_| io::Error::other("更新包校验文件格式无效"))?;
    let mut fields = line.split_whitespace();
    let hash = fields
        .next()
        .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()));
    if fields.next() != Some(filename) || fields.next().is_some() || hash.is_none() {
        return Err(io::Error::other("更新包校验文件与安装包不匹配"));
    }
    let hash = hash.unwrap();
    Ok(std::array::from_fn(|index| {
        u8::from_str_radix(&hash[index * 2..index * 2 + 2], 16).unwrap()
    }))
}

fn verify_installer(mut file: impl Read + Seek, expected: &[u8; 32]) -> io::Result<()> {
    file.rewind()?;
    let mut magic = [0; 2];
    file.read_exact(&mut magic)?;
    if magic != *b"MZ" {
        return Err(io::Error::other("下载文件不是 Windows 安装包"));
    }
    let mut hash = Sha256::new();
    hash.update(magic);
    let mut buffer = [0u8; 32 * 1024];
    let mut rest = file.take(MAX_INSTALLER_BYTES - 1);
    loop {
        let count = rest.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    if rest.limit() == 0 || hash.finalize().as_slice() != expected {
        return Err(io::Error::other("更新包 SHA-256 校验未通过，请重新下载"));
    }
    Ok(())
}

fn fetch_installer(tag: &str, directory: &Path) -> io::Result<DownloadedUpdate> {
    let name = format!("JimiStudio-{tag}-Windows-Setup.exe");
    let url = format!("https://github.com/{REPO}/releases/download/{tag}/{name}");
    let mut checksum = Vec::new();
    crate::http_tester::github_asset(&format!("{url}.sha256"), 1024, &mut checksum)?;
    let digest = parse_checksum(&checksum, &name)?;
    let path = crate::maintenance::save_validated_file(directory, &name, |file| {
        crate::http_tester::github_asset(&url, MAX_INSTALLER_BYTES, file)?;
        verify_installer(file, &digest)
    })?;
    Ok(DownloadedUpdate { path, digest })
}

pub fn download(tag: &str, directory: &Path) -> io::Result<DownloadedUpdate> {
    if !tag.starts_with('v')
        || tag.len() > 64
        || version(tag).is_none_or(|latest| latest <= version(CURRENT).unwrap())
    {
        return Err(io::Error::other("更新版本无效"));
    }
    fetch_installer(tag, directory)
}

impl DownloadedUpdate {
    pub fn launch(&self, current_exe: &Path) -> io::Result<Child> {
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&self.path)?;
        verify_installer(&file, &self.digest)?;
        let directory = current_exe
            .parent()
            .ok_or_else(|| io::Error::other("无法找到当前安装目录"))?;
        if !directory.join("芯工坊.exe").is_file() {
            return Err(io::Error::other("当前目录缺少芯工坊.exe，无法原地升级"));
        }
        for name in ["jimi-serial-logs.exe", "jimi-studio-agent.exe"] {
            let helper = directory.join(name);
            if helper.is_file() {
                OpenOptions::new()
                    .write(true)
                    .open(helper)
                    .map_err(|error| {
                        io::Error::other(format!(
                            "无法更新 {name}，请关闭正在使用它的 Agent 或日志工具后重试：{error}"
                        ))
                    })?;
            }
        }
        let mut destination = OsString::from("/D=");
        destination.push(directory);
        let child = Command::new(&self.path)
            .arg("/S")
            .arg(format!("/JIMI_UPDATE_PID={}", std::process::id()))
            // NSIS requires this last argument unquoted, including paths with spaces.
            .raw_arg(destination)
            .current_dir(directory)
            .spawn()?;
        drop(file);
        Ok(child)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn updates_validate_the_release_redirect_and_compare_versions() {
        let root = format!("https://github.com/{REPO}/releases");
        assert_eq!(
            evaluate(&format!("{root}/tag/v0.12.0")).unwrap()["available"],
            true
        );
        assert_eq!(
            evaluate(&format!("{root}/tag/v{CURRENT}")).unwrap()["available"],
            false
        );
        assert_eq!(evaluate(&root).unwrap()["unpublished"], true);
        assert!(evaluate(&format!("{root}/tag/v9.9.0-beta")).is_err());
        assert!(evaluate(&format!("{root}/tag/v0.1.0/elsewhere")).is_err());
        assert!(evaluate("https://github.com/another/repo/releases/tag/v0.1.0").is_err());
    }

    #[test]
    fn update_checks_the_checksum_filename_and_installer_bytes() {
        let name = "JimiStudio-v0.1.8-Windows-Setup.exe";
        let fixture = b"MZ installer fixture";
        let hash = "6cf5f2889e5984cbd830560220ff6fd4c10f489533e558e67f88587c6e7bc32d";
        let manifest = format!("{hash}  {name}\r\n");
        let digest = parse_checksum(manifest.as_bytes(), name).unwrap();
        assert!(parse_checksum(manifest.as_bytes(), "another.exe").is_err());
        assert!(verify_installer(io::Cursor::new(fixture), &digest).is_ok());
        assert!(verify_installer(io::Cursor::new(b"MZ changed"), &digest).is_err());
    }

    #[test]
    #[ignore = "downloads a public GitHub asset to a disposable workspace directory"]
    fn downloads_and_validates_public_release() {
        let directory = jimi_serial_prototype::storage::settings_path()
            .unwrap()
            .with_file_name(format!("update-download-test-{}", std::process::id()));
        let package = fetch_installer("v0.1.7", &directory).unwrap();
        assert!(package.path.is_file());
        std::fs::remove_file(package.path).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }
}
