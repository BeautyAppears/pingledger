# 第三方组件许可说明

PingLedger 以 MIT 许可发布（见 [LICENSE](LICENSE)）。下面列出直接依赖及其许可，
全部为宽松许可，可与 MIT 兼容分发。

## Rust 依赖

| 组件 | 版本 | 许可 |
| --- | --- | --- |
| [tauri](https://github.com/tauri-apps/tauri) | 2.x | Apache-2.0 OR MIT |
| [tauri-plugin-dialog](https://github.com/tauri-apps/plugins-workspace) | 2.x | Apache-2.0 OR MIT |
| [serde](https://github.com/serde-rs/serde) / serde_json | 1.x | MIT OR Apache-2.0 |
| [rusqlite](https://github.com/rusqlite/rusqlite) | 0.32 | MIT |
| [rust_xlsxwriter](https://github.com/jmcnamara/rust_xlsxwriter) | 0.104 | MIT OR Apache-2.0 |
| [tempfile](https://github.com/Stebalien/tempfile) | 3.x | MIT OR Apache-2.0 |
| [windows-sys](https://github.com/microsoft/windows-rs) | 0.61 | MIT OR Apache-2.0 |

## 前端依赖

| 组件 | 版本 | 许可 |
| --- | --- | --- |
| [Vue](https://github.com/vuejs/core) | 3.5 | MIT |
| [Naive UI](https://github.com/tusen-ai/naive-ui) | 2.x | MIT |
| [@tauri-apps/api](https://github.com/tauri-apps/tauri) | 2.x | Apache-2.0 OR MIT |
| [@tauri-apps/cli](https://github.com/tauri-apps/tauri) | 2.x | Apache-2.0 OR MIT |
| [Vite](https://github.com/vitejs/vite) | 6.x | MIT |
| [@vitejs/plugin-vue](https://github.com/vitejs/vite-plugin-vue) | 5.x | MIT |
| [TypeScript](https://github.com/microsoft/TypeScript) | 5.x | Apache-2.0 |
| [vue-tsc](https://github.com/vuejs/language-tools) | 3.x | MIT |

## 运行期依赖

- **SQLite**（通过 rusqlite 编译进应用）属于公有领域。
- **Microsoft Edge WebView2 Runtime** 由系统提供，不随本程序分发，适用其自身许可条款。
- Windows 的 `PING.EXE` 仅作为子进程调用，不随本程序分发。

完整的传递依赖清单可用 `cargo tree` 与 `pnpm list --depth Infinity` 生成；
需要机器可读的许可清单时，可运行 `cargo install cargo-license && cargo license`。
