// Copyright 2026 Ast Rin
// SPDX-License-Identifier: Apache-2.0

//! 从启动配置与内嵌工具构造静态目录。
use super::{DirAccess, LoadedConfig};
use anyhow::Context as _;
use lancet_node::{decl::HandleKind, dispatch::ComponentArtifact};
use lattice_cxp::{
    DescribeOk, EnvironmentSummary, Handle, Mode, OpDecl, Seam, SeamDirection, SeamPolicy,
    catalog_digest,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub fn build(
    loaded: &LoadedConfig,
    artifacts: &[ComponentArtifact<'_>],
) -> anyhow::Result<DescribeOk> {
    let config = &loaded.config;
    let tools = artifacts.iter().flat_map(|a| &a.decls);
    let mut seen = BTreeSet::new();
    let records = tools
        .clone()
        .flat_map(|tool| &tool.records)
        .filter(|record| seen.insert(&record.name))
        .cloned()
        .collect::<Vec<_>>();
    let mut ops = Vec::new();
    let mut usage = BTreeMap::new();
    for kind in HandleKind::ALL {
        let mut modes = BTreeSet::new();
        let mut effects = BTreeSet::new();
        for tool in tools.clone().filter(|t| t.handle_kind.accepts(kind)) {
            let op = OpDecl {
                handle_kind: kind.class_name().to_owned(),
                method: tool.method.clone(),
                docs: tool.docs.clone(),
                params: tool.params.clone(),
                returns: tool.returns.clone(),
                effects: tool.handle_kind.declared_effects(),
            };
            effects.extend(op.effects.iter().copied());
            match tool.handle_kind {
                HandleKind::ReadDir => {
                    modes.insert(Mode::Read);
                }
                HandleKind::WriteDir => {
                    modes.insert(Mode::ReadWrite);
                }
                _ => {}
            }
            ops.push(op);
        }
        usage.insert(
            kind.class_name(),
            (
                modes.into_iter().collect::<Vec<_>>(),
                effects.into_iter().collect::<Vec<_>>(),
            ),
        );
    }
    let handle = |name: &str, kind: HandleKind, path, attributes| {
        let (modes, effects) = usage[kind.class_name()].clone();
        Handle {
            name: name.to_owned(),
            kind: kind.class_name().to_owned(),
            effects,
            modes,
            path,
            attributes,
        }
    };
    let mut handles = Vec::with_capacity(config.dir.len() + config.env.len() + config.egress.len());

    for dir in &config.dir {
        let kind = match dir.access {
            DirAccess::Read => HandleKind::ReadDir,
            DirAccess::Write => HandleKind::WriteDir,
        };
        handles.push(handle(
            &dir.name,
            kind,
            Some(dir.path.clone()),
            BTreeMap::new(),
        ));
    }
    for env in &config.env {
        handles.push(handle(
            &env.name,
            HandleKind::ExecEnv,
            None,
            BTreeMap::from([
                ("mounts".into(), json!(env.mounts)),
                ("tools".into(), json!(env.tools)),
            ]),
        ));
    }
    for egress in &config.egress {
        handles.push(handle(
            &egress.name,
            HandleKind::Egress,
            None,
            BTreeMap::from([("hosts".into(), json!(egress.hosts))]),
        ));
    }
    let mut seams = Vec::new();
    for env in &config.env {
        for dir in &config.dir {
            if dir.access == DirAccess::Write && env.mounts.contains(&dir.name) {
                seams.push(Seam {
                    from: dir.name.clone(),
                    to: env.name.clone(),
                    direction: SeamDirection::Integrity,
                    policy: SeamPolicy::Allow,
                });
            }
        }
    }
    for egress in &config.egress {
        for dir in &config.dir {
            seams.push(Seam {
                from: dir.name.clone(),
                to: egress.name.clone(),
                direction: SeamDirection::Confidentiality,
                policy: SeamPolicy::Allow,
            });
        }
        for env in &config.env {
            seams.push(Seam {
                from: env.name.clone(),
                to: egress.name.clone(),
                direction: SeamDirection::Confidentiality,
                policy: SeamPolicy::Allow,
            });
        }
    }

    let summary = EnvironmentSummary::new(handles, seams).context("构造环境简述失败")?;
    let authorization = json!({"dir":config.dir,"env":config.env,"egress":config.egress});
    let digest = catalog_digest(&ops, &records, &summary, &authorization);
    let private_paths = vec![loaded.config_path.clone(), config.node.state_dir.clone()];
    DescribeOk::new(digest, summary, private_paths, ops, records, Vec::new())
        .context("构造节点目录失败")
}
