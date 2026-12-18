// Copyright 2026 Ast Rin
// SPDX-License-Identifier: Apache-2.0

//! 构建时从 WIT 提取、运行时由分发器加载的工具声明。
use lattice_cxp::{EffectKind, ParamDecl, RecordDecl, ReturnType};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HandleKind {
    ReadDir,
    WriteDir,
    ExecEnv,
    Egress,
}

impl HandleKind {
    pub const ALL: [Self; 4] = [Self::ReadDir, Self::WriteDir, Self::ExecEnv, Self::Egress];

    pub fn class_name(&self) -> &'static str {
        match self {
            Self::ReadDir => "ReadDir",
            Self::WriteDir => "WriteDir",
            Self::ExecEnv => "ExecEnv",
            Self::Egress => "Egress",
        }
    }

    pub fn accepts(self, arg: Self) -> bool {
        self == arg || matches!((self, arg), (Self::ReadDir, Self::WriteDir))
    }

    pub fn declared_effects(self) -> Vec<EffectKind> {
        match self {
            Self::ReadDir => vec![],
            Self::WriteDir => vec![EffectKind::Write],
            Self::ExecEnv => vec![EffectKind::Exec],
            Self::Egress => vec![EffectKind::Emit],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDecl {
    pub wit_interface: String,
    pub wit_function: String,
    pub method: String,
    pub docs: Option<String>,
    pub handle_kind: HandleKind,
    pub handle_param_index: usize,
    pub params: Vec<ParamDecl>,
    pub returns: ReturnType,
    pub records: Vec<RecordDecl>,
}

pub fn wit_to_ident(name: &str) -> String {
    name.replace('-', "_")
}

pub fn wit_to_type_name(name: &str) -> String {
    let mut result = String::new();
    for part in name.split('-') {
        let mut chars = part.chars();
        if let Some(c) = chars.next() {
            result.push(c.to_ascii_uppercase());
            result.push_str(chars.as_str());
        }
    }
    result
}
