//! 升级检测模块：从 JSON URL 拉取最新版本信息，并与当前程序版本比较。

use semver::Version;
use serde::{Deserialize, Serialize};

/// 当前程序版本（来自 Cargo.toml）
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 服务端升级清单格式：{"version": "0.2.0", "url": "...", "notes": "..."}
#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseInfo {
    pub version: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub notes: String,
}

/// 一次检查的结果（可持久化到本地 config.json）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CheckResult {
    pub current: String,
    pub latest: String,
    pub update_available: bool,
    pub url: String,
    pub notes: String,
}

/// 拉取升级清单并比较版本。错误以字符串返回，便于直接展示到 GUI。
pub fn check_update(url: &str) -> Result<CheckResult, String> {
    let body = ureq::get(url)
        .timeout(std::time::Duration::from_secs(10))
        .call()
        .map_err(|e| format!("请求失败: {e}"))?
        .into_string()
        .map_err(|e| format!("读取响应失败: {e}"))?;
    parse_and_compare(&body)
}

/// 解析 JSON 并与当前版本比较（纯函数，便于单元测试）。
pub fn parse_and_compare(body: &str) -> Result<CheckResult, String> {
    let info: ReleaseInfo =
        serde_json::from_str(body).map_err(|e| format!("解析升级清单失败: {e}"))?;
    let latest =
        Version::parse(&info.version).map_err(|_| format!("版本号格式错误: {}", info.version))?;
    let current = Version::parse(CURRENT_VERSION).expect("内置版本号必须是合法 semver");
    Ok(CheckResult {
        current: CURRENT_VERSION.to_string(),
        latest: info.version,
        update_available: latest > current,
        url: info.url,
        notes: info.notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_newer_version() {
        let r = parse_and_compare(r#"{"version":"99.0.0","url":"http://a/b.exe","notes":"x"}"#)
            .unwrap();
        assert!(r.update_available);
        assert_eq!(r.latest, "99.0.0");
    }

    #[test]
    fn same_version_not_available() {
        let json = format!(r#"{{"version":"{CURRENT_VERSION}"}}"#);
        let r = parse_and_compare(&json).unwrap();
        assert!(!r.update_available);
    }

    #[test]
    fn invalid_json_returns_err() {
        assert!(parse_and_compare("not json").is_err());
    }

    #[test]
    fn invalid_semver_returns_err() {
        let r = parse_and_compare(r#"{"version":"abc"}"#);
        assert!(r.is_err());
        assert!(r.unwrap_err().contains("版本号格式错误"));
    }
}
