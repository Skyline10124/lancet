// Copyright 2026 Ast Rin
// SPDX-License-Identifier: Apache-2.0

//! 打包并预编译工具组件，写出声明 JSON 与 `.cwasm`。

use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

use wasm_encoder::{ComponentSection as _, CustomSection};

use crate::declaration;
use crate::engine;

pub fn build_and_precompile(
    workspace_root: &Path,
    out_dir: &Path,
    spec: &crate::ToolArtifactSpec,
) -> Vec<crate::decl::ToolDecl> {
    let package_name = spec.package_name;
    let output_stem = spec.output_stem;
    let wasm_target_dir = out_dir.join("wasm-target");
    let target_triple = "wasm32-unknown-unknown";
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());

    let mut cmd = Command::new(&cargo);
    cmd.current_dir(workspace_root)
        .args([
            "build",
            "--locked",
            "--release",
            "-p",
            package_name,
            "--target",
            target_triple,
        ])
        .arg("--target-dir")
        .arg(&wasm_target_dir)
        // 若外层设置了 build-dir，`--target-dir` 只隔离最终产物，需同时隔离中间构建目录避免锁争用。
        .env("CARGO_BUILD_BUILD_DIR", &wasm_target_dir)
        // 外层 `cargo clippy` 会设置 clippy 包装器，带入内层会破坏 wasm 组件编译。
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        // 外层目标（如 x86_64）的编译标志不能传给 wasm 内层构建。
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        // 避免子进程引用已关闭的 jobserver 管道 fd 产生警告。
        .env_remove("CARGO_MAKEFLAGS");

    let status = cmd
        .status()
        .unwrap_or_else(|e| panic!("无法启动内层 cargo 构建 `{package_name}`：{e}"));
    if !status.success() {
        panic!("内层 cargo 构建 `{package_name}`（{target_triple}）失败：{status}");
    }

    let core =
        fs::read(wasm_target_dir.join(format!("{target_triple}/release/{}.wasm", spec.lib_stem)))
            .expect("读取工具模块失败");
    let mut packed_bytes = wit_component::ComponentEncoder::default()
        .module(&core)
        .and_then(|e| e.validate(true).encode())
        .unwrap_or_else(|e| panic!("封装工具 {package_name} 失败：{e:#}"));
    let mut resolve = wit_parser::Resolve::default();
    let (package, _) = resolve
        .push_dir(workspace_root.join(spec.rel_dir).join("wit"))
        .expect("解析工具 WIT 失败");
    CustomSection {
        name: declaration::WIT_SECTION.into(),
        data: wit_component::encode(&resolve, package)
            .expect("编码 WIT 包失败")
            .into(),
    }
    .append_to_component(&mut packed_bytes);
    let decls = declaration::load_tool_declarations(package_name, &packed_bytes)
        .unwrap_or_else(|e| panic!("加载工具 `{package_name}` 声明失败：{e:#}"));
    let decl_json = serde_json::to_string_pretty(&decls)
        .unwrap_or_else(|e| panic!("序列化 `{package_name}` 声明 JSON 失败：{e}"));
    fs::write(out_dir.join(format!("{output_stem}.decl.json")), decl_json)
        .unwrap_or_else(|e| panic!("写入 {output_stem}.decl.json 失败：{e}"));

    let engine =
        wasmtime::Engine::new(&engine::engine_config()).expect("创建 wasmtime 预编译引擎失败");
    let precompiled = engine
        .precompile_component(&packed_bytes)
        .unwrap_or_else(|e| panic!("预编译组件 `{output_stem}` 失败：{e}"));
    let cwasm_path = out_dir.join(format!("{output_stem}.cwasm"));
    fs::write(&cwasm_path, precompiled)
        .unwrap_or_else(|e| panic!("写入预编译产物 {} 失败：{e}", cwasm_path.display()));
    decls
}
