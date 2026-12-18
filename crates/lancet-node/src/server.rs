// Copyright 2026 Ast Rin
// SPDX-License-Identifier: Apache-2.0

//! Unix 域套接字服务、连接内多路复用分派与断连取消。

use std::io;
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::{
    calls::{Ledger, Operation},
    execute, skills, state,
};
use anyhow::Context as _;
use lancet_node::{dispatch::Dispatcher, read_dir::HostDir};
use lattice_cxp::{
    CXP_VERSION, Capabilities, CatalogDigest, DescribeOk, EnvironmentSummary, Frame, NodeName,
    OpDecl, RecordDecl, Request, Response, SkillEntry, node_socket_path, read_frame, write_frame,
};
use rustix::fs::{FlockOperation, Mode, OFlags};
use serde::Serialize;

/// 连接线程共享的节点服务状态。
pub struct NodeView {
    pub node_id: String,
    pub capabilities: Capabilities,
    pub catalog: DescribeOk,
    pub skill_dirs: Vec<(HostDir, bool)>,
    pub dispatcher: Dispatcher,
    pub ledger: Ledger,
}

/// 同名节点共用锁文件，只有持锁者才能清理残留套接字。
pub fn serve(home: &Path, name: &NodeName, view: NodeView) -> anyhow::Result<()> {
    let sock_path = node_socket_path(home, name);
    state::create_private_dir(&home.join(".lattice"))?;
    state::create_private_dir(sock_path.parent().expect("套接字有上级目录"))?;
    let lock_path = sock_path.with_extension("lock");
    let lock = rustix::fs::open(
        &lock_path,
        OFlags::CREATE | OFlags::RDWR | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )
    .with_context(|| format!("打开节点锁 {} 失败", lock_path.display()))?;
    rustix::fs::flock(&lock, FlockOperation::NonBlockingLockExclusive).with_context(|| {
        format!(
            "无法取得节点 {} 的独占锁 {}",
            name.as_str(),
            lock_path.display()
        )
    })?;
    match std::fs::remove_file(&sock_path) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err)
                .with_context(|| format!("无法删除旧的套接字文件：{}", sock_path.display()));
        }
    }
    let listener = UnixListener::bind(&sock_path)
        .with_context(|| format!("无法绑定 Unix 域套接字：{}", sock_path.display()))?;
    let shared = Arc::new(view);
    let mut next_conn_id = 1u64;

    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                let conn_id = next_conn_id;
                next_conn_id += 1;
                let shared = Arc::clone(&shared);
                if let Err(err) = std::thread::Builder::new().spawn(move || {
                    handle_connection(stream, conn_id, &shared);
                }) {
                    eprintln!("警告：无法创建连接处理线程：{err}");
                }
            }
            Err(err) => {
                eprintln!("警告：接受套接字连接失败：{err}");
            }
        }
    }
    Ok(())
}

fn handle_connection(mut stream: UnixStream, conn_id: u64, shared: &Arc<NodeView>) {
    let Ok(Some(first)) = read_frame::<_, Request>(&mut stream) else {
        return;
    };
    let Request::Hello { supported_versions } = first.message else {
        return;
    };
    if !supported_versions.contains(&CXP_VERSION) {
        let _ = write_frame(
            &mut stream,
            &Frame {
                request_id: first.request_id,
                message: Response::HelloUnsupported {
                    supported_versions: vec![CXP_VERSION],
                },
            },
        );
        return;
    }

    let hello_ok = Frame {
        request_id: first.request_id,
        message: Response::HelloOk {
            version: CXP_VERSION,
            node_id: shared.node_id.clone(),
            capabilities: shared.capabilities,
        },
    };
    if write_frame(&mut stream, &hello_ok).is_err() {
        return;
    }

    let Ok(writer_stream) = stream.try_clone() else {
        return;
    };
    let writer = Arc::new(Mutex::new(writer_stream));

    while let Ok(Some(frame)) = read_frame::<_, Request>(&mut stream) {
        let received_at = Instant::now();
        if !dispatch_request(frame, received_at, conn_id, shared, &writer) {
            break;
        }
    }

    shared.ledger.cancel_connection(conn_id);
    // 立即关闭底层双向套接字，避免执行线程尚持有写端克隆时读端未及时感知断开。
    let _ = stream.shutdown(Shutdown::Both);
}

fn dispatch_request(
    frame: Frame<Request>,
    received_at: Instant,
    conn_id: u64,
    shared: &Arc<NodeView>,
    writer: &Arc<Mutex<UnixStream>>,
) -> bool {
    match frame.message {
        // 握手后再次收到 hello：关闭连接，不回复。
        Request::Hello { .. } => false,
        Request::Describe => write_reply(
            writer,
            frame.request_id,
            Description::new(&shared.catalog, &skills::scan(&shared.skill_dirs)),
        ),
        Request::Cancel { call_id } => {
            shared.ledger.cancel(&call_id);
            write_reply(writer, frame.request_id, Response::CancelOk)
        }
        Request::Receipt { call_id } => {
            let lookup = shared.ledger.query_receipt(&call_id);
            write_reply(writer, frame.request_id, Response::ReceiptResult { lookup })
        }
        Request::Execute {
            call_id,
            catalog_digest,
            handle,
            method,
            arguments,
            remaining_ms,
            output_limit,
        } => {
            let operation = Operation {
                call_id,
                catalog_digest,
                handle,
                method,
            };
            match shared.ledger.admit_execute(
                conn_id,
                operation,
                shared.catalog.catalog_digest(),
                |op| {
                    shared
                        .dispatcher
                        .prepare_call(&op.handle, &op.method, &arguments, output_limit)
                },
            ) {
                Ok(admitted) => {
                    let deadline = received_at + Duration::from_millis(remaining_ms);
                    let shared_bg = Arc::clone(shared);
                    let writer_bg = Arc::clone(writer);
                    let request_id = frame.request_id;
                    if let Err(err) = std::thread::Builder::new()
                        .name(format!("tool-exec-{conn_id}-{request_id}"))
                        .spawn(move || {
                            let response =
                                execute::run_admitted(admitted, deadline, &shared_bg.ledger);
                            write_reply(&writer_bg, request_id, response);
                        })
                    {
                        crate::calls::fatal_error(
                            anyhow::Error::new(err).context("无法创建执行线程"),
                        );
                    }
                    true
                }
                Err((code, message)) => write_reply(
                    writer,
                    frame.request_id,
                    Response::Rejected { code, message },
                ),
            }
        }
    }
}

fn write_reply(writer: &Mutex<UnixStream>, request_id: u64, message: impl Serialize) -> bool {
    let mut guard = writer.lock().expect("套接字写锁不应中毒");
    write_frame(
        &mut *guard,
        &Frame {
            request_id,
            message,
        },
    )
    .is_ok()
}

// 静态字段已在启动时校验。索引按原样交给网关，由网关拒绝超限配置。
#[derive(Serialize)]
#[serde(tag = "type", rename = "describe_ok")]
struct Description<'a> {
    catalog_digest: &'a CatalogDigest,
    environment_summary: &'a EnvironmentSummary,
    private_paths: &'a [PathBuf],
    ops: &'a [OpDecl],
    records: &'a [RecordDecl],
    skills: &'a [SkillEntry],
}

impl<'a> Description<'a> {
    fn new(base: &'a DescribeOk, skills: &'a [SkillEntry]) -> Self {
        Self {
            catalog_digest: base.catalog_digest(),
            environment_summary: base.environment_summary(),
            private_paths: base.private_paths(),
            ops: base.ops(),
            records: base.records(),
            skills,
        }
    }
}

#[test]
fn borrowed_description_matches_response() {
    let base = DescribeOk::new(
        CatalogDigest::from_sha256_bytes([0; 32]),
        EnvironmentSummary::new(vec![], vec![]).unwrap(),
        vec!["/state".into()],
        vec![],
        vec![],
        vec![],
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(Description::new(&base, &[])).unwrap(),
        serde_json::to_value(Response::DescribeOk(base.clone())).unwrap()
    );
}
