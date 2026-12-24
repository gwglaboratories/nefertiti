#!/usr/bin/env bash
set -e

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
USER_SERVICE_DIR="${HOME}/.config/systemd/user"

mkdir -p "${USER_SERVICE_DIR}"

SERVICE_FILE="${USER_SERVICE_DIR}/routa-engine.service"

cat <<EOF > "${SERVICE_FILE}"
[Unit]
Description=Routa Engine Multi-Agent & Tier 3 Gateway Service
After=network.target

[Service]
Type=simple
WorkingDirectory=${SCRIPT_DIR}
ExecStart=${SCRIPT_DIR}/start-service.sh
Restart=always
RestartSec=5
Environment=PATH=${HOME}/.local/bin:/usr/local/bin:/usr/bin:/bin
Environment=ROUTA_DB_PATH=${SCRIPT_DIR}/routa.db
Environment=ROUTA_T3_DB_PATH=${SCRIPT_DIR}/t3_gateway.db
Environment=ROUTA_API_URL=http://127.0.0.1:3210
Environment=ROUTA_HOST=127.0.0.1
Environment=ROUTA_PORT=3210
Environment=ROUTA_T3_PORT=3211
Environment=ROUTA_SPECIALISTS_RESOURCE_DIR=${SCRIPT_DIR}/resources/specialists

[Install]
WantedBy=default.target
EOF

echo "Installed systemd user service to ${SERVICE_FILE}"

systemctl --user daemon-reload
systemctl --user enable routa-engine.service
systemctl --user restart routa-engine.service

echo "Routa Engine service enabled and restarted."
systemctl --user status routa-engine.service --no-pager
