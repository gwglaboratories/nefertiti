#!/usr/bin/env bash
set -e

echo "=========================================="
echo "  Vaultwarden Engine - Docker Installer   "
echo "=========================================="

if command -v docker &> /dev/null; then
    echo "[✓] Docker is already installed:"
    docker --version
    exit 0
fi

echo "[*] Installing Docker package via apt..."
sudo apt-get update
sudo apt-get install -y docker.io

echo "[*] Enabling and starting Docker service..."
sudo systemctl enable --now docker

echo "[*] Adding current user ($USER) to docker group..."
sudo usermod -aG docker "$USER" || true

echo "=========================================="
echo "[✓] Docker installation complete!"
echo "    Run 'bash vaultwarden-engine/run.sh' to launch Vaultwarden."
echo "=========================================="
