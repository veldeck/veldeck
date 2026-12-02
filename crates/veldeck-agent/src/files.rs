use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::UNIX_EPOCH;

use rand::RngCore;
use sha2::{Digest, Sha256};
use veldeck_proto::v1::{
    ErrorResponse, FileEntry, FileListRequest, FileListResponse, FileReadRequest, FileReadResponse,
    FileRequest, FileResponse, FileWriteRequest, FileWriteResponse, file_request, file_response,
};
use veldeck_wire::MuxStream;
use veldeck_wire::codec::{read_proto_frame, write_proto_frame};

/// Hard ceiling for single-shot file reads/writes on the file RPC stream (4 MiB).
const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;

pub async fn handle_file_stream(mut stream: MuxStream) {
    let req: FileRequest = match read_proto_frame(&mut stream).await {
        Ok(r) => r,
        Err(_) => return,
    };

    let response = match req.op {
        Some(file_request::Op::List(r)) => handle_list(r),
        Some(file_request::Op::Read(r)) => handle_read(r),
        Some(file_request::Op::Write(r)) => handle_write(r),
        None => error_resp("INVALID_REQUEST", "missing file operation"),
    };

    let _ = write_proto_frame(&mut stream, &response).await;
}

fn handle_list(req: FileListRequest) -> FileResponse {
    let read_dir = match fs::read_dir(&req.path) {
        Ok(rd) => rd,
        Err(e) => return error_resp("FS_ERROR", format!("cannot list {}: {e}", req.path)),
    };

    let mut entries = Vec::new();
    for item in read_dir.flatten() {
        let Ok(meta) = item.metadata() else {
            continue;
        };
        let modified_unix_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode()
        };
        #[cfg(not(unix))]
        let mode = 0u32;

        entries.push(FileEntry {
            name: item.file_name().to_string_lossy().into_owned(),
            is_dir: meta.is_dir(),
            size: meta.len(),
            modified_unix_secs,
            mode,
        });
    }

    entries.sort_by(|a, b| a.name.cmp(&b.name));
    FileResponse {
        result: Some(file_response::Result::List(FileListResponse { entries })),
    }
}

fn handle_read(req: FileReadRequest) -> FileResponse {
    let limit = if req.max_bytes == 0 {
        MAX_FILE_BYTES
    } else {
        (req.max_bytes as usize).min(MAX_FILE_BYTES)
    };

    let meta = match fs::metadata(&req.path) {
        Ok(m) => m,
        Err(e) => return error_resp("FS_ERROR", format!("cannot stat {}: {e}", req.path)),
    };
    if meta.len() as usize > limit {
        return error_resp(
            "FILE_TOO_LARGE",
            format!("file size {} exceeds read limit {}", meta.len(), limit),
        );
    }

    let content = match fs::read(&req.path) {
        Ok(c) => c,
        Err(e) => return error_resp("FS_ERROR", format!("cannot read {}: {e}", req.path)),
    };
    let sha256 = sha256_hex(&content);
    let size = content.len() as u64;

    FileResponse {
        result: Some(file_response::Result::Read(FileReadResponse {
            content,
            sha256,
            size,
        })),
    }
}

fn handle_write(req: FileWriteRequest) -> FileResponse {
    if req.content.len() > MAX_FILE_BYTES {
        return error_resp(
            "FILE_TOO_LARGE",
            format!(
                "write payload {} exceeds limit {}",
                req.content.len(),
                MAX_FILE_BYTES
            ),
        );
    }

    let target = Path::new(&req.path);

    // Optimistic lock verification when `expected_sha256` is provided.
    if !req.expected_sha256.is_empty() {
        match fs::read(target) {
            Ok(existing) => {
                let actual = sha256_hex(&existing);
                if !actual.eq_ignore_ascii_case(req.expected_sha256.trim()) {
                    return error_resp(
                        "FILE_CONFLICT",
                        format!(
                            "file modified externally: expected sha256 {}, actual {}",
                            req.expected_sha256, actual
                        ),
                    );
                }
            }
            Err(e) => {
                return error_resp(
                    "FILE_CONFLICT",
                    format!("cannot verify expected_sha256 on {}: {e}", req.path),
                );
            }
        }
    }

    let parent = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");

    let mut suffix = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut suffix);
    let tmp_name = format!(".veldeck.tmp.{file_name}.{}", hex_bytes(&suffix));
    let tmp_path = parent.join(tmp_name);

    let write_res = (|| -> std::io::Result<()> {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        f.write_all(&req.content)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp_path, target)?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return error_resp("FS_ERROR", format!("atomic write failed: {e}"));
    }

    let new_sha256 = sha256_hex(&req.content);
    FileResponse {
        result: Some(file_response::Result::Write(FileWriteResponse {
            new_sha256,
        })),
    }
}

pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    hex_bytes(&digest)
}

fn hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn error_resp(code: &str, message: impl Into<String>) -> FileResponse {
    FileResponse {
        result: Some(file_response::Result::Error(ErrorResponse {
            code: code.into(),
            message: message.into(),
        })),
    }
}
