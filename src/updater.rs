//! 升级检测模块：查询 GitHub Releases 的最新版本，并与当前程序版本比较。

use std::time::Duration;

use semver::Version;
use serde::{Deserialize, Serialize};

/// 当前程序版本（来自 Cargo.toml）
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 默认 GitHub 仓库（owner/repo）
pub const DEFAULT_REPO: &str = "vonjia/smpp_tool_rust";

/// GitHub Releases API 中本模块关心的字段
#[derive(Debug, Clone, Deserialize)]
pub struct GithubRelease {
    /// 发布 tag，如 "v0.2.0"
    pub tag_name: String,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub body: String,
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

/// 查询 GitHub 仓库最新 Release 并比较版本。错误以字符串返回，便于直接展示到 GUI。
pub fn check_github(repo: &str) -> Result<CheckResult, String> {
    let repo = normalize_repo(repo)?;
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let body = ureq::get(&url)
        .set("User-Agent", concat!("smpp_tool/", env!("CARGO_PKG_VERSION")))
        .set("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(10))
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => format!("仓库或 Release 不存在: {repo}"),
            ureq::Error::Status(code, _) => format!("GitHub 返回状态码 {code}"),
            e => format!("请求失败: {e}"),
        })?
        .into_string()
        .map_err(|e| format!("读取响应失败: {e}"))?;
    parse_github_release(&body)
}

/// 仓库标识归一化：接受 "owner/repo"、"owner/repo.git" 或仓库主页 URL
pub(crate) fn normalize_repo(input: &str) -> Result<String, String> {
    let s = input.trim();
    if s.is_empty() {
        return Err("GitHub 仓库为空".into());
    }
    let s = s.trim_end_matches('/');
    let s = s.strip_suffix(".git").unwrap_or(s);
    let s = s
        .strip_prefix("https://github.com/")
        .or_else(|| s.strip_prefix("http://github.com/"))
        .or_else(|| s.strip_prefix("github.com/"))
        .unwrap_or(s);
    let parts: Vec<&str> = s.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() != 2 {
        return Err(format!("仓库格式应为 owner/repo: {input}"));
    }
    Ok(format!("{}/{}", parts[0], parts[1]))
}

/// 解析 GitHub Release JSON 并比较版本（纯函数，便于单元测试）。
pub fn parse_github_release(body: &str) -> Result<CheckResult, String> {
    let rel: GithubRelease =
        serde_json::from_str(body).map_err(|e| format!("解析 Release 失败: {e}"))?;
    let tag = rel.tag_name.trim();
    // tag 通常带 v 前缀，如 v0.2.0
    let version = tag
        .strip_prefix('v')
        .or_else(|| tag.strip_prefix('V'))
        .unwrap_or(tag);
    let latest = Version::parse(version).map_err(|_| format!("版本号格式错误: {}", rel.tag_name))?;
    let current = Version::parse(CURRENT_VERSION).expect("内置版本号必须是合法 semver");
    Ok(CheckResult {
        current: CURRENT_VERSION.to_string(),
        latest: version.to_string(),
        update_available: latest > current,
        url: rel.html_url,
        notes: compact_notes(&rel.body),
    })
}

/// 更新说明压缩为单行摘要（换行折叠、超长截断）
fn compact_notes(body: &str) -> String {
    let one_line = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() > 200 {
        let cut: String = one_line.chars().take(200).collect();
        format!("{cut}…")
    } else {
        one_line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_newer_version() {
        let r = parse_github_release(
            r#"{"tag_name":"v99.0.0","html_url":"https://github.com/a/b/releases/tag/v99.0.0","body":"x"}"#,
        )
        .unwrap();
        assert!(r.update_available);
        assert_eq!(r.latest, "99.0.0");
        assert!(r.url.ends_with("v99.0.0"));
    }

    #[test]
    fn same_version_not_available() {
        let json = format!(r#"{{"tag_name":"v{CURRENT_VERSION}"}}"#);
        let r = parse_github_release(&json).unwrap();
        assert!(!r.update_available);
    }

    #[test]
    fn invalid_json_returns_err() {
        assert!(parse_github_release("not json").is_err());
    }

    #[test]
    fn invalid_semver_returns_err() {
        let r = parse_github_release(r#"{"tag_name":"nightly"}"#);
        assert!(r.is_err());
        assert!(r.unwrap_err().contains("版本号格式错误"));
    }

    #[test]
    fn notes_are_compacted() {
        let r = parse_github_release(r#"{"tag_name":"v0.2.0","body":"第一个更新\n\n- 修复 A\n- 修复 B"}"#)
            .unwrap();
        assert_eq!(r.notes, "第一个更新 - 修复 A - 修复 B");
    }

    #[test]
    fn normalizes_repo_forms() {
        assert_eq!(normalize_repo(" vonjia/smpp_tool_rust ").unwrap(), "vonjia/smpp_tool_rust");
        assert_eq!(
            normalize_repo("https://github.com/vonjia/smpp_tool_rust.git").unwrap(),
            "vonjia/smpp_tool_rust"
        );
        assert_eq!(
            normalize_repo("github.com/vonjia/smpp_tool_rust/").unwrap(),
            "vonjia/smpp_tool_rust"
        );
        assert!(normalize_repo("").is_err());
        assert!(normalize_repo("justowner").is_err());
    }
}
