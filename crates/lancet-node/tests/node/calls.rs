// Copyright 2026 Ast Rin
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn admission_priority_and_call_identity() {
    let ws = Workspace::new();
    let node = ws.start("", "");
    let (mut stream, digest) = connect_ready(&node);
    let stale = CatalogDigest::from_sha256_bytes([0; 32]);
    let call = id("group/一");
    let invalid =
        |digest: &CatalogDigest| request(call.clone(), digest, "work", "read", json!({"path":"a"}));
    for (request_id, req, expected) in [
        (3, invalid(&stale), RejectCode::CatalogMismatch),
        (4, invalid(&digest), RejectCode::InvalidRequest),
        (
            5,
            request(call.clone(), &digest, "work", "run", json!({})),
            RejectCode::InvalidRequest,
        ),
        (
            6,
            request(call.clone(), &digest, "unknown", "read", json!({})),
            RejectCode::InvalidRequest,
        ),
    ] {
        assert!(
            matches!(send_request(&mut stream,request_id,req).message,Response::Rejected{code,..} if code==expected)
        );
    }
    let read = |call| {
        request(
            call,
            &digest,
            "work",
            "read",
            json!({"path":"a","missing_ok":true}),
        )
    };
    let mut too_large = read(call.clone());
    if let Request::Execute { output_limit, .. } = &mut too_large {
        *output_limit = MAX_OUTPUT_LIMIT + 1;
    }
    assert!(matches!(
        send_request(&mut stream, 7, too_large).message,
        Response::Rejected {
            code: RejectCode::InvalidRequest,
            ..
        }
    ));
    assert!(matches!(
        run_exec(&mut stream, 8, read(call.clone())),
        ExecuteOutcome::Succeeded {
            content: Value::Null,
            ..
        }
    ));
    assert!(matches!(
        send_request(&mut stream, 9, invalid(&stale)).message,
        Response::Rejected {
            code: RejectCode::DuplicateInvocation,
            ..
        }
    ));
    let ReceiptLookup::Settled { receipt } = query_receipt(&mut stream, 10, "group/一") else {
        panic!("应已结算")
    };
    assert_eq!(receipt.call_id, call);
    assert_eq!(receipt.catalog_digest, digest);
    assert_eq!(
        (receipt.handle.as_str(), receipt.method.as_str()),
        ("work", "read")
    );
    let mut next = read(CallId { ordinal: 1, ..call });
    if let Request::Execute { remaining_ms, .. } = &mut next {
        *remaining_ms = 0;
    }
    assert!(matches!(
        run_exec(&mut stream, 11, next),
        ExecuteOutcome::Deadline { .. }
    ));
}

#[test]
fn fences_and_expired_receipts_survive_restart() {
    let ws = Workspace::new();
    let start = || ws.start("receipt_retention_ms=0", "");
    let node = start();
    let (mut stream, digest) = connect_ready(&node);
    assert_eq!(
        query_receipt(&mut stream, 3, "fence"),
        ReceiptLookup::NeverExecuted
    );
    let req = request(
        id("done"),
        &digest,
        "work",
        "read",
        json!({"path":"a","missing_ok":false}),
    );
    assert!(matches!(
        run_exec(&mut stream, 4, req),
        ExecuteOutcome::Failed { .. }
    ));
    drop(node);
    let node = start();
    let (mut stream, _) = connect_ready(&node);
    assert_eq!(
        query_receipt(&mut stream, 3, "done"),
        ReceiptLookup::Expired {
            outcome: OutcomeKind::Failed
        }
    );
    for (i, name) in ["fence", "done"].into_iter().enumerate() {
        let req = request(id(name), &digest, "work", "read", json!({}));
        assert!(matches!(
            send_request(&mut stream, 4 + i as u64, req).message,
            Response::Rejected {
                code: RejectCode::DuplicateInvocation,
                ..
            }
        ));
    }
}

#[test]
fn read_tools_respect_directory_and_encoding_boundaries() {
    let ws = Workspace::new();
    let work = &ws.work;
    std::fs::write(work.join("a"), "第一行\nhello").unwrap();
    std::fs::write(work.join("binary"), [255]).unwrap();
    std::os::unix::fs::symlink("a", work.join("link")).unwrap();
    std::os::unix::fs::symlink("../node.toml", work.join("escape")).unwrap();
    let node = ws.start("", "");
    let (mut stream, digest) = connect_ready(&node);
    for (i, (method, args, expected)) in [
        (
            "read",
            json!({"path":"link","missing_ok":null}),
            Some(json!("第一行\nhello")),
        ),
        (
            "list",
            json!({"path":"absent","missing_ok":true}),
            Some(Value::Null),
        ),
        (
            "search",
            json!({"pattern":"hello","glob":"a"}),
            Some(json!([{"path":"a","line_no":2,"text":"hello"}])),
        ),
        ("read", json!({"path":"escape","missing_ok":true}), None),
        ("read", json!({"path":"binary","missing_ok":true}), None),
        ("search", json!({"pattern":"[","glob":null}), None),
        ("search", json!({"pattern":"hello","glob":"binary"}), None),
    ]
    .into_iter()
    .enumerate()
    {
        let req = request(id(&i.to_string()), &digest, "work", method, args);
        let result = run_exec(&mut stream, i as u64 + 3, req);
        match expected {
            Some(value) => {
                assert!(matches!(result,ExecuteOutcome::Succeeded{content,..} if content==value))
            }
            None => assert!(
                matches!(result,ExecuteOutcome::Failed{error,..} if error.code=="ToolError")
            ),
        }
    }
}
