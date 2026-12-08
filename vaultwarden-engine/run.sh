#!/usr/bin/env bash
set -e

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DATA_DIR="$SCRIPT_DIR/vw-data"

echo "=========================================="
echo "    Launching Vaultwarden Container       "
echo "=========================================="

mkdir -p "$DATA_DIR"

if sudo docker ps -a --format '{{.Names}}' | grep -q "^vaultwarden-engine$"; then
    echo "[*] Removing existing vaultwarden-engine container..."
    sudo docker rm -f vaultwarden-engine || true
fi

echo "[*] Pulling and running vaultwarden/server:latest on port 8085..."
sudo docker run -d \
  --name vaultwarden-engine \
  --restart=always \
  -e SIGNUPS_ALLOWED=true \
  -e WEBSOCKET_ENABLED=true \
  -v "$DATA_DIR":/data \
  -p 8085:80 \
  vaultwarden/server:latest

echo "=========================================="
echo "[✓] Vaultwarden container running!"
echo "    Local URL: http://localhost:8085"
echo "    Data volume: $DATA_DIR"
echo "=========================================="
