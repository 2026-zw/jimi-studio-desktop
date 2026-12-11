use std::io;

use serde_json::{json, Value};

const REPO: &str = "Lukazan001/jimi-studio-desktop";
const CURRENT: &str = env!("CARGO_PKG_VERSION");

fn version(value: &str) -> Option<[u64; 3]> {
    let components: Vec<_> = value
        .trim_start_matches('v')
        .split('.')
        .map(str::parse::<u64>)
        .collect::<Result<_, _>>()
        .ok()?;
    components.try_into().ok()
}

fn evaluate(release: &Value) -> io::Result<Value> {
    let tag = release["tag_name"].as_str().unwrap_or_default();
    let latest = version(tag).ok_or_else(|| io::Error::other("GitHub 返回了无法识别的版本号"))?;
    let published = release["draft"] != true && release["prerelease"] != true;
    Ok(
        json!({"current":CURRENT,"latest":tag,"available":published && latest > version(CURRENT).unwrap(),
        "notes":release["body"].as_str().unwrap_or_default().chars().take(4000).collect::<String>(),
        "url": format!("https://github.com/{REPO}/releases/tag/{tag}")}),
    )
}

pub fn check() -> io::Result<Value> {
    let (status, body) = crate::http_tester::github_release(REPO)?;
    match status {
        200 => evaluate(&serde_json::from_str(&body)?),
        404 => Ok(json!({"current":CURRENT,"available":false,"unpublished":true})),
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
    fn updates_compare_digits_and_ignore_prereleases() {
        assert_eq!(
            evaluate(&json!({"tag_name":"v0.12.0","prerelease":false})).unwrap()["available"],
            true
        );
        assert_eq!(
            evaluate(&json!({"tag_name":"v0.1.0","prerelease":false})).unwrap()["available"],
            false
        );
        assert_eq!(
            evaluate(&json!({"tag_name":"v9.9.0","prerelease":true})).unwrap()["available"],
            false
        );
        assert!(version("v0.1.0/elsewhere").is_none());
    }
}
