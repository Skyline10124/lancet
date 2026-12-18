// Copyright 2026 Ast Rin
// SPDX-License-Identifier: Apache-2.0

//! 内嵌工具组件与声明。

use crate::decl::ToolDecl;

/// 构建时打包的产品工具组件条目。
struct EmbeddedComponent {
    name: &'static str,
    decls_json: &'static str,
    cwasm: &'static [u8],
}

/// 构建时生成的产品 API 工具组件清单（`fs-read`、`fs-list`、`fs-search`、`fs-write`、`fs-edit`、`proc-run`、`proc-pipe`）。
const EMBEDDED_COMPONENTS: &[EmbeddedComponent] =
    &include!(concat!(env!("OUT_DIR"), "/product_tools.rs"));

fn parse_component_decls(component: &EmbeddedComponent) -> Vec<ToolDecl> {
    serde_json::from_str(component.decls_json)
        .unwrap_or_else(|e| panic!("内嵌工具 `{}` 声明 JSON 应合法：{e}", component.name))
}

/// 返回本版本内嵌的产品工具组件声明与预编译产物。
pub fn embedded_artifacts() -> Vec<crate::dispatch::ComponentArtifact<'static>> {
    EMBEDDED_COMPONENTS
        .iter()
        .map(|component| crate::dispatch::ComponentArtifact {
            name: component.name,
            decls: parse_component_decls(component),
            cwasm: component.cwasm,
        })
        .collect()
}
