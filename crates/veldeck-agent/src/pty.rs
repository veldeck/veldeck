use veldeck_proto::v1::{ErrorResponse, PtyFrame, pty_frame};
use veldeck_wire::MuxStream;
use veldeck_wire::codec::write_proto_frame;

#[cfg(unix)]
pub async fn handle_pty_stream(mut stream: MuxStream) {
    use std::os::fd::{AsRawFd, OwnedFd};
    use std::process::Stdio;

    use futures::AsyncReadExt;
    use nix::fcntl::{FcntlArg, OFlag, fcntl};
    use nix::pty::{Winsize, openpty};
    use tokio::io::unix::AsyncFd;
    use tokio::process::Command;
    use veldeck_proto::v1::PtyOpenRequest;
    use veldeck_wire::codec::read_proto_frame;

    let open_req: PtyOpenRequest = match read_proto_frame(&mut stream).await {
        Ok(r) => r,
        Err(_) => return,
    };

    let cols = open_req.cols.clamp(20, 500) as u16;
    let rows = open_req.rows.clamp(5, 200) as u16;
    let winsize = Winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };

    let pty = match openpty(Some(&winsize), None) {
        Ok(p) => p,
        Err(e) => {
            let _ = send_pty_error(&mut stream, "PTY_OPEN_FAILED", format!("openpty: {e}")).await;
            return;
        }
    };

    let shell = if !open_req.shell.trim().is_empty() {
        open_req.shell
    } else {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into())
    };

    let slave_in = match pty.slave.try_clone() {
        Ok(f) => f,
        Err(e) => {
            let _ = send_pty_error(&mut stream, "PTY_OPEN_FAILED", format!("dup stdin: {e}")).await;
            return;
        }
    };
    let slave_out = match pty.slave.try_clone() {
        Ok(f) => f,
        Err(e) => {
            let _ =
                send_pty_error(&mut stream, "PTY_OPEN_FAILED", format!("dup stdout: {e}")).await;
            return;
        }
    };
    let slave_err = pty.slave;

    let mut cmd = Command::new(&shell);
    cmd.env("TERM", "xterm-256color")
        .stdin(Stdio::from(slave_in))
        .stdout(Stdio::from(slave_out))
        .stderr(Stdio::from(slave_err));

    // SAFETY: only async-signal-safe syscalls (`setsid`, `ioctl`) run between fork and exec.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = send_pty_error(
                &mut stream,
                "PTY_SPAWN_FAILED",
                format!("spawn {shell}: {e}"),
            )
            .await;
            return;
        }
    };

    // Configure master fd as non-blocking for Tokio AsyncFd.
    let master_raw = pty.master.as_raw_fd();
    if let Err(e) = fcntl(master_raw, FcntlArg::F_SETFL(OFlag::O_NONBLOCK)) {
        let _ = child.kill().await;
        let _ = send_pty_error(&mut stream, "PTY_CONFIG_FAILED", format!("O_NONBLOCK: {e}")).await;
        return;
    }

    // SAFETY: `pty.master` is a uniquely owned `OwnedFd` whose lifetime is bound to `AsyncFd`.
    let master_async = match unsafe { AsyncFd::register(pty.master) } {
        Ok(fd) => fd,
        Err(e) => {
            let _ = child.kill().await;
            let _ = send_pty_error(&mut stream, "PTY_CONFIG_FAILED", format!("AsyncFd: {e}")).await;
            return;
        }
    };

    let (mut stream_rx, mut stream_tx) = stream.split();
    let mut pty_read_buf = vec![0u8; 4096];
    let mut known_exit_code: Option<i32> = None;

    loop {
        tokio::select! {
            // PTY stdout -> remote control plane
            readable = master_async.readable() => {
                let mut guard = match readable {
                    Ok(g) => g,
                    Err(_) => break,
                };
                match guard.try_io(|inner: &AsyncFd<OwnedFd>| {
                    let n = unsafe {
                        libc::read(
                            inner.as_raw_fd(),
                            pty_read_buf.as_mut_ptr().cast::<libc::c_void>(),
                            pty_read_buf.len(),
                        )
                    };
                    if n < 0 {
                        Err(std::io::Error::last_os_error())
                    } else {
                        Ok(n as usize)
                    }
                }) {
                    Ok(Ok(0)) => break,
                    Ok(Ok(n)) => {
                        let frame = PtyFrame {
                            payload: Some(pty_frame::Payload::Data(pty_read_buf[..n].to_vec())),
                        };
                        if write_proto_frame(&mut stream_tx, &frame).await.is_err() {
                            break;
                        }
                    }
                    Ok(Err(e)) => {
                        // Linux returns EIO on PTY master once all slave fds close.
                        if e.raw_os_error() == Some(libc::EIO) {
                            break;
                        }
                        break;
                    }
                    Err(_would_block) => continue,
                }
            }

            // Child process exited -> drain any remaining buffered PTY output then exit.
            status_res = child.wait() => {
                known_exit_code = Some(
                    status_res
                        .ok()
                        .and_then(|s| s.code())
                        .unwrap_or(-1),
                );
                loop {
                    let n = unsafe {
                        libc::read(
                            master_async.as_raw_fd(),
                            pty_read_buf.as_mut_ptr().cast::<libc::c_void>(),
                            pty_read_buf.len(),
                        )
                    };
                    if n <= 0 {
                        break;
                    }
                    let frame = PtyFrame {
                        payload: Some(pty_frame::Payload::Data(pty_read_buf[..n as usize].to_vec())),
                    };
                    if write_proto_frame(&mut stream_tx, &frame).await.is_err() {
                        break;
                    }
                }
                break;
            }

            // Remote control plane -> PTY stdin / resize
            frame_res = read_proto_frame::<_, PtyFrame>(&mut stream_rx) => {
                match frame_res {
                    Ok(PtyFrame { payload: Some(pty_frame::Payload::Data(bytes)) }) => {
                        if write_all_pty(&master_async, &bytes).await.is_err() {
                            break;
                        }
                    }
                    Ok(PtyFrame { payload: Some(pty_frame::Payload::Resize(sz)) }) => {
                        let ws = Winsize {
                            ws_row: sz.rows.clamp(5, 200) as u16,
                            ws_col: sz.cols.clamp(20, 500) as u16,
                            ws_xpixel: 0,
                            ws_ypixel: 0,
                        };
                        unsafe {
                            let _ = libc::ioctl(
                                master_async.as_raw_fd(),
                                libc::TIOCSWINSZ as _,
                                &ws,
                            );
                        }
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
    }

    // Reap child process cleanly if it has not already exited.
    let exit_code = match known_exit_code {
        Some(code) => code,
        None => match child.try_wait() {
            Ok(Some(status)) => status.code().unwrap_or(-1),
            _ => {
                let _ = child.kill().await;
                child.wait().await.ok().and_then(|s| s.code()).unwrap_or(-1)
            }
        },
    };

    let _ = write_proto_frame(
        &mut stream_tx,
        &PtyFrame {
            payload: Some(pty_frame::Payload::ExitCode(exit_code)),
        },
    )
    .await;
}

#[cfg(unix)]
async fn write_all_pty(
    master: &tokio::io::unix::AsyncFd<std::os::fd::OwnedFd>,
    mut data: &[u8],
) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;

    while !data.is_empty() {
        let mut guard = master.writable().await?;
        match guard.try_io(|inner| {
            let n = unsafe {
                libc::write(
                    inner.as_raw_fd(),
                    data.as_ptr().cast::<libc::c_void>(),
                    data.len(),
                )
            };
            if n < 0 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(n as usize)
            }
        }) {
            Ok(Ok(0)) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::WriteZero,
                    "PTY master write returned 0",
                ));
            }
            Ok(Ok(n)) => data = &data[n..],
            Ok(Err(e)) => return Err(e),
            Err(_would_block) => continue,
        }
    }
    Ok(())
}

#[cfg(not(unix))]
pub async fn handle_pty_stream(mut stream: MuxStream) {
    let _ = send_pty_error(
        &mut stream,
        "UNSUPPORTED_PLATFORM",
        "veldeck-agent PTY is only supported on Linux/Unix",
    )
    .await;
}

async fn send_pty_error(
    stream: &mut MuxStream,
    code: &str,
    message: impl Into<String>,
) -> Result<(), veldeck_wire::WireError> {
    write_proto_frame(
        stream,
        &PtyFrame {
            payload: Some(pty_frame::Payload::Error(ErrorResponse {
                code: code.into(),
                message: message.into(),
            })),
        },
    )
    .await
}
