# LANCET

本仓库提供面向 Linux 软件工作区的 [CXP 节点](docs/architecture/lancet-node/README.md) `lancet-node`。

> **警告**：项目处于早期搭建与快速迭代阶段，接口、配置和实现仍会有破坏性调整，请勿用于生产环境。
>
> 本项目主要由 Code Agents 驱动，个人开发者实力有限，使用前风险自斟。

## 定位与状态

`lancet-node` 通过 [CXP v2](https://github.com/Skyline10124/lattice/blob/994b99e377adeb3ef18444701a0df98ca23d8267/docs/architecture/cxp/protocol.md) 提供文件读取、搜索、写入、编辑、进程和管道操作。节点按工作目录与执行环境授权，报告可用技能，持久保存每次调用的回执。

## 启动

按[节点配置](docs/architecture/lancet-node/config.md)准备配置文件。只授予工作目录时，可在仓库根目录运行以下命令。

```sh
cargo build -p lancet-node
target/debug/lancet-node /绝对路径/node.toml
```

授予执行环境时，按[启动校验](docs/architecture/lancet-node/config.md#启动校验)准备独立的 cgroup v2 委派根。LATTICE 通过[节点名](https://github.com/Skyline10124/lattice/blob/994b99e377adeb3ef18444701a0df98ca23d8267/docs/architecture/cxp/protocol.md#节点名与连接)连接节点。

## 环境要求与验证

目前仅支持 Linux 主机。Rust 工具链版本由 [rust-toolchain.toml](rust-toolchain.toml) 固定。工具组件使用 `wasm32-unknown-unknown` 目标。执行环境测试需要 systemd 用户会话、bubblewrap、Landlock、cgroup v2 内存控制器和支持 `FICLONE` 的缓存文件系统。

在仓库根目录运行本地检查：

```sh
cargo xtask docs-check
cargo xtask ci
cargo test --workspace
```

## 开发与贡献

任务、问题与实现讨论在 GitHub Issues 和 PR 中进行。
提交贡献或使用编码 Agent 前，请阅读 [AGENTS.md](AGENTS.md)。

## 文档导航

| 内容 | 入口 |
| --- | --- |
| 文档索引 | [docs/README.md](docs/README.md) |
| Agent 工作指引 | [AGENTS.md](AGENTS.md) |
| 工程规范 | [docs/development/engineering.md](docs/development/engineering.md) |
| 领域术语 | [docs/reference/glossary.md](docs/reference/glossary.md) |

## 许可证

本项目采用 [Apache-2.0](LICENSE) 许可证。
