//! FTShare HTTP 引擎：GET + `FTSHARE_API_KEY` + 信封（`code ∈ {200,0}`）+ 10 QPS 串行闸。
//!
//! 移植自 protocol-ftshare（Apache-2.0，见 NOTICE）。与参考实现的差异：
//! - 限速闸改为每客户端一个（参考实现是进程级 static，测试/多客户端会互相拖慢）；
//! - 基址可配（测试用本地 mock），默认与参考实现一致；
//! - 403 套餐边界原样带回，**不重试**（参考实现同样不重试）。

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

pub const DEFAULT_BASE: &str = "https://market.ft.tech/gateway/";
pub const DEFAULT_MIN_INTERVAL_MS: u64 = 1000 / 10;
const GATEWAY_PREFIX: &str = "gateway/";

/// 一次调用完整信封的结果；`ok=false` 时 `code`/`message`/`http_status` 尽量带回。
#[derive(Debug, Serialize)]
pub struct CallResult {
    pub ok: bool,
    pub data: Value,
    pub code: Option<i64>,
    pub message: Option<String>,
    pub http_status: Option<u16>,
    /// 403 时的响应正文片段（供上层标 `blocked_by_plan`，不回显整包）。
    pub body_hint: Option<String>,
}

pub struct FtShareClient {
    http: reqwest::Client,
    min_interval: Duration,
    last: Mutex<Option<Instant>>,
}

impl FtShareClient {
    pub fn new(min_interval_ms: u64) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("ftshare HTTP 客户端构建失败（结构性依赖）");
        Self {
            http,
            min_interval: Duration::from_millis(min_interval_ms),
            last: Mutex::new(None),
        }
    }

    pub async fn get(&self, base: &str, api_key: &str, path: &str, params: &Value) -> CallResult {
        self.rate_limit().await;
        let base = if base.trim().is_empty() {
            DEFAULT_BASE
        } else {
            base.trim()
        };
        let url = format!("{}{}", base, normalize_path(path));
        let pairs = json_params_to_pairs(params);
        let mut req = self
            .http
            .get(&url)
            .header("FTSHARE_API_KEY", api_key)
            .header("Accept", "application/json");
        if !pairs.is_empty() {
            req = req.query(&pairs);
        }
        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                return failure(None, format!("{e}"), None, None);
            }
        };
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        if status == 403 {
            return failure(
                Some(403),
                "route_not_allowed".to_string(),
                Some(403),
                Some(text.chars().take(300).collect()),
            );
        }
        let envelope: Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(e) => {
                return failure(None, format!("响应不是 JSON: {e}"), Some(status), None);
            }
        };
        let code = envelope.get("code").and_then(Value::as_i64).unwrap_or(0);
        if code == 200 || code == 0 {
            return CallResult {
                ok: true,
                data: envelope.get("data").cloned().unwrap_or(Value::Null),
                code: Some(code),
                message: None,
                http_status: Some(status),
                body_hint: None,
            };
        }
        failure(
            Some(code),
            envelope
                .get("msg")
                .or_else(|| envelope.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("上游返回非成功 code")
                .to_string(),
            Some(status),
            None,
        )
    }

    /// 10 QPS 串行闸：距上次调用不足最小间隔则 sleep 补足。
    async fn rate_limit(&self) {
        let wait = {
            let mut guard = self.last.lock().unwrap_or_else(|p| p.into_inner());
            let now = Instant::now();
            let wait = match *guard {
                Some(last) => {
                    let elapsed = now.duration_since(last);
                    if elapsed < self.min_interval {
                        Some(self.min_interval - elapsed)
                    } else {
                        None
                    }
                }
                None => None,
            };
            *guard = Some(now);
            wait
        };
        if let Some(d) = wait {
            tokio::time::sleep(d).await;
        }
    }
}

fn failure(
    code: Option<i64>,
    message: String,
    http_status: Option<u16>,
    body_hint: Option<String>,
) -> CallResult {
    CallResult {
        ok: false,
        data: Value::Null,
        code,
        message: Some(message),
        http_status,
        body_hint,
    }
}

fn normalize_path(path: &str) -> String {
    let mut clean = path.trim_start_matches('/').to_string();
    if let Some(stripped) = clean.strip_prefix(GATEWAY_PREFIX) {
        clean = stripped.to_string();
    }
    clean
}

fn json_params_to_pairs(params: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Value::Object(map) = params {
        for (k, v) in map {
            push_param(&mut out, k, v);
        }
    }
    out
}

fn push_param(out: &mut Vec<(String, String)>, key: &str, value: &Value) {
    match value {
        Value::Null => {}
        Value::String(s) => out.push((key.to_string(), s.clone())),
        Value::Bool(b) => out.push((key.to_string(), b.to_string())),
        Value::Number(n) => out.push((key.to_string(), n.to_string())),
        Value::Array(items) => {
            for it in items {
                push_param(out, key, it);
            }
        }
        Value::Object(_) => out.push((key.to_string(), value.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn path_strips_gateway_prefix() {
        assert_eq!(normalize_path("gateway/api/x"), "api/x");
        assert_eq!(normalize_path("/api/x"), "api/x");
        assert_eq!(normalize_path("api/x"), "api/x");
    }

    #[test]
    fn params_expand_arrays() {
        let pairs = json_params_to_pairs(&json!({"a": ["1", "2"], "n": 3}));
        assert!(pairs.contains(&("a".to_string(), "1".to_string())));
        assert!(pairs.contains(&("a".to_string(), "2".to_string())));
        assert!(pairs.contains(&("n".to_string(), "3".to_string())));
    }
}
