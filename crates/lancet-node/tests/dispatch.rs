// Copyright 2026 Ast Rin
// SPDX-License-Identifier: Apache-2.0

use lancet_node::decl::ToolDecl;
use lancet_node::dispatch::{ComponentArtifact, Dispatcher, HandleSlot};
use lancet_node::read_dir::HostDir;
use lancet_node::tools::embedded_artifacts;
use lattice_cxp::{EffectKind, MAX_OUTPUT_LIMIT, ReceiptOutcome, Residue};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const PROBE_DECLS_JSON: &str = include_str!(concat!(env!("OUT_DIR"), "/tool-probe.decl.json"));
const PROBE_CWASM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/tool-probe.cwasm"));

fn setup_harness() -> (TempDir, Dispatcher) {
    let dir = TempDir::new().expect("创建临时目录失败");
    let read_dir = HostDir::open("ro", dir.path()).expect("打开只读目录资源失败");
    let write_dir = HostDir::open("work", dir.path()).unwrap();
    let mut artifacts = embedded_artifacts();
    let probe_decls: Vec<ToolDecl> =
        serde_json::from_str(PROBE_DECLS_JSON).expect("解析 tool-probe.decl.json 失败");
    artifacts.push(ComponentArtifact {
        name: "tool-probe",
        decls: probe_decls,
        cwasm: PROBE_CWASM,
    });

    // SAFETY: `embedded_artifacts()` 与 `PROBE_CWASM` 均由同一构建以相同 `engine_config()` 预编译。
    let dispatcher = unsafe {
        Dispatcher::new(
            artifacts,
            vec![
                HandleSlot::ReadDir(read_dir),
                HandleSlot::WriteDir(write_dir),
            ],
        )
    }
    .expect("构造分发器失败");
    (dir, dispatcher)
}

fn run(dispatcher: &Dispatcher, method: &str, args: Value, limit: u64) -> ReceiptOutcome {
    dispatcher
        .prepare_call("work", method, &args, limit)
        .unwrap()
        .execute(Instant::now() + Duration::from_secs(5), Arc::default())
        .0
}

#[test]
fn checks_grants_keys_and_numeric_widths() {
    let (_root, d) = setup_harness();
    let args = json!({"d":1.5,"c":u64::MAX,"b":i32::MIN,"a":255,"e":[0,255]});
    assert!(
        matches!(run(&d,"echo",args.clone(),1024),ReceiptOutcome::Succeeded{content} if content=="a=255,b=-2147483648,c=18446744073709551615,d=1.5,e=[0, 255]")
    );
    for (key, bad) in [
        ("a", json!(256)),
        ("b", json!(2147483648_i64)),
        ("c", json!(-1)),
        ("d", json!(1e40)),
        ("e", json!([256])),
        ("extra", json!(0)),
    ] {
        let mut input = args.clone();
        input[key] = bad;
        assert!(d.prepare_call("ro", "echo", &input, 100).is_err(), "{key}");
    }
    for (handle, method, args) in [
        ("ro", "write", json!({"path":"a","content":"x"})),
        ("absent", "unit", json!({})),
        ("work", "read", json!({"path":"a"})),
        ("work", "read", json!({"path":"a","other":null})),
        ("work", "read", json!({"path":5,"missing_ok":false})),
        ("work", "unit", json!([])),
    ] {
        assert!(
            d.prepare_call(handle, method, &args, 100).is_err(),
            "{args}"
        )
    }
}

#[test]
fn encodes_null_records_and_compact_utf8_window() {
    let (_root, d) = setup_harness();
    for (method, args, content) in [
        ("unit", json!({}), Value::Null),
        ("optional", json!({}), json!({"maybe_text":null})),
        (
            "write",
            json!({"path":"file","content":"中\n"}),
            Value::Null,
        ),
        (
            "list",
            json!({"path":".","missing_ok":null}),
            json!([{"name":"file","is_link":false,"is_dir":false}]),
        ),
        (
            "search",
            json!({"pattern":"中","glob":null}),
            json!([{"path":"file","line_no":1,"text":"中"}]),
        ),
    ] {
        assert_eq!(
            run(&d, method, args, 1024),
            ReceiptOutcome::Succeeded { content }
        );
    }
    let args = json!({"path":"file","missing_ok":null});
    assert_eq!(
        run(&d, "read", args.clone(), 7),
        ReceiptOutcome::Succeeded {
            content: json!("中\n")
        }
    );
    assert!(
        matches!(run(&d,"read",args,6),ReceiptOutcome::Failed{error} if error.code=="OutputLimitExceeded" && error.message.contains("proc.pipe"))
    );
}

#[test]
fn write_survives_tool_error() {
    let (root, d) = setup_harness();
    let call = d
        .prepare_call(
            "work",
            "write_then_fail",
            &json!({"path":"a","content":"hello"}),
            MAX_OUTPUT_LIMIT,
        )
        .unwrap();
    let (out, effects) = call.execute(Instant::now() + Duration::from_secs(5), Arc::default());
    assert!(
        matches!(out,ReceiptOutcome::Failed{error} if error.code=="ToolError" && error.message.contains("故意报错"))
    );
    assert_eq!(std::fs::read(root.path().join("a")).unwrap(), b"hello");
    assert_eq!(effects[0].kind(), EffectKind::Write);
    assert_eq!(effects[0].changes()[0].residue, Residue::NotRetained);
}

#[test]
fn interrupts_only_the_selected_store() {
    let (_root, d) = setup_harness();
    for (method, reason) in [("grow", "内存上限"), ("misuse", "陷入")] {
        assert!(
            matches!(run(&d,method,json!({}),100),ReceiptOutcome::Failed{error} if error.code=="ToolError" && error.message.contains(reason))
        );
    }
    let spin = || d.prepare_call("ro", "spin", &json!({}), 100).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let call = spin();
    let task =
        std::thread::spawn(move || call.execute(Instant::now() + Duration::from_secs(5), flag));
    assert_eq!(
        spin()
            .execute(Instant::now() + Duration::from_millis(40), Arc::default())
            .0,
        ReceiptOutcome::Deadline
    );
    cancel.store(true, Ordering::Release);
    assert_eq!(task.join().unwrap().0, ReceiptOutcome::Cancelled);
    assert_eq!(
        run(&d, "unit", json!({}), 4),
        ReceiptOutcome::Succeeded {
            content: Value::Null
        }
    );
}
