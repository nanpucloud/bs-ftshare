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
| 被铂书直接装载 | **可用**（B72 编译型泳道，仅官方档；签名需官方私钥） |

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
cargo test --offline        # 6 单测 + 9 端到端（本地 mock HTTP）+ 5 版本机检，不联网
cargo build --release --offline
./target/release/bs-ftshare-engine <<'EOF'
{"action":"read","domain":"fundamental","as_of":"2026-12-11","symbols":["600519.SH"]}
EOF
```

release 二进制约 3.9 MB，低于插件包单文件 50 MB 上限。

## 版本管理

- 单一真源是 `Cargo.toml` 的 `version`；`--version`、`manifest.proposed.json`、`CHANGELOG.md`
  与 git tag 由 `tests/version.rs` 机检，不一致即 `cargo test` 变红。
- 发布用 `scripts/release.sh`（测试 → release 构建 → `dist/` 打包 + `SHA256SUMS` → annotated tag）；
  签名必须离线人工完成，脚本不接触私钥。
- 版本规则、兼容矩阵、升级/回滚流程见 `docs/版本策略-v1.md`。

## 接入铂书（B72 已支持）

1. `cargo build --release`，把二进制放进插件包（`bin/` 下），按 `manifest.proposed.json` 写清单：
   `abi: "compiled"`、`entry: "bin/<engine>"`、`sandbox`、`secrets`（如 `["FTSHARE_API_KEY"]`）。
2. 用官方私钥对 **二进制字节** 签名，填 `public_key`/`signature`；公钥必须同时在该用户
   `config/whitelist.json` 的 `allowed` 与 `official` 里。
3. zip 根目录放 `manifest.json`、`bin/<engine>`、`config.schema.json`，在 `/plugins.html`
   或 `POST /api/plugins/install` 安装；`boshu plugins` 应显示 `loaded`。
4. 需要 Key 时，把同名键写进 `secrets/*.toml`（0600）；内核只对官方 compiled 插件
   注入 `manifest.secrets` 声明的环境变量。
5. 插件配置放 `config/plugins/<id>.json`（只读，无 UI）；数据页填标的后点“读取”。

`manifest.proposed.json` 是待签名口径（compiled 泳道落地后改名 `manifest.json`），
`public_key`/`signature` 需用官方密钥补齐。

## 许可

Apache-2.0。移植来源与范围见 `NOTICE`。数据服务授权/再分发另计（SDK 是 MIT，数据不是）。
