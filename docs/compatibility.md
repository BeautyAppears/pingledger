# 数据与接口兼容策略

PingLedger 只做本地存储，升级时最重要的约束是：**新版本必须能打开旧数据，不能静默丢弃用户的历史和设置**。应用版本与数据库 schema 版本相互独立，只有表结构变化时才需要升 schema。

## 版本关系

- 应用版本使用语义化版本（0.1.2、0.2.0、1.0.0…）。
- SQLite 的 `PRAGMA user_version` 是 schema 版本，当前为 **2**（`src-tauri/src/database.rs` 的 `SCHEMA_VERSION`）。
- 配置文件是 `settings` 表里的一段 JSON，没有独立文件版本号；新增字段必须带默认值。

## 数据库

- 迁移只允许增量变更：新增表、新增列、回填数据；不删除、不重命名、不复用已有列。
- 所有迁移步骤必须在同一个事务中完成，失败时回滚，不能留下半迁移状态。
- 升级前自动备份为 `pingledger.db.bak-v<旧版本>`，使用 SQLite backup API（包含 WAL 中尚未 checkpoint 的数据），备份成功后才会执行迁移。同名备份已存在时保留第一次的备份。
- 新应用必须能打开所有旧 schema；旧应用打开新 schema 时由 `migrate()` 拒绝并提示，不要尝试写入。
- 每次升 `SCHEMA_VERSION` 都必须补一条测试：用上一版 schema 和代表性数据启动，断言数据保留且新结构可用。现有测试见 `src-tauri/src/database.rs` 的 `migrates_original_schema_with_data_and_stable_order`、`rejects_partial_and_future_schemas_without_migrating`。

## 配置 JSON

- 只允许新增字段，并在 `src/settings.ts` 的 `readSettings()` 里提供安全默认值；不重命名、不复用已有键。
- 旧配置缺少新字段、包含未知字段、字段值非法时，都应回落到默认值而不是启动失败；`tests/settings.test.ts` 覆盖这些情况。
- Rust 侧只读取自己需要的字段（如 `monitor::SettingsFile` 的 `hosts`），新增字段不能破坏这部分反序列化。

## 导出与外部数据

- XLSX 的 `name`/`host`/`group` 以及 `ts (UTC)`/`ms`/`status` 是稳定契约；新列只能追加在右侧，不删除、不改名、不重排已有列。
- 「复制 JSON」的 `name`、`host`、`stats.count/averageMs/minMs/maxMs/p95Ms/lossPercent/jitterMs` 是稳定契约；新指标只能追加。
- Tauri 命令和事件属于应用内部接口，前后端一起发布，不承诺跨应用版本兼容；真正的外部契约是 SQLite 文件、配置 JSON、XLSX 和剪贴板 JSON。

## 无法兼容时

- 优先在当前主版本内写迁移；如果迁移风险或成本确实过高，**升主版本**（例如 2.0.0），不要用删除/重建表来绕过。
- 启动时检测到数据库 schema 高于当前应用支持的范围，必须明确提示：数据由更新版本创建、当前支持的最高 schema、数据路径，并建议使用新版应用或先备份 `data`。
- 任何情况下都不能自动删除、重置或覆盖用户数据库；备份文件和旧版本应用是回退手段。
- 应用版本与 schema 版本不是一一对应；不要仅凭应用版本号决定能否打开数据库。

## 发布检查清单

1. 同步 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json`（以及 `Cargo.lock` 中的本地包版本）。
2. 判断是否需要升 `SCHEMA_VERSION`；如果升，必须补旧库升级测试。
3. 运行 `pnpm typecheck`、`pnpm test`、`pnpm build`、`cargo test --locked`。
4. 用上一版数据库实际启动一次，确认目标、设置、历史、结果组和导出正常。
5. 确认升级前备份文件生成，且新版能正常读取备份。
6. 推送 `main`，CI 通过后再打并推送版本标签。

## 用户升级

- ZIP 解压后为 `pingledger/pingledger.exe`，数据在 `pingledger/data/pingledger.db`；升级时保留 `data`。
- 从 0.1.1（exe 与 `data` 同级）升级到 0.1.2 时，先把旧 `data` 移入新的 `pingledger/` 目录，再用新 ZIP 覆盖 exe。
- 替换整个文件夹前先备份 `data`；不要用旧版应用打开新版数据库。
