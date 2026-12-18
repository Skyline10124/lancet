// Copyright 2026 Ast Rin
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn writes_and_edits_record_only_actual_changes() {
    let ws = Workspace::new();
    let node = ws.start("", "");
    let (mut stream, digest) = connect_ready(&node);
    let path = "sub/a";
    let write = json!({"path":path,"content":"xyxy"});
    let edit = |all| json!({"path":path,"old":"x","new":"z","all":all});
    for (i, (method, args, changed, ok)) in [
        ("write", write.clone(), true, true),
        ("write", write, false, true),
        ("edit", edit(false), false, false),
        ("edit", edit(true), true, true),
        ("edit", edit(true), false, false),
        (
            "write",
            json!({"path":"../escape","content":"x"}),
            false,
            false,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let name = i.to_string();
        let req = request(id(&name), &digest, "work", method, args);
        let outcome = run_exec(&mut stream, 3 + i as u64 * 2, req);
        let summary = match outcome {
            ExecuteOutcome::Succeeded {
                content: Value::Null,
                receipt_summary,
            } if ok => receipt_summary,
            ExecuteOutcome::Failed {
                error,
                receipt_summary: Some(summary),
            } if !ok && error.code == "ToolError" => summary,
            other => panic!("意外结局 {other:?}"),
        };
        let ReceiptLookup::Settled { receipt } =
            query_receipt(&mut stream, 4 + i as u64 * 2, &name)
        else {
            panic!("应已结算")
        };
        assert_eq!(summary.effects(), receipt.effects);
        assert_eq!(receipt.effects.len(), usize::from(changed));
        if changed {
            let entry = &receipt.effects[0];
            assert_eq!((entry.handle(), entry.kind()), ("work", EffectKind::Write));
            assert_eq!(entry.changes()[0].target, path);
        }
    }
    assert_eq!(std::fs::read_to_string(ws.work.join(path)).unwrap(), "zyzy");
}

#[test]
fn write_effect_survives_tiny_window() {
    let ws = Workspace::new();
    let node = ws.start("", "");
    let (mut stream, digest) = connect_ready(&node);
    let mut req = request(
        id("tiny"),
        &digest,
        "work",
        "write",
        json!({"path":"a","content":"new"}),
    );
    if let Request::Execute { output_limit, .. } = &mut req {
        *output_limit = 3
    }
    assert!(
        matches!(run_exec(&mut stream,3,req),ExecuteOutcome::Failed{error,receipt_summary:Some(summary)} if error.code=="OutputLimitExceeded" && summary.effects()[0].kind()==EffectKind::Write)
    );
    assert_eq!(std::fs::read(ws.work.join("a")).unwrap(), b"new");
}

#[test]
fn trailing_slash_in_link_target_requires_a_directory() {
    let ws = Workspace::new();
    let file = ws.work.join("plain");
    std::fs::write(&file, "original").unwrap();
    std::os::unix::fs::symlink("plain/", ws.work.join("alias")).unwrap();
    let node = ws.start("", "");
    let (mut stream, digest) = connect_ready(&node);
    for (i, method) in ["read", "list", "write"].into_iter().enumerate() {
        let args = if method == "write" {
            json!({"path":"alias","content":"changed"})
        } else {
            json!({"path":"alias","missing_ok":true})
        };
        let req = request(id(method), &digest, "work", method, args);
        assert!(
            matches!(run_exec(&mut stream,3+i as u64,req),ExecuteOutcome::Failed{error,receipt_summary:Some(summary)} if error.message.contains("不是目录") && summary.effects().is_empty())
        );
    }
    assert_eq!(std::fs::read(file).unwrap(), b"original");
    let req = request(
        id("root"),
        &digest,
        "work",
        "list",
        json!({"path":".","missing_ok":null}),
    );
    assert!(
        matches!(run_exec(&mut stream,6,req),ExecuteOutcome::Succeeded{content,..} if content.as_array().unwrap().len()==1 && content[0]["name"]=="plain")
    );
}

#[test]
fn write_only_file_same_content_is_never_replaced() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let ws = Workspace::new();
    let target = ws.work.join("file");
    std::fs::write(&target, "hello").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o200)).unwrap();
    let inode = target.metadata().unwrap().ino();
    let readable = std::fs::File::open(&target).is_ok();
    let node = ws.start("", "");
    let (mut stream, digest) = connect_ready(&node);
    let req = request(
        id("write"),
        &digest,
        "work",
        "write",
        json!({"path":"file","content":"hello"}),
    );
    let result = run_exec(&mut stream, 3, req);
    match (readable, result) {
        (
            true,
            ExecuteOutcome::Succeeded {
                receipt_summary, ..
            },
        ) => assert!(receipt_summary.effects().is_empty()),
        (
            false,
            ExecuteOutcome::Failed {
                error,
                receipt_summary: Some(summary),
            },
        ) => {
            assert!(error.message.contains("比较内容失败"));
            assert!(summary.effects().is_empty());
        }
        (_, other) => panic!("结局与文件可读性不符：{other:?}"),
    }
    assert_eq!(target.metadata().unwrap().ino(), inode);
}
