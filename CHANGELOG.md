# 更新日志

格式遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，
版本遵循 [SemVer 2.0.0](https://semver.org/lang/zh-CN/)。版本策略见 `docs/版本策略-v1.md`。

## [0.1.0] - 2026-12-13

### 新增

- HTTP 引擎：GET + `FTSHARE_API_KEY` + 信封 `code ∈ {200,0}` + 10 QPS 串行闸
  （移植自 `protocol-ftshare`，Apache-2.0，固定 commit `a6643ef14`，见 `NOTICE`）。
- 403 套餐边界独立错误码 `ftshare.plan_blocked`：**不重试、不降级**。
- `daily` 域：`/api/v1/market/data/stock-candlesticks`，单码日线，按 `as_of` 做 PIT 过滤。
- `corporate_action` 域：`/api/v1/market/data/stock-dividends`；除息日缺失时退回公告日。
- compiled 泳道 JSON stdin/stdout 协议，稳定错误码 `ftshare.*`（8 个，见 README）。
- 版本管理：`manifest.proposed.json` 的 `version`/`api` 字段、`--version` 输出、
  `tests/version.rs` 一致性机检、`scripts/release.sh`、CI。

### 未支持

- `tick` / `fundamental` / `fx` 域显式拒绝（`ftshare.domain_unsupported`），不返回假数据。
- 铂书装载：compiled 泳道尚未落地，当前不能被 `/data.html` 选为数据源。
- FTShare 端点目录共 243 个（SDK v1.0.11 元数据），v1 只接与铂书五域对得上的 2 个。