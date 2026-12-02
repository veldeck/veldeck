use std::fs;
use std::path::Path;

use crate::files::sha256_hex;

/// Stage a candidate `veldeck-agent` binary into the inactive A/B slot (`slot-a` or `slot-b`),
/// verify its SHA-256 checksum, set executable permissions, and write a pending switch marker
/// consumed by the external supervisor (`systemd` + `veldeck-agent-ab-switch.sh`).
pub fn stage_ab_update(
    install_root: &Path,
    candidate_path: &Path,
    expected_sha256: &str,
) -> Result<String, String> {
    let bytes = fs::read(candidate_path).map_err(|e| {
        format!(
            "failed reading candidate binary {}: {e}",
            candidate_path.display()
        )
    })?;
    let actual_sha = sha256_hex(&bytes);
    if !actual_sha.eq_ignore_ascii_case(expected_sha256.trim()) {
        return Err(format!(
            "checksum mismatch: expected {}, got {}",
            expected_sha256, actual_sha
        ));
    }

    let current_link = install_root.join("current");
    let current_target = fs::read_link(&current_link)
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();

    let inactive_slot = if current_target.contains("slot-a") {
        "slot-b"
    } else {
        "slot-a"
    };
    let slot_dir = install_root.join(inactive_slot);
    fs::create_dir_all(&slot_dir)
        .map_err(|e| format!("failed creating {}: {e}", slot_dir.display()))?;

    let dest = slot_dir.join("veldeck-agent");
    let tmp = slot_dir.join(".veldeck-agent.new");
    fs::write(&tmp, &bytes).map_err(|e| format!("failed writing {}: {e}", tmp.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod failed: {e}"))?;
    }

    fs::rename(&tmp, &dest).map_err(|e| format!("atomic rename failed: {e}"))?;
    fs::write(
        install_root.join("pending-slot"),
        format!("{inactive_slot}\n"),
    )
    .map_err(|e| format!("failed writing pending-slot marker: {e}"))?;

    Ok(inactive_slot.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ab_updater_verifies_sha256_and_stages_inactive_slot() {
        let root = std::env::temp_dir().join(format!("veldeck-ab-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        let candidate = root.join("candidate.bin");
        fs::write(&candidate, b"fake-elf-binary-v2").unwrap();
        let good_sha = sha256_hex(b"fake-elf-binary-v2");

        assert!(stage_ab_update(&root, &candidate, "deadbeef").is_err());

        let slot = stage_ab_update(&root, &candidate, &good_sha).unwrap();
        assert_eq!(slot, "slot-a");
        assert!(root.join("slot-a/veldeck-agent").is_file());
        assert_eq!(
            fs::read_to_string(root.join("pending-slot"))
                .unwrap()
                .trim(),
            "slot-a"
        );

        let _ = fs::remove_dir_all(&root);
    }
}
