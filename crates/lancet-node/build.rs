// Copyright 2026 Ast Rin
// SPDX-License-Identifier: Apache-2.0

//! 构建并预编译产品工具与测试探针。
#[path = "src/decl.rs"]
pub mod decl;
#[path = "build/declaration.rs"]
mod declaration;
#[path = "src/engine.rs"]
mod engine;
#[path = "build/tool.rs"]
mod tool;

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

struct ToolArtifactSpec {
    package_name: &'static str,
    lib_stem: &'static str,
    rel_dir: &'static str,
    output_stem: &'static str,
}

/// 产品 API 工具清单：统一驱动 `rerun-if-changed`、打包预编译与生成 Rust 引入表。
const PRODUCT_TOOLS: &[ToolArtifactSpec] = &[
    ToolArtifactSpec {
        package_name: "lancet-fs-read",
        lib_stem: "lancet_fs_read",
        rel_dir: "tools/fs-read",
        output_stem: "fs-read",
    },
    ToolArtifactSpec {
        package_name: "lancet-fs-list",
        lib_stem: "lancet_fs_list",
        rel_dir: "tools/fs-list",
        output_stem: "fs-list",
    },
    ToolArtifactSpec {
        package_name: "lancet-fs-search",
        lib_stem: "lancet_fs_search",
        rel_dir: "tools/fs-search",
        output_stem: "fs-search",
    },
    ToolArtifactSpec {
        package_name: "lancet-fs-write",
        lib_stem: "lancet_fs_write",
        rel_dir: "tools/fs-write",
        output_stem: "fs-write",
    },
    ToolArtifactSpec {
        package_name: "lancet-fs-edit",
        lib_stem: "lancet_fs_edit",
        rel_dir: "tools/fs-edit",
        output_stem: "fs-edit",
    },
    ToolArtifactSpec {
        package_name: "lancet-proc-run",
        lib_stem: "lancet_proc_run",
        rel_dir: "tools/proc-run",
        output_stem: "proc-run",
    },
    ToolArtifactSpec {
        package_name: "lancet-proc-pipe",
        lib_stem: "lancet_proc_pipe",
        rel_dir: "tools/proc-pipe",
        output_stem: "proc-pipe",
    },
];

const TEST_PROBE: ToolArtifactSpec = ToolArtifactSpec {
    package_name: "lancet-tool-probe",
    lib_stem: "lancet_tool_probe",
    rel_dir: "crates/lancet-node/tests/fixtures/tool-probe",
    output_stem: "tool-probe",
};

fn main() {
    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("缺少 CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("无法定位工作区根目录");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("缺少 OUT_DIR"));

    emit_rerun_if_changed(workspace_root, &manifest_dir);

    let mut all_decls = Vec::new();
    for spec in PRODUCT_TOOLS {
        all_decls.extend(tool::build_and_precompile(workspace_root, &out_dir, spec));
    }
    declaration::check_tool_conflicts(&all_decls)
        .unwrap_or_else(|e| panic!("产品 API 工具声明冲突：{e:#}"));
    write_product_tools_table(&out_dir);
    tool::build_and_precompile(workspace_root, &out_dir, &TEST_PROBE);
}

fn write_product_tools_table(out_dir: &Path) {
    let mut code = String::from("[\n");
    for spec in PRODUCT_TOOLS {
        let stem = spec.output_stem;
        let _ = writeln!(
            code,
            "    EmbeddedComponent {{\n        name: {stem:?},\n        decls_json: include_str!(concat!(env!(\"OUT_DIR\"), \"/{stem}.decl.json\")),\n        cwasm: include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{stem}.cwasm\")),\n    }},"
        );
    }
    code.push_str("]\n");
    let table_path = out_dir.join("product_tools.rs");
    fs::write(&table_path, code)
        .unwrap_or_else(|e| panic!("写入产品工具表 {} 失败：{e}", table_path.display()));
}

fn emit_rerun_if_changed(workspace_root: &Path, manifest_dir: &Path) {
    for path in [
        workspace_root.join("Cargo.toml"),
        workspace_root.join("Cargo.lock"),
        workspace_root.join("tools/proc_common.rs"),
        manifest_dir.join("src/engine.rs"),
        manifest_dir.join("build/tool.rs"),
        manifest_dir.join("build/declaration.rs"),
        manifest_dir.join("wit/lancet-host"),
        manifest_dir.join("src/decl.rs"),
    ] {
        println!("cargo::rerun-if-changed={}", path.display());
    }
    for spec in PRODUCT_TOOLS.iter().chain(std::iter::once(&TEST_PROBE)) {
        let dir = workspace_root.join(spec.rel_dir);
        for sub in ["Cargo.toml", "wit", "src"] {
            println!("cargo::rerun-if-changed={}", dir.join(sub).display());
        }
    }
}
