#!/usr/bin/env bash
# Supervisor-backed A/B slot switcher with automatic rollback for veldeck-agent.
# Usage:
#   1. veldeck-agent stage-update /opt/veldeck /tmp/veldeck-agent.new <expected_sha256>
#   2. sudo ./veldeck-agent-ab-switch.sh /opt/veldeck 30
set -euo pipefail

INSTALL_ROOT="${1:-/opt/veldeck}"
GRACE_SECS="${2:-30}"
PENDING_FILE="${INSTALL_ROOT}/pending-slot"
CURRENT_LINK="${INSTALL_ROOT}/current"
HEALTH_MARKER="/run/veldeck-agent/healthy"

if [ ! -f "$PENDING_FILE" ]; then
  echo "No pending-slot marker found at ${PENDING_FILE}; nothing to switch."
  exit 0
fi

NEXT_SLOT="$(tr -d '[:space:]' < "$PENDING_FILE")"
NEXT_DIR="${INSTALL_ROOT}/${NEXT_SLOT}"
if [ ! -x "${NEXT_DIR}/veldeck-agent" ]; then
  echo "Candidate binary missing or not executable: ${NEXT_DIR}/veldeck-agent" >&2
  exit 1
fi

PREV_TARGET=""
if [ -L "$CURRENT_LINK" ]; then
  PREV_TARGET="$(readlink "$CURRENT_LINK")"
fi

echo "Switching ${CURRENT_LINK} -> ${NEXT_DIR} (previous: ${PREV_TARGET:-none})"
rm -f "$HEALTH_MARKER"
ln -sfn "$NEXT_DIR" "${CURRENT_LINK}.next"
mv -Tf "${CURRENT_LINK}.next" "$CURRENT_LINK"

systemctl restart veldeck-agent.service

echo "Waiting up to ${GRACE_SECS}s for health reconnection marker (${HEALTH_MARKER})..."
for _ in $(seq 1 "$GRACE_SECS"); do
  if [ -f "$HEALTH_MARKER" ] && systemctl is-active --quiet veldeck-agent.service; then
    echo "Health check confirmed: $(cat "$HEALTH_MARKER"). Commit A/B switch."
    rm -f "$PENDING_FILE"
    exit 0
  fi
  sleep 1
done

echo "ERROR: Candidate failed health window! Rolling back to ${PREV_TARGET}." >&2
if [ -n "$PREV_TARGET" ]; then
  ln -sfn "$PREV_TARGET" "${CURRENT_LINK}.rollback"
  mv -Tf "${CURRENT_LINK}.rollback" "$CURRENT_LINK"
  systemctl restart veldeck-agent.service
fi
rm -f "$PENDING_FILE"
exit 1
