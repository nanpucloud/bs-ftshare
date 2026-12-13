//! 端到端协议测试：本地 mock HTTP 服务 + 真实 reqwest 调用，不联网、不碰生产 Key。

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use bs_ftshare_engine::handle;
use serde_json::{json, Value};

const AS_OF: &str = "2026-12-11T15:00:00";

struct Mock {
    base_url: String,
    requests: Arc<Mutex<Vec<String>>>,
    handle: JoinHandle<()>,
}

impl Mock {
    fn start(bodies: Vec<String>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&requests);
        let handle = std::thread::spawn(move || {
            for body in bodies {
                let (mut stream, _) = listener.accept().expect("accept");
                let request = read_request(&mut stream);
                seen.lock().expect("lock").push(request);
                let _ = stream.write_all(body.as_bytes());
            }
        });
        Self {
            base_url: format!("http://{addr}/gateway/"),
            requests,
            handle,
        }
    }

    fn count(&self) -> usize {
        self.requests.lock().expect("lock").len()
    }

    fn first_request(&self) -> String {
        self.requests
            .lock()
            .expect("lock")
            .first()
            .cloned()
            .unwrap_or_default()
    }

    fn finish(self) {
        self.handle.join().expect("mock 线程");
    }
}

fn read_request(stream: &mut TcpStream) -> String {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 1024];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buf).to_string()
}

fn http_ok(body: &Value) -> String {
    let text = body.to_string();
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        text.len(),
        text
    )
}

fn http_status(code: u16, body: &str) -> String {
    format!(
        "HTTP/1.1 {code} ERROR\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    )
}

fn request(base_url: &str, env_name: &str, extra: Value) -> String {
    let mut payload = json!({
        "action": "read",
        "domain": "daily",
        "as_of": AS_OF,
        "symbols": ["600519.SH"],
        "config": {
            "base_url": base_url,
            "api_key_env": env_name,
            "min_interval_ms": 0,
        },
    });
    if let Value::Object(extra) = extra {
        for (k, v) in extra {
            payload[k] = v;
        }
    }
    payload.to_string()
}

#[tokio::test]
async fn daily_success_filters_pit_and_parses_string_close() {
    std::env::set_var("BS_FTSHARE_TEST_KEY_DAILY", "test-key");
    let body = http_ok(&json!({
        "code": 200,
        "msg": "ok",
        "data": {"items": [
            {"ts_millis": 1_796_832_000_000_i64, "close": "10.50"},
            {"ts_millis": 1_797_004_800_000_i64, "close": "99.0"},
        ]},
    }));
    let mock = Mock::start(vec![body]);
    let out = request(&mock.base_url, "BS_FTSHARE_TEST_KEY_DAILY", json!({}));
    let (value, code) = handle(&out).await;
    mock.finish();
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["rows"].as_array().map(Vec::len), Some(1));
    assert_eq!(value["rows"][0]["symbol"], "600519.SH");
    assert_eq!(value["rows"][0]["value"], 10.5);
    assert_eq!(value["rows"][0]["event_time"], "2026-12-10T00:00:00");
}

#[tokio::test]
async fn daily_request_carries_millis_window_and_interval() {
    std::env::set_var("BS_FTSHARE_TEST_KEY_PARAMS", "test-key");
    let body = http_ok(&json!({"code": 200, "data": {"items": []}}));
    let mock = Mock::start(vec![body]);
    let out = request(&mock.base_url, "BS_FTSHARE_TEST_KEY_PARAMS", json!({}));
    let (_, code) = handle(&out).await;
    assert_eq!(code, 0);
    let sent = mock.first_request();
    assert!(sent.contains("interval_unit=day"), "{sent}");
    assert!(sent.contains("adjust_kind=none"), "{sent}");
    assert!(sent.contains("until_ts_millis=1796972400000"), "{sent}");
    assert!(sent.contains("symbol=600519.SH"), "{sent}");
    mock.finish();
}

#[tokio::test]
async fn code_zero_is_also_success() {
    std::env::set_var("BS_FTSHARE_TEST_KEY_ZERO", "test-key");
    let body = http_ok(&json!({
        "code": 0,
        "data": {"items": [{"ts_millis": 1_796_832_000_000_i64, "close": "7.0"}]},
    }));
    let mock = Mock::start(vec![body]);
    let out = request(&mock.base_url, "BS_FTSHARE_TEST_KEY_ZERO", json!({}));
    let (value, code) = handle(&out).await;
    mock.finish();
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["rows"][0]["value"], 7.0);
}

#[tokio::test]
async fn http_403_is_plan_blocked_and_not_retried() {
    std::env::set_var("BS_FTSHARE_TEST_KEY_403", "test-key");
    let body = http_status(
        403,
        "{\"code\":403,\"data\":{\"reason\":\"当前套餐无权访问该接口\"},\"msg\":\"route_not_allowed\"}",
    );
    let mock = Mock::start(vec![body]);
    let out = request(&mock.base_url, "BS_FTSHARE_TEST_KEY_403", json!({}));
    let (value, code) = handle(&out).await;
    assert_eq!(code, 1);
    assert_eq!(value["error"]["code"], "ftshare.plan_blocked");
    assert!(value["error"]["message"]
        .as_str()
        .unwrap_or("")
        .contains("套餐无权访问"));
    assert_eq!(mock.count(), 1, "403 不应重试");
    mock.finish();
}

#[tokio::test]
async fn upstream_code_fails_fast_without_retry() {
    std::env::set_var("BS_FTSHARE_TEST_KEY_400", "test-key");
    let body = http_ok(&json!({"code": 400, "msg": "参数错误", "data": null}));
    let mock = Mock::start(vec![body]);
    let out = request(&mock.base_url, "BS_FTSHARE_TEST_KEY_400", json!({}));
    let (value, code) = handle(&out).await;
    assert_eq!(code, 1);
    assert_eq!(value["error"]["code"], "ftshare.upstream");
    assert_eq!(mock.count(), 1, "非成功 code 不应重试");
    mock.finish();
}

#[tokio::test]
async fn missing_api_key_is_a_stable_error() {
    let out = request(
        "http://127.0.0.1:9/gateway/",
        "BS_FTSHARE_TEST_KEY_UNSET",
        json!({}),
    );
    let (value, code) = handle(&out).await;
    assert_eq!(code, 1);
    assert_eq!(value["error"]["code"], "ftshare.missing_api_key");
}

#[tokio::test]
async fn unsupported_domain_is_explicit() {
    std::env::set_var("BS_FTSHARE_TEST_KEY_DOMAIN", "test-key");
    let out = request(
        "http://127.0.0.1:9/gateway/",
        "BS_FTSHARE_TEST_KEY_DOMAIN",
        json!({"domain": "tick"}),
    );
    let (value, code) = handle(&out).await;
    assert_eq!(code, 1);
    assert_eq!(value["error"]["code"], "ftshare.domain_unsupported");
}

#[tokio::test]
async fn symbol_count_is_enforced() {
    std::env::set_var("BS_FTSHARE_TEST_KEY_SYMBOL", "test-key");
    let out = request(
        "http://127.0.0.1:9/gateway/",
        "BS_FTSHARE_TEST_KEY_SYMBOL",
        json!({"symbols": ["600519.SH", "000001.SZ"]}),
    );
    let (value, code) = handle(&out).await;
    assert_eq!(code, 1);
    assert_eq!(value["error"]["code"], "ftshare.symbol_count");
}

#[tokio::test]
async fn invalid_action_is_rejected() {
    std::env::set_var("BS_FTSHARE_TEST_KEY_ACTION", "test-key");
    let out = request(
        "http://127.0.0.1:9/gateway/",
        "BS_FTSHARE_TEST_KEY_ACTION",
        json!({"action": "write"}),
    );
    let (value, code) = handle(&out).await;
    assert_eq!(code, 1);
    assert_eq!(value["error"]["code"], "ftshare.invalid_action");
}
