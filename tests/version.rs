//! 版本一致性机检：二进制常量 / manifest / CHANGELOG / 命名规则。
//!
//! `VERSION` 由 `Cargo.toml` 编译期注入（`env!("CARGO_PKG_VERSION")`），其余载体必须与它一致；
//! 任一不一致即 `cargo test` 变红，发布脚本与 CI 复用同一判定。

use std::fs;
use std::path::PathBuf;

use bs_ftshare_engine::{ABI, API_VERSION, COMPAT, PLUGIN_ID, VERSION};
use serde_json::Value;

/// 清单文件名：compiled 泳道落地前保持 `proposed` 口径，落地后改名 `manifest.json`。
const MANIFEST: &str = "manifest.proposed.json";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn manifest() -> Value {
    let text = fs::read_to_string(root().join(MANIFEST)).expect("读 manifest 失败");
    serde_json::from_str(&text).expect("manifest 必须是合法 JSON")
}

fn is_semver(value: &str) -> bool {
    let core = value.split(['-', '+']).next().unwrap_or_default();
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            !part.is_empty()
                && part.chars().all(|c| c.is_ascii_digit())
                && (part.len() == 1 || !part.starts_with('0'))
        })
}

fn is_valid_plugin_id(id: &str) -> bool {
    let Some(rest) = id.strip_prefix("bs-") else {
        return false;
    };
    let mut chars = rest.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_lowercase() || first.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && rest.len() <= 61
}

#[test]
fn version_is_semver() {
    assert!(is_semver(VERSION), "VERSION 不是 SemVer：{VERSION}");
}

#[test]
fn manifest_matches_binary_constants() {
    let data = manifest();
    assert_eq!(data["id"], PLUGIN_ID);
    assert_eq!(data["version"], VERSION);
    assert_eq!(data["abi"], ABI);
    assert_eq!(data["api"], API_VERSION);
    assert_eq!(data["compat"], COMPAT);
}

#[test]
fn plugin_id_follows_boshu_rule() {
    assert!(is_valid_plugin_id(PLUGIN_ID), "id 不匹配铂书规则：{PLUGIN_ID}");
}

#[test]
fn config_schema_file_exists() {
    let data = manifest();
    let schema = data["config_schema"].as_str().expect("config_schema 必须是字符串");
    let path = root().join(schema);
    assert!(path.is_file(), "config_schema 不存在：{}", path.display());
}

#[test]
fn changelog_head_matches_version() {
    let text = fs::read_to_string(root().join("CHANGELOG.md")).expect("读 CHANGELOG 失败");
    let head = text
        .lines()
        .find_map(|line| line.strip_prefix("## ["))
        .and_then(|rest| rest.split(']').next())
        .expect("CHANGELOG 缺 `## [版本]` 首条");
    assert_eq!(head, VERSION, "CHANGELOG 首条与 Cargo 版本不一致");
}
