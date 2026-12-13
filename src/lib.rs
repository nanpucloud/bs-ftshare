//! bs-ftshare 引擎库：`handle` 是 compiled 泳道的唯一入口（JSON 进、JSON 出）。

pub mod client;
pub mod domain;

use serde_json::{json, Value};

/// 处理一次请求；返回 (stdout JSON, 退出码)。成功 `{"rows":[...]}`，失败 `{"error":{code,message}}`。
pub async fn handle(input: &str) -> (Value, i32) {
    match domain::run(input).await {
        Ok(rows) => (json!({"rows": rows}), 0),
        Err(error) => (
            json!({"error": {"code": error.code(), "message": error.to_string()}}),
            1,
        ),
    }
}
