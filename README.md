# bs-ftshare-engine

铂书（boshu）FTShare（market.ft.tech/gateway）数据源引擎：一个 Rust 单二进制，JSON stdin/stdout 进出，
目标形态是铂书插件的 **compiled 泳道**（`abi: "compiled"`）。

## 现在能做什么

| 项 | 状态 |
|---|---|
| HTTP 引擎（GET + `FTSHARE_API_KEY` + 信封 `code∈{200,0}` + 10 QPS 串行闸） | 已实现，移植自 `protocol-ftshare`（Apache-2.0，见 `NOTICE`） |
| `daily` 域（`/api/v1/market/data/stock-candlesticks`，单码、日线、PIT 过滤） | 已实现 |
| `corporate_action` 域（`/api/v1/market/data/stock-dividends`） | 已实现；除息日缺失时退回公告日 |
| `tick` / `fundamental` / `fx` | 显式拒绝（`ftshare.domain_unsupported`），不返回假数据 |
| 403 套餐边界 | 独立错误码 `ftshare.plan_blocked`，**不重试、不降级** |
| 被铂书直接装载 | **还不行**：铂书缺 compiled 泳道、数据源 ABI 缺 `symbols`/`config`/密钥通道 |

端点目录共 243 个（SDK v1.0.11 元数据），v1 只接与铂书五域对得上的两个；
其余端点等数据源 ABI v2 与配置面落地后再按需扩展，不一次性铺开。

## 协议

stdin 一个 JSON 对象，stdout 一个 JSON 对象。

请求：

```json
{
  "action": "read",
  "domain": "daily",
  "as_of": "2026-12-11T15:00:00",
  "symbols": ["600519.SH"],
  "config": {
    "base_url": "https://market.ft.tech/gateway/",
    "api_key_env": "FTSHARE_API_KEY",
    "lookback_days": 5,
    "adjust": "none",
    "min_interval_ms": 100
  }
}
```

成功（退出码 0）：

```json
{"rows": [{"symbol": "600519.SH", "value": 10.5, "event_time": "2026-12-10T00:00:00"}]}
```

失败（退出码 1）：

```json
{"error": {"code": "ftshare.plan_blocked", "message": "当前套餐无权访问该接口（403 route_not_allowed，不重试）：…"}}
```

稳定错误码：`ftshare.invalid_payload`、`ftshare.invalid_action`、`ftshare.invalid_as_of`、
`ftshare.domain_unsupported`、`ftshare.symbol_count`、`ftshare.missing_api_key`、
`ftshare.plan_blocked`、`ftshare.upstream`。

约定：

- 单码约束：v1 用单标端点，一次请求恰好 1 个标的；10 QPS 闸在进程内串行。
- 数值：FTShare 金额/净值是字符串，引擎按十进制文本转 `f64`；不做跨端点单位换算。
- PIT：只返回 `event_time <= as_of` 的行，`as_of` 按 `Asia/Shanghai` 解释。
- `corporate_action` 的事件时间：优先 `ex_dividend_date`，为空退回 `ann_date`；两者都缺则丢弃。
- Key 只从环境变量（默认 `FTSHARE_API_KEY`）读，**不接受**放在请求体里，也不写 stdout/stderr。
- 403 是套餐边界：不重试、不降级、不拿免费数据冒充付费能力。
- 10 QPS 是参考实现口径；上游长期 QPS 未实测（P0-7 明确记录）。

## 构建与测试

```bash
cargo test --offline        # 6 单测 + 9 端到端（本地 mock HTTP，不联网）
cargo build --release --offline
./target/release/bs-ftshare-engine <<'EOF'
{"action":"read","domain":"fundamental","as_of":"2026-12-11","symbols":["600519.SH"]}
EOF
```

release 二进制约 3.9 MB，低于插件包单文件 50 MB 上限。

## 与铂书的接线（未完成，分两块）

1. **编译型泳道**：`manifest` 用 `abi: "compiled"` + `entry` 指向二进制 + `sandbox` 声明；
   安装器验签覆盖二进制字节，装载器 spawn 二进制并喂 JSON。当前铂书对 `compiled`
   一律 `LANE_UNSUPPORTED`（`src/boshu/plugins/context.py`），且安装器只认 `plugin.py`。
2. **数据源 ABI v2**：当前数据页只传 `{action, domain, as_of}`；需要加 `symbols` 与 `config`，
   并给官方编译插件一条密钥通道（建议内核从 secrets 注入环境变量，记为 SEC-4 官方档例外）。

两块落地前，本引擎只能手工跑通，不能被 `/data.html` 选为权威源。
`manifest.proposed.json` 是目标形态的示例，不是当前可安装的清单。

## 许可

Apache-2.0。移植来源与范围见 `NOTICE`。数据服务授权/再分发另计（SDK 是 MIT，数据不是）。
