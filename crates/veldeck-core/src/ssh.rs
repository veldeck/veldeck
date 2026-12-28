use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use russh::client;
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, decode_secret_key};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::crypto::sha256_hex;
use crate::error::CoreError;
use crate::models::{
    ApplyConfigDto, ClamAvStatusDto, CommandOutputDto, ComposeProjectDto,
    CreateDockerContainerInput, CronJobDto, DiskMetricsDto, DiskUsageItemDto,
    DockerContainerDetailDto, DockerContainerDto, DockerContainerNetDto, DockerDaemonConfigDto,
    DockerImageDto, DockerMountDto, DockerNetworkDto, DockerVolumeDto, Fail2banConfigDto,
    Fail2banStatusDto, FileEntryDto, FileReadDto, FirewallRuleDto, FirewallStatusDto,
    HostMetricsDto, HostOverviewDto, HostSystemInfoDto, ListeningPortDto, OverviewContainerStatDto,
    ProcessInfoDto, QuarantineItemDto, SecurityAuditDto, SystemdUnitDto,
    UpdateDockerDaemonConfigInput,
};
use crate::security;

const SSH_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

struct VeldeckSshHandler {
    expected_fp: Option<String>,
    observed_fp: Arc<tokio::sync::Mutex<Option<String>>>,
}

impl client::Handler for VeldeckSshHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &russh::keys::PublicKey,
    ) -> Result<bool, Self::Error> {
        let fp = server_public_key.fingerprint(HashAlg::Sha256).to_string();
        *self.observed_fp.lock().await = Some(fp.clone());
        match &self.expected_fp {
            Some(expected) if !expected.is_empty() => Ok(expected == &fp),
            // Trust-On-First-Use (TOFU): caller persists `observed_fp` on first successful connect.
            _ => Ok(true),
        }
    }
}

pub struct SshConnectParams {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth_type: String,
    pub secret: String,
    pub expected_host_key_fp: Option<String>,
}

pub struct SshConnection {
    handle: client::Handle<VeldeckSshHandler>,
    pub observed_host_key_fp: Option<String>,
}

impl SshConnection {
    pub async fn connect(params: &SshConnectParams) -> Result<Self, CoreError> {
        let config = Arc::new(client::Config {
            inactivity_timeout: Some(Duration::from_secs(60)),
            ..Default::default()
        });

        let observed = Arc::new(tokio::sync::Mutex::new(None));
        let handler = VeldeckSshHandler {
            expected_fp: params.expected_host_key_fp.clone(),
            observed_fp: observed.clone(),
        };

        let addr = format!("{}:{}", params.host, params.port);
        let mut handle = tokio::time::timeout(
            SSH_CONNECT_TIMEOUT,
            client::connect(config, addr.as_str(), handler),
        )
        .await
        .map_err(|_| CoreError::Upstream(format!("SSH connect timeout to {addr}")))?
        .map_err(|e| CoreError::Upstream(format!("SSH connect failed: {e}")))?;

        let auth_ok = match params.auth_type.as_str() {
            "password" => handle
                .authenticate_password(&params.user, &params.secret)
                .await
                .map_err(|e| CoreError::Upstream(format!("SSH password auth error: {e}")))?
                .success(),
            "private_key" => {
                let key = decode_secret_key(&params.secret, None)
                    .map_err(|e| CoreError::Validation(format!("invalid SSH private key: {e}")))?;
                let hash_alg = handle
                    .best_supported_rsa_hash()
                    .await
                    .map_err(|e| CoreError::Upstream(format!("SSH hash negotiation failed: {e}")))?
                    .flatten();
                handle
                    .authenticate_publickey(
                        &params.user,
                        PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg),
                    )
                    .await
                    .map_err(|e| CoreError::Upstream(format!("SSH key auth error: {e}")))?
                    .success()
            }
            other => {
                return Err(CoreError::Validation(format!(
                    "unsupported SSH auth_type: {other}"
                )));
            }
        };

        if !auth_ok {
            return Err(CoreError::Unauthorized(
                "SSH authentication rejected".into(),
            ));
        }

        let observed_host_key_fp = observed.lock().await.clone();
        Ok(Self {
            handle,
            observed_host_key_fp,
        })
    }

    pub async fn exec_capture(&self, cmd: &str) -> Result<String, CoreError> {
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|e| CoreError::Upstream(format!("SSH channel open failed: {e}")))?;
        channel
            .exec(true, cmd)
            .await
            .map_err(|e| CoreError::Upstream(format!("SSH exec failed: {e}")))?;

        let mut stream = channel.into_stream();
        let mut buf = Vec::new();
        tokio::time::timeout(Duration::from_secs(15), stream.read_to_end(&mut buf))
            .await
            .map_err(|_| CoreError::Upstream("SSH command timed out".into()))?
            .map_err(|e| CoreError::Upstream(format!("SSH read failed: {e}")))?;

        Ok(String::from_utf8_lossy(&buf).into_owned())
    }

    async fn exec_capture_checked(&self, cmd: &str) -> Result<(i32, String), CoreError> {
        let wrapped = format!("{{ {cmd}; }} 2>&1; printf '\\n__VDK_EXIT__%d\\n' $?");
        let raw = self.exec_capture(&wrapped).await?;
        let marker = "\n__VDK_EXIT__";
        if let Some(pos) = raw.rfind(marker) {
            let output = raw[..pos].trim_end().to_string();
            let code_str = raw[pos + marker.len()..].trim();
            let code = code_str.parse::<i32>().unwrap_or(1);
            Ok((code, output))
        } else {
            Ok((0, raw.trim_end().to_string()))
        }
    }

    pub async fn open_exec_channel(&self, cmd: &str) -> Result<russh::Channel<client::Msg>, CoreError> {
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|e| CoreError::Upstream(format!("SSH channel open failed: {e}")))?;
        channel
            .exec(true, cmd)
            .await
            .map_err(|e| CoreError::Upstream(format!("SSH exec failed: {e}")))?;
        Ok(channel)
    }

    pub async fn exec_streaming<F, Fut>(
        &self,
        cmd: &str,
        timeout_secs: u64,
        mut on_chunk: F,
    ) -> Result<i32, CoreError>
    where
        F: FnMut(String) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let mut channel = self.open_exec_channel(cmd).await?;
        let mut exit_code: Option<i32> = None;
        let run = async {
            while let Some(msg) = channel.wait().await {
                match msg {
                    russh::ChannelMsg::Data { data }
                    | russh::ChannelMsg::ExtendedData { data, .. } => {
                        let txt = String::from_utf8_lossy(&data).into_owned();
                        if !txt.is_empty() {
                            on_chunk(txt).await;
                        }
                    }
                    russh::ChannelMsg::ExitStatus { exit_status } => {
                        exit_code = Some(exit_status as i32);
                    }
                    russh::ChannelMsg::Eof | russh::ChannelMsg::Close => {}
                    _ => {}
                }
            }
            Ok::<i32, CoreError>(exit_code.unwrap_or(0))
        };

        tokio::time::timeout(Duration::from_secs(timeout_secs.max(10)), run)
            .await
            .map_err(|_| CoreError::Upstream("SSH streaming command timed out".into()))?
    }

    /// On-demand agentless Linux `/proc` telemetry sampling over SSH exec.
    pub async fn metrics_snapshot(&self) -> Result<HostMetricsDto, CoreError> {
        let (dto, _) = self.metrics_snapshot_with_prev(None).await?;
        Ok(dto)
    }

    /// Samples Linux `/proc` metrics, using `prev_cpu` when available to avoid sleeping 200ms per tick.
    pub async fn metrics_snapshot_with_prev(
        &self,
        prev_cpu: Option<CpuStatSample>,
    ) -> Result<(HostMetricsDto, Option<CpuStatSample>), CoreError> {
        let probe = if prev_cpu.is_some() {
            "echo '---STAT2---'; head -n1 /proc/stat 2>/dev/null; echo '---NET---'; cat /proc/net/dev 2>/dev/null; echo '---MEM---'; cat /proc/meminfo 2>/dev/null; echo '---LOAD---'; cat /proc/loadavg 2>/dev/null; echo '---UP---'; cat /proc/uptime 2>/dev/null; echo '---DF---'; df -B1 -P 2>/dev/null; echo '---DFI---'; df -i -P 2>/dev/null; echo '---DISKIO---'; cat /proc/diskstats 2>/dev/null; echo '---TCP---'; awk '$4==\"01\"{c++} END{print c+0}' /proc/net/tcp /proc/net/tcp6 2>/dev/null"
        } else {
            "echo '---STAT1---'; head -n1 /proc/stat 2>/dev/null; sleep 0.2; echo '---STAT2---'; head -n1 /proc/stat 2>/dev/null; echo '---NET---'; cat /proc/net/dev 2>/dev/null; echo '---MEM---'; cat /proc/meminfo 2>/dev/null; echo '---LOAD---'; cat /proc/loadavg 2>/dev/null; echo '---UP---'; cat /proc/uptime 2>/dev/null; echo '---DF---'; df -B1 -P 2>/dev/null; echo '---DFI---'; df -i -P 2>/dev/null; echo '---DISKIO---'; cat /proc/diskstats 2>/dev/null; echo '---TCP---'; awk '$4==\"01\"{c++} END{print c+0}' /proc/net/tcp /proc/net/tcp6 2>/dev/null"
        };
        let out = self.exec_capture(probe).await?;
        Ok(parse_ssh_metrics_output(&out, prev_cpu))
    }

    /// Single-shot compound overview collector for health diagnostics, workload counts, and top resource consumers.
    pub async fn host_overview(&self) -> Result<HostOverviewDto, CoreError> {
        let probe = "\
echo '---TOP_CPU---'; LC_ALL=C ps -eo pid=,user:32=,pcpu=,pmem=,rss=,stat=,args= --sort=-pcpu 2>/dev/null | head -n 8; \
echo '---TOP_MEM---'; LC_ALL=C ps -eo pid=,user:32=,pcpu=,pmem=,rss=,stat=,args= --sort=-pmem 2>/dev/null | head -n 8; \
echo '---SYSTEMD_ACTIVE---'; if command -v systemctl >/dev/null 2>&1; then SYSTEMD_COLORS=0 LC_ALL=C systemctl list-units --type=service --state=active --no-pager --no-legend --plain 2>/dev/null | wc -l; else echo 0; fi; \
echo '---SYSTEMD_FAILED---'; if command -v systemctl >/dev/null 2>&1; then SYSTEMD_COLORS=0 LC_ALL=C systemctl list-units --type=service --state=failed --no-pager --no-legend --plain 2>/dev/null || true; fi; \
echo '---PORTS---'; LC_ALL=C ss -tulnH 2>/dev/null || LC_ALL=C ss -tuln 2>/dev/null || true; \
echo '---CRON---'; (crontab -l 2>/dev/null || true) | grep -vE '^[[:space:]]*(#|$|[A-Za-z_][A-Za-z0-9_]*=)' | wc -l; \
echo '---FIREWALL---'; if command -v ufw >/dev/null 2>&1; then echo \"ufw:$(LC_ALL=C ufw status 2>/dev/null | head -n1)\"; elif command -v firewall-cmd >/dev/null 2>&1; then echo \"firewalld:$(LC_ALL=C firewall-cmd --state 2>/dev/null || echo inactive)\"; else echo 'none:inactive'; fi; \
echo '---DOCKER---'; if command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then \
  echo 'OK'; \
  echo '---DOCKER_PS---'; docker ps -a --format '{{.ID}}\\t{{.Names}}\\t{{.Image}}\\t{{.State}}\\t{{.Status}}' 2>/dev/null || true; \
  echo '---DOCKER_IMG---'; docker images --format '{{.Size}}' 2>/dev/null || true; \
  if [ -n \"$(docker ps -q 2>/dev/null)\" ]; then \
    echo '---DOCKER_STATS---'; (command -v timeout >/dev/null 2>&1 && timeout 4 docker stats --no-stream --format '{{.ID}}\\t{{.CPUPerc}}\\t{{.MemPerc}}\\t{{.MemUsage}}' || docker stats --no-stream --format '{{.ID}}\\t{{.CPUPerc}}\\t{{.MemPerc}}\\t{{.MemUsage}}') 2>/dev/null || true; \
  fi; \
else echo 'NO'; fi";
        let out = self.exec_capture(probe).await?;
        Ok(parse_host_overview_output(&out))
    }

    pub async fn system_info(&self) -> Result<HostSystemInfoDto, CoreError> {
        let probe = "echo '---HOSTNAME---'; hostname 2>/dev/null || uname -n; echo '---OS---'; cat /etc/os-release 2>/dev/null; echo '---KERNEL---'; uname -r 2>/dev/null; echo '---ARCH---'; uname -m 2>/dev/null; echo '---CORES---'; nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 1; echo '---CPUMODEL---'; grep -m1 'model name' /proc/cpuinfo 2>/dev/null || lscpu 2>/dev/null | grep -m1 'Model name'; echo '---IP---'; hostname -I 2>/dev/null | awk '{print $1}'";
        let out = self.exec_capture(probe).await?;
        Ok(parse_system_info_output(&out))
    }

    pub async fn list_processes(
        &self,
        limit: usize,
        sort_by: &str,
    ) -> Result<Vec<ProcessInfoDto>, CoreError> {
        let limit = limit.clamp(1, 250);
        let sort_flag = match sort_by.trim().to_ascii_lowercase().as_str() {
            "mem" => "--sort=-pmem",
            "rss" => "--sort=-rss",
            "pid" => "--sort=pid",
            "user" => "--sort=user",
            _ => "--sort=-pcpu",
        };
        let cmd = format!(
            "LC_ALL=C ps -eo pid=,user:32=,pcpu=,pmem=,rss=,stat=,args= {sort_flag} 2>/dev/null | head -n {limit}"
        );
        let out = self.exec_capture(&cmd).await?;
        let mut items = parse_ps_processes(&out);
        if items.is_empty() {
            let fallback = format!(
                "LC_ALL=C ps -eo pid=,user=,pcpu=,pmem=,rss=,stat=,args= 2>/dev/null | head -n {limit}"
            );
            let fallback_out = self.exec_capture(&fallback).await?;
            items = parse_ps_processes(&fallback_out);
        }
        Ok(items)
    }

    pub async fn signal_process(&self, pid: u32, signal: &str) -> Result<(), CoreError> {
        if pid <= 1 {
            return Err(CoreError::Validation(
                "refusing to signal PID <= 1 (init/kernel)".into(),
            ));
        }
        let sig = match signal.trim().to_ascii_uppercase().as_str() {
            "TERM" | "SIGTERM" => "TERM",
            "KILL" | "SIGKILL" => "KILL",
            other => {
                return Err(CoreError::Validation(format!(
                    "unsupported signal '{other}'; expected TERM or KILL"
                )));
            }
        };
        let cmd = format!("kill -{sig} {pid}");
        let (code, output) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if output.is_empty() {
                format!("kill -{sig} {pid} exited with status {code}")
            } else {
                output
            }));
        }
        Ok(())
    }

    pub async fn list_systemd_units(&self) -> Result<Vec<SystemdUnitDto>, CoreError> {
        let cmd = "SYSTEMD_COLORS=0 LC_ALL=C systemctl list-units --type=service --all --no-pager --no-legend --plain 2>/dev/null || true";
        let out = self.exec_capture(cmd).await?;
        Ok(parse_systemd_units(&out))
    }

    pub async fn systemd_action(&self, unit: &str, action: &str) -> Result<String, CoreError> {
        let unit = validate_systemd_unit(unit)?;
        let act = match action.trim().to_ascii_lowercase().as_str() {
            "start" => "start",
            "stop" => "stop",
            "restart" => "restart",
            "reload" => "reload",
            other => {
                return Err(CoreError::Validation(format!(
                    "unsupported systemd action '{other}'; expected start, stop, restart, or reload"
                )));
            }
        };
        let quoted = shell_quote(unit);
        let cmd = format!("SYSTEMD_COLORS=0 LC_ALL=C systemctl {act} -- {quoted}");
        let (code, output) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if output.is_empty() {
                format!("systemctl {act} {unit} failed (exit {code})")
            } else {
                output
            }));
        }
        Ok(output)
    }

    pub async fn systemd_logs(&self, unit: &str, lines: u32) -> Result<String, CoreError> {
        let unit = validate_systemd_unit(unit)?;
        let lines = lines.clamp(10, 500);
        let quoted = shell_quote(unit);
        let cmd = format!(
            "SYSTEMD_COLORS=0 LC_ALL=C journalctl -u {quoted} -n {lines} --no-pager --output=short-iso 2>&1 || true"
        );
        self.exec_capture(&cmd).await
    }

    pub async fn list_listening_ports(&self) -> Result<Vec<ListeningPortDto>, CoreError> {
        let cmd = "LC_ALL=C ss -tulnpH 2>/dev/null || LC_ALL=C ss -tulnp 2>/dev/null || true";
        let out = self.exec_capture(cmd).await?;
        Ok(parse_ss_ports(&out))
    }

    pub async fn list_docker_containers(
        &self,
    ) -> Result<(bool, Vec<DockerContainerDto>), CoreError> {
        let cmd = "if command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then \
                   echo '---DOCKER_OK---'; \
                   docker ps -a --format '{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.State}}\t{{.Status}}\t{{.Ports}}' 2>/dev/null || true; \
                   echo '---STATS---'; \
                   docker stats --no-stream --format '{{.ID}}\t{{.CPUPerc}}\t{{.MemUsage}}' 2>/dev/null || true; \
                   fi";
        let out = self.exec_capture(cmd).await?;
        if !out.contains("---DOCKER_OK---") {
            return Ok((false, Vec::new()));
        }
        Ok((true, parse_docker_containers(&out)))
    }

    pub async fn docker_action(&self, container_id: &str, action: &str) -> Result<String, CoreError> {
        let cid = validate_docker_id(container_id)?;
        let quoted = shell_quote(cid);
        let (act_label, cmd) = match action.trim().to_ascii_lowercase().as_str() {
            "start" => ("start", format!("docker start -- {quoted}")),
            "stop" => ("stop", format!("docker stop -- {quoted}")),
            "restart" => ("restart", format!("docker restart -- {quoted}")),
            "pause" => ("pause", format!("docker pause -- {quoted}")),
            "unpause" => ("unpause", format!("docker unpause -- {quoted}")),
            "remove" => ("rm", format!("docker rm -- {quoted}")),
            "force_remove" => ("rm -f", format!("docker rm -f -- {quoted}")),
            other => {
                return Err(CoreError::Validation(format!(
                    "unsupported docker action '{other}'"
                )));
            }
        };
        let (code, output) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if output.is_empty() {
                format!("docker {act_label} {cid} failed (exit {code})")
            } else {
                output
            }));
        }
        Ok(output)
    }

    pub async fn inspect_docker_container(
        &self,
        container_id: &str,
    ) -> Result<DockerContainerDetailDto, CoreError> {
        let cid = validate_docker_id(container_id)?;
        let quoted = shell_quote(cid);
        let cmd = format!("docker inspect -- {quoted}");
        let (code, out) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("docker inspect {cid} failed (exit {code})")
            } else {
                out
            }));
        }
        parse_docker_inspect_json(&out)
    }

    pub async fn create_docker_container_streaming<F, Fut>(
        &self,
        input: &CreateDockerContainerInput,
        mut on_chunk: F,
    ) -> Result<i32, CoreError>
    where
        F: FnMut(String) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let img = validate_image_ref(&input.image)?;
        let run_cmd = build_docker_run_command(input)?;
        if input.pull_first {
            let pull_cmd = format!("docker pull -- {} 2>&1", shell_quote(img));
            on_chunk(format!("$ {pull_cmd}\n")).await;
            let code = self.exec_streaming(&pull_cmd, 600, &mut on_chunk).await?;
            if code != 0 {
                return Ok(code);
            }
        }
        on_chunk(format!("$ {run_cmd}\n")).await;
        let full_run = format!("{run_cmd} 2>&1");
        self.exec_streaming(&full_run, 180, &mut on_chunk).await
    }

    pub async fn pull_docker_image_streaming<F, Fut>(
        &self,
        image: &str,
        mut on_chunk: F,
    ) -> Result<i32, CoreError>
    where
        F: FnMut(String) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let img = validate_image_ref(image)?;
        let cmd = format!("docker pull -- {} 2>&1", shell_quote(img));
        on_chunk(format!("$ {cmd}\n")).await;
        self.exec_streaming(&cmd, 600, on_chunk).await
    }

    pub async fn open_docker_logs_stream(
        &self,
        container_id: &str,
        tail: u32,
    ) -> Result<russh::Channel<client::Msg>, CoreError> {
        let cid = validate_docker_id(container_id)?;
        let tail = tail.clamp(20, 1000);
        let cmd = format!(
            "docker logs -f --tail {tail} --timestamps -- {} 2>&1",
            shell_quote(cid)
        );
        self.open_exec_channel(&cmd).await
    }

    pub async fn list_docker_networks(&self) -> Result<Vec<DockerNetworkDto>, CoreError> {
        let cmd = "ids=$(docker network ls -q 2>/dev/null || true); if [ -n \"$ids\" ]; then docker network inspect $ids 2>/dev/null || printf '[]'; else printf '[]'; fi";
        let out = self.exec_capture(cmd).await?;
        parse_docker_networks_json(&out)
    }

    pub async fn create_docker_network(
        &self,
        name: &str,
        driver: Option<&str>,
        subnet: Option<&str>,
    ) -> Result<String, CoreError> {
        let net_name = validate_docker_id(name)?;
        let drv = match driver.unwrap_or("bridge").trim() {
            "bridge" | "overlay" | "macvlan" | "ipvlan" => driver.unwrap_or("bridge").trim(),
            "" => "bridge",
            other => {
                return Err(CoreError::Validation(format!(
                    "unsupported network driver '{other}'"
                )));
            }
        };
        let mut parts = vec![
            "docker".to_string(),
            "network".to_string(),
            "create".to_string(),
            "--driver".to_string(),
            shell_quote(drv),
        ];
        if let Some(sub) = subnet.map(str::trim).filter(|s| !s.is_empty()) {
            if !sub
                .chars()
                .all(|c| c.is_ascii_hexdigit() || matches!(c, '.' | ':' | '/'))
            {
                return Err(CoreError::Validation("invalid subnet CIDR".into()));
            }
            parts.push("--subnet".to_string());
            parts.push(shell_quote(sub));
        }
        parts.push("--".to_string());
        parts.push(shell_quote(net_name));
        let cmd = parts.join(" ");
        let (code, out) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("docker network create failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(out)
    }

    pub async fn remove_docker_network(&self, network_id: &str) -> Result<String, CoreError> {
        let id = validate_docker_id(network_id)?;
        let cmd = format!("docker network rm -- {}", shell_quote(id));
        let (code, out) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("docker network rm failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(out)
    }

    pub async fn prune_docker_networks(&self) -> Result<String, CoreError> {
        let (code, out) = self.exec_capture_checked("docker network prune -f").await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("docker network prune failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(out)
    }

    pub async fn list_docker_volumes(&self) -> Result<Vec<DockerVolumeDto>, CoreError> {
        let cmd = "ids=$(docker volume ls -q 2>/dev/null || true); if [ -n \"$ids\" ]; then docker volume inspect $ids 2>/dev/null || printf '[]'; else printf '[]'; fi";
        let out = self.exec_capture(cmd).await?;
        parse_docker_volumes_json(&out)
    }

    pub async fn create_docker_volume(
        &self,
        name: &str,
        driver: Option<&str>,
    ) -> Result<String, CoreError> {
        let vol_name = validate_docker_id(name)?;
        let drv = driver.unwrap_or("local").trim();
        let drv = if drv.is_empty() { "local" } else { drv };
        if !drv
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        {
            return Err(CoreError::Validation("invalid volume driver".into()));
        }
        let cmd = format!(
            "docker volume create --driver {} -- {}",
            shell_quote(drv),
            shell_quote(vol_name)
        );
        let (code, out) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("docker volume create failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(out)
    }

    pub async fn remove_docker_volume(&self, name: &str) -> Result<String, CoreError> {
        let vol_name = validate_docker_id(name)?;
        let cmd = format!("docker volume rm -- {}", shell_quote(vol_name));
        let (code, out) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("docker volume rm failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(out)
    }

    pub async fn prune_docker_volumes(&self) -> Result<String, CoreError> {
        let (code, out) = self.exec_capture_checked("docker volume prune -f").await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("docker volume prune failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(out)
    }

    pub async fn create_compose_stack(
        &self,
        project_name: &str,
        base_dir: Option<&str>,
        content: &str,
    ) -> Result<(String, String), CoreError> {
        let name = validate_docker_id(project_name)?;
        if name.starts_with('.') || name.contains("..") {
            return Err(CoreError::Validation("invalid compose project name".into()));
        }
        let base = base_dir
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("/opt/stacks");
        let base = validate_abs_or_rel_path(base)?;
        let project_dir = format!("{}/{}", base.trim_end_matches('/'), name);
        let compose_file = format!("{project_dir}/compose.yaml");

        let validate_cmd = "tmp=$(mktemp /tmp/.veldeck-compose.XXXXXX.yaml) && cat > \"$tmp\" && docker compose -f \"$tmp\" config -q; rc=$?; rm -f \"$tmp\"; exit $rc";
        let (code, val_out) = self.exec_with_stdin(validate_cmd, content.as_bytes()).await?;
        if code != 0 {
            return Err(CoreError::Validation(if val_out.is_empty() {
                "docker compose config validation failed".into()
            } else {
                val_out
            }));
        }

        let q_dir = shell_quote(&project_dir);
        let (mk_code, mk_out) = self.exec_capture_checked(&format!("mkdir -p -- {q_dir}")).await?;
        if mk_code != 0 {
            return Err(CoreError::Upstream(mk_out));
        }

        self.write_file_atomic(&compose_file, content, "").await?;
        let git_cmd = format!(
            "cd -- {q_dir} && if command -v git >/dev/null 2>&1; then \
             if [ ! -d .git ]; then git init -q; fi; \
             git config user.name >/dev/null 2>&1 || git config user.name veldeck; \
             git config user.email >/dev/null 2>&1 || git config user.email veldeck@local; \
             git add compose.yaml && (git diff --cached --quiet || git commit -q -m 'create stack'); fi"
        );
        let _ = self.exec_capture_checked(&git_cmd).await;

        Ok((project_dir, compose_file))
    }

    pub async fn run_compose_up_streaming<F, Fut>(
        &self,
        project_dir: &str,
        mut on_chunk: F,
    ) -> Result<i32, CoreError>
    where
        F: FnMut(String) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let dir = validate_abs_or_rel_path(project_dir)?;
        let q_dir = shell_quote(dir);
        let cmd = format!("cd -- {q_dir} && docker compose up -d --remove-orphans 2>&1");
        on_chunk(format!("$ cd {dir} && docker compose up -d --remove-orphans\n")).await;
        self.exec_streaming(&cmd, 600, on_chunk).await
    }

    pub async fn read_docker_daemon_config(&self) -> Result<DockerDaemonConfigDto, CoreError> {
        let cmd = "if [ -f /etc/docker/daemon.json ]; then printf '---EXISTS---\\n'; base64 /etc/docker/daemon.json; else printf '---MISSING---\\n'; fi";
        let out = self.exec_capture(cmd).await?;
        if let Some(rest) = out.strip_prefix("---EXISTS---\n") {
            let compact: String = rest.chars().filter(|c| !c.is_whitespace()).collect();
            let bytes = BASE64
                .decode(compact.as_bytes())
                .map_err(|e| CoreError::Upstream(format!("failed decoding daemon.json: {e}")))?;
            let raw = String::from_utf8_lossy(&bytes).into_owned();
            Ok(parse_docker_daemon_config(true, &raw))
        } else {
            Ok(parse_docker_daemon_config(false, "{\n}\n"))
        }
    }

    pub async fn write_docker_daemon_config(
        &self,
        input: &UpdateDockerDaemonConfigInput,
    ) -> Result<DockerDaemonConfigDto, CoreError> {
        let parsed: serde_json::Value = serde_json::from_str(&input.raw_json)
            .map_err(|e| CoreError::Validation(format!("invalid daemon.json: {e}")))?;
        if !parsed.is_object() {
            return Err(CoreError::Validation(
                "daemon.json root must be a JSON object".into(),
            ));
        }
        let pretty = serde_json::to_string_pretty(&parsed)
            .map_err(|e| CoreError::Validation(format!("failed formatting JSON: {e}")))?;
        let final_content = format!("{pretty}\n");

        let current = self.read_docker_daemon_config().await?;
        if current.exists
            && let Some(expected) = input
                .expected_sha256
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            && !current.sha256.eq_ignore_ascii_case(expected)
        {
            return Err(CoreError::Conflict(format!(
                "daemon.json modified externally: expected {expected}, actual {}",
                current.sha256
            )));
        }

        let prep = "mkdir -p /etc/docker && if [ -f /etc/docker/daemon.json ]; then cp /etc/docker/daemon.json /etc/docker/daemon.json.bak; fi";
        let (prep_code, prep_out) = self.exec_capture_checked(prep).await?;
        if prep_code != 0 {
            return Err(CoreError::Upstream(prep_out));
        }

        self.write_file_atomic("/etc/docker/daemon.json", &final_content, "")
            .await?;

        if input.reload {
            let reload_cmd = "if command -v systemctl >/dev/null 2>&1; then systemctl reload docker 2>/dev/null || systemctl restart docker; elif command -v service >/dev/null 2>&1; then service docker reload 2>/dev/null || service docker restart; else kill -HUP $(cat /var/run/docker.pid 2>/dev/null) 2>/dev/null || true; fi";
            let (rc, rout) = self.exec_capture_checked(reload_cmd).await?;
            if rc != 0 {
                return Err(CoreError::Upstream(if rout.is_empty() {
                    format!("docker reload failed (exit {rc})")
                } else {
                    rout
                }));
            }
        }

        Ok(parse_docker_daemon_config(true, &final_content))
    }

    pub async fn docker_logs(&self, container_id: &str, tail: u32) -> Result<String, CoreError> {
        let cid = validate_docker_id(container_id)?;
        let tail = tail.clamp(20, 500);
        let quoted = shell_quote(cid);
        let cmd = format!("docker logs --tail {tail} --timestamps -- {quoted} 2>&1 || true");
        self.exec_capture(&cmd).await
    }

    pub async fn list_docker_images(&self) -> Result<Vec<DockerImageDto>, CoreError> {
        let cmd = concat!(
            "printf -- '---USED---\\n'; ",
            "docker ps -a --format '{{.Image}}' 2>/dev/null || true; ",
            "ids=$(docker ps -aq 2>/dev/null || true); ",
            "if [ -n \"$ids\" ]; then docker inspect --format '{{.Image}}' $ids 2>/dev/null || true; fi; ",
            "printf -- '---IMAGES---\\n'; ",
            "docker images --no-trunc --format '{{.ID}}\\t{{.Repository}}\\t{{.Tag}}\\t{{.Size}}\\t{{.CreatedSince}}' 2>/dev/null || true"
        );
        let out = self.exec_capture(cmd).await?;
        Ok(parse_docker_images_listing(&out))
    }

    pub async fn prune_docker_images(&self, all: bool) -> Result<String, CoreError> {
        let cmd = if all {
            "docker image prune -a -f"
        } else {
            "docker image prune -f"
        };
        let (code, out) = self.exec_capture_checked(cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("{cmd} failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(out)
    }

    pub async fn remove_docker_image(&self, image_id: &str) -> Result<String, CoreError> {
        let id = validate_image_ref(image_id)?;
        let quoted = shell_quote(id);
        let cmd = format!("docker rmi -- {quoted}");
        let (code, out) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("docker rmi {id} failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(out)
    }

    pub async fn list_compose_projects(&self) -> Result<Vec<ComposeProjectDto>, CoreError> {
        let cmd = "docker compose ls -a --format '{{.Name}}\t{{.ConfigFiles}}' 2>/dev/null || true";
        let out = self.exec_capture(cmd).await?;
        Ok(parse_compose_ls(&out))
    }

    async fn resolve_compose_file(&self, project_dir: &str) -> Result<String, CoreError> {
        let dir = validate_abs_or_rel_path(project_dir)?;
        let q_dir = shell_quote(dir);
        let cmd = format!(
            "for f in compose.yaml compose.yml docker-compose.yml docker-compose.yaml; do \
             if [ -f {q_dir}/\"$f\" ]; then printf '%s' \"$f\"; exit 0; fi; done; printf 'compose.yaml'"
        );
        let filename = self.exec_capture(&cmd).await?;
        let fname = filename.trim();
        let clean = if fname.is_empty() { "compose.yaml" } else { fname };
        Ok(format!("{}/{}", dir.trim_end_matches('/'), clean))
    }

    pub async fn compose_action(
        &self,
        project_dir: &str,
        action: &str,
        tail_lines: u32,
    ) -> Result<CommandOutputDto, CoreError> {
        let dir = validate_abs_or_rel_path(project_dir)?;
        let tail = tail_lines.clamp(20, 500);
        let sub = match action.trim().to_ascii_lowercase().as_str() {
            "ps" => "ps".to_string(),
            "up" => "up -d --remove-orphans".to_string(),
            "down" => "down".to_string(),
            "restart" => "restart".to_string(),
            "pull" => "pull".to_string(),
            "logs" => format!("logs --tail {tail} --no-color"),
            other => {
                return Err(CoreError::Validation(format!(
                    "unsupported compose action '{other}'"
                )));
            }
        };
        let q_dir = shell_quote(dir);
        let cmd = format!("cd -- {q_dir} && docker compose {sub}");
        let (code, output) = self.exec_capture_checked(&cmd).await?;
        Ok(CommandOutputDto {
            exit_code: code,
            stdout: output,
            stderr: String::new(),
        })
    }

    pub async fn apply_compose(
        &self,
        project_dir: &str,
        content: &str,
        expected_sha256: &str,
        dry_run_only: bool,
        run_up: bool,
    ) -> Result<ApplyConfigDto, CoreError> {
        let dir = validate_abs_or_rel_path(project_dir)?;
        let q_dir = shell_quote(dir);
        let validate_cmd = "tmp=$(mktemp /tmp/.veldeck-compose.XXXXXX.yaml) && cat > \"$tmp\" && docker compose -f \"$tmp\" config -q; rc=$?; rm -f \"$tmp\"; exit $rc";
        let (code, val_out) = self.exec_with_stdin(validate_cmd, content.as_bytes()).await?;
        if code != 0 {
            return Err(CoreError::Validation(if val_out.is_empty() {
                "docker compose config validation failed".into()
            } else {
                val_out
            }));
        }
        if dry_run_only {
            return Ok(ApplyConfigDto {
                validated: true,
                applied: false,
                new_sha256: expected_sha256.to_string(),
                git_commit: String::new(),
                output: "docker compose config OK".into(),
            });
        }

        let target_file = self.resolve_compose_file(dir).await?;
        let new_sha256 = self
            .write_file_atomic(&target_file, content, expected_sha256)
            .await?;

        let mut output = format!("written to {target_file}");
        if run_up {
            let up_cmd = format!("cd -- {q_dir} && docker compose up -d --remove-orphans");
            let (up_code, up_out) = self.exec_capture_checked(&up_cmd).await?;
            if up_code != 0 {
                return Err(CoreError::Upstream(if up_out.is_empty() {
                    format!("docker compose up failed (exit {up_code})")
                } else {
                    up_out
                }));
            }
            if !up_out.is_empty() {
                output = up_out;
            }
        }

        Ok(ApplyConfigDto {
            validated: true,
            applied: true,
            new_sha256,
            git_commit: String::new(),
            output,
        })
    }

    pub async fn firewall_status(&self) -> Result<FirewallStatusDto, CoreError> {
        let cmd = "if command -v ufw >/dev/null 2>&1; then \
                   echo '---UFW---'; LC_ALL=C ufw status numbered 2>&1 || true; \
                   elif command -v firewall-cmd >/dev/null 2>&1; then \
                   echo '---FIREWALLD---'; \
                   LC_ALL=C firewall-cmd --state 2>&1 || true; \
                   echo '---PORTS---'; LC_ALL=C firewall-cmd --list-ports 2>/dev/null || true; \
                   echo '---SERVICES---'; LC_ALL=C firewall-cmd --list-services 2>/dev/null || true; \
                   else echo '---NONE---'; fi; \
                   echo '---DOCKER_PORTS---'; (command -v docker >/dev/null 2>&1 && docker ps --format '{{.Names}}\\t{{.Ports}}' 2>/dev/null) || true";
        let out = self.exec_capture(cmd).await?;
        let docker_section = out.split("---DOCKER_PORTS---").nth(1).unwrap_or("");
        let docker_exposed_ports = security::parse_docker_exposed_ports(docker_section);
        let fw_section = out.split("---DOCKER_PORTS---").next().unwrap_or(&out);
        let mut dto = if fw_section.contains("---UFW---") {
            parse_ufw_status(fw_section)
        } else if fw_section.contains("---FIREWALLD---") {
            parse_firewalld_status(fw_section)
        } else {
            FirewallStatusDto {
                backend: "none".into(),
                active: false,
                rules: Vec::new(),
                docker_exposed_ports: Vec::new(),
            }
        };
        dto.docker_exposed_ports = docker_exposed_ports;
        Ok(dto)
    }

    pub async fn firewall_install_streaming<F, Fut>(
        &self,
        ssh_port: u16,
        mut on_chunk: F,
    ) -> Result<i32, CoreError>
    where
        F: FnMut(String) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let extra_port = if ssh_port != 22 && ssh_port > 0 {
            ssh_port
        } else {
            22
        };
        let cmd = format!(
            "if command -v ufw >/dev/null 2>&1 || command -v firewall-cmd >/dev/null 2>&1; then \
               echo 'Firewall package already installed.'; \
             elif command -v apt-get >/dev/null 2>&1; then \
               DEBIAN_FRONTEND=noninteractive apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y ufw; \
               ufw allow 22/tcp && ufw allow {extra_port}/tcp && ufw --force enable; \
             elif command -v dnf >/dev/null 2>&1 || command -v yum >/dev/null 2>&1; then \
               PKG=$(command -v dnf || command -v yum); \
               $PKG install -y firewalld && systemctl enable --now firewalld && \
               firewall-cmd --permanent --add-service=ssh && firewall-cmd --permanent --add-port={extra_port}/tcp && firewall-cmd --reload; \
             else \
               echo 'Unsupported package manager (requires apt-get, dnf, or yum).' >&2; exit 2; \
             fi 2>&1"
        );
        self.exec_streaming(&cmd, 300, &mut on_chunk).await
    }

    pub async fn firewall_toggle(
        &self,
        enable: bool,
        ssh_port: u16,
    ) -> Result<String, CoreError> {
        let status = self.firewall_status().await?;
        let extra_ssh_ufw = if ssh_port != 22 && ssh_port > 0 {
            format!(" && LC_ALL=C ufw allow {ssh_port}/tcp")
        } else {
            String::new()
        };
        let extra_ssh_fwd = if ssh_port != 22 && ssh_port > 0 {
            format!(" && LC_ALL=C firewall-cmd --permanent --add-port={ssh_port}/tcp")
        } else {
            String::new()
        };
        let cmd = match (status.backend.as_str(), enable) {
            ("ufw", true) => format!(
                "LC_ALL=C ufw allow 22/tcp{extra_ssh_ufw} && LC_ALL=C ufw --force enable"
            ),
            ("ufw", false) => "LC_ALL=C ufw --force disable".to_string(),
            ("firewalld", true) => format!(
                "systemctl enable --now firewalld && LC_ALL=C firewall-cmd --permanent --add-service=ssh{extra_ssh_fwd} && LC_ALL=C firewall-cmd --reload"
            ),
            ("firewalld", false) => "systemctl disable --now firewalld".to_string(),
            _ => {
                return Err(CoreError::Validation(
                    "neither ufw nor firewalld is installed on this host".into(),
                ));
            }
        };
        let (code, out) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("firewall toggle failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(out)
    }

    pub async fn firewall_add_rule(
        &self,
        port: u16,
        proto: &str,
        action: &str,
        ssh_port: u16,
    ) -> Result<String, CoreError> {
        self.firewall_add_rule_ext(&port.to_string(), proto, action, None, ssh_port)
            .await
    }

    pub async fn firewall_add_rule_ext(
        &self,
        port_spec: &str,
        proto: &str,
        action: &str,
        source_cidr: Option<&str>,
        ssh_port: u16,
    ) -> Result<String, CoreError> {
        let norm_port = security::validate_port_spec(port_spec)?;
        let p = match proto.trim().to_ascii_lowercase().as_str() {
            "tcp" => "tcp",
            "udp" => "udp",
            other => {
                return Err(CoreError::Validation(format!(
                    "unsupported protocol '{other}'; expected tcp or udp"
                )));
            }
        };
        let act = match action.trim().to_ascii_lowercase().as_str() {
            "allow" => "allow",
            "deny" => "deny",
            other => {
                return Err(CoreError::Validation(format!(
                    "unsupported action '{other}'; expected allow or deny"
                )));
            }
        };
        let src = match source_cidr.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => Some(security::validate_ip_or_cidr(s)?),
            None => None,
        };
        if act == "deny" && is_ssh_lockout_port(&format!("{norm_port}/{p}"), ssh_port) {
            return Err(CoreError::Validation(format!(
                "refusing to deny SSH port {norm_port} (anti-lockout protection)"
            )));
        }
        let status = self.firewall_status().await?;
        let cmd = match status.backend.as_str() {
            "ufw" => match src {
                Some(ref cidr) => {
                    format!("LC_ALL=C ufw {act} from {cidr} to any port {norm_port} proto {p}")
                }
                None => format!("LC_ALL=C ufw {act} {norm_port}/{p}"),
            },
            "firewalld" => {
                let fwd_port = norm_port.replace(':', "-");
                match src {
                    Some(ref cidr) => {
                        let family = if cidr.contains(':') { "ipv6" } else { "ipv4" };
                        let verdict = if act == "allow" { "accept" } else { "reject" };
                        format!(
                            "LC_ALL=C firewall-cmd --permanent --add-rich-rule='rule family=\"{family}\" source address=\"{cidr}\" port port=\"{fwd_port}\" protocol=\"{p}\" {verdict}' && LC_ALL=C firewall-cmd --reload"
                        )
                    }
                    None => {
                        if act == "allow" {
                            format!(
                                "LC_ALL=C firewall-cmd --permanent --add-port={fwd_port}/{p} && LC_ALL=C firewall-cmd --reload"
                            )
                        } else {
                            format!(
                                "LC_ALL=C firewall-cmd --permanent --add-rich-rule='rule family=\"ipv4\" port port=\"{fwd_port}\" protocol=\"{p}\" reject' && LC_ALL=C firewall-cmd --reload"
                            )
                        }
                    }
                }
            }
            _ => {
                return Err(CoreError::Validation(
                    "neither ufw nor firewalld is available on this host".into(),
                ));
            }
        };
        let (code, out) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("firewall rule update failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(out)
    }

    pub async fn fail2ban_status(&self) -> Result<Fail2banStatusDto, CoreError> {
        let probe = "\
echo '---INSTALLED---'; \
if command -v fail2ban-client >/dev/null 2>&1; then echo 1; else echo 0; fi; \
echo '---RUNNING---'; \
(systemctl is-active fail2ban 2>/dev/null || (fail2ban-client ping >/dev/null 2>&1 && echo active) || echo inactive); \
echo '---VERSION---'; \
(fail2ban-client --version 2>/dev/null | head -n1 || true); \
for j in $(fail2ban-client status 2>/dev/null | awk -F: '/Jail list:/{print $2}' | tr ',' ' '); do \
  echo \"---JAIL:${j}---\"; \
  LC_ALL=C fail2ban-client status \"$j\" 2>/dev/null || true; \
done; \
echo '---CONFIG---'; \
(cat /etc/fail2ban/jail.d/veldeck.local 2>/dev/null || true); \
echo '---LOGS---'; \
(tail -n 120 /var/log/fail2ban.log 2>/dev/null | grep -E 'Ban |Unban ' | tail -n 30 || journalctl -u fail2ban -n 30 --no-pager 2>/dev/null | grep -E 'Ban |Unban ' || true)";
        let out = self.exec_capture(probe).await?;
        Ok(security::parse_fail2ban_status_output(&out))
    }

    pub async fn fail2ban_install_streaming<F, Fut>(
        &self,
        ssh_port: u16,
        mut on_chunk: F,
    ) -> Result<i32, CoreError>
    where
        F: FnMut(String) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let port = if ssh_port > 0 { ssh_port } else { 22 };
        let cmd = format!(
            "if ! command -v fail2ban-client >/dev/null 2>&1; then \
               if command -v apt-get >/dev/null 2>&1; then \
                 DEBIAN_FRONTEND=noninteractive apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y fail2ban; \
               elif command -v dnf >/dev/null 2>&1 || command -v yum >/dev/null 2>&1; then \
                 PKG=$(command -v dnf || command -v yum); \
                 $PKG install -y epel-release 2>/dev/null || true; \
                 $PKG install -y fail2ban; \
               else \
                 echo 'Unsupported package manager (requires apt-get, dnf, or yum).' >&2; exit 2; \
               fi; \
             fi && \
             mkdir -p /etc/fail2ban/jail.d && \
             if [ -f /var/log/auth.log ] || [ -f /var/log/secure ]; then BACKEND=auto; else BACKEND=systemd; fi && \
             cat > /etc/fail2ban/jail.d/veldeck.local <<EOF
[DEFAULT]
bantime = 1h
findtime = 10m
maxretry = 5
ignoreip = 127.0.0.1/8 ::1

[sshd]
enabled = true
port = {port}
backend = $BACKEND
EOF
             systemctl enable --now fail2ban && \
             fail2ban-client reload 2>/dev/null || systemctl restart fail2ban && \
             fail2ban-client status 2>&1"
        );
        self.exec_streaming(&cmd, 300, &mut on_chunk).await
    }

    pub async fn fail2ban_update_config(
        &self,
        cfg: &Fail2banConfigDto,
        ssh_port: u16,
    ) -> Result<String, CoreError> {
        let bantime = security::validate_duration_spec(&cfg.bantime)?;
        let findtime = security::validate_duration_spec(&cfg.findtime)?;
        let maxretry = cfg.maxretry.clamp(1, 50);
        let mut valid_ignores = Vec::new();
        for tok in cfg.ignoreip.split(|c: char| c.is_whitespace() || c == ',') {
            let trimmed = tok.trim();
            if trimmed.is_empty() {
                continue;
            }
            valid_ignores.push(security::validate_ip_or_cidr(trimmed)?);
        }
        if valid_ignores.is_empty() {
            valid_ignores.push("127.0.0.1/8".into());
            valid_ignores.push("::1".into());
        }
        let ignoreip_line = valid_ignores.join(" ");
        let port = if ssh_port > 0 { ssh_port } else { 22 };
        let cmd = format!(
            "mkdir -p /etc/fail2ban/jail.d && \
             if [ -f /var/log/auth.log ] || [ -f /var/log/secure ]; then BACKEND=auto; else BACKEND=systemd; fi && \
             cat > /etc/fail2ban/jail.d/veldeck.local <<'EOF'
[DEFAULT]
bantime = {bantime}
findtime = {findtime}
maxretry = {maxretry}
ignoreip = {ignoreip_line}

[sshd]
enabled = true
port = {port}
EOF
             sed -i \"s/^\\[sshd\\]/[sshd]\\nbackend = $BACKEND/\" /etc/fail2ban/jail.d/veldeck.local && \
             LC_ALL=C fail2ban-client reload 2>&1"
        );
        let (code, out) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("fail2ban-client reload failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(out)
    }

    pub async fn fail2ban_ban_ip(&self, jail: &str, ip: &str) -> Result<String, CoreError> {
        let j = security::validate_jail_name(jail)?;
        let clean_ip = security::validate_ban_ip(ip)?;
        let cmd = format!(
            "LC_ALL=C fail2ban-client set {} banip {} 2>&1",
            shell_quote(j),
            shell_quote(&clean_ip)
        );
        let (code, out) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("fail2ban banip failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(out)
    }

    pub async fn fail2ban_unban_ip(&self, jail: &str, ip: &str) -> Result<String, CoreError> {
        let j = security::validate_jail_name(jail)?;
        let clean_ip = security::validate_ip_or_cidr(ip)?;
        let cmd = format!(
            "LC_ALL=C fail2ban-client set {} unbanip {} 2>&1",
            shell_quote(j),
            shell_quote(&clean_ip)
        );
        let (code, out) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("fail2ban unbanip failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(out)
    }

    pub async fn clamav_status(&self) -> Result<ClamAvStatusDto, CoreError> {
        let probe = "\
echo '---INSTALLED---'; \
if command -v clamscan >/dev/null 2>&1; then echo 1; else echo 0; fi; \
echo '---CLAMD---'; \
(systemctl is-active clamav-daemon 2>/dev/null || systemctl is-active clamd@scan 2>/dev/null || echo inactive); \
echo '---FRESHCLAM---'; \
(systemctl is-active clamav-freshclam 2>/dev/null || echo inactive); \
echo '---VERSION---'; \
(clamscan --version 2>/dev/null | head -n1 || true); \
echo '---DB_DATE---'; \
(stat -c '%y' /var/lib/clamav/daily.cvd /var/lib/clamav/daily.cld 2>/dev/null | head -n1 | cut -d'.' -f1 || true); \
echo '---MEM_KB---'; \
(awk '/MemTotal:/{print $2}' /proc/meminfo 2>/dev/null || echo 0); \
echo '---QUARANTINE_COUNT---'; \
(ls -1 /var/veldeck/quarantine/*.meta.json 2>/dev/null | wc -l || echo 0)";
        let out = self.exec_capture(probe).await?;
        Ok(security::parse_clamav_status_output(&out))
    }

    pub async fn clamav_install_streaming<F, Fut>(
        &self,
        mut on_chunk: F,
    ) -> Result<i32, CoreError>
    where
        F: FnMut(String) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let cmd = "\
if ! command -v clamscan >/dev/null 2>&1; then \
  if command -v apt-get >/dev/null 2>&1; then \
    DEBIAN_FRONTEND=noninteractive apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y clamav clamav-freshclam; \
  elif command -v dnf >/dev/null 2>&1 || command -v yum >/dev/null 2>&1; then \
    PKG=$(command -v dnf || command -v yum); \
    $PKG install -y epel-release 2>/dev/null || true; \
    $PKG install -y clamav clamav-update; \
  else \
    echo 'Unsupported package manager (requires apt-get, dnf, or yum).' >&2; exit 2; \
  fi; \
fi && \
mkdir -p /var/veldeck/quarantine && chmod 700 /var/veldeck/quarantine && \
systemctl stop clamav-freshclam 2>/dev/null || true && \
freshclam && \
(systemctl enable --now clamav-freshclam 2>/dev/null || true) && \
clamscan --version 2>&1";
        self.exec_streaming(cmd, 600, &mut on_chunk).await
    }

    pub async fn clamav_update_db_streaming<F, Fut>(
        &self,
        mut on_chunk: F,
    ) -> Result<i32, CoreError>
    where
        F: FnMut(String) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let cmd = "\
WAS_ACTIVE=$(systemctl is-active clamav-freshclam 2>/dev/null || true); \
if [ \"$WAS_ACTIVE\" = \"active\" ]; then systemctl stop clamav-freshclam 2>/dev/null || true; fi; \
freshclam; CODE=$?; \
if [ \"$WAS_ACTIVE\" = \"active\" ]; then systemctl start clamav-freshclam 2>/dev/null || true; fi; \
exit $CODE";
        self.exec_streaming(cmd, 300, &mut on_chunk).await
    }

    pub async fn clamav_scan_streaming<F, Fut>(
        &self,
        target_path: &str,
        mut on_chunk: F,
    ) -> Result<(i32, String), CoreError>
    where
        F: FnMut(String) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let clean_path = security::validate_scan_path(target_path)?;
        let cmd = format!(
            "LC_ALL=C clamscan -r -i --max-filesize=100M --max-scansize=250M --exclude-dir='^/(proc|sys|dev|run)' --exclude-dir='^/var/veldeck/quarantine' -- {} 2>&1",
            shell_quote(clean_path)
        );
        let mut full_output = String::new();
        let code = self
            .exec_streaming(&cmd, 1800, |chunk| {
                full_output.push_str(&chunk);
                on_chunk(chunk)
            })
            .await?;
        Ok((code, full_output))
    }

    pub async fn clamav_quarantine_file(
        &self,
        file_path: &str,
        signature: &str,
    ) -> Result<QuarantineItemDto, CoreError> {
        let clean_path = security::validate_scan_path(file_path)?;
        if clean_path == "/" || clean_path.starts_with("/var/veldeck/quarantine") {
            return Err(CoreError::Validation(
                "refusing to quarantine root or quarantine directory path".into(),
            ));
        }
        let qid = uuid::Uuid::now_v7().to_string();
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let q_path = shell_quote(clean_path);
        let size_out = self
            .exec_capture(&format!("stat -c '%s' -- {q_path} 2>/dev/null || echo 0"))
            .await?;
        let size_bytes = size_out.trim().parse::<u64>().unwrap_or(0);

        let meta_json = serde_json::to_string(&serde_json::json!({
            "id": qid,
            "original_path": clean_path,
            "signature": signature.trim(),
            "quarantined_at": now_secs,
            "size_bytes": size_bytes,
        }))
        .map_err(|e| CoreError::Upstream(e.to_string()))?;

        let bin_path = format!("/var/veldeck/quarantine/{qid}.bin");
        let meta_path = format!("/var/veldeck/quarantine/{qid}.meta.json");
        let cmd = format!(
            "mkdir -p /var/veldeck/quarantine && chmod 700 /var/veldeck/quarantine && \
             mv -- {q_path} {} && chmod 000 {} && \
             printf '%s' {} > {} && chmod 600 {}",
            shell_quote(&bin_path),
            shell_quote(&bin_path),
            shell_quote(&meta_json),
            shell_quote(&meta_path),
            shell_quote(&meta_path)
        );
        let (code, out) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("quarantine move failed (exit {code})")
            } else {
                out
            }));
        }

        Ok(QuarantineItemDto {
            id: qid,
            original_path: clean_path.to_string(),
            signature: signature.trim().to_string(),
            quarantined_at: now_secs,
            size_bytes,
        })
    }

    pub async fn clamav_list_quarantine(&self) -> Result<Vec<QuarantineItemDto>, CoreError> {
        let cmd = "for f in /var/veldeck/quarantine/*.meta.json; do [ -f \"$f\" ] && echo '---ITEM---' && cat \"$f\"; done 2>/dev/null || true";
        let out = self.exec_capture(cmd).await?;
        Ok(security::parse_quarantine_list_output(&out))
    }

    pub async fn clamav_restore_quarantine(&self, qid: &str) -> Result<String, CoreError> {
        let id = security::validate_quarantine_id(qid)?;
        let meta_path = format!("/var/veldeck/quarantine/{id}.meta.json");
        let bin_path = format!("/var/veldeck/quarantine/{id}.bin");
        let meta_raw = self
            .exec_capture(&format!("cat -- {} 2>/dev/null", shell_quote(&meta_path)))
            .await?;
        let val: serde_json::Value = serde_json::from_str(meta_raw.trim())
            .map_err(|_| CoreError::NotFound("quarantine metadata not found".into()))?;
        let orig = val
            .get("original_path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| CoreError::Upstream("corrupt quarantine metadata".into()))?;
        let clean_orig = security::validate_scan_path(orig)?;
        let parent = std::path::Path::new(clean_orig)
            .parent()
            .and_then(|p| p.to_str())
            .unwrap_or("/");
        let cmd = format!(
            "mkdir -p {} && chmod 644 {} && mv -- {} {} && rm -f -- {}",
            shell_quote(parent),
            shell_quote(&bin_path),
            shell_quote(&bin_path),
            shell_quote(clean_orig),
            shell_quote(&meta_path)
        );
        let (code, out) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("quarantine restore failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(clean_orig.to_string())
    }

    pub async fn clamav_delete_quarantine(&self, qid: &str) -> Result<(), CoreError> {
        let id = security::validate_quarantine_id(qid)?;
        let meta_path = format!("/var/veldeck/quarantine/{id}.meta.json");
        let bin_path = format!("/var/veldeck/quarantine/{id}.bin");
        let cmd = format!("rm -f -- {} {}", shell_quote(&bin_path), shell_quote(&meta_path));
        let (code, out) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("quarantine delete failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(())
    }

    pub async fn security_audit(&self, _ssh_port: u16) -> Result<SecurityAuditDto, CoreError> {
        let probe = "\
echo '---FW---'; \
if command -v ufw >/dev/null 2>&1; then echo \"ufw:$(LC_ALL=C ufw status 2>/dev/null | head -n1)\"; \
elif command -v firewall-cmd >/dev/null 2>&1; then echo \"firewalld:$(LC_ALL=C firewall-cmd --state 2>/dev/null || echo inactive)\"; \
else echo 'none:inactive'; fi; \
echo '---F2B---'; (systemctl is-active fail2ban 2>/dev/null || echo inactive); \
echo '---CLAM---'; if command -v clamscan >/dev/null 2>&1; then echo 1; else echo 0; fi; \
echo '---SSH---'; (sshd -T 2>/dev/null || grep -Ei '^(PermitRootLogin|PasswordAuthentication|PermitEmptyPasswords)' /etc/ssh/sshd_config /etc/ssh/sshd_config.d/*.conf 2>/dev/null) | grep -Ei '^(permitrootlogin|passwordauthentication|permitemptypasswords)' || true; \
echo '---PORTS---'; (LC_ALL=C ss -tulnH 2>/dev/null || LC_ALL=C ss -tuln 2>/dev/null || true); \
echo '---TMP_EXEC---'; find /tmp /dev/shm -maxdepth 2 -type f -perm /111 2>/dev/null | head -n 15; \
echo '---MINERS---'; ps -eo pid=,comm=,args= 2>/dev/null | grep -Ewi '(xmrig|kdevtmpfsi|kinsing|minerd|cpuminer|ethminer)' | grep -v grep | head -n 10 || true";
        let out = self.exec_capture(probe).await?;
        Ok(security::parse_security_audit_output(&out))
    }

    pub async fn firewall_delete_rule(
        &self,
        rule_id: &str,
        port_proto: &str,
        ssh_port: u16,
    ) -> Result<String, CoreError> {
        if is_ssh_lockout_port(port_proto, ssh_port) {
            return Err(CoreError::Validation(format!(
                "refusing to delete rule '{port_proto}' protecting SSH access"
            )));
        }
        let status = self.firewall_status().await?;
        let cmd = match status.backend.as_str() {
            "ufw" => {
                let num: u32 = rule_id
                    .trim()
                    .parse()
                    .map_err(|_| CoreError::Validation("invalid ufw rule number".into()))?;
                format!("LC_ALL=C ufw --force delete {num}")
            }
            "firewalld" => {
                let spec = port_proto.trim();
                if let Some((port_str, proto_str)) = spec.split_once('/') {
                    let port: u16 = port_str
                        .parse()
                        .map_err(|_| CoreError::Validation("invalid port number".into()))?;
                    let proto = if proto_str.eq_ignore_ascii_case("udp") {
                        "udp"
                    } else {
                        "tcp"
                    };
                    format!(
                        "LC_ALL=C firewall-cmd --permanent --remove-port={port}/{proto} && LC_ALL=C firewall-cmd --reload"
                    )
                } else {
                    let svc = validate_docker_id(spec)?;
                    let q = shell_quote(svc);
                    format!(
                        "LC_ALL=C firewall-cmd --permanent --remove-service={q} && LC_ALL=C firewall-cmd --reload"
                    )
                }
            }
            _ => {
                return Err(CoreError::Validation(
                    "neither ufw nor firewalld is available on this host".into(),
                ));
            }
        };
        let (code, out) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("firewall rule delete failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(out)
    }

    pub async fn list_cron_jobs(&self) -> Result<Vec<CronJobDto>, CoreError> {
        let raw = self.exec_capture("crontab -l 2>/dev/null || true").await?;
        Ok(parse_cron_lines(&raw))
    }

    pub async fn mutate_cron(
        &self,
        op: &str,
        index: Option<usize>,
        schedule: Option<&str>,
        command: Option<&str>,
    ) -> Result<Vec<CronJobDto>, CoreError> {
        let raw = self.exec_capture("crontab -l 2>/dev/null || true").await?;
        let updated = apply_cron_mutation(&raw, op, index, schedule, command)?;
        let (code, out) = self.exec_with_stdin("crontab -", updated.as_bytes()).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if out.is_empty() {
                format!("crontab update failed (exit {code})")
            } else {
                out
            }));
        }
        Ok(parse_cron_lines(&updated))
    }

    pub async fn disk_usage(&self, path: &str) -> Result<Vec<DiskUsageItemDto>, CoreError> {
        if path.trim().is_empty() || path.contains('\0') {
            return Err(CoreError::Validation("invalid path".into()));
        }
        let quoted = shell_quote(path);
        let cmd = format!("LC_ALL=C du -xB1 -d 1 {quoted} 2>/dev/null | sort -rn | head -n 25");
        let out = self.exec_capture(&cmd).await?;
        Ok(parse_disk_usage(&out, path))
    }

    async fn exec_with_stdin(&self, cmd: &str, stdin_bytes: &[u8]) -> Result<(i32, String), CoreError> {
        let wrapped = format!("{{ {cmd}; }} 2>&1; printf '\\n__VDK_EXIT__%d\\n' $?");
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|e| CoreError::Upstream(format!("SSH channel open failed: {e}")))?;
        channel
            .exec(true, wrapped.as_str())
            .await
            .map_err(|e| CoreError::Upstream(format!("SSH exec failed: {e}")))?;

        let mut stream = channel.into_stream();
        tokio::time::timeout(Duration::from_secs(60), async {
            stream.write_all(stdin_bytes).await?;
            stream.shutdown().await?;
            let mut buf = Vec::new();
            stream.read_to_end(&mut buf).await?;
            Ok::<Vec<u8>, std::io::Error>(buf)
        })
        .await
        .map_err(|_| CoreError::Upstream("SSH stream command timed out".into()))?
        .map_err(|e| CoreError::Upstream(format!("SSH stream failed: {e}")))
        .map(|buf| {
            let raw = String::from_utf8_lossy(&buf).into_owned();
            let marker = "\n__VDK_EXIT__";
            if let Some(pos) = raw.rfind(marker) {
                let output = raw[..pos].trim_end().to_string();
                let code = raw[pos + marker.len()..].trim().parse::<i32>().unwrap_or(1);
                (code, output)
            } else {
                (0, raw.trim_end().to_string())
            }
        })
    }

    pub async fn download_file_bytes(&self, path: &str) -> Result<Vec<u8>, CoreError> {
        if path.trim().is_empty() || path.contains('\0') {
            return Err(CoreError::Validation("invalid path".into()));
        }
        let escaped = shell_quote(path);
        let check_cmd = format!(
            "test -f {escaped} && sz=$(stat -c %s {escaped} 2>/dev/null || wc -c < {escaped}) && [ \"$sz\" -le 20971520 ] && echo \"OK\" || echo \"TOO_BIG_OR_MISSING\""
        );
        let check = self.exec_capture(&check_cmd).await?;
        if !check.trim().ends_with("OK") {
            return Err(CoreError::Validation(
                "file is missing, not a regular file, or exceeds 20 MiB download limit".into(),
            ));
        }
        let cmd = format!("base64 {escaped}");
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|e| CoreError::Upstream(format!("SSH channel open failed: {e}")))?;
        channel
            .exec(true, cmd.as_str())
            .await
            .map_err(|e| CoreError::Upstream(format!("SSH exec failed: {e}")))?;
        let mut stream = channel.into_stream();
        let mut buf = Vec::new();
        tokio::time::timeout(Duration::from_secs(60), stream.read_to_end(&mut buf))
            .await
            .map_err(|_| CoreError::Upstream("SSH download timed out".into()))?
            .map_err(|e| CoreError::Upstream(format!("SSH read failed: {e}")))?;

        let compact: Vec<u8> = buf
            .into_iter()
            .filter(|b| !b.is_ascii_whitespace())
            .collect();
        BASE64
            .decode(&compact)
            .map_err(|e| CoreError::Upstream(format!("failed decoding remote file: {e}")))
    }

    pub async fn upload_file_bytes(&self, path: &str, bytes: &[u8]) -> Result<String, CoreError> {
        if path.trim().is_empty() || path.contains('\0') {
            return Err(CoreError::Validation("invalid path".into()));
        }
        if bytes.len() > 10 * 1024 * 1024 {
            return Err(CoreError::Validation(
                "upload exceeds 10 MiB limit".into(),
            ));
        }
        let escaped = shell_quote(path);
        let cmd = format!(
            "tmp=$(mktemp \"$(dirname {escaped})/.veldeck.tmp.XXXXXX\") && base64 -d > \"$tmp\" && mv -f \"$tmp\" {escaped}"
        );
        let encoded = BASE64.encode(bytes);
        let (code, output) = self.exec_with_stdin(&cmd, encoded.as_bytes()).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if output.is_empty() {
                format!("upload failed (exit {code})")
            } else {
                output
            }));
        }
        Ok(sha256_hex(bytes))
    }

    pub async fn file_op(
        &self,
        op: &str,
        path: &str,
        target: Option<&str>,
    ) -> Result<(), CoreError> {
        if path.trim().is_empty() || path.contains('\0') {
            return Err(CoreError::Validation("invalid path".into()));
        }
        let escaped_path = shell_quote(path);
        let cmd = match op.trim() {
            "mkdir" => format!("mkdir -p -- {escaped_path}"),
            "rename" => {
                let dst = target
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && !s.contains('\0'))
                    .ok_or_else(|| CoreError::Validation("target path is required".into()))?;
                let escaped_dst = shell_quote(dst);
                format!("mv -- {escaped_path} {escaped_dst}")
            }
            "delete" => {
                let norm = path.trim();
                if matches!(norm, "/" | "." | ".." | "/*") {
                    return Err(CoreError::Validation(
                        "refusing to delete root or relative dot path".into(),
                    ));
                }
                format!("rm -rf -- {escaped_path}")
            }
            "chmod" => {
                let mode = target
                    .ok_or_else(|| CoreError::Validation("chmod mode is required".into()))?;
                let valid = validate_chmod_mode(mode)?;
                format!("chmod {valid} -- {escaped_path}")
            }
            other => {
                return Err(CoreError::Validation(format!(
                    "unsupported file op '{other}'"
                )));
            }
        };
        let (code, output) = self.exec_capture_checked(&cmd).await?;
        if code != 0 {
            return Err(CoreError::Upstream(if output.is_empty() {
                format!("file op '{op}' failed (exit {code})")
            } else {
                output
            }));
        }
        Ok(())
    }

    pub async fn list_files(&self, path: &str) -> Result<Vec<FileEntryDto>, CoreError> {
        let escaped = shell_quote(path);
        let cmd =
            format!("LC_ALL=C ls -la --time-style=+%s {escaped} 2>/dev/null || ls -la {escaped}");
        let out = self.exec_capture(&cmd).await?;
        let mut entries = Vec::new();
        for line in out.lines().skip(1) {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 7 {
                continue;
            }
            let perm = parts[0];
            let name = parts[6..].join(" ");
            if name == "." || name == ".." {
                continue;
            }
            entries.push(FileEntryDto {
                name,
                is_dir: perm.starts_with('d'),
                size: parts[4].parse().unwrap_or(0),
                modified_unix_secs: parts[5].parse().unwrap_or(0),
                mode: 0,
            });
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(entries)
    }

    pub async fn read_file(&self, path: &str) -> Result<FileReadDto, CoreError> {
        let escaped = shell_quote(path);
        let cmd = format!("base64 {escaped}");
        let b64 = self.exec_capture(&cmd).await?;
        let compact: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
        let bytes = BASE64
            .decode(compact.as_bytes())
            .map_err(|e| CoreError::Upstream(format!("failed decoding remote file: {e}")))?;
        let sha256 = sha256_hex(&bytes);
        let size = bytes.len() as u64;
        let content = String::from_utf8_lossy(&bytes).into_owned();
        Ok(FileReadDto {
            content,
            sha256,
            size,
        })
    }

    pub async fn write_file_atomic(
        &self,
        path: &str,
        content: &str,
        expected_sha256: &str,
    ) -> Result<String, CoreError> {
        if !expected_sha256.is_empty() {
            let current = self.read_file(path).await?;
            if !current.sha256.eq_ignore_ascii_case(expected_sha256.trim()) {
                return Err(CoreError::Conflict(format!(
                    "file modified externally: expected {}, actual {}",
                    expected_sha256, current.sha256
                )));
            }
        }

        let escaped = shell_quote(path);
        let encoded = BASE64.encode(content.as_bytes());
        let cmd = format!(
            "tmp=$(mktemp \"$(dirname {escaped})/.veldeck.tmp.XXXXXX\") && printf '%s' '{encoded}' | base64 -d > \"$tmp\" && mv -f \"$tmp\" {escaped}"
        );
        let _ = self.exec_capture(&cmd).await?;
        Ok(sha256_hex(content.as_bytes()))
    }

    pub async fn open_pty_channel(
        &self,
        cols: u32,
        rows: u32,
    ) -> Result<russh::Channel<client::Msg>, CoreError> {
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|e| CoreError::Upstream(format!("SSH PTY channel open failed: {e}")))?;
        channel
            .request_pty(false, "xterm-256color", cols, rows, 0, 0, &[])
            .await
            .map_err(|e| CoreError::Upstream(format!("SSH request_pty failed: {e}")))?;
        channel
            .request_shell(false)
            .await
            .map_err(|e| CoreError::Upstream(format!("SSH request_shell failed: {e}")))?;
        Ok(channel)
    }
}

fn shell_quote(input: &str) -> String {
    format!("'{}'", input.replace('\'', "'\\''"))
}

pub fn validate_systemd_unit(unit: &str) -> Result<&str, CoreError> {
    let trimmed = unit.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || trimmed.starts_with('-') {
        return Err(CoreError::Validation("invalid systemd unit name".into()));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '.' | '_' | ':' | '-'))
    {
        return Err(CoreError::Validation(
            "systemd unit name contains disallowed characters".into(),
        ));
    }
    Ok(trimmed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuStatSample {
    pub total: u64,
    pub user: u64,
    pub sys: u64,
    pub idle: u64,
    pub iowait: u64,
}

pub fn parse_proc_stat_detail(line: &str) -> Option<CpuStatSample> {
    let mut parts = line.split_whitespace();
    if parts.next()? != "cpu" {
        return None;
    }
    let vals: Vec<u64> = parts.filter_map(|p| p.parse::<u64>().ok()).collect();
    if vals.len() < 4 {
        return None;
    }
    let total: u64 = vals.iter().sum();
    let user = vals[0].saturating_add(vals[1]);
    let sys = vals[2]
        .saturating_add(*vals.get(5).unwrap_or(&0))
        .saturating_add(*vals.get(6).unwrap_or(&0))
        .saturating_add(*vals.get(7).unwrap_or(&0));
    let idle = vals[3];
    let iowait = *vals.get(4).unwrap_or(&0);
    Some(CpuStatSample {
        total,
        user,
        sys,
        idle,
        iowait,
    })
}

pub fn compute_cpu_breakdown(prev: CpuStatSample, curr: CpuStatSample) -> (f32, f32, f32, f32) {
    let total_delta = curr.total.saturating_sub(prev.total);
    if total_delta == 0 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let idle_only_delta = curr.idle.saturating_sub(prev.idle);
    let iowait_delta = curr.iowait.saturating_sub(prev.iowait);
    let idle_total = idle_only_delta.saturating_add(iowait_delta).min(total_delta);
    let busy_delta = total_delta - idle_total;
    let user_delta = curr.user.saturating_sub(prev.user).min(total_delta);
    let sys_delta = curr.sys.saturating_sub(prev.sys).min(total_delta);
    let denom = total_delta as f64;
    let busy_pct = ((busy_delta as f64 / denom) * 100.0).clamp(0.0, 100.0) as f32;
    let user_pct = ((user_delta as f64 / denom) * 100.0).clamp(0.0, 100.0) as f32;
    let sys_pct = ((sys_delta as f64 / denom) * 100.0).clamp(0.0, 100.0) as f32;
    let iowait_pct = ((iowait_delta as f64 / denom) * 100.0).clamp(0.0, 100.0) as f32;
    (busy_pct, user_pct, sys_pct, iowait_pct)
}

pub fn parse_proc_stat_cpu(line: &str) -> Option<(u64, u64)> {
    let s = parse_proc_stat_detail(line)?;
    Some((s.total, s.idle.saturating_add(s.iowait)))
}

pub fn compute_cpu_percent(prev: (u64, u64), curr: (u64, u64)) -> f32 {
    let total_delta = curr.0.saturating_sub(prev.0);
    if total_delta == 0 {
        return 0.0;
    }
    let idle_delta = curr.1.saturating_sub(prev.1).min(total_delta);
    let busy = total_delta - idle_delta;
    ((busy as f64 / total_delta as f64) * 100.0).clamp(0.0, 100.0) as f32
}

fn is_whole_physical_disk(dev: &str) -> bool {
    if dev.starts_with("nvme") {
        // Whole disk looks like `nvme0n1`; partitions look like `nvme0n1p1`.
        return dev.contains('n') && !dev.rsplit_once('n').is_some_and(|(_, tail)| tail.contains('p'));
    }
    if dev.starts_with("mmcblk") {
        // Whole disk looks like `mmcblk0`; partitions look like `mmcblk0p1`.
        return !dev.contains('p');
    }
    for prefix in ["xvd", "vd", "sd", "hd"] {
        if let Some(rest) = dev.strip_prefix(prefix) {
            return !rest.is_empty() && rest.chars().all(|c| c.is_ascii_lowercase());
        }
    }
    false
}

pub fn parse_proc_diskstats(section: &str) -> (u64, u64) {
    let mut phys_read = 0u64;
    let mut phys_write = 0u64;
    let mut phys_count = 0usize;
    let mut logical_read = 0u64;
    let mut logical_write = 0u64;

    for line in section.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 10 {
            continue;
        }
        let dev = cols[2];
        if dev.starts_with("loop")
            || dev.starts_with("ram")
            || dev.starts_with("sr")
            || dev.starts_with("fd")
            || dev.starts_with("zram")
        {
            continue;
        }
        let read_bytes = cols[5].parse::<u64>().unwrap_or(0).saturating_mul(512);
        let write_bytes = cols[9].parse::<u64>().unwrap_or(0).saturating_mul(512);
        if is_whole_physical_disk(dev) {
            phys_count += 1;
            phys_read = phys_read.saturating_add(read_bytes);
            phys_write = phys_write.saturating_add(write_bytes);
        } else if dev.starts_with("dm-") || dev.starts_with("md") {
            logical_read = logical_read.saturating_add(read_bytes);
            logical_write = logical_write.saturating_add(write_bytes);
        }
    }

    if phys_count > 0 {
        (phys_read, phys_write)
    } else {
        (logical_read, logical_write)
    }
}

pub fn parse_proc_net_dev(section: &str) -> (u64, u64) {
    let mut rx_total = 0u64;
    let mut tx_total = 0u64;
    for line in section.lines() {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        if iface.trim() == "lo" {
            continue;
        }
        let cols: Vec<&str> = rest.split_whitespace().collect();
        if cols.len() >= 9 {
            rx_total = rx_total.saturating_add(cols[0].parse::<u64>().unwrap_or(0));
            tx_total = tx_total.saturating_add(cols[8].parse::<u64>().unwrap_or(0));
        }
    }
    (rx_total, tx_total)
}

fn parse_ssh_metrics_output(
    out: &str,
    prev_cpu: Option<CpuStatSample>,
) -> (HostMetricsDto, Option<CpuStatSample>) {
    let timestamp_unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);

    let mut stat1: Option<CpuStatSample> = prev_cpu;
    let mut stat2: Option<CpuStatSample> = None;
    let mut net_section = String::new();
    let mut diskstats_section = String::new();
    let mut mem_total = 0u64;
    let mut mem_free = 0u64;
    let mut mem_avail = 0u64;
    let mut mem_buffers = 0u64;
    let mut mem_cached = 0u64;
    let mut mem_sreclaimable = 0u64;
    let mut swap_total = 0u64;
    let mut swap_free = 0u64;
    let mut load = (0.0, 0.0, 0.0);
    let mut uptime_secs = 0u64;
    let mut disks = Vec::new();
    let mut inodes: HashMap<String, (u64, u64)> = HashMap::new();
    let mut tcp_established = 0u32;

    let mut section = "MEM";
    for line in out.lines() {
        match line.trim() {
            "---STAT1---" => {
                section = "STAT1";
                continue;
            }
            "---STAT2---" => {
                section = "STAT2";
                continue;
            }
            "---NET---" => {
                section = "NET";
                continue;
            }
            "---MEM---" => {
                section = "MEM";
                continue;
            }
            "---LOAD---" => {
                section = "LOAD";
                continue;
            }
            "---UP---" => {
                section = "UP";
                continue;
            }
            "---DF---" => {
                section = "DF";
                continue;
            }
            "---DFI---" => {
                section = "DFI";
                continue;
            }
            "---DISKIO---" => {
                section = "DISKIO";
                continue;
            }
            "---TCP---" => {
                section = "TCP";
                continue;
            }
            _ => {}
        }

        match section {
            "STAT1" => {
                if stat1.is_none() {
                    stat1 = parse_proc_stat_detail(line);
                }
            }
            "STAT2" => {
                if stat2.is_none() {
                    stat2 = parse_proc_stat_detail(line);
                }
            }
            "NET" => {
                net_section.push_str(line);
                net_section.push('\n');
            }
            "MEM" => {
                let mut parts = line.split_whitespace();
                let (Some(k), Some(v)) = (parts.next(), parts.next()) else {
                    continue;
                };
                let bytes = v.parse::<u64>().unwrap_or(0).saturating_mul(1024);
                match k {
                    "MemTotal:" => mem_total = bytes,
                    "MemFree:" => mem_free = bytes,
                    "MemAvailable:" => mem_avail = bytes,
                    "Buffers:" => mem_buffers = bytes,
                    "Cached:" => mem_cached = bytes,
                    "SReclaimable:" => mem_sreclaimable = bytes,
                    "SwapTotal:" => swap_total = bytes,
                    "SwapFree:" => swap_free = bytes,
                    _ => {}
                }
            }
            "LOAD" => {
                let mut p = line.split_whitespace();
                load.0 = p.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                load.1 = p.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                load.2 = p.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
            }
            "UP" => {
                if let Some(secs) = line
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<f64>().ok())
                {
                    uptime_secs = secs.max(0.0) as u64;
                }
            }
            "DF" => {
                let p: Vec<&str> = line.split_whitespace().collect();
                if p.len() >= 6 && p[0].starts_with("/dev/") {
                    let total_bytes = p[1].parse::<u64>().unwrap_or(0);
                    let used_bytes = p[2].parse::<u64>().unwrap_or(0);
                    if total_bytes > 0 {
                        disks.push(DiskMetricsDto {
                            mount_point: p[5].to_string(),
                            used_bytes,
                            total_bytes,
                            inode_used: 0,
                            inode_total: 0,
                            inode_used_percent: 0.0,
                        });
                    }
                }
            }
            "DFI" => {
                let p: Vec<&str> = line.split_whitespace().collect();
                if p.len() >= 6 && p[0].starts_with("/dev/") {
                    let inode_total = p[1].parse::<u64>().unwrap_or(0);
                    let inode_used = p[2].parse::<u64>().unwrap_or(0);
                    if inode_total > 0 {
                        inodes.insert(p[5].to_string(), (inode_used, inode_total));
                    }
                }
            }
            "DISKIO" => {
                diskstats_section.push_str(line);
                diskstats_section.push('\n');
            }
            "TCP" => {
                if let Ok(cnt) = line.trim().parse::<u32>() {
                    tcp_established = tcp_established.saturating_add(cnt);
                }
            }
            _ => {}
        }
    }

    for disk in &mut disks {
        if let Some(&(used, total)) = inodes.get(&disk.mount_point) {
            disk.inode_used = used;
            disk.inode_total = total;
            disk.inode_used_percent = if total > 0 {
                ((used as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
            } else {
                0.0
            };
        }
    }

    let (cpu_usage_percent, cpu_user_percent, cpu_sys_percent, cpu_iowait_percent) =
        match (stat1, stat2) {
            (Some(p), Some(c)) => compute_cpu_breakdown(p, c),
            _ => (0.0, 0.0, 0.0, 0.0),
        };
    let (net_rx_bytes, net_tx_bytes) = parse_proc_net_dev(&net_section);
    let (disk_read_bytes, disk_write_bytes) = parse_proc_diskstats(&diskstats_section);
    let memory_cached_bytes = mem_buffers
        .saturating_add(mem_cached)
        .saturating_add(mem_sreclaimable);
    let memory_available_bytes = if mem_avail > 0 {
        mem_avail
    } else {
        mem_free.saturating_add(memory_cached_bytes).min(mem_total)
    };
    let memory_used_bytes = mem_total.saturating_sub(memory_available_bytes);

    let dto = HostMetricsDto {
        timestamp_unix_ms,
        cpu_usage_percent,
        cpu_user_percent,
        cpu_sys_percent,
        cpu_iowait_percent,
        memory_used_bytes,
        memory_total_bytes: mem_total,
        memory_available_bytes,
        memory_cached_bytes,
        swap_used_bytes: swap_total.saturating_sub(swap_free),
        swap_total_bytes: swap_total,
        load_avg_1m: load.0,
        load_avg_5m: load.1,
        load_avg_15m: load.2,
        uptime_secs,
        net_rx_bytes,
        net_tx_bytes,
        disk_read_bytes,
        disk_write_bytes,
        tcp_established,
        disks,
    };
    (dto, stat2.or(prev_cpu))
}

fn parse_system_info_output(out: &str) -> HostSystemInfoDto {
    let mut hostname = String::new();
    let mut os_name = String::new();
    let mut kernel = String::new();
    let mut arch = String::new();
    let mut cpu_cores = 1u32;
    let mut cpu_model = String::new();
    let mut primary_ip = String::new();

    let mut section = "";
    for line in out.lines() {
        let trimmed = line.trim();
        match trimmed {
            "---HOSTNAME---" => {
                section = "HOSTNAME";
                continue;
            }
            "---OS---" => {
                section = "OS";
                continue;
            }
            "---KERNEL---" => {
                section = "KERNEL";
                continue;
            }
            "---ARCH---" => {
                section = "ARCH";
                continue;
            }
            "---CORES---" => {
                section = "CORES";
                continue;
            }
            "---CPUMODEL---" => {
                section = "CPUMODEL";
                continue;
            }
            "---IP---" => {
                section = "IP";
                continue;
            }
            _ => {}
        }

        match section {
            "HOSTNAME" if hostname.is_empty() && !trimmed.is_empty() => {
                hostname = trimmed.to_string();
            }
            "OS" => {
                if let Some(rest) = trimmed.strip_prefix("PRETTY_NAME=") {
                    os_name = rest.trim_matches('"').to_string();
                } else if os_name.is_empty() && let Some(rest) = trimmed.strip_prefix("NAME=") {
                    os_name = rest.trim_matches('"').to_string();
                }
            }
            "KERNEL" if kernel.is_empty() && !trimmed.is_empty() => {
                kernel = trimmed.to_string();
            }
            "ARCH" if arch.is_empty() && !trimmed.is_empty() => {
                arch = trimmed.to_string();
            }
            "CORES" if !trimmed.is_empty() => {
                if let Ok(n) = trimmed.parse::<u32>() {
                    cpu_cores = n.max(1);
                }
            }
            "CPUMODEL" if cpu_model.is_empty() && !trimmed.is_empty() => {
                if let Some((_, val)) = trimmed.split_once(':') {
                    cpu_model = val.trim().to_string();
                }
            }
            "IP" if primary_ip.is_empty() && !trimmed.is_empty() => {
                primary_ip = trimmed.to_string();
            }
            _ => {}
        }
    }

    HostSystemInfoDto {
        hostname: if hostname.is_empty() {
            "unknown".into()
        } else {
            hostname
        },
        os_name: if os_name.is_empty() {
            "Linux".into()
        } else {
            os_name
        },
        kernel,
        arch,
        cpu_model,
        cpu_cores,
        primary_ip,
    }
}

pub fn parse_ps_processes(raw: &str) -> Vec<ProcessInfoDto> {
    let mut items = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut rest = trimmed;
        let mut cols = Vec::with_capacity(6);
        let mut ok = true;
        for _ in 0..6 {
            rest = rest.trim_start();
            let Some(idx) = rest.find(char::is_whitespace) else {
                ok = false;
                break;
            };
            cols.push(&rest[..idx]);
            rest = &rest[idx..];
        }
        if !ok {
            continue;
        }
        let command = rest.trim_start();
        let Ok(pid) = cols[0].parse::<u32>() else {
            continue;
        };
        let cpu_percent = cols[2].parse::<f32>().unwrap_or(0.0);
        let mem_percent = cols[3].parse::<f32>().unwrap_or(0.0);
        let rss_kib = cols[4].parse::<u64>().unwrap_or(0);
        items.push(ProcessInfoDto {
            pid,
            user: cols[1].to_string(),
            cpu_percent,
            mem_percent,
            rss_bytes: rss_kib.saturating_mul(1024),
            state: cols[5].to_string(),
            command: command.to_string(),
        });
    }
    items
}

pub fn parse_systemd_units(raw: &str) -> Vec<SystemdUnitDto> {
    let mut items = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("UNIT ") {
            continue;
        }
        let mut rest = trimmed;
        let mut cols = Vec::with_capacity(4);
        let mut ok = true;
        for _ in 0..4 {
            rest = rest.trim_start();
            if let Some(idx) = rest.find(char::is_whitespace) {
                cols.push(&rest[..idx]);
                rest = &rest[idx..];
            } else {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        let name = cols[0].trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
        if name.is_empty() || !name.contains('.') {
            continue;
        }
        items.push(SystemdUnitDto {
            name: name.to_string(),
            load_state: cols[1].to_string(),
            active_state: cols[2].to_string(),
            sub_state: cols[3].to_string(),
            description: rest.trim_start().to_string(),
        });
    }
    items
}

pub fn parse_ss_ports(raw: &str) -> Vec<ListeningPortDto> {
    let mut items = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("Netid") || trimmed.starts_with("State") {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() < 5 {
            continue;
        }
        let proto = cols[0].to_ascii_lowercase();
        if !proto.starts_with("tcp") && !proto.starts_with("udp") {
            continue;
        }
        let state = cols[1];
        if proto.starts_with("tcp") && !state.eq_ignore_ascii_case("LISTEN") {
            continue;
        }
        let local = cols[4];
        let Some((addr_part, port_str)) = local.rsplit_once(':') else {
            continue;
        };
        let Ok(port) = port_str.parse::<u16>() else {
            continue;
        };
        let local_addr = addr_part
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string();

        let users_col = cols.get(6).copied().unwrap_or("");
        let (process, pid) = parse_ss_users(users_col);
        items.push(ListeningPortDto {
            proto,
            local_addr,
            port,
            process,
            pid,
        });
    }
    items.sort_by_key(|p| (p.port, p.proto.clone(), p.local_addr.clone()));
    items
}

fn parse_ss_users(field: &str) -> (String, Option<u32>) {
    let process = if let Some(start) = field.find("((\"") {
        let rest = &field[start + 3..];
        rest.split('"').next().unwrap_or("").to_string()
    } else {
        String::new()
    };
    let pid = if let Some(idx) = field.find("pid=") {
        let rest = &field[idx + 4..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        digits.parse::<u32>().ok()
    } else {
        None
    };
    (process, pid)
}

pub fn decode_base64_payload(input: &str) -> Result<Vec<u8>, CoreError> {
    let compact: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    BASE64
        .decode(compact.as_bytes())
        .map_err(|e| CoreError::Validation(format!("invalid base64 payload: {e}")))
}

pub fn validate_docker_id(id: &str) -> Result<&str, CoreError> {
    let trimmed = id.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || trimmed.starts_with('-') {
        return Err(CoreError::Validation("invalid container id or name".into()));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
    {
        return Err(CoreError::Validation(
            "container id contains disallowed characters".into(),
        ));
    }
    Ok(trimmed)
}

pub fn validate_image_ref(id: &str) -> Result<&str, CoreError> {
    let trimmed = id.trim();
    if trimmed.is_empty() || trimmed.len() > 256 || trimmed.starts_with('-') {
        return Err(CoreError::Validation("invalid image id or reference".into()));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | ':' | '/' | '@'))
    {
        return Err(CoreError::Validation(
            "image reference contains disallowed characters".into(),
        ));
    }
    Ok(trimmed)
}

fn validate_abs_or_rel_path(path: &str) -> Result<&str, CoreError> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err(CoreError::Validation("invalid path".into()));
    }
    Ok(trimmed)
}

fn short_docker_image_id(raw: &str) -> String {
    let trimmed = raw.trim();
    let hex = trimmed.strip_prefix("sha256:").unwrap_or(trimmed);
    hex.chars().take(12).collect()
}

pub fn parse_docker_size_bytes(raw: &str) -> u64 {
    let s = raw.trim();
    if s.is_empty() {
        return 0;
    }
    let split_idx = s
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(s.len());
    let num: f64 = s[..split_idx].trim().parse().unwrap_or(0.0);
    let unit = s[split_idx..].trim().to_ascii_lowercase();
    let mult: f64 = match unit.as_str() {
        "" | "b" => 1.0,
        "k" | "kb" => 1_000.0,
        "kib" => 1_024.0,
        "m" | "mb" => 1_000_000.0,
        "mib" => 1_048_576.0,
        "g" | "gb" => 1_000_000_000.0,
        "gib" => 1_073_741_824.0,
        "t" | "tb" => 1_000_000_000_000.0,
        "tib" => 1_099_511_627_776.0,
        _ => 1.0,
    };
    if !num.is_finite() || num <= 0.0 {
        0
    } else {
        (num * mult) as u64
    }
}

pub fn parse_docker_images_listing(raw: &str) -> Vec<DockerImageDto> {
    let mut used_refs: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut images_buf = String::new();
    let mut section = "images";

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed == "---USED---" {
            section = "used";
            continue;
        }
        if trimmed == "---IMAGES---" {
            section = "images";
            continue;
        }
        if section == "used" {
            if !trimmed.is_empty() {
                used_refs.insert(trimmed.to_string());
                if let Some(hex) = trimmed.strip_prefix("sha256:") {
                    used_refs.insert(hex.to_string());
                    used_refs.insert(hex.chars().take(12).collect());
                } else if trimmed.len() >= 12 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
                    used_refs.insert(trimmed.chars().take(12).collect());
                }
            }
        } else {
            images_buf.push_str(line);
            images_buf.push('\n');
        }
    }

    parse_docker_images_with_used(&images_buf, &used_refs)
}

pub fn parse_docker_images(raw: &str) -> Vec<DockerImageDto> {
    let empty = std::collections::HashSet::new();
    parse_docker_images_with_used(raw, &empty)
}

fn parse_docker_images_with_used(
    raw: &str,
    used_refs: &std::collections::HashSet<String>,
) -> Vec<DockerImageDto> {
    let mut items = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 4 {
            continue;
        }
        let raw_id = cols[0].trim();
        let short_id = short_docker_image_id(raw_id);
        let repository = cols[1].trim().to_string();
        let tag = cols[2].trim().to_string();
        let size = cols[3].trim().to_string();
        let size_bytes = parse_docker_size_bytes(&size);
        let created_since = cols.get(4).copied().unwrap_or("").trim().to_string();
        let dangling = repository == "<none>" || tag == "<none>";

        let ref_pair = if repository != "<none>" && tag != "<none>" {
            Some(format!("{repository}:{tag}"))
        } else {
            None
        };
        let in_use = used_refs.contains(raw_id)
            || used_refs.contains(raw_id.strip_prefix("sha256:").unwrap_or(raw_id))
            || (!short_id.is_empty() && used_refs.contains(&short_id))
            || ref_pair.as_ref().is_some_and(|r| used_refs.contains(r))
            || (tag == "latest" && repository != "<none>" && used_refs.contains(&repository));

        items.push(DockerImageDto {
            id: short_id,
            repository,
            tag,
            size,
            size_bytes,
            created_since,
            in_use,
            dangling,
        });
    }
    items
}

pub fn build_docker_run_command(input: &CreateDockerContainerInput) -> Result<String, CoreError> {
    let image = validate_image_ref(&input.image)?;
    let mut parts = vec!["docker".to_string(), "run".to_string(), "-d".to_string()];

    let name = input.name.trim();
    if !name.is_empty() {
        let valid_name = validate_docker_id(name)?;
        parts.push("--name".to_string());
        parts.push(shell_quote(valid_name));
    }

    if let Some(rp) = input.restart_policy.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let valid_rp = match rp {
            "no" | "always" | "unless-stopped" | "on-failure" => true,
            _ if rp.starts_with("on-failure:") => rp["on-failure:".len()..].chars().all(|c| c.is_ascii_digit()),
            _ => false,
        };
        if !valid_rp {
            return Err(CoreError::Validation(format!("invalid restart policy '{rp}'")));
        }
        parts.push("--restart".to_string());
        parts.push(shell_quote(rp));
    }

    if let Some(net) = input.network.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let valid_net = validate_docker_id(net)?;
        parts.push("--network".to_string());
        parts.push(shell_quote(valid_net));
    }

    if let Some(mem_mb) = input.memory_mb {
        if mem_mb == 0 || mem_mb > 1_048_576 {
            return Err(CoreError::Validation("memory_mb must be 1..=1048576".into()));
        }
        parts.push("--memory".to_string());
        parts.push(format!("{mem_mb}m"));
    }

    if let Some(cpus) = input.cpus {
        if !cpus.is_finite() || cpus <= 0.0 || cpus > 1024.0 {
            return Err(CoreError::Validation("cpus must be 0 < cpus <= 1024".into()));
        }
        parts.push("--cpus".to_string());
        parts.push(format!("{cpus:.2}"));
    }

    for p in &input.ports {
        let p = p.trim();
        if p.is_empty() {
            continue;
        }
        if !p.contains(':')
            || !p
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-' | '/'))
        {
            return Err(CoreError::Validation(format!("invalid port mapping '{p}'")));
        }
        parts.push("-p".to_string());
        parts.push(shell_quote(p));
    }

    for v in &input.volumes {
        let v = v.trim();
        if v.is_empty() {
            continue;
        }
        if !v.contains(':') || v.contains('\0') || v.contains('\n') || v.contains('\r') {
            return Err(CoreError::Validation(format!("invalid volume mapping '{v}'")));
        }
        parts.push("-v".to_string());
        parts.push(shell_quote(v));
    }

    for e in &input.env {
        let e = e.trim();
        if e.is_empty() {
            continue;
        }
        if !e.contains('=') || e.contains('\0') || e.contains('\n') || e.contains('\r') {
            return Err(CoreError::Validation(format!("invalid env entry '{e}'")));
        }
        parts.push("-e".to_string());
        parts.push(shell_quote(e));
    }

    parts.push(shell_quote(image));

    if let Some(cmd) = input.cmd.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if cmd.contains('\0') || cmd.contains('\n') || cmd.contains('\r') {
            return Err(CoreError::Validation("invalid container cmd".into()));
        }
        for tok in cmd.split_whitespace() {
            parts.push(shell_quote(tok));
        }
    }

    Ok(parts.join(" "))
}

pub fn parse_docker_inspect_json(raw: &str) -> Result<DockerContainerDetailDto, CoreError> {
    let val: serde_json::Value = serde_json::from_str(raw.trim())
        .map_err(|e| CoreError::Upstream(format!("failed parsing docker inspect JSON: {e}")))?;
    let obj = val
        .as_array()
        .and_then(|arr| arr.first())
        .unwrap_or(&val);

    let full_id = obj.get("Id").and_then(|v| v.as_str()).unwrap_or("");
    let id = short_docker_image_id(full_id);
    let name = obj
        .get("Name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim_start_matches('/')
        .to_string();
    let image = obj
        .pointer("/Config/Image")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let state_obj = obj.get("State");
    let state = state_obj
        .and_then(|s| s.get("Status"))
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();
    let status = state_obj
        .and_then(|s| s.get("Error"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| state.clone());
    let created = obj.get("Created").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let started_at = state_obj
        .and_then(|s| s.get("StartedAt"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let restart_policy = obj
        .pointer("/HostConfig/RestartPolicy/Name")
        .and_then(|v| v.as_str())
        .unwrap_or("no")
        .to_string();
    let restart_count = obj.get("RestartCount").and_then(|v| v.as_i64()).unwrap_or(0);

    let to_str_vec = |v: Option<&serde_json::Value>| -> Vec<String> {
        v.and_then(|a| a.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(ToString::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };

    let cmd = to_str_vec(obj.pointer("/Config/Cmd"));
    let entrypoint = to_str_vec(obj.pointer("/Config/Entrypoint"));
    let working_dir = obj
        .pointer("/Config/WorkingDir")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let env = to_str_vec(obj.pointer("/Config/Env"));

    let mut ports = Vec::new();
    if let Some(port_map) = obj.pointer("/NetworkSettings/Ports").and_then(|v| v.as_object()) {
        for (cport, bindings) in port_map {
            if let Some(arr) = bindings.as_array() {
                for b in arr {
                    let hip = b.get("HostIp").and_then(|v| v.as_str()).unwrap_or("0.0.0.0");
                    let hport = b.get("HostPort").and_then(|v| v.as_str()).unwrap_or("");
                    if !hport.is_empty() {
                        ports.push(format!("{hip}:{hport}->{cport}"));
                    }
                }
            } else {
                ports.push(cport.clone());
            }
        }
    }
    ports.sort();

    let mounts = obj
        .get("Mounts")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|m| DockerMountDto {
                    mount_type: m.get("Type").and_then(|v| v.as_str()).unwrap_or("bind").to_string(),
                    source: m.get("Source").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    destination: m.get("Destination").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    mode: m.get("Mode").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    rw: m.get("RW").and_then(|v| v.as_bool()).unwrap_or(true),
                })
                .collect()
        })
        .unwrap_or_default();

    let mut networks = Vec::new();
    if let Some(net_map) = obj.pointer("/NetworkSettings/Networks").and_then(|v| v.as_object()) {
        for (net_name, info) in net_map {
            networks.push(DockerContainerNetDto {
                name: net_name.clone(),
                ip_address: info.get("IPAddress").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                gateway: info.get("Gateway").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                mac_address: info.get("MacAddress").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            });
        }
    }
    networks.sort_by(|a, b| a.name.cmp(&b.name));

    let mut labels = Vec::new();
    if let Some(lbl_map) = obj.pointer("/Config/Labels").and_then(|v| v.as_object()) {
        for (k, v) in lbl_map {
            labels.push((k.clone(), v.as_str().unwrap_or("").to_string()));
        }
    }
    labels.sort_by(|a, b| a.0.cmp(&b.0));

    Ok(DockerContainerDetailDto {
        id,
        name,
        image,
        state,
        status,
        created,
        started_at,
        restart_policy,
        restart_count,
        cmd,
        entrypoint,
        working_dir,
        env,
        ports,
        mounts,
        networks,
        labels,
    })
}

pub fn parse_docker_networks_json(raw: &str) -> Result<Vec<DockerNetworkDto>, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let val: serde_json::Value = serde_json::from_str(trimmed)
        .map_err(|e| CoreError::Upstream(format!("failed parsing docker networks JSON: {e}")))?;
    let arr = val.as_array().cloned().unwrap_or_default();
    let mut items = Vec::with_capacity(arr.len());
    for net in arr {
        let id = short_docker_image_id(net.get("Id").and_then(|v| v.as_str()).unwrap_or(""));
        let name = net.get("Name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let driver = net.get("Driver").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let scope = net.get("Scope").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let internal = net.get("Internal").and_then(|v| v.as_bool()).unwrap_or(false);
        let cfg0 = net.pointer("/IPAM/Config/0");
        let subnet = cfg0
            .and_then(|c| c.get("Subnet"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let gateway = cfg0
            .and_then(|c| c.get("Gateway"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let containers = net
            .get("Containers")
            .and_then(|v| v.as_object())
            .map(|m| m.len())
            .unwrap_or(0);
        items.push(DockerNetworkDto {
            id,
            name,
            driver,
            scope,
            subnet,
            gateway,
            internal,
            containers,
        });
    }
    items.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(items)
}

pub fn parse_docker_volumes_json(raw: &str) -> Result<Vec<DockerVolumeDto>, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let val: serde_json::Value = serde_json::from_str(trimmed)
        .map_err(|e| CoreError::Upstream(format!("failed parsing docker volumes JSON: {e}")))?;
    let arr = val.as_array().cloned().unwrap_or_default();
    let mut items = Vec::with_capacity(arr.len());
    for vol in arr {
        items.push(DockerVolumeDto {
            name: vol.get("Name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            driver: vol.get("Driver").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            mountpoint: vol.get("Mountpoint").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            created_at: vol.get("CreatedAt").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            scope: vol.get("Scope").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        });
    }
    items.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(items)
}

pub fn parse_docker_daemon_config(exists: bool, raw_json: &str) -> DockerDaemonConfigDto {
    let parsed: serde_json::Value = serde_json::from_str(raw_json).unwrap_or_else(|_| serde_json::json!({}));
    let registry_mirrors = parsed
        .get("registry-mirrors")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default();
    let log_driver = parsed
        .get("log-driver")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let log_max_size = parsed
        .pointer("/log-opts/max-size")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let log_max_file = parsed
        .pointer("/log-opts/max-file")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    DockerDaemonConfigDto {
        path: "/etc/docker/daemon.json".to_string(),
        exists,
        raw_json: raw_json.to_string(),
        sha256: if exists { sha256_hex(raw_json.as_bytes()) } else { String::new() },
        registry_mirrors,
        log_driver,
        log_max_size,
        log_max_file,
    }
}

pub fn parse_compose_ls(raw: &str) -> Vec<ComposeProjectDto> {
    let mut items = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 2 {
            continue;
        }
        let name = cols[0].trim().to_string();
        let first_file = cols[1].split(',').next().unwrap_or("").trim().to_string();
        if name.is_empty() || first_file.is_empty() {
            continue;
        }
        let project_dir = first_file
            .rsplit_once('/')
            .map(|(dir, _)| if dir.is_empty() { "/" } else { dir })
            .unwrap_or(".")
            .to_string();
        items.push(ComposeProjectDto {
            name,
            project_dir,
            compose_file: first_file,
            has_git: false,
        });
    }
    items
}

pub fn parse_ufw_status(raw: &str) -> FirewallStatusDto {
    let mut active = false;
    let mut rules = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Status:") {
            active = rest.trim().eq_ignore_ascii_case("active");
            continue;
        }
        if !trimmed.starts_with('[') {
            continue;
        }
        let Some(close_idx) = trimmed.find(']') else {
            continue;
        };
        let id = trimmed[1..close_idx].trim().to_string();
        let remainder = trimmed[close_idx + 1..].trim();
        let (port_proto, action, source) = split_ufw_columns(remainder);
        rules.push(FirewallRuleDto {
            id,
            port_proto,
            action,
            source,
            raw: trimmed.to_string(),
        });
    }
    FirewallStatusDto {
        backend: "ufw".into(),
        active,
        rules,
        docker_exposed_ports: Vec::new(),
    }
}

fn split_ufw_columns(remainder: &str) -> (String, String, String) {
    for action_kw in [
        "ALLOW IN",
        "DENY IN",
        "REJECT IN",
        "LIMIT IN",
        "ALLOW OUT",
        "DENY OUT",
        "ALLOW",
        "DENY",
        "REJECT",
        "LIMIT",
    ] {
        if let Some(idx) = remainder.find(action_kw) {
            let port_proto = remainder[..idx].trim().to_string();
            let source = remainder[idx + action_kw.len()..].trim().to_string();
            return (port_proto, action_kw.to_string(), source);
        }
    }
    (remainder.to_string(), String::new(), String::new())
}

pub fn parse_firewalld_status(raw: &str) -> FirewallStatusDto {
    let mut active = false;
    let mut rules = Vec::new();
    let mut section = "";
    for line in raw.lines() {
        let trimmed = line.trim();
        match trimmed {
            "---FIREWALLD---" => {
                section = "STATE";
                continue;
            }
            "---PORTS---" => {
                section = "PORTS";
                continue;
            }
            "---SERVICES---" => {
                section = "SERVICES";
                continue;
            }
            _ => {}
        }
        match section {
            "STATE" => {
                if trimmed.eq_ignore_ascii_case("running") {
                    active = true;
                }
            }
            "PORTS" => {
                for tok in trimmed.split_whitespace() {
                    rules.push(FirewallRuleDto {
                        id: tok.to_string(),
                        port_proto: tok.to_string(),
                        action: "ALLOW IN".into(),
                        source: "public".into(),
                        raw: tok.to_string(),
                    });
                }
            }
            "SERVICES" => {
                for tok in trimmed.split_whitespace() {
                    rules.push(FirewallRuleDto {
                        id: tok.to_string(),
                        port_proto: tok.to_string(),
                        action: "ALLOW SERVICE".into(),
                        source: "public".into(),
                        raw: tok.to_string(),
                    });
                }
            }
            _ => {}
        }
    }
    FirewallStatusDto {
        backend: "firewalld".into(),
        active,
        rules,
        docker_exposed_ports: Vec::new(),
    }
}

pub fn is_ssh_lockout_port(port_spec: &str, ssh_port: u16) -> bool {
    let first_tok = port_spec
        .split_whitespace()
        .next()
        .unwrap_or("")
        .split('/')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if first_tok == "ssh" || first_tok == "openssh" {
        return true;
    }
    if let Ok(p) = first_tok.parse::<u16>() {
        return p == 22 || p == ssh_port;
    }
    if let Some((a, b)) = first_tok.split_once(':')
        && let (Ok(start), Ok(end)) = (a.parse::<u16>(), b.parse::<u16>())
    {
        return (start..=end).contains(&22) || (start..=end).contains(&ssh_port);
    }
    false
}

const DISABLED_CRON_PREFIX: &str = "#VELDECK_DISABLED# ";

pub fn validate_cron_schedule(sched: &str) -> Result<&str, CoreError> {
    let trimmed = sched.trim();
    if trimmed.is_empty() || trimmed.contains('\n') || trimmed.contains('\r') || trimmed.contains('\0') {
        return Err(CoreError::Validation("invalid cron schedule".into()));
    }
    if matches!(
        trimmed,
        "@reboot" | "@yearly" | "@annually" | "@monthly" | "@weekly" | "@daily" | "@midnight" | "@hourly"
    ) {
        return Ok(trimmed);
    }
    if trimmed.split_whitespace().count() != 5 {
        return Err(CoreError::Validation(
            "cron schedule must have 5 fields (e.g. '*/5 * * * *') or a preset like '@daily'".into(),
        ));
    }
    Ok(trimmed)
}

fn split_cron_entry(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('@') {
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let sched = parts.next()?.trim();
        let cmd = parts.next()?.trim();
        if cmd.is_empty() {
            return None;
        }
        return Some((sched.to_string(), cmd.to_string()));
    }
    let mut rest = trimmed;
    let mut fields = Vec::with_capacity(5);
    for _ in 0..5 {
        rest = rest.trim_start();
        let idx = rest.find(char::is_whitespace)?;
        fields.push(&rest[..idx]);
        rest = &rest[idx..];
    }
    let cmd = rest.trim_start();
    if cmd.is_empty() {
        return None;
    }
    Some((fields.join(" "), cmd.to_string()))
}

pub fn parse_cron_lines(raw: &str) -> Vec<CronJobDto> {
    let mut items = Vec::new();
    for (index, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(disabled_body) = trimmed.strip_prefix(DISABLED_CRON_PREFIX) {
            if let Some((schedule, command)) = split_cron_entry(disabled_body) {
                items.push(CronJobDto {
                    index,
                    schedule,
                    command,
                    enabled: false,
                    raw: line.to_string(),
                });
            }
            continue;
        }
        if trimmed.starts_with('#') {
            continue;
        }
        // Skip env var assignments like PATH=... or MAILTO=...
        if let Some((lhs, _)) = trimmed.split_once('=')
            && !lhs.contains(char::is_whitespace)
            && !lhs.is_empty()
        {
            continue;
        }
        if let Some((schedule, command)) = split_cron_entry(trimmed) {
            items.push(CronJobDto {
                index,
                schedule,
                command,
                enabled: true,
                raw: line.to_string(),
            });
        }
    }
    items
}

pub fn apply_cron_mutation(
    raw: &str,
    op: &str,
    index: Option<usize>,
    schedule: Option<&str>,
    command: Option<&str>,
) -> Result<String, CoreError> {
    let mut lines: Vec<String> = raw.lines().map(ToString::to_string).collect();
    match op.trim() {
        "add" => {
            let sched = validate_cron_schedule(
                schedule.ok_or_else(|| CoreError::Validation("schedule is required".into()))?,
            )?;
            let cmd = command
                .map(str::trim)
                .filter(|c| !c.is_empty() && !c.contains('\n') && !c.contains('\r') && !c.contains('\0'))
                .ok_or_else(|| CoreError::Validation("command is required".into()))?;
            lines.push(format!("{sched} {cmd}"));
        }
        "toggle" => {
            let idx = index.ok_or_else(|| CoreError::Validation("index is required".into()))?;
            let line = lines
                .get_mut(idx)
                .ok_or_else(|| CoreError::NotFound("cron job line not found".into()))?;
            let trimmed = line.trim().to_string();
            if let Some(rest) = trimmed.strip_prefix(DISABLED_CRON_PREFIX) {
                *line = rest.to_string();
            } else {
                *line = format!("{DISABLED_CRON_PREFIX}{trimmed}");
            }
        }
        "delete" => {
            let idx = index.ok_or_else(|| CoreError::Validation("index is required".into()))?;
            if idx >= lines.len() {
                return Err(CoreError::NotFound("cron job line not found".into()));
            }
            lines.remove(idx);
        }
        other => {
            return Err(CoreError::Validation(format!(
                "unsupported cron op '{other}'"
            )));
        }
    }
    let mut out = lines.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    Ok(out)
}

pub fn validate_chmod_mode(mode: &str) -> Result<&str, CoreError> {
    let trimmed = mode.trim();
    if !(3..=4).contains(&trimmed.len()) || !trimmed.chars().all(|c| ('0'..='7').contains(&c)) {
        return Err(CoreError::Validation(
            "chmod mode must be 3 or 4 octal digits (e.g. 644, 0755)".into(),
        ));
    }
    Ok(trimmed)
}

pub fn parse_docker_containers(raw: &str) -> Vec<DockerContainerDto> {
    let mut stats_map: std::collections::HashMap<String, (String, String)> =
        std::collections::HashMap::new();
    let mut in_stats = false;
    let mut ps_lines = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed == "---DOCKER_OK---" {
            continue;
        }
        if trimmed == "---STATS---" {
            in_stats = true;
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }
        if in_stats {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 3 {
                stats_map.insert(
                    cols[0].trim().to_string(),
                    (cols[1].trim().to_string(), cols[2].trim().to_string()),
                );
            }
        } else {
            ps_lines.push(line);
        }
    }

    let mut items = Vec::new();
    for line in ps_lines {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 5 {
            continue;
        }
        let id = cols[0].trim().to_string();
        if id.is_empty() {
            continue;
        }
        let (cpu_percent, mem_usage) = stats_map
            .get(&id)
            .cloned()
            .unwrap_or_else(|| ("—".to_string(), "—".to_string()));
        items.push(DockerContainerDto {
            id,
            name: cols[1].trim().to_string(),
            image: cols[2].trim().to_string(),
            state: cols[3].trim().to_ascii_lowercase(),
            status: cols[4].trim().to_string(),
            ports: cols.get(5).copied().unwrap_or("").trim().to_string(),
            cpu_percent,
            mem_usage,
        });
    }
    items
}

pub fn parse_disk_usage(raw: &str, root_path: &str) -> Vec<DiskUsageItemDto> {
    let norm_root = root_path.trim_end_matches('/');
    let norm_root = if norm_root.is_empty() { "/" } else { norm_root };
    let mut items = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((bytes_str, path_str)) = trimmed.split_once('\t').or_else(|| trimmed.split_once(char::is_whitespace)) else {
            continue;
        };
        let Ok(size_bytes) = bytes_str.trim().parse::<u64>() else {
            continue;
        };
        let path = path_str.trim().to_string();
        let norm_item = path.trim_end_matches('/');
        let norm_item = if norm_item.is_empty() { "/" } else { norm_item };
        if norm_item == norm_root {
            continue;
        }
        items.push(DiskUsageItemDto { path, size_bytes });
    }
    items.sort_by_key(|d| std::cmp::Reverse(d.size_bytes));
    items
}

fn is_self_ps_probe(command: &str) -> bool {
    command.contains("ps -eo pid=") || command.contains("---TOP_CPU---") || command.contains("---TOP_MEM---")
}

fn is_loopback_addr(addr: &str) -> bool {
    let clean = addr.split('%').next().unwrap_or(addr).trim();
    clean == "127.0.0.1"
        || clean.starts_with("127.")
        || clean == "::1"
        || clean.eq_ignore_ascii_case("localhost")
}

fn parse_percent_num(raw: &str) -> f32 {
    raw.trim().trim_end_matches('%').parse::<f32>().unwrap_or(0.0)
}

pub fn parse_host_overview_output(out: &str) -> HostOverviewDto {
    let collected_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let mut top_cpu_raw = String::new();
    let mut top_mem_raw = String::new();
    let mut systemd_active = 0u32;
    let mut failed_units: Vec<String> = Vec::new();
    let mut ports_raw = String::new();
    let mut cron_total = 0u32;
    let mut firewall_backend = "none".to_string();
    let mut firewall_active = false;
    let mut docker_available = false;
    let mut docker_ps_raw = String::new();
    let mut docker_img_sizes = Vec::<String>::new();
    let mut docker_stats_raw = String::new();

    let mut section = "";
    for line in out.lines() {
        match line.trim() {
            "---TOP_CPU---" => {
                section = "TOP_CPU";
                continue;
            }
            "---TOP_MEM---" => {
                section = "TOP_MEM";
                continue;
            }
            "---SYSTEMD_ACTIVE---" => {
                section = "SYSTEMD_ACTIVE";
                continue;
            }
            "---SYSTEMD_FAILED---" => {
                section = "SYSTEMD_FAILED";
                continue;
            }
            "---PORTS---" => {
                section = "PORTS";
                continue;
            }
            "---CRON---" => {
                section = "CRON";
                continue;
            }
            "---FIREWALL---" => {
                section = "FIREWALL";
                continue;
            }
            "---DOCKER---" => {
                section = "DOCKER";
                continue;
            }
            "---DOCKER_PS---" => {
                section = "DOCKER_PS";
                continue;
            }
            "---DOCKER_IMG---" => {
                section = "DOCKER_IMG";
                continue;
            }
            "---DOCKER_STATS---" => {
                section = "DOCKER_STATS";
                continue;
            }
            _ => {}
        }

        let trimmed = line.trim();
        match section {
            "TOP_CPU" => {
                top_cpu_raw.push_str(line);
                top_cpu_raw.push('\n');
            }
            "TOP_MEM" => {
                top_mem_raw.push_str(line);
                top_mem_raw.push('\n');
            }
            "SYSTEMD_ACTIVE" => {
                if let Ok(cnt) = trimmed.parse::<u32>() {
                    systemd_active = cnt;
                }
            }
            "SYSTEMD_FAILED" => {
                for unit in parse_systemd_units(line) {
                    failed_units.push(unit.name);
                }
            }
            "PORTS" => {
                ports_raw.push_str(line);
                ports_raw.push('\n');
            }
            "CRON" => {
                if let Ok(cnt) = trimmed.parse::<u32>() {
                    cron_total = cnt;
                }
            }
            "FIREWALL" if !trimmed.is_empty() => {
                if let Some((backend, state)) = trimmed.split_once(':') {
                    firewall_backend = backend.trim().to_string();
                    let lower = state.trim().to_ascii_lowercase();
                    firewall_active = lower.contains("running")
                        || (lower.contains("active") && !lower.contains("inactive"));
                }
            }
            "DOCKER" => {
                if trimmed == "OK" {
                    docker_available = true;
                }
            }
            "DOCKER_PS" => {
                docker_ps_raw.push_str(line);
                docker_ps_raw.push('\n');
            }
            "DOCKER_IMG" if !trimmed.is_empty() => {
                docker_img_sizes.push(trimmed.to_string());
            }
            "DOCKER_STATS" => {
                docker_stats_raw.push_str(line);
                docker_stats_raw.push('\n');
            }
            _ => {}
        }
    }

    let top_processes_cpu: Vec<ProcessInfoDto> = parse_ps_processes(&top_cpu_raw)
        .into_iter()
        .filter(|p| !is_self_ps_probe(&p.command))
        .take(5)
        .collect();
    let top_processes_mem: Vec<ProcessInfoDto> = parse_ps_processes(&top_mem_raw)
        .into_iter()
        .filter(|p| !is_self_ps_probe(&p.command))
        .take(5)
        .collect();

    let mut seen_ports = HashSet::<(String, u16, String)>::new();
    let mut ports_total = 0u32;
    let mut ports_public = 0u32;
    for port in parse_ss_ports(&ports_raw) {
        let key = (port.proto.clone(), port.port, port.local_addr.clone());
        if seen_ports.insert(key) {
            ports_total = ports_total.saturating_add(1);
            if !is_loopback_addr(&port.local_addr) {
                ports_public = ports_public.saturating_add(1);
            }
        }
    }

    let images_total = docker_img_sizes.len() as u32;
    let images_total_bytes: u64 = docker_img_sizes
        .iter()
        .map(|s| parse_docker_size_bytes(s))
        .sum();

    let mut stats_map: HashMap<String, (f32, f32, String)> = HashMap::new();
    for line in docker_stats_raw.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() >= 4 {
            let short_id = cols[0].trim().chars().take(12).collect::<String>();
            stats_map.insert(
                short_id,
                (
                    parse_percent_num(cols[1]),
                    parse_percent_num(cols[2]),
                    cols[3].trim().to_string(),
                ),
            );
        }
    }

    let mut containers_total = 0u32;
    let mut containers_running = 0u32;
    let mut containers_stopped = 0u32;
    let mut containers_unhealthy = 0u32;
    let mut top_containers: Vec<OverviewContainerStatDto> = Vec::new();

    for line in docker_ps_raw.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 5 {
            continue;
        }
        containers_total = containers_total.saturating_add(1);
        let id = cols[0].trim().chars().take(12).collect::<String>();
        let name = cols[1].trim().to_string();
        let image = cols[2].trim().to_string();
        let state = cols[3].trim().to_ascii_lowercase();
        let status = cols[4].trim().to_string();
        let status_lower = status.to_ascii_lowercase();

        if state == "running" {
            containers_running = containers_running.saturating_add(1);
        } else {
            containers_stopped = containers_stopped.saturating_add(1);
        }
        if status_lower.contains("unhealthy")
            || status_lower.contains("restarting")
            || matches!(state.as_str(), "restarting" | "dead" | "oomkilled")
        {
            containers_unhealthy = containers_unhealthy.saturating_add(1);
        }

        if state == "running" {
            let (cpu_percent, mem_percent, mem_usage) = stats_map
                .get(&id)
                .cloned()
                .unwrap_or_else(|| (0.0, 0.0, "—".to_string()));
            top_containers.push(OverviewContainerStatDto {
                id,
                name,
                image,
                state,
                status,
                cpu_percent,
                mem_percent,
                mem_usage,
            });
        }
    }

    top_containers.sort_by(|a, b| {
        b.cpu_percent
            .partial_cmp(&a.cpu_percent)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                b.mem_percent
                    .partial_cmp(&a.mem_percent)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    top_containers.truncate(10);

    let systemd_failed = failed_units.len() as u32;

    HostOverviewDto {
        docker_available,
        containers_total,
        containers_running,
        containers_stopped,
        containers_unhealthy,
        images_total,
        images_total_bytes,
        systemd_active,
        systemd_failed,
        failed_units,
        ports_total,
        ports_public,
        cron_total,
        firewall_backend,
        firewall_active,
        top_processes_cpu,
        top_processes_mem,
        top_containers,
        recent_tasks: Vec::new(),
        collected_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_stat_and_computes_cpu_percent() {
        let s1 = parse_proc_stat_cpu("cpu  1000 100 300 8000 200 10 20 0 0 0").unwrap();
        let s2 = parse_proc_stat_cpu("cpu  1200 100 350 8150 200 10 20 0 0 0").unwrap();
        // total delta = 200 + 50 + 150 = 400; idle delta = 150 -> busy = 250 -> 62.5%
        let pct = compute_cpu_percent(s1, s2);
        assert!((pct - 62.5).abs() < 0.01);
        assert_eq!(compute_cpu_percent(s1, s1), 0.0);
    }

    #[test]
    fn parses_proc_net_dev_skipping_lo() {
        let raw = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 1234567 100 0 0 0 0 0 0 1234567 100 0 0 0 0 0 0
  eth0: 500000 400 0 0 0 0 0 0 250000 300 0 0 0 0 0 0
 docker0: 1000 10 0 0 0 0 0 0 500 5 0 0 0 0 0 0
";
        assert_eq!(parse_proc_net_dev(raw), (501_000, 250_500));
    }

    #[test]
    fn parses_ps_processes_output() {
        let raw = "\
  1042 root      12.3  4.5 102400 Ss   /usr/sbin/sshd -D
  2210 postgres   0.8  1.2  51200 S    postgres: writer process
";
        let procs = parse_ps_processes(raw);
        assert_eq!(procs.len(), 2);
        assert_eq!(procs[0].pid, 1042);
        assert_eq!(procs[0].user, "root");
        assert!((procs[0].cpu_percent - 12.3).abs() < 0.01);
        assert_eq!(procs[0].rss_bytes, 102400 * 1024);
        assert_eq!(procs[1].command, "postgres: writer process");
    }

    #[test]
    fn parses_systemd_units_output() {
        let raw = "\
  nginx.service                loaded active running A high performance web server
  postgresql@16-main.service   loaded failed failed  PostgreSQL Cluster 16-main
";
        let units = parse_systemd_units(raw);
        assert_eq!(units.len(), 2);
        assert_eq!(units[0].name, "nginx.service");
        assert_eq!(units[0].active_state, "active");
        assert_eq!(units[1].name, "postgresql@16-main.service");
        assert_eq!(units[1].active_state, "failed");
    }

    #[test]
    fn parses_ss_listening_ports_output() {
        let raw = "\
Netid State  Recv-Q Send-Q Local Address:Port Peer Address:Port Process
tcp   LISTEN 0      128    0.0.0.0:22         0.0.0.0:*         users:((\"sshd\",pid=1024,fd=3))
tcp   LISTEN 0      511    [::]:443           [::]:*            users:((\"caddy\",pid=3100,fd=8))
udp   UNCONN 0      0      127.0.0.53%lo:53   0.0.0.0:*         users:((\"systemd-resolve\",pid=512,fd=13))
tcp   ESTAB  0      0      10.10.0.220:22     10.10.0.10:55122
";
        let ports = parse_ss_ports(raw);
        assert_eq!(ports.len(), 3);
        assert_eq!(ports[0].port, 22);
        assert_eq!(ports[0].local_addr, "0.0.0.0");
        assert_eq!(ports[0].process, "sshd");
        assert_eq!(ports[0].pid, Some(1024));
        assert_eq!(ports[1].port, 53);
        assert_eq!(ports[2].port, 443);
        assert_eq!(ports[2].local_addr, "::");
    }

    #[test]
    fn validates_systemd_unit_names() {
        assert!(validate_systemd_unit("nginx.service").is_ok());
        assert!(validate_systemd_unit("postgresql@16-main.service").is_ok());
        assert!(validate_systemd_unit("-rf").is_err());
        assert!(validate_systemd_unit("nginx; rm -rf /").is_err());
        assert!(validate_systemd_unit("").is_err());
    }

    #[test]
    fn parses_docker_containers_and_validates_ids() {
        let raw = "\
---DOCKER_OK---
abc123456789\tweb-proxy\tnginx:1.27\trunning\tUp 4 days\t0.0.0.0:80->80/tcp
def987654321\tredis-cache\tredis:7-alpine\texited\tExited (0) 2 hours ago\t
---STATS---
abc123456789\t1.25%\t24.5MiB / 31GiB
";
        let containers = parse_docker_containers(raw);
        assert_eq!(containers.len(), 2);
        assert_eq!(containers[0].name, "web-proxy");
        assert_eq!(containers[0].cpu_percent, "1.25%");
        assert_eq!(containers[0].mem_usage, "24.5MiB / 31GiB");
        assert_eq!(containers[1].state, "exited");
        assert_eq!(containers[1].cpu_percent, "—");

        assert!(validate_docker_id("web-proxy_1.0").is_ok());
        assert!(validate_docker_id("-bad").is_err());
        assert!(validate_docker_id("bad;id").is_err());
    }

    #[test]
    fn parses_disk_usage_and_validates_chmod() {
        let raw = "\
10737418240\t/
6442450944\t/var
2147483648\t/usr
";
        let items = parse_disk_usage(raw, "/");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].path, "/var");
        assert_eq!(items[0].size_bytes, 6_442_450_944);
        assert!(validate_chmod_mode("0755").is_ok());
        assert!(validate_chmod_mode("644").is_ok());
        assert!(validate_chmod_mode("999").is_err());
        assert!(validate_chmod_mode("+x").is_err());
    }

    #[test]
    fn parses_docker_images_and_compose_ls() {
        let imgs = parse_docker_images("abc123\tnginx\t1.27-alpine\t48.2MB\t3 weeks ago\n");
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].repository, "nginx");
        assert_eq!(imgs[0].tag, "1.27-alpine");
        assert_eq!(imgs[0].size_bytes, 48_200_000);
        assert!(!imgs[0].in_use);
        assert!(!imgs[0].dangling);

        let listed = parse_docker_images_listing(
            "---USED---\n\
             nginx:1.27-alpine\n\
             sha256:deadbeef00112233445566778899aabbccddeeff\n\
             ---IMAGES---\n\
             sha256:11223344556677889900aabbccddeeff\tnginx\t1.27-alpine\t48.2MB\t3 weeks ago\n\
             sha256:deadbeef00112233445566778899aabbccddeeff\tredis\t7-alpine\t1.2GB\t2 months ago\n\
             sha256:cafebabe112233445566778899aabbcc\t<none>\t<none>\t256kB\t4 days ago\n",
        );
        assert_eq!(listed.len(), 3);
        assert_eq!(listed[0].id, "112233445566");
        assert!(listed[0].in_use);
        assert!(!listed[0].dangling);
        assert!(listed[1].in_use);
        assert_eq!(listed[1].size_bytes, 1_200_000_000);
        assert!(!listed[2].in_use);
        assert!(listed[2].dangling);
        assert_eq!(listed[2].size_bytes, 256_000);

        let stacks = parse_compose_ls("web-stack\t/opt/stacks/web/compose.yaml,/opt/stacks/web/override.yaml\n");
        assert_eq!(stacks.len(), 1);
        assert_eq!(stacks[0].name, "web-stack");
        assert_eq!(stacks[0].project_dir, "/opt/stacks/web");
        assert_eq!(stacks[0].compose_file, "/opt/stacks/web/compose.yaml");
    }

    #[test]
    fn parses_ufw_status_and_detects_ssh_lockout() {
        let raw = "\
---UFW---
Status: active

     To                         Action      From
     --                         ------      ----
[ 1] 22/tcp                     ALLOW IN    Anywhere
[ 2] 80,443/tcp                 ALLOW IN    Anywhere
[ 3] 22/tcp (v6)                ALLOW IN    Anywhere (v6)
";
        let st = parse_ufw_status(raw);
        assert_eq!(st.backend, "ufw");
        assert!(st.active);
        assert_eq!(st.rules.len(), 3);
        assert_eq!(st.rules[0].id, "1");
        assert_eq!(st.rules[0].port_proto, "22/tcp");
        assert_eq!(st.rules[0].action, "ALLOW IN");
        assert!(is_ssh_lockout_port("22/tcp", 2222));
        assert!(is_ssh_lockout_port("2222/tcp", 2222));
        assert!(is_ssh_lockout_port("20:25/tcp", 2222));
        assert!(!is_ssh_lockout_port("8080/tcp", 2222));
    }

    #[test]
    fn parses_and_mutates_cron_lines_preserving_env() {
        let initial = "PATH=/usr/local/bin:/usr/bin\n# regular comment\n0 3 * * * /opt/backup.sh\n";
        let jobs = parse_cron_lines(initial);
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].schedule, "0 3 * * *");
        assert!(jobs[0].enabled);

        let toggled = apply_cron_mutation(initial, "toggle", Some(2), None, None).unwrap();
        let jobs2 = parse_cron_lines(&toggled);
        assert_eq!(jobs2.len(), 1);
        assert!(!jobs2[0].enabled);

        let added = apply_cron_mutation(&toggled, "add", None, Some("*/5 * * * *"), Some("echo hi")).unwrap();
        let jobs3 = parse_cron_lines(&added);
        assert_eq!(jobs3.len(), 2);
        assert!(added.contains("PATH=/usr/local/bin:/usr/bin"));
        assert!(validate_cron_schedule("invalid").is_err());
    }

    #[test]
    fn builds_docker_run_cmd_and_parses_inspect_networks_volumes_daemon() {
        let cmd = build_docker_run_command(&CreateDockerContainerInput {
            name: "my-redis".into(),
            image: "redis:7-alpine".into(),
            pull_first: true,
            ports: vec!["6379:6379".into()],
            volumes: vec!["redis-data:/data".into()],
            env: vec!["TZ=Asia/Shanghai".into()],
            network: Some("app-net".into()),
            restart_policy: Some("unless-stopped".into()),
            memory_mb: Some(512),
            cpus: Some(1.5),
            cmd: Some("redis-server --appendonly yes".into()),
        })
        .unwrap();
        assert!(cmd.contains("docker run -d --name 'my-redis'"));
        assert!(cmd.contains("--memory 512m"));
        assert!(cmd.contains("--cpus 1.50"));
        assert!(cmd.contains("'redis:7-alpine' 'redis-server' '--appendonly' 'yes'"));

        let inspect_raw = r#"[{
            "Id": "sha256:abcdef1234567890",
            "Name": "/my-redis",
            "Created": "2026-12-01T00:00:00Z",
            "RestartCount": 2,
            "State": {"Status": "running", "StartedAt": "2026-12-01T00:00:01Z", "Error": ""},
            "Config": {"Image": "redis:7-alpine", "Cmd": ["redis-server"], "Entrypoint": ["docker-entrypoint.sh"], "WorkingDir": "/data", "Env": ["TZ=UTC"], "Labels": {"app": "cache"}},
            "HostConfig": {"RestartPolicy": {"Name": "unless-stopped"}},
            "Mounts": [{"Type": "volume", "Source": "/var/lib/docker/volumes/redis/_data", "Destination": "/data", "Mode": "rw", "RW": true}],
            "NetworkSettings": {
                "Ports": {"6379/tcp": [{"HostIp": "0.0.0.0", "HostPort": "6379"}]},
                "Networks": {"app-net": {"IPAddress": "172.18.0.2", "Gateway": "172.18.0.1", "MacAddress": "02:42:ac:12:00:02"}}
            }
        }]"#;
        let detail = parse_docker_inspect_json(inspect_raw).unwrap();
        assert_eq!(detail.id, "abcdef123456");
        assert_eq!(detail.name, "my-redis");
        assert_eq!(detail.mounts.len(), 1);
        assert_eq!(detail.networks[0].ip_address, "172.18.0.2");
        assert_eq!(detail.ports, vec!["0.0.0.0:6379->6379/tcp"]);

        let nets = parse_docker_networks_json(
            r#"[{"Id":"11223344556677","Name":"app-net","Driver":"bridge","Scope":"local","Internal":false,"IPAM":{"Config":[{"Subnet":"172.18.0.0/16","Gateway":"172.18.0.1"}]},"Containers":{"c1":{}}}]"#,
        )
        .unwrap();
        assert_eq!(nets.len(), 1);
        assert_eq!(nets[0].subnet, "172.18.0.0/16");
        assert_eq!(nets[0].containers, 1);

        let vols = parse_docker_volumes_json(
            r#"[{"Name":"redis-data","Driver":"local","Mountpoint":"/var/lib/docker/volumes/redis-data/_data","CreatedAt":"2026-12-01","Scope":"local"}]"#,
        )
        .unwrap();
        assert_eq!(vols.len(), 1);
        assert_eq!(vols[0].name, "redis-data");

        let cfg = parse_docker_daemon_config(
            true,
            r#"{"registry-mirrors":["https://mirror.example.com"],"log-driver":"json-file","log-opts":{"max-size":"50m","max-file":"3"}}"#,
        );
        assert_eq!(cfg.registry_mirrors, vec!["https://mirror.example.com"]);
        assert_eq!(cfg.log_max_size, "50m");
        assert_eq!(cfg.log_max_file, "3");
    }

    #[test]
    fn parses_cpu_breakdown_diskstats_and_enriched_metrics() {
        let s1 = parse_proc_stat_detail("cpu  1000 100 300 8000 200 50 50 0 0 0").unwrap();
        let s2 = parse_proc_stat_detail("cpu  1300 100 400 8100 300 50 50 0 0 0").unwrap();
        // deltas: user=300, sys=100, idle=100, iowait=100, total=600 -> busy = 400/600 = 66.67%
        let (busy, user, sys, iowait) = compute_cpu_breakdown(s1, s2);
        assert!((busy - 66.666).abs() < 0.1);
        assert!((user - 50.0).abs() < 0.1);
        assert!((sys - 16.666).abs() < 0.1);
        assert!((iowait - 16.666).abs() < 0.1);

        // /proc/diskstats: prefer whole physical disks (`sda`, `nvme0n1`) over partitions (`sda1`, `nvme0n1p1`)
        let diskstats = "\
   8       0 sda 100 0 2000 10 50 0 1000 5 0 0 15
   8       1 sda1 90 0 1800 9 40 0 800 4 0 0 13
 259       0 nvme0n1 10 0 400 1 10 0 200 1 0 0 2
 259       1 nvme0n1p1 10 0 400 1 10 0 200 1 0 0 2
   7       0 loop0 50 0 500 0 0 0 0 0 0 0 0
";
        let (r_bytes, w_bytes) = parse_proc_diskstats(diskstats);
        assert_eq!(r_bytes, (2000 + 400) * 512);
        assert_eq!(w_bytes, (1000 + 200) * 512);

        let raw_metrics = "\
---STAT1---
cpu  1000 0 200 8000 100 0 0 0 0 0
---STAT2---
cpu  1200 0 250 8200 150 0 0 0 0 0
---NET---
  eth0: 10000 10 0 0 0 0 0 0 5000 8 0 0 0 0 0 0
---MEM---
MemTotal:       1000000 kB
MemFree:         100000 kB
MemAvailable:    600000 kB
Buffers:          50000 kB
Cached:          200000 kB
SReclaimable:     50000 kB
SwapTotal:       200000 kB
SwapFree:        150000 kB
---LOAD---
0.42 0.31 0.25 1/120 555
---UP---
86400.5 1000.0
---DF---
/dev/vda1 100000000 40000000 60000000 40% /
---DFI---
/dev/vda1 1000000 120000 880000 12% /
---DISKIO---
 253       0 vda 100 0 2000 0 50 0 1000 0 0 0 0
---TCP---
42
7
";
        let (dto, next_cpu) = parse_ssh_metrics_output(raw_metrics, None);
        assert!(next_cpu.is_some());
        assert_eq!(dto.memory_total_bytes, 1_000_000 * 1024);
        assert_eq!(dto.memory_available_bytes, 600_000 * 1024);
        assert_eq!(dto.memory_used_bytes, 400_000 * 1024);
        assert_eq!(dto.memory_cached_bytes, 300_000 * 1024);
        assert_eq!(dto.disk_read_bytes, 2000 * 512);
        assert_eq!(dto.disk_write_bytes, 1000 * 512);
        assert_eq!(dto.tcp_established, 49);
        assert_eq!(dto.disks.len(), 1);
        assert_eq!(dto.disks[0].inode_used, 120_000);
        assert_eq!(dto.disks[0].inode_total, 1_000_000);
        assert!((dto.disks[0].inode_used_percent - 12.0).abs() < 0.01);
    }

    #[test]
    fn parses_host_overview_output_completely() {
        let raw = "\
---TOP_CPU---
  1201 www-data  42.5  3.1 204800 R    /usr/bin/node server.js
  9999 root       0.5  0.1   4096 R    LC_ALL=C ps -eo pid=,user:32=
---TOP_MEM---
  1300 postgres   2.0 18.4 1048576 Ss  postgres: main
---SYSTEMD_ACTIVE---
48
---SYSTEMD_FAILED---
  broken.service loaded failed failed Broken worker
---PORTS---
tcp   LISTEN 0 128 0.0.0.0:80 0.0.0.0:*
tcp   LISTEN 0 128 127.0.0.1:5432 0.0.0.0:*
---CRON---
3
---FIREWALL---
ufw:Status: active
---DOCKER---
OK
---DOCKER_PS---
abc123456789\tweb\tnginx:1.27\trunning\tUp 2 hours (healthy)
def987654321\tworker\tapp:latest\texited\tExited (1) 5 minutes ago
---DOCKER_IMG---
48.2MB
1.2GB
---DOCKER_STATS---
abc123456789\t12.40%\t1.50%\t120MiB / 8GiB
";
        let ov = parse_host_overview_output(raw);
        assert!(ov.docker_available);
        assert_eq!(ov.containers_total, 2);
        assert_eq!(ov.containers_running, 1);
        assert_eq!(ov.containers_stopped, 1);
        assert_eq!(ov.containers_unhealthy, 0);
        assert_eq!(ov.images_total, 2);
        assert_eq!(ov.images_total_bytes, 1_248_200_000);
        assert_eq!(ov.systemd_active, 48);
        assert_eq!(ov.systemd_failed, 1);
        assert_eq!(ov.failed_units, vec!["broken.service"]);
        assert_eq!(ov.ports_total, 2);
        assert_eq!(ov.ports_public, 1);
        assert_eq!(ov.cron_total, 3);
        assert_eq!(ov.firewall_backend, "ufw");
        assert!(ov.firewall_active);
        assert_eq!(ov.top_processes_cpu.len(), 1);
        assert_eq!(ov.top_processes_cpu[0].pid, 1201);
        assert_eq!(ov.top_processes_mem[0].pid, 1300);
        assert_eq!(ov.top_containers.len(), 1);
        assert!((ov.top_containers[0].cpu_percent - 12.4).abs() < 0.01);
    }
}
