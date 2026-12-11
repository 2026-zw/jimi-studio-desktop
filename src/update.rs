use std::io;

use serde_json::{json, Value};

const REPO: &str = "Lukazan001/jimi-studio-desktop";
const CURRENT: &str = env!("CARGO_PKG_VERSION");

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
        (301 | 302 | 303 | 307 | 308, Some(location)) => evaluate(&location),
        (404, _) => Ok(json!({"current":CURRENT,"available":false,"unpublished":true})),
        _ => Err(io::Error::other(format!(
            "GitHub 检查更新失败（HTTP {status}）"
        ))),
    }
}

pub fn open(tag: &str) -> io::Result<()> {
    if version(tag).is_none() || tag.len() > 64 {
        return Err(io::Error::other("更新版本无效"));
    }
    crate::window::open_external(&format!("https://github.com/{REPO}/releases/tag/{tag}"))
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
}
