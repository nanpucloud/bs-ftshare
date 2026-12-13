//! 数据源域映射：`{action, domain, as_of, symbols, config}` → FTShare 端点 → 规范行。

use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use thiserror::Error;

use crate::client::{FtShareClient, DEFAULT_BASE, DEFAULT_MIN_INTERVAL_MS};

pub const DEFAULT_API_KEY_ENV: &str = "FTSHARE_API_KEY";
pub const DEFAULT_DAILY_LOOKBACK_DAYS: i64 = 5;
pub const DEFAULT_ACTION_LOOKBACK_DAYS: i64 = 365;

/// 引擎稳定错误码；内核 compiled 泳道按码分派，不解析消息。
#[derive(Debug, Error)]
pub enum EngineError {
    #[error("请求体不是合法 JSON：{0}")]
    InvalidPayload(String),
    #[error("action 只支持 read，收到 {0:?}")]
    InvalidAction(String),
    #[error("缺少 as_of 或格式不是 YYYY-MM-DD[THH:MM:SS]")]
    InvalidAsOf,
    #[error("域 {0:?} 暂不支持；v1 支持 daily / corporate_action")]
    DomainUnsupported(String),
    #[error("域 {0} 需要恰好 1 个标的，收到 {1} 个")]
    SymbolCount(&'static str, usize),
    #[error("未配置 API Key：环境变量 {0} 为空或未设置")]
    MissingApiKey(String),
    #[error("当前套餐无权访问该接口（403 route_not_allowed，不重试）：{0}")]
    PlanBlocked(String),
    #[error("上游调用失败：code={code:?} http={http:?} {message}")]
    Upstream {
        code: Option<i64>,
        http: Option<u16>,
        message: String,
    },
}

impl EngineError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidPayload(_) => "ftshare.invalid_payload",
            Self::InvalidAction(_) => "ftshare.invalid_action",
            Self::InvalidAsOf => "ftshare.invalid_as_of",
            Self::DomainUnsupported(_) => "ftshare.domain_unsupported",
            Self::SymbolCount(..) => "ftshare.symbol_count",
            Self::MissingApiKey(_) => "ftshare.missing_api_key",
            Self::PlanBlocked(_) => "ftshare.plan_blocked",
            Self::Upstream { .. } => "ftshare.upstream",
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Request {
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub as_of: String,
    #[serde(default)]
    pub symbols: Vec<String>,
    #[serde(default)]
    pub config: Config,
}

#[derive(Debug, Default, Deserialize)]
pub struct Config {
    pub base_url: Option<String>,
    pub api_key_env: Option<String>,
    pub lookback_days: Option<i64>,
    pub adjust: Option<String>,
    pub min_interval_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Domain {
    Daily,
    CorporateAction,
}

impl Domain {
    fn parse(raw: &str) -> Result<Self, EngineError> {
        match raw {
            "daily" => Ok(Self::Daily),
            "corporate_action" => Ok(Self::CorporateAction),
            other => Err(EngineError::DomainUnsupported(other.to_string())),
        }
    }

    fn endpoint(self) -> &'static str {
        match self {
            Self::Daily => "/api/v1/market/data/stock-candlesticks",
            Self::CorporateAction => "/api/v1/market/data/stock-dividends",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::CorporateAction => "corporate_action",
        }
    }

    fn default_lookback(self) -> i64 {
        match self {
            Self::Daily => DEFAULT_DAILY_LOOKBACK_DAYS,
            Self::CorporateAction => DEFAULT_ACTION_LOOKBACK_DAYS,
        }
    }
}

#[derive(Debug, serde::Serialize, PartialEq)]
pub struct Row {
    pub symbol: String,
    pub value: f64,
    pub event_time: String,
}

/// 解析并执行一次 `read`；成功返回行，失败返回稳定码错误。
pub async fn run(input: &str) -> Result<Vec<Row>, EngineError> {
    let req: Request =
        serde_json::from_str(input).map_err(|e| EngineError::InvalidPayload(e.to_string()))?;
    if req.action != "read" {
        return Err(EngineError::InvalidAction(req.action));
    }
    let domain = Domain::parse(&req.domain)?;
    if req.symbols.len() != 1 {
        return Err(EngineError::SymbolCount(domain.label(), req.symbols.len()));
    }
    let as_of_ms = parse_as_of(&req.as_of)?;
    let api_key = api_key(&req.config)?;
    let client = FtShareClient::new(
        req.config
            .min_interval_ms
            .unwrap_or(DEFAULT_MIN_INTERVAL_MS),
    );
    let base = req.config.base_url.as_deref().unwrap_or(DEFAULT_BASE);
    let symbol = req.symbols[0].trim().to_string();
    let lookback = req
        .config
        .lookback_days
        .unwrap_or(domain.default_lookback());
    let params = params_for(domain, &symbol, as_of_ms, lookback, &req.config);
    let result = client.get(base, &api_key, domain.endpoint(), &params).await;
    if !result.ok {
        if result.http_status == Some(403) {
            return Err(EngineError::PlanBlocked(
                result.body_hint.unwrap_or_default(),
            ));
        }
        return Err(EngineError::Upstream {
            code: result.code,
            http: result.http_status,
            message: result.message.unwrap_or_default(),
        });
    }
    let mut rows = rows_for(domain, &symbol, &result.data, as_of_ms);
    rows.sort_by(|a, b| a.event_time.cmp(&b.event_time));
    Ok(rows)
}

fn params_for(
    domain: Domain,
    symbol: &str,
    as_of_ms: i64,
    lookback_days: i64,
    cfg: &Config,
) -> Value {
    match domain {
        Domain::Daily => {
            let start = as_of_ms - lookback_days.max(0) * 86_400_000;
            json!({
                "symbol": symbol,
                "interval_unit": "day",
                "adjust_kind": cfg.adjust.as_deref().unwrap_or("none"),
                "since_ts_millis": start.to_string(),
                "until_ts_millis": as_of_ms.to_string(),
            })
        }
        Domain::CorporateAction => {
            let (start, end) = window(as_of_ms, lookback_days);
            json!({
                "symbol": symbol,
                "since_date": start,
                "until_date": end,
                "page": 1,
                "page_size": 200,
            })
        }
    }
}

fn rows_for(domain: Domain, symbol: &str, data: &Value, as_of_ms: i64) -> Vec<Row> {
    records(data)
        .into_iter()
        .filter_map(|item| match domain {
            Domain::Daily => daily_row(symbol, item, as_of_ms),
            Domain::CorporateAction => action_row(symbol, item, as_of_ms),
        })
        .collect()
}

fn daily_row(symbol: &str, item: &Value, as_of_ms: i64) -> Option<Row> {
    let ms = item.get("ts_millis").and_then(Value::as_i64)?;
    if ms > as_of_ms {
        return None;
    }
    let value = number(item.get("close"))?;
    Some(Row {
        symbol: symbol.to_string(),
        value,
        event_time: format_ms(ms),
    })
}

/// 除息日优先；未给除息日时退回公告日（公告日即可知），两者都缺则丢弃。
fn action_row(symbol: &str, item: &Value, as_of_ms: i64) -> Option<Row> {
    let date = item
        .get("ex_dividend_date")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| item.get("ann_date").and_then(Value::as_str))?;
    let ms = parse_date_ms(date)?;
    if ms > as_of_ms {
        return None;
    }
    let value = number(item.get("cash_dividend_ratio"))?;
    Some(Row {
        symbol: symbol.to_string(),
        value,
        event_time: format_ms(ms),
    })
}

/// 兼容 `data` 顶层数组与 `items` / `item` / `list` / `rows` 四种嵌套。
fn records(data: &Value) -> Vec<&Value> {
    if let Value::Array(items) = data {
        return items.iter().collect();
    }
    for key in ["items", "item", "list", "rows"] {
        if let Some(Value::Array(items)) = data.get(key) {
            return items.iter().collect();
        }
    }
    Vec::new()
}

/// FTShare 金额/净值多为字符串保精度；接受 number 或可解析字符串。
fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn api_key(cfg: &Config) -> Result<String, EngineError> {
    let name = cfg
        .api_key_env
        .as_deref()
        .unwrap_or(DEFAULT_API_KEY_ENV)
        .to_string();
    match std::env::var(&name) {
        Ok(value) if !value.trim().is_empty() => Ok(value),
        _ => Err(EngineError::MissingApiKey(name)),
    }
}

fn shanghai() -> FixedOffset {
    FixedOffset::east_opt(8 * 3600).expect("+08:00 是合法偏移")
}

fn parse_as_of(raw: &str) -> Result<i64, EngineError> {
    let naive = NaiveDateTime::parse_from_str(raw.trim(), "%Y-%m-%dT%H:%M:%S")
        .or_else(|_| {
            NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d")
                .map(|date| date.and_hms_opt(0, 0, 0).expect("00:00:00 合法"))
        })
        .map_err(|_| EngineError::InvalidAsOf)?;
    Ok(shanghai()
        .from_local_datetime(&naive)
        .single()
        .expect("+08:00 无夏令时")
        .timestamp_millis())
}

fn parse_date_ms(raw: &str) -> Option<i64> {
    let date = NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d").ok()?;
    let naive = date.and_hms_opt(0, 0, 0)?;
    Some(
        shanghai()
            .from_local_datetime(&naive)
            .single()?
            .timestamp_millis(),
    )
}

fn format_ms(ms: i64) -> String {
    match DateTime::<Utc>::from_timestamp_millis(ms) {
        Some(dt) => dt
            .with_timezone(&shanghai())
            .format("%Y-%m-%dT%H:%M:%S")
            .to_string(),
        None => String::new(),
    }
}

/// `[as_of - lookback_days, as_of]` 的日期窗口，按 Asia/Shanghai 取日。
fn window(as_of_ms: i64, lookback_days: i64) -> (String, String) {
    let as_of = DateTime::<Utc>::from_timestamp_millis(as_of_ms)
        .expect("as_of 由本模块解析，必然合法")
        .with_timezone(&shanghai());
    let start = as_of - chrono::Duration::days(lookback_days.max(0));
    (
        start.format("%Y-%m-%d").to_string(),
        as_of.format("%Y-%m-%d").to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_of_accepts_date_and_datetime() {
        let a = parse_as_of("2026-12-11").unwrap();
        let b = parse_as_of("2026-12-11T00:00:00").unwrap();
        assert_eq!(a, b);
        assert!(parse_as_of("2026/12/11").is_err());
    }

    #[test]
    fn daily_pit_and_string_close() {
        let as_of = parse_as_of("2026-12-11T15:00:00").unwrap();
        let data = json!({"items": [
            {"ts_millis": 1_796_832_000_000_i64, "close": "10.50"},
            {"ts_millis": 1_797_004_800_000_i64, "close": "99.0"},
        ]});
        let rows = rows_for(Domain::Daily, "600519.SH", &data, as_of);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].value, 10.5);
    }

    #[test]
    fn corporate_action_falls_back_to_announcement_date() {
        let as_of = parse_as_of("2026-12-11").unwrap();
        let data = json!({"items": [
            {"ann_date": "2026-12-01", "ex_dividend_date": null, "cash_dividend_ratio": "0.3"},
            {"ann_date": "2026-12-01", "ex_dividend_date": "2026-12-12", "cash_dividend_ratio": "0.9"},
        ]});
        let rows = rows_for(Domain::CorporateAction, "600519.SH", &data, as_of);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].value, 0.3);
        assert_eq!(rows[0].event_time, "2026-12-01T00:00:00");
    }

    #[test]
    fn daily_params_use_millis_window() {
        let as_of = parse_as_of("2026-12-11T15:00:00").unwrap();
        let cfg = Config::default();
        let params = params_for(Domain::Daily, "600519.SH", as_of, 5, &cfg);
        assert_eq!(params["symbol"], "600519.SH");
        assert_eq!(params["interval_unit"], "day");
        assert_eq!(params["until_ts_millis"], as_of.to_string());
        assert_eq!(
            params["since_ts_millis"],
            (as_of - 5 * 86_400_000).to_string()
        );
    }
}
