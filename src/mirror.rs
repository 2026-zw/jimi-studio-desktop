use std::{
    fs, io,
    io::{Read, Seek, Write},
    net::{Ipv4Addr, SocketAddrV4},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};

const VERSION: &str = "5.1";
const REPO: &str = "Genymobile/scrcpy";
const NO_CONSOLE: u32 = 0x0800_0000;
const PACKAGE_LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Settings {
    enabled: bool,
    address: Option<SocketAddrV4>,
    serial: Option<String>,
    component: Component,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(tag = "source", rename_all = "snake_case")]
enum Component {
    #[default]
    Default,
    Managed {
        version: String,
    },
    Local {
        directory: PathBuf,
        version: Option<String>,
    },
}

#[derive(Deserialize)]
struct LocalRequest {
    path: PathBuf,
}

#[derive(Deserialize)]
struct AddressRequest {
    address: String,
}

#[derive(Deserialize)]
struct PairRequest {
    address: String,
    code: String,
}

#[derive(Default)]
pub struct Mirror {
    session: Option<(Child, SocketAddrV4)>,
    detected: Vec<PathBuf>,
    update: Option<OfficialRelease>,
}

struct OfficialRelease {
    version: String,
    digest: String,
    notes: Option<String>,
}

fn address(input: &str) -> io::Result<SocketAddrV4> {
    fn parse(input: &str) -> Option<SocketAddrV4> {
        let (ip, port) = input.split_once([':', '：'])?;
        let ip = ip.trim().parse::<Ipv4Addr>().ok()?;
        let port = port.trim().parse::<u16>().ok()?;
        (port != 0 && !ip.is_unspecified() && !ip.is_multicast() && !ip.is_broadcast())
            .then(|| SocketAddrV4::new(ip, port))
    }
    parse(input)
        .ok_or_else(|| io::Error::other("请输入有效的 IPv4 地址和端口，例如 192.0.2.10:37123"))
}

fn package() -> io::Result<(&'static str, &'static str)> {
    match std::env::consts::ARCH {
        "x86_64" => Ok((
            "win64",
            "c605b06a5875f54dcceecc499dcee0eca0e3102ecfacf738660c12dbcbdc78d4",
        )),
        "x86" => Ok((
            "win32",
            "cc2a110e7caa93f32aa2c9a0cc2d5e8158fabfb07e30e38a276f04839986b641",
        )),
        "aarch64" => Ok((
            "winarm64",
            "d8ef91552640f896fd79a8d09e0ed7b8dac7fc43263e26e4203b680c7a287ddc",
        )),
        _ => Err(io::Error::other("当前系统架构没有对应的 scrcpy 组件")),
    }
}

fn installed(directory: &Path) -> bool {
    ["adb.exe", "scrcpy.exe", "scrcpy-server", "SDL3.dll"]
        .iter()
        .all(|file| directory.join(file).is_file())
}

fn version_parts(version: &str) -> Option<[u32; 3]> {
    let mut fields = version.split('.');
    let mut numbers = [0; 3];
    for (index, number) in numbers.iter_mut().enumerate() {
        let Some(field) = fields.next() else {
            return (index == 2).then_some(numbers);
        };
        if !field.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        *number = field.parse().ok()?;
    }
    fields.next().is_none().then_some(numbers)
}

fn local_installation(directory: &Path) -> bool {
    directory.is_absolute()
        && ["scrcpy.exe", "adb.exe", "scrcpy-server"]
            .iter()
            .all(|file| directory.join(file).is_file())
        && (directory.join("SDL3.dll").is_file() || directory.join("SDL2.dll").is_file())
}

fn detect_local(executable: &Path, configured: Option<&Path>) -> Vec<PathBuf> {
    let mut locations: Vec<_> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    if let Some(directory) = executable.parent() {
        locations.push(directory.to_owned());
        for base in [Some(directory), directory.parent()].into_iter().flatten() {
            locations.extend(
                fs::read_dir(base)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|entry| entry.file_name().to_string_lossy().starts_with("scrcpy"))
                    .map(|entry| entry.path()),
            );
        }
    }
    locations.retain(|path| local_installation(path));
    locations.sort();
    if let Some(directory) = configured.filter(|path| local_installation(path)) {
        locations.insert(0, directory.to_owned());
    }
    let mut seen = std::collections::HashSet::new();
    locations.retain(|path| {
        let canonical = fs::canonicalize(&*path).unwrap_or_else(|_| path.clone());
        seen.insert(canonical.to_string_lossy().to_lowercase())
    });
    locations
}

fn check_release(release: &Value, platform: &str) -> io::Result<OfficialRelease> {
    let version = release["tag_name"]
        .as_str()
        .and_then(|tag| tag.strip_prefix('v'))
        .filter(|version| version_parts(version).is_some())
        .filter(|_| release["draft"] == false && release["prerelease"] == false)
        .ok_or_else(|| io::Error::other("未找到官方稳定版 scrcpy"))?;
    let name = format!("scrcpy-{platform}-v{version}.zip");
    let url = format!("https://github.com/{REPO}/releases/download/v{version}/{name}");
    let digest = release["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|asset| asset["name"] == name && asset["browser_download_url"] == url)
        .and_then(|asset| asset["digest"].as_str())
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .filter(|digest| digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .ok_or_else(|| io::Error::other("官方发布缺少适用的 Windows 包或 SHA-256 校验值"))?;
    Ok(OfficialRelease {
        version: version.into(),
        digest: digest.into(),
        notes: crate::http_tester::release_notes(release),
    })
}

fn local_version(directory: &Path) -> io::Result<Option<String>> {
    let mut child = Command::new(directory.join("scrcpy.exe"))
        .current_dir(directory)
        .creation_flags(NO_CONSOLE)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
    loop {
        if child.try_wait()?.is_some() {
            break;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("读取本机 scrcpy 版本超时"));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(io::Error::other(
            "本机 scrcpy 无法运行，请检查该目录的依赖文件",
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("scrcpy "))
        .and_then(|line| line.split_whitespace().next())
        .filter(|version| version_parts(version).is_some())
        .map(str::to_owned))
}

impl Component {
    fn version(&self) -> Option<&str> {
        match self {
            Self::Default => Some(VERSION),
            Self::Managed { version } => Some(version),
            Self::Local { version, .. } => version.as_deref(),
        }
    }

    fn directory(&self, root: &Path, platform: &str) -> io::Result<PathBuf> {
        match self {
            Self::Local { directory, .. } => Ok(directory.clone()),
            _ => {
                let version = self
                    .version()
                    .filter(|version| version_parts(version).is_some())
                    .ok_or_else(|| io::Error::other("投屏组件版本无效"))?;
                Ok(root.join(format!("scrcpy-{platform}-v{version}")))
            }
        }
    }

    fn available(&self, directory: &Path) -> bool {
        match self {
            Self::Local { .. } => local_installation(directory),
            _ => installed(directory),
        }
    }
}

fn install(
    root: &Path,
    destination: &Path,
    basename: &str,
    version: &str,
    expected_hash: &str,
    local_archive: Option<&[u8]>,
) -> io::Result<()> {
    if local_archive.is_some_and(|bytes| bytes.len() as u64 > PACKAGE_LIMIT) {
        return Err(io::Error::other("投屏组件 ZIP 超过 64 MB"));
    }
    let staging = root.join(format!(
        ".scrcpy-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    ));
    fs::create_dir(&staging)?;
    let mut preserve_staging = false;
    let result = (|| {
        let archive = crate::maintenance::save_validated_file(
            &staging,
            &format!("{basename}.zip"),
            |file| {
                if let Some(bytes) = local_archive {
                    file.write_all(bytes)?;
                } else {
                    let url = format!(
                        "https://github.com/{REPO}/releases/download/v{version}/{basename}.zip"
                    );
                    crate::http_tester::github_asset(&url, PACKAGE_LIMIT, file)?;
                }
                file.rewind()?;
                let mut hash = Sha256::new();
                let mut buffer = [0u8; 32 * 1024];
                loop {
                    let count = file.read(&mut buffer)?;
                    if count == 0 {
                        break;
                    }
                    hash.update(&buffer[..count]);
                }
                let digest = hash.finalize();
                let expected = std::array::from_fn::<_, 32, _>(|index| {
                    u8::from_str_radix(&expected_hash[index * 2..index * 2 + 2], 16).unwrap()
                });
                if digest.as_slice() != expected {
                    return Err(io::Error::other(format!(
                        "scrcpy 组件校验失败，请选择官方 {basename}.zip"
                    )));
                }
                Ok(())
            },
        )?;
        let tar = PathBuf::from(
            std::env::var_os("SystemRoot")
                .ok_or_else(|| io::Error::other("找不到 Windows 系统目录"))?,
        )
        .join("System32/tar.exe");
        let output = Command::new(tar)
            .arg("-xf")
            .arg(archive)
            .arg("-C")
            .arg(&staging)
            .creation_flags(NO_CONSOLE)
            .output()?;
        let unpacked = staging.join(basename);
        if !output.status.success() || !installed(&unpacked) {
            return Err(io::Error::other("无法解压 scrcpy 组件或组件文件不完整"));
        }
        if installed(destination) {
            return Ok(());
        }
        if destination.exists() {
            let previous = staging.join("previous");
            fs::rename(destination, &previous)?;
            if let Err(error) = fs::rename(unpacked, destination) {
                if fs::rename(previous, destination).is_err() {
                    preserve_staging = true;
                }
                return Err(error);
            }
            Ok(())
        } else {
            fs::rename(unpacked, destination)
        }
    })();
    if !preserve_staging {
        let _ = fs::remove_dir_all(staging);
    }
    result
}

fn load_config(root: &Path) -> io::Result<Settings> {
    match fs::read(root.join("phone-mirror.json")) {
        Ok(config) => Ok(serde_json::from_slice(&config)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(error) => Err(error),
    }
}

fn save_config(root: &Path, settings: &Settings) -> io::Result<()> {
    let config = root.join("phone-mirror.json");
    let temporary = root.join(format!(".phone-mirror-{}.tmp", std::process::id()));
    fs::write(&temporary, serde_json::to_vec_pretty(settings)?)?;
    if unsafe {
        MoveFileExW(
            crate::window::wide(&temporary).as_ptr(),
            crate::window::wide(config).as_ptr(),
            MOVEFILE_REPLACE_EXISTING,
        )
    } == 0
    {
        let error = io::Error::last_os_error();
        let _ = fs::remove_file(temporary);
        return Err(error);
    }
    Ok(())
}

fn adb(directory: &Path) -> Command {
    let mut command = Command::new(directory.join("adb.exe"));
    command.current_dir(directory).creation_flags(NO_CONSOLE);
    command
}

fn pair(directory: &Path, request: PairRequest) -> io::Result<()> {
    let address = address(&request.address)?.to_string();
    let code = request.code.trim();
    if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(io::Error::other("请输入手机弹窗显示的 6 位配对码"));
    }
    let mut child = adb(directory)
        .args(["pair", &address])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let sent = writeln!(child.stdin.take().expect("piped stdin"), "{code}");
    let output = child.wait_with_output()?;
    if sent.is_err()
        || !output.status.success()
        || !String::from_utf8_lossy(&output.stdout).contains("Successfully paired")
    {
        return Err(io::Error::other(
            "配对失败。请保持手机配对弹窗打开，核对弹窗地址和配对码后重试。",
        ));
    }
    Ok(())
}

fn discovered_addresses(output: &str, serial: &str) -> Vec<SocketAddrV4> {
    let prefix = format!("adb-{serial}-");
    output
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let instance = fields.next()?;
            if fields.next()? != "_adb-tls-connect._tcp" || !instance.starts_with(&prefix) {
                return None;
            }
            fields.next()?.parse().ok()
        })
        .collect()
}

fn connect(directory: &Path, settings: &Settings) -> io::Result<(SocketAddrV4, String)> {
    let mut candidates = Vec::new();
    if let Some(serial) = &settings.serial {
        let discovery = adb(directory).args(["mdns", "services"]).output()?;
        candidates = discovered_addresses(&String::from_utf8_lossy(&discovery.stdout), serial);
    }
    if let Some(address) = settings
        .address
        .filter(|address| !candidates.contains(address))
    {
        candidates.push(address);
    }
    if candidates.is_empty() {
        return Err(io::Error::other(
            "请填写手机无线调试主页面显示的连接地址并保存",
        ));
    }
    for candidate in candidates {
        let target = candidate.to_string();
        adb(directory).args(["connect", &target]).output()?;
        let result = adb(directory)
            .args(["-s", &target, "shell", "getprop", "ro.serialno"])
            .output()?;
        let serial = String::from_utf8_lossy(&result.stdout);
        let serial = serial.trim();
        if result.status.success()
            && !serial.is_empty()
            && settings
                .serial
                .as_deref()
                .is_none_or(|saved| saved == serial)
        {
            return Ok((candidate, serial.to_owned()));
        }
    }
    Err(io::Error::other(
        "连接失败。请检查同一局域网、无线调试状态，以及主页面上的 IP 和端口。首次使用请先配对。",
    ))
}

impl Mirror {
    pub fn handle(
        &mut self,
        root: &Path,
        method: &str,
        route: &str,
        body: &[u8],
    ) -> io::Result<Value> {
        let (platform, digest) = package()?;
        let basename = format!("scrcpy-{platform}-v{VERSION}");
        let default_directory = root.join(&basename);
        let mut settings = load_config(root)?;
        let directory = settings.component.directory(root, platform)?;
        let available = settings.component.available(&directory);
        if let Some((child, _)) = &mut self.session {
            if child.try_wait()?.is_some() {
                self.session = None;
            }
        }
        match (method, route) {
            ("GET", "/desktop/mirror") => {}
            ("POST", "/desktop/mirror/detect") => {
                let configured = match &settings.component {
                    Component::Local { directory, .. } => Some(directory.as_path()),
                    _ => None,
                };
                self.detected = detect_local(&std::env::current_exe()?, configured);
            }
            ("POST", "/desktop/mirror/use-local") if self.session.is_none() => {
                let request: LocalRequest = serde_json::from_slice(body)?;
                if !local_installation(&request.path) {
                    return Err(io::Error::other(
                        "请选择包含 scrcpy.exe、ADB 和依赖文件的完整 scrcpy 目录",
                    ));
                }
                let version = local_version(&request.path)?;
                settings.component = Component::Local {
                    directory: request.path,
                    version,
                };
                save_config(root, &settings)?;
            }
            ("POST", "/desktop/mirror/enable") => {
                settings.enabled = true;
                save_config(root, &settings)?;
            }
            ("POST", "/desktop/mirror/install" | "/desktop/mirror/import")
                if self.session.is_none() =>
            {
                let import = route.ends_with("/import");
                if !installed(&default_directory) || import {
                    install(
                        root,
                        &default_directory,
                        &basename,
                        VERSION,
                        digest,
                        import.then_some(body),
                    )?;
                }
                settings.component = Component::Default;
                save_config(root, &settings)?;
            }
            ("POST", "/desktop/mirror/check-update") => {
                let (status, location) = crate::http_tester::github_release(REPO)?;
                let current = format!("https://github.com/{REPO}/releases/tag/v{VERSION}");
                let update = if status == 302 && location.as_deref() == Some(current.as_str()) {
                    let mut pinned = OfficialRelease {
                        version: VERSION.into(),
                        digest: digest.into(),
                        notes: None,
                    };
                    if update_needed(&settings.component, available, &pinned) {
                        if let Ok(release) = crate::http_tester::github_release_metadata(
                            REPO,
                            &format!("tags/v{VERSION}"),
                        ) {
                            if release["tag_name"] == format!("v{VERSION}") {
                                pinned.notes = crate::http_tester::release_notes(&release);
                            }
                        }
                    }
                    pinned
                } else {
                    check_release(
                        &crate::http_tester::github_release_metadata(REPO, "latest")?,
                        platform,
                    )?
                };
                self.update = Some(update);
            }
            ("POST", "/desktop/mirror/update") if self.session.is_none() => {
                let update = self
                    .update
                    .as_ref()
                    .filter(|update| update_needed(&settings.component, available, update))
                    .ok_or_else(|| io::Error::other("没有可安装的新版，请先检查组件更新"))?;
                let basename = format!("scrcpy-{platform}-v{}", update.version);
                let destination = root.join(&basename);
                if !installed(&destination) {
                    install(
                        root,
                        &destination,
                        &basename,
                        &update.version,
                        &update.digest,
                        None,
                    )?;
                }
                settings.component = Component::Managed {
                    version: update.version.clone(),
                };
                save_config(root, &settings)?;
            }
            (
                "POST",
                "/desktop/mirror/use-local"
                | "/desktop/mirror/update"
                | "/desktop/mirror/import"
                | "/desktop/mirror/install",
            ) => {
                return Err(io::Error::other("请先关闭投屏窗口，再更换或更新组件"));
            }
            ("POST", "/desktop/mirror/disable") => {
                if let Some((child, _)) = &mut self.session {
                    if child.kill().is_err() && child.try_wait()?.is_none() {
                        return Err(io::Error::other("请先关闭投屏窗口再停用"));
                    }
                    child.wait()?;
                    self.session = None;
                }
                settings.enabled = false;
                save_config(root, &settings)?;
            }
            ("POST", "/desktop/mirror/address") if settings.enabled => {
                let request: AddressRequest = serde_json::from_slice(body)?;
                let next = address(&request.address)?;
                if settings.address != Some(next) {
                    settings.address = Some(next);
                    settings.serial = None;
                    save_config(root, &settings)?;
                }
            }
            ("POST", "/desktop/mirror/pair") if settings.enabled && available => {
                pair(&directory, serde_json::from_slice(body)?)?;
            }
            ("POST", "/desktop/mirror/launch") if settings.enabled && available => {
                if self.session.is_none() {
                    let (target, serial) = connect(&directory, &settings)?;
                    if settings.serial.as_deref() != Some(&serial) {
                        settings.serial = Some(serial);
                        save_config(root, &settings)?;
                    }
                    let child = Command::new(directory.join("scrcpy.exe"))
                        .current_dir(&directory)
                        .env("ADB", directory.join("adb.exe"))
                        .args(["-s", &target.to_string()])
                        .creation_flags(NO_CONSOLE)
                        .spawn()?;
                    self.session = Some((child, target));
                }
            }
            _ if !settings.enabled => return Err(io::Error::other("请先启用安卓投屏插件")),
            _ => return Err(io::Error::other("请先配置投屏依赖")),
        }
        let directory = settings.component.directory(root, platform)?;
        let available = settings.component.available(&directory);
        Ok(json!({
            "enabled": settings.enabled,
            "installed": available,
            "version": if available { settings.component.version() } else { None },
            "defaultVersion": VERSION,
            "source": if matches!(settings.component, Component::Local { .. }) { "local" } else { "managed" },
            "componentPath": available.then_some(directory),
            "detected": self.detected,
            "latestVersion": self.update.as_ref().map(|update| &update.version),
            "updateNotes": self.update.as_ref().and_then(|update| update.notes.as_deref()),
            "canUpdate": self.update.as_ref().is_some_and(|update| update_needed(&settings.component, available, update)),
            "address": settings.address,
            "activeAddress": self.session.as_ref().map(|(_, address)| address),
        }))
    }
}

fn update_needed(component: &Component, available: bool, update: &OfficialRelease) -> bool {
    !available || version_parts(&update.version) > component.version().and_then(version_parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "downloads a verified scrcpy release into a disposable workspace directory"]
    fn installs_official_scrcpy_on_demand() -> io::Result<()> {
        let root = std::env::current_dir()?
            .join("target")
            .join(format!("mirror-package-test-{}", std::process::id()));
        fs::create_dir(&root)?;
        let result = (|| {
            let state =
                Mirror::default().handle(&root, "POST", "/desktop/mirror/install", b"{}")?;
            assert_eq!(state["enabled"], false);
            assert_eq!(state["installed"], true);
            Ok(())
        })();
        fs::remove_dir_all(root)?;
        result
    }

    #[test]
    fn recognizes_new_connection_port_without_using_pairing_service() {
        let services = "adb-phone-one _adb-tls-pairing._tcp 192.0.2.10:41234\n\
                        adb-phone-one _adb-tls-connect._tcp 192.0.2.10:37123\n\
                        adb-other-one _adb-tls-connect._tcp 192.0.2.11:37124";
        assert_eq!(
            discovered_addresses(services, "phone"),
            [address("192.0.2.10：37123").unwrap()]
        );
        assert!(address("192.0.2.10:65536").is_err());
    }

    #[test]
    fn only_accepts_the_official_windows_asset_and_compares_version_parts() {
        let digest = "f".repeat(64);
        let mut release = json!({
            "tag_name": "v5.10", "draft": false, "prerelease": false,
            "assets": [{
                "name": "scrcpy-win64-v5.10.zip",
                "browser_download_url": "https://github.com/Genymobile/scrcpy/releases/download/v5.10/scrcpy-win64-v5.10.zip",
                "digest": format!("sha256:{digest}"),
            }],
        });
        let update = check_release(&release, "win64").unwrap();
        let component = Component::Managed {
            version: "5.9.1".into(),
        };
        assert!(update_needed(&component, true, &update));
        assert!(!update_needed(
            &Component::Managed {
                version: "5.10.0".into()
            },
            true,
            &update
        ));
        assert!(check_release(&release, "winarm64").is_err());
        release["assets"][0]["browser_download_url"] = json!("https://example.test/scrcpy.zip");
        assert!(check_release(&release, "win64").is_err());
    }

    #[test]
    fn status_is_read_only_and_disable_keeps_local_settings() -> io::Result<()> {
        let root = std::env::current_dir()?
            .join("target")
            .join(format!("mirror-config-test-{}", std::process::id()));
        fs::create_dir_all(root.parent().unwrap())?;
        fs::create_dir(&root)?;
        let result = (|| {
            let mut mirror = Mirror::default();
            let state = mirror.handle(&root, "GET", "/desktop/mirror", b"")?;
            assert_eq!(state["enabled"], false);
            assert_eq!(fs::read_dir(&root)?.count(), 0);
            assert!(mirror
                .handle(&root, "POST", "/desktop/mirror/import", b"invalid ZIP")
                .is_err());
            assert_eq!(fs::read_dir(&root)?.count(), 0);
            let enabled = mirror.handle(&root, "POST", "/desktop/mirror/enable", b"{}")?;
            assert_eq!(enabled["enabled"], true);
            assert_eq!(enabled["installed"], false);
            assert_eq!(fs::read_dir(&root)?.count(), 1);
            let (platform, _) = package()?;
            let component = root.join(format!("scrcpy-{platform}-v{VERSION}"));
            fs::create_dir(&component)?;
            for file in ["adb.exe", "scrcpy.exe", "scrcpy-server", "SDL3.dll"] {
                fs::write(component.join(file), b"")?;
            }
            let ready = mirror.handle(&root, "POST", "/desktop/mirror/install", b"{}")?;
            assert_eq!(ready["enabled"], true);
            assert_eq!(ready["installed"], true);
            mirror.handle(
                &root,
                "POST",
                "/desktop/mirror/address",
                br#"{"address":"192.0.2.10:37123"}"#,
            )?;
            mirror.handle(&root, "POST", "/desktop/mirror/disable", b"{}")?;
            let state = Mirror::default().handle(&root, "GET", "/desktop/mirror", b"")?;
            assert_eq!(state["enabled"], false);
            assert_eq!(state["installed"], true);
            assert_eq!(state["address"], "192.0.2.10:37123");

            let mut settings = load_config(&root)?;
            settings.component = Component::Local {
                directory: component.clone(),
                version: Some(VERSION.into()),
            };
            settings.enabled = true;
            save_config(&root, &settings)?;
            let state = mirror.handle(&root, "POST", "/desktop/mirror/detect", b"{}")?;
            assert_eq!(state["enabled"], true);
            assert_eq!(state["detected"][0], json!(component));
            assert_eq!(state["componentPath"], json!(component));
            Ok(())
        })();
        fs::remove_dir_all(root)?;
        result
    }
}
