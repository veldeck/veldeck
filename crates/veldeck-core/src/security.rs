use std::collections::HashSet;
use std::net::IpAddr;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use crate::error::CoreError;
use crate::models::{
    ClamAvStatusDto, ClamAvThreatDto, Fail2banConfigDto, Fail2banJailDto, Fail2banStatusDto,
    QuarantineItemDto, SecurityAuditDto, SecurityCheckItemDto,
};

pub fn validate_ip_or_cidr(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(CoreError::Validation("invalid IP or CIDR value".into()));
    }
    if let Some((ip_part, prefix_str)) = trimmed.split_once('/') {
        let ip: IpAddr = ip_part
            .parse()
            .map_err(|_| CoreError::Validation(format!("invalid IP in CIDR '{trimmed}'")))?;
        let prefix: u8 = prefix_str
            .parse()
            .map_err(|_| CoreError::Validation(format!("invalid CIDR prefix '{prefix_str}'")))?;
        let max_prefix = match ip {
            IpAddr::V4(_) => 32,
            IpAddr::V6(_) => 128,
        };
        if prefix > max_prefix {
            return Err(CoreError::Validation(format!(
                "CIDR prefix /{prefix} exceeds /{max_prefix}"
            )));
        }
        Ok(format!("{ip}/{prefix}"))
    } else {
        let ip: IpAddr = trimmed
            .parse()
            .map_err(|_| CoreError::Validation(format!("invalid IP address '{trimmed}'")))?;
        Ok(ip.to_string())
    }
}

pub fn validate_ban_ip(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    let ip: IpAddr = trimmed
        .parse()
        .map_err(|_| CoreError::Validation(format!("invalid IP address '{trimmed}'")))?;
    if ip.is_loopback() || ip.is_unspecified() {
        return Err(CoreError::Validation(format!(
            "refusing to ban loopback/unspecified IP '{ip}'"
        )));
    }
    Ok(ip.to_string())
}

pub fn validate_port_spec(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    if let Some((a, b)) = trimmed.split_once(':').or_else(|| trimmed.split_once('-')) {
        let start: u16 = a
            .trim()
            .parse()
            .map_err(|_| CoreError::Validation(format!("invalid start port in '{trimmed}'")))?;
        let end: u16 = b
            .trim()
            .parse()
            .map_err(|_| CoreError::Validation(format!("invalid end port in '{trimmed}'")))?;
        if start == 0 || end == 0 || start >= end {
            return Err(CoreError::Validation(
                "port range must have 1 <= start < end <= 65535".into(),
            ));
        }
        Ok(format!("{start}:{end}"))
    } else {
        let port: u16 = trimmed
            .parse()
            .map_err(|_| CoreError::Validation(format!("invalid port '{trimmed}'")))?;
        if port == 0 {
            return Err(CoreError::Validation("port must be 1..=65535".into()));
        }
        Ok(port.to_string())
    }
}

pub fn validate_jail_name(raw: &str) -> Result<&str, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err(CoreError::Validation("invalid Fail2ban jail name".into()));
    }
    Ok(trimmed)
}

pub fn validate_duration_spec(raw: &str) -> Result<&str, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 24 {
        return Err(CoreError::Validation("invalid duration specification".into()));
    }
    if trimmed == "-1" {
        return Ok(trimmed);
    }
    let digits_and_suffix = trimmed.strip_suffix(['s', 'm', 'h', 'd', 'w']).unwrap_or(trimmed);
    if digits_and_suffix.is_empty() || !digits_and_suffix.chars().all(|c| c.is_ascii_digit()) {
        return Err(CoreError::Validation(format!(
            "invalid duration '{trimmed}'; expected e.g. 10m, 1h, 1d, 3600, or -1"
        )));
    }
    Ok(trimmed)
}

pub fn validate_scan_path(raw: &str) -> Result<&str, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || !trimmed.starts_with('/') {
        return Err(CoreError::Validation(
            "scan path must be an absolute path starting with '/'".into(),
        ));
    }
    if trimmed.contains('\0')
        || trimmed.chars().any(|c| c.is_control())
        || trimmed.split('/').any(|seg| seg == "..")
    {
        return Err(CoreError::Validation(
            "scan path contains disallowed traversal or control characters".into(),
        ));
    }
    Ok(trimmed)
}

pub fn validate_quarantine_id(raw: &str) -> Result<&str, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err(CoreError::Validation("invalid quarantine ID".into()));
    }
    Ok(trimmed)
}

pub fn parse_docker_exposed_ports(raw: &str) -> Vec<String> {
    let mut exposed = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((name, ports)) = trimmed.split_once('\t') else {
            continue;
        };
        let pub_bindings: Vec<&str> = ports
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty() && (p.contains("0.0.0.0:") || p.contains(":::")))
            .collect();
        if !pub_bindings.is_empty() {
            exposed.push(format!("{} ({})", name.trim(), pub_bindings.join(", ")));
        }
    }
    exposed
}

pub fn parse_fail2ban_status_output(raw: &str) -> Fail2banStatusDto {
    let mut installed = false;
    let mut running = false;
    let mut version = String::new();
    let mut jails: Vec<Fail2banJailDto> = Vec::new();
    let mut current_jail: Option<Fail2banJailDto> = None;
    let mut recent_logs: Vec<String> = Vec::new();
    let mut config = Fail2banConfigDto {
        bantime: "1h".into(),
        findtime: "10m".into(),
        maxretry: 5,
        ignoreip: "127.0.0.1/8 ::1".into(),
    };

    let mut section = "";
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed == "---INSTALLED---" {
            section = "INSTALLED";
            continue;
        }
        if trimmed == "---RUNNING---" {
            section = "RUNNING";
            continue;
        }
        if trimmed == "---VERSION---" {
            section = "VERSION";
            continue;
        }
        if let Some(jname) = trimmed
            .strip_prefix("---JAIL:")
            .and_then(|s| s.strip_suffix("---"))
        {
            if let Some(prev) = current_jail.take() {
                jails.push(prev);
            }
            current_jail = Some(Fail2banJailDto {
                name: jname.trim().to_string(),
                currently_failed: 0,
                total_failed: 0,
                currently_banned: 0,
                total_banned: 0,
                banned_ips: Vec::new(),
            });
            section = "JAIL";
            continue;
        }
        if trimmed == "---CONFIG---" {
            if let Some(prev) = current_jail.take() {
                jails.push(prev);
            }
            section = "CONFIG";
            continue;
        }
        if trimmed == "---LOGS---" {
            if let Some(prev) = current_jail.take() {
                jails.push(prev);
            }
            section = "LOGS";
            continue;
        }

        match section {
            "INSTALLED" if !trimmed.is_empty() => {
                installed = trimmed == "1" || trimmed.eq_ignore_ascii_case("true");
            }
            "RUNNING" if !trimmed.is_empty() => {
                running = trimmed == "active" || trimmed == "1";
            }
            "VERSION" if version.is_empty() && !trimmed.is_empty() => {
                version = trimmed.to_string();
            }
            "JAIL" => {
                if let Some(jail) = current_jail.as_mut() {
                    if let Some(val) = trimmed.strip_prefix("Currently failed:") {
                        jail.currently_failed = val.trim().parse().unwrap_or(0);
                    } else if let Some(val) = trimmed.strip_prefix("Total failed:") {
                        jail.total_failed = val.trim().parse().unwrap_or(0);
                    } else if let Some(val) = trimmed.strip_prefix("Currently banned:") {
                        jail.currently_banned = val.trim().parse().unwrap_or(0);
                    } else if let Some(val) = trimmed.strip_prefix("Total banned:") {
                        jail.total_banned = val.trim().parse().unwrap_or(0);
                    } else if let Some(val) = trimmed.strip_prefix("Banned IP list:") {
                        jail.banned_ips = val
                            .split_whitespace()
                            .filter(|s| !s.is_empty())
                            .map(ToString::to_string)
                            .collect();
                    }
                }
            }
            "CONFIG" => {
                if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
                    continue;
                }
                if let Some((k, v)) = trimmed.split_once('=') {
                    let key = k.trim();
                    let val = v.trim();
                    match key {
                        "bantime" if !val.is_empty() => config.bantime = val.to_string(),
                        "findtime" if !val.is_empty() => config.findtime = val.to_string(),
                        "maxretry" => {
                            if let Ok(n) = val.parse::<u32>() {
                                config.maxretry = n.max(1);
                            }
                        }
                        "ignoreip" if !val.is_empty() => config.ignoreip = val.to_string(),
                        _ => {}
                    }
                }
            }
            "LOGS" if !trimmed.is_empty() => {
                recent_logs.push(trimmed.to_string());
            }
            _ => {}
        }
    }
    if let Some(last) = current_jail.take() {
        jails.push(last);
    }

    let total_banned_all = jails.iter().map(|j| j.total_banned).sum();
    let currently_banned_all = jails.iter().map(|j| j.currently_banned).sum();

    Fail2banStatusDto {
        installed,
        running,
        version,
        jails,
        config,
        recent_logs,
        total_banned_all,
        currently_banned_all,
    }
}

pub fn parse_clamav_status_output(raw: &str) -> ClamAvStatusDto {
    let mut installed = false;
    let mut clamd_running = false;
    let mut freshclam_running = false;
    let mut version = String::new();
    let mut db_updated_at = String::new();
    let mut host_memory_mb = 0u64;
    let mut quarantine_count = 0u32;

    let mut section = "";
    for line in raw.lines() {
        let trimmed = line.trim();
        match trimmed {
            "---INSTALLED---" => {
                section = "INSTALLED";
                continue;
            }
            "---CLAMD---" => {
                section = "CLAMD";
                continue;
            }
            "---FRESHCLAM---" => {
                section = "FRESHCLAM";
                continue;
            }
            "---VERSION---" => {
                section = "VERSION";
                continue;
            }
            "---DB_DATE---" => {
                section = "DB_DATE";
                continue;
            }
            "---MEM_KB---" => {
                section = "MEM_KB";
                continue;
            }
            "---QUARANTINE_COUNT---" => {
                section = "QUARANTINE_COUNT";
                continue;
            }
            _ => {}
        }

        match section {
            "INSTALLED" if !trimmed.is_empty() => {
                installed = trimmed == "1" || trimmed.eq_ignore_ascii_case("true");
            }
            "CLAMD" if !trimmed.is_empty() => {
                clamd_running = trimmed == "active" || trimmed == "1";
            }
            "FRESHCLAM" if !trimmed.is_empty() => {
                freshclam_running = trimmed == "active" || trimmed == "1";
            }
            "VERSION" if version.is_empty() && !trimmed.is_empty() => {
                version = trimmed.to_string();
            }
            "DB_DATE" if db_updated_at.is_empty() && !trimmed.is_empty() => {
                db_updated_at = trimmed.to_string();
            }
            "MEM_KB" if !trimmed.is_empty() => {
                if let Ok(kb) = trimmed.parse::<u64>() {
                    host_memory_mb = kb / 1024;
                }
            }
            "QUARANTINE_COUNT" if !trimmed.is_empty() => {
                if let Ok(cnt) = trimmed.parse::<u32>() {
                    quarantine_count = cnt;
                }
            }
            _ => {}
        }
    }

    let recommended_mode = if host_memory_mb >= 3500 {
        "daemon".to_string()
    } else {
        "on_demand".to_string()
    };

    ClamAvStatusDto {
        installed,
        clamd_running,
        freshclam_running,
        version,
        db_updated_at,
        host_memory_mb,
        recommended_mode,
        quarantine_count,
    }
}

pub fn parse_clamscan_output(raw: &str) -> (u64, u64, Vec<ClamAvThreatDto>) {
    let mut scanned_files = 0u64;
    let mut infected_count = 0u64;
    let mut threats = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(before_found) = trimmed.strip_suffix(" FOUND")
            && let Some((file_path, sig)) = before_found.rsplit_once(": ")
        {
            threats.push(ClamAvThreatDto {
                file_path: file_path.trim().to_string(),
                signature: sig.trim().to_string(),
            });
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("Scanned files:") {
            scanned_files = rest.trim().parse().unwrap_or(scanned_files);
        } else if let Some(rest) = trimmed.strip_prefix("Infected files:") {
            infected_count = rest.trim().parse().unwrap_or(infected_count);
        }
    }

    if infected_count == 0 && !threats.is_empty() {
        infected_count = threats.len() as u64;
    }

    (scanned_files, infected_count, threats)
}

#[derive(Deserialize)]
struct RawQuarantineMeta {
    id: String,
    original_path: String,
    signature: String,
    quarantined_at: i64,
    #[serde(default)]
    size_bytes: u64,
}

pub fn parse_quarantine_list_output(raw: &str) -> Vec<QuarantineItemDto> {
    let mut items = Vec::new();
    for chunk in raw.split("---ITEM---") {
        let trimmed = chunk.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(meta) = serde_json::from_str::<RawQuarantineMeta>(trimmed) {
            items.push(QuarantineItemDto {
                id: meta.id,
                original_path: meta.original_path,
                signature: meta.signature,
                quarantined_at: meta.quarantined_at,
                size_bytes: meta.size_bytes,
            });
        }
    }
    items.sort_by_key(|i| std::cmp::Reverse(i.quarantined_at));
    items
}

pub fn parse_security_audit_output(raw: &str) -> SecurityAuditDto {
    let checked_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let mut fw_line = String::new();
    let mut f2b_line = String::new();
    let mut clam_line = String::new();
    let mut ssh_lines = Vec::<String>::new();
    let mut pub_ports = HashSet::<u16>::new();
    let mut tmp_execs = Vec::<String>::new();
    let mut miner_procs = Vec::<String>::new();

    let mut section = "";
    for line in raw.lines() {
        let trimmed = line.trim();
        match trimmed {
            "---FW---" => {
                section = "FW";
                continue;
            }
            "---F2B---" => {
                section = "F2B";
                continue;
            }
            "---CLAM---" => {
                section = "CLAM";
                continue;
            }
            "---SSH---" => {
                section = "SSH";
                continue;
            }
            "---PORTS---" => {
                section = "PORTS";
                continue;
            }
            "---TMP_EXEC---" => {
                section = "TMP_EXEC";
                continue;
            }
            "---MINERS---" => {
                section = "MINERS";
                continue;
            }
            _ => {}
        }

        if trimmed.is_empty() {
            continue;
        }
        match section {
            "FW" if fw_line.is_empty() => fw_line = trimmed.to_string(),
            "F2B" if f2b_line.is_empty() => f2b_line = trimmed.to_string(),
            "CLAM" if clam_line.is_empty() => clam_line = trimmed.to_string(),
            "SSH" => ssh_lines.push(trimmed.to_ascii_lowercase()),
            "PORTS" => {
                let cols: Vec<&str> = trimmed.split_whitespace().collect();
                if cols.len() >= 5
                    && (cols[0].starts_with("tcp") || cols[0].starts_with("udp"))
                    && let Some((addr, port_s)) = cols[4].rsplit_once(':')
                {
                    let clean_addr = addr.trim_start_matches('[').trim_end_matches(']');
                    let is_local = clean_addr == "127.0.0.1"
                        || clean_addr.starts_with("127.")
                        || clean_addr == "::1";
                    if !is_local && let Ok(p) = port_s.parse::<u16>() {
                        pub_ports.insert(p);
                    }
                }
            }
            "TMP_EXEC" => tmp_execs.push(trimmed.to_string()),
            "MINERS" => miner_procs.push(trimmed.to_string()),
            _ => {}
        }
    }

    let mut score: i32 = 100;
    let mut checks = Vec::new();

    // 1. System Firewall
    let fw_lower = fw_line.to_ascii_lowercase();
    let fw_ok = fw_lower.contains("running")
        || (fw_lower.contains("active") && !fw_lower.contains("inactive"));
    if fw_ok {
        checks.push(SecurityCheckItemDto {
            id: "firewall".into(),
            title: "System Firewall".into(),
            severity: "pass".into(),
            detail: fw_line,
            recommendation: String::new(),
        });
    } else {
        score -= 20;
        checks.push(SecurityCheckItemDto {
            id: "firewall".into(),
            title: "System Firewall".into(),
            severity: "critical".into(),
            detail: if fw_line.is_empty() {
                "No active firewall detected".into()
            } else {
                fw_line
            },
            recommendation: "Install and enable ufw or firewalld in the Firewall view.".into(),
        });
    }

    // 2. Fail2ban IPS
    if f2b_line.eq_ignore_ascii_case("active") {
        checks.push(SecurityCheckItemDto {
            id: "fail2ban".into(),
            title: "Brute-Force Protection (Fail2ban)".into(),
            severity: "pass".into(),
            detail: "fail2ban service is active".into(),
            recommendation: String::new(),
        });
    } else {
        score -= 15;
        checks.push(SecurityCheckItemDto {
            id: "fail2ban".into(),
            title: "Brute-Force Protection (Fail2ban)".into(),
            severity: "warn".into(),
            detail: "Fail2ban is not running".into(),
            recommendation: "Install & auto-configure Fail2ban to block SSH brute-force attacks.".into(),
        });
    }

    // 3. SSH Daemon Policy
    let empty_pw = ssh_lines
        .iter()
        .any(|l| l.starts_with("permitemptypasswords ") && l.ends_with(" yes"));
    let pass_auth = ssh_lines
        .iter()
        .any(|l| l.starts_with("passwordauthentication ") && l.ends_with(" yes"));
    let root_yes = ssh_lines
        .iter()
        .any(|l| l.starts_with("permitrootlogin ") && l.ends_with(" yes"));
    if empty_pw {
        score -= 25;
        checks.push(SecurityCheckItemDto {
            id: "ssh_policy".into(),
            title: "SSH Hardening".into(),
            severity: "critical".into(),
            detail: "PermitEmptyPasswords is enabled".into(),
            recommendation: "Set PermitEmptyPasswords no in /etc/ssh/sshd_config immediately.".into(),
        });
    } else if root_yes && pass_auth {
        score -= 10;
        checks.push(SecurityCheckItemDto {
            id: "ssh_policy".into(),
            title: "SSH Hardening".into(),
            severity: "warn".into(),
            detail: "Root password login is permitted".into(),
            recommendation: "Prefer SSH key auth (PermitRootLogin prohibit-password) and keep Fail2ban active.".into(),
        });
    } else {
        checks.push(SecurityCheckItemDto {
            id: "ssh_policy".into(),
            title: "SSH Hardening".into(),
            severity: "pass".into(),
            detail: if ssh_lines.is_empty() {
                "No obvious weak sshd flags detected".into()
            } else {
                ssh_lines.join(" · ")
            },
            recommendation: String::new(),
        });
    }

    // 4. High-risk public ports
    let high_risk = [2375u16, 3306, 5432, 6379, 9200, 11211, 27017];
    let exposed: Vec<u16> = high_risk
        .iter()
        .copied()
        .filter(|p| pub_ports.contains(p))
        .collect();
    if !exposed.is_empty() {
        score -= 20;
        let list = exposed
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        checks.push(SecurityCheckItemDto {
            id: "risky_ports".into(),
            title: "Sensitive Service Exposure".into(),
            severity: "critical".into(),
            detail: format!("Database/Docker daemon ports listening publicly: {list}"),
            recommendation: "Bind databases/Docker daemon to 127.0.0.1 or restrict access with firewall rules.".into(),
        });
    } else {
        checks.push(SecurityCheckItemDto {
            id: "risky_ports".into(),
            title: "Sensitive Service Exposure".into(),
            severity: "pass".into(),
            detail: "No high-risk DB/Docker API ports exposed on 0.0.0.0/::".into(),
            recommendation: String::new(),
        });
    }

    // 5. Suspicious executables in /tmp or /dev/shm
    if !tmp_execs.is_empty() {
        score -= 10;
        checks.push(SecurityCheckItemDto {
            id: "tmp_exec".into(),
            title: "Suspicious Executables in /tmp or /dev/shm".into(),
            severity: "warn".into(),
            detail: format!("{} executable(s): {}", tmp_execs.len(), tmp_execs.join(", ")),
            recommendation: "Inspect these paths or run a ClamAV scan on /tmp and /dev/shm.".into(),
        });
    } else {
        checks.push(SecurityCheckItemDto {
            id: "tmp_exec".into(),
            title: "Temp Directory Integrity".into(),
            severity: "pass".into(),
            detail: "No unexpected executables found in /tmp or /dev/shm".into(),
            recommendation: String::new(),
        });
    }

    // 6. Known crypto-miner process check
    if !miner_procs.is_empty() {
        score -= 25;
        checks.push(SecurityCheckItemDto {
            id: "miners".into(),
            title: "Crypto-Miner Process Scan".into(),
            severity: "critical".into(),
            detail: format!("Suspicious process match: {}", miner_procs.join(" | ")),
            recommendation: "Investigate immediately in Processes view and scan host binaries with ClamAV.".into(),
        });
    } else {
        checks.push(SecurityCheckItemDto {
            id: "miners".into(),
            title: "Crypto-Miner Process Scan".into(),
            severity: "pass".into(),
            detail: "No known miner signatures detected in running processes".into(),
            recommendation: String::new(),
        });
    }

    // 7. ClamAV Antivirus
    if clam_line == "1" {
        checks.push(SecurityCheckItemDto {
            id: "clamav".into(),
            title: "Malware & Virus Scanner (ClamAV)".into(),
            severity: "pass".into(),
            detail: "ClamAV engine installed and ready for scans".into(),
            recommendation: String::new(),
        });
    } else {
        score -= 5;
        checks.push(SecurityCheckItemDto {
            id: "clamav".into(),
            title: "Malware & Virus Scanner (ClamAV)".into(),
            severity: "warn".into(),
            detail: "ClamAV is not installed".into(),
            recommendation: "Install ClamAV in the Antivirus tab to scan web roots and upload directories.".into(),
        });
    }

    SecurityAuditDto {
        score: score.clamp(0, 100) as u32,
        checks,
        checked_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_security_inputs_strictly() {
        assert_eq!(validate_ip_or_cidr("192.168.1.0/24").unwrap(), "192.168.1.0/24");
        assert_eq!(validate_ip_or_cidr("2001:db8::/32").unwrap(), "2001:db8::/32");
        assert!(validate_ip_or_cidr("10.0.0.1/33").is_err());
        assert!(validate_ip_or_cidr("10.0.0.1; rm -rf /").is_err());

        assert_eq!(validate_ban_ip("203.0.113.42").unwrap(), "203.0.113.42");
        assert!(validate_ban_ip("127.0.0.1").is_err());
        assert!(validate_ban_ip("::1").is_err());

        assert_eq!(validate_port_spec("443").unwrap(), "443");
        assert_eq!(validate_port_spec("8000-8100").unwrap(), "8000:8100");
        assert!(validate_port_spec("9000:8000").is_err());
        assert!(validate_port_spec("0").is_err());

        assert!(validate_jail_name("sshd").is_ok());
        assert!(validate_jail_name("sshd; id").is_err());

        assert!(validate_duration_spec("1h").is_ok());
        assert!(validate_duration_spec("-1").is_ok());
        assert!(validate_duration_spec("1h; id").is_err());

        assert!(validate_scan_path("/var/www").is_ok());
        assert!(validate_scan_path("/var/../etc").is_err());
        assert!(validate_scan_path("relative/path").is_err());
    }

    #[test]
    fn parses_docker_exposed_fail2ban_clamav_and_audit() {
        let exposed = parse_docker_exposed_ports(
            "mysql\t0.0.0.0:3306->3306/tcp\nredis\t127.0.0.1:6379->6379/tcp\nweb\t:::443->443/tcp\n",
        );
        assert_eq!(exposed.len(), 2);
        assert!(exposed[0].contains("mysql"));
        assert!(exposed[1].contains("web"));

        let f2b = parse_fail2ban_status_output(
            "\
---INSTALLED---
1
---RUNNING---
active
---VERSION---
Fail2Ban v1.0.2
---JAIL:sshd---
Currently failed: 3
Total failed: 120
Currently banned: 2
Total banned: 45
Banned IP list: 198.51.100.10 203.0.113.77
---CONFIG---
[DEFAULT]
bantime = 2h
findtime = 10m
maxretry = 3
ignoreip = 127.0.0.1/8 10.0.0.0/8
---LOGS---
2026-12-03 10:00:00 fail2ban.actions [sshd] Ban 198.51.100.10
",
        );
        assert!(f2b.installed);
        assert!(f2b.running);
        assert_eq!(f2b.jails.len(), 1);
        assert_eq!(f2b.jails[0].banned_ips, vec!["198.51.100.10", "203.0.113.77"]);
        assert_eq!(f2b.total_banned_all, 45);
        assert_eq!(f2b.currently_banned_all, 2);
        assert_eq!(f2b.config.maxretry, 3);

        let clam = parse_clamav_status_output(
            "\
---INSTALLED---
1
---CLAMD---
inactive
---FRESHCLAM---
active
---VERSION---
ClamAV 1.0.7
---DB_DATE---
2026-12-03 04:00:00
---MEM_KB---
2048000
---QUARANTINE_COUNT---
1
",
        );
        assert!(clam.installed);
        assert!(!clam.clamd_running);
        assert!(clam.freshclam_running);
        assert_eq!(clam.recommended_mode, "on_demand");
        assert_eq!(clam.quarantine_count, 1);

        let (scanned, infected, threats) = parse_clamscan_output(
            "\
/var/www/uploads/bad.php: Php.Webshell.Generic FOUND

----------- SCAN SUMMARY -----------
Scanned files: 412
Infected files: 1
",
        );
        assert_eq!(scanned, 412);
        assert_eq!(infected, 1);
        assert_eq!(threats[0].file_path, "/var/www/uploads/bad.php");
        assert_eq!(threats[0].signature, "Php.Webshell.Generic");

        let audit = parse_security_audit_output(
            "\
---FW---
firewalld:running
---F2B---
active
---CLAM---
1
---SSH---
permitrootlogin prohibit-password
passwordauthentication no
---PORTS---
tcp LISTEN 0 128 0.0.0.0:3306 0.0.0.0:*
---TMP_EXEC---
---MINERS---
",
        );
        assert_eq!(audit.score, 80);
        assert!(audit.checks.iter().any(|c| c.id == "firewall" && c.severity == "pass"));
        assert!(audit.checks.iter().any(|c| c.id == "risky_ports" && c.severity == "critical"));
    }
}
