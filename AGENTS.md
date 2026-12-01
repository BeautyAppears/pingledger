# PingLedger 开发约定

先读 [README.md](README.md) 了解打包、数据存放与验收。

- 保持 Windows 优先、低资源占用和本地存储。用真实探测验收网络功能。
- 变更数据库前明确迁移策略，保留现有配置和历史。新增遥测、账户或远程服务须有明确需求。具体规则见 [docs/compatibility.md](docs/compatibility.md)。
- 明确新需求的范围与验收条件，核对新增依赖的 API 和许可。变更后运行相关检查、同步 README 并报告未执行项。
