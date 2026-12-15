#!/usr/bin/env bash
# Prepares the bundled native Routa sidecar binary & static assets inside hive-gui/manager/
# so the downloadable installer (.deb / .msi / .dmg) includes Routa out-of-the-box with zero
# manual component installs required by end users.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HIVE_GUI_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
REPO_ROOT="$(cd "${HIVE_GUI_DIR}/.." && pwd)"
TRIPLE="$(rustc -vV | awk '/^host:/ {print $2}')"

mkdir -p "${HIVE_GUI_DIR}/manager/binaries" \
         "${HIVE_GUI_DIR}/manager/resources/routa-frontend" \
         "${HIVE_GUI_DIR}/manager/resources/routa-flows" \
         "${HIVE_GUI_DIR}/manager/resources/guardrails-config" \
         "${HIVE_GUI_DIR}/manager/resources/laya-vector-store" \
         "${HIVE_GUI_DIR}/manager/resources/laya-trainingdata"

# Locate native routa binary for current host
ROUTA_SRC=""
for candidate in \
  "${HOME}/.local/lib/node_modules/routa-cli/node_modules/routa-cli-linux-x64/vendor/routa" \
  "${HOME}/.local/lib/node_modules/routa-cli/node_modules/routa-cli-darwin-arm64/vendor/routa" \
  "${HOME}/.local/lib/node_modules/routa-cli/node_modules/routa-cli-darwin-x64/vendor/routa" \
  "${HOME}/.local/lib/node_modules/routa-cli/node_modules/routa-cli-windows-x64/vendor/routa.exe"; do
  if [ -f "${candidate}" ]; then
    ROUTA_SRC="${candidate}"
    break
  fi
done

if [ -z "${ROUTA_SRC}" ]; then
  echo "ERROR: Could not locate native routa binary. Install routa-cli or pass ROUTA_BIN=/path/to/routa." >&2
  exit 1
fi

EXT=""
if [[ "${TRIPLE}" == *"windows"* ]]; then
  EXT=".exe"
fi

DEST_BIN="${HIVE_GUI_DIR}/manager/binaries/routa-${TRIPLE}${EXT}"
cp "${ROUTA_SRC}" "${DEST_BIN}"
chmod +x "${DEST_BIN}"
echo "Bundled sidecar binary: ${DEST_BIN}"

if [ -d "${REPO_ROOT}/routa-engine/frontend" ]; then
  cp -a "${REPO_ROOT}/routa-engine/frontend/." "${HIVE_GUI_DIR}/manager/resources/routa-frontend/"
  echo "Bundled Routa frontend assets -> manager/resources/routa-frontend/"
fi

if [ -d "${REPO_ROOT}/routa-engine/resources/flows" ]; then
  cp -a "${REPO_ROOT}/routa-engine/resources/flows/." "${HIVE_GUI_DIR}/manager/resources/routa-flows/"
  echo "Bundled Routa flows -> manager/resources/routa-flows/"
fi

if [ -d "${REPO_ROOT}/guardrails-engine/config" ]; then
  cp -a "${REPO_ROOT}/guardrails-engine/config/." "${HIVE_GUI_DIR}/manager/resources/guardrails-config/"
  echo "Bundled Guardrails config -> manager/resources/guardrails-config/"
fi

if [ -d "${REPO_ROOT}/laya-engine/vector_store" ]; then
  cp -a "${REPO_ROOT}/laya-engine/vector_store/." "${HIVE_GUI_DIR}/manager/resources/laya-vector-store/"
  echo "Bundled Laya vector store -> manager/resources/laya-vector-store/"
fi

if [ -d "${REPO_ROOT}/trainingdata" ]; then
  cp -a "${REPO_ROOT}/trainingdata/." "${HIVE_GUI_DIR}/manager/resources/laya-trainingdata/"
  echo "Bundled Laya training data -> manager/resources/laya-trainingdata/"
fi

if [ -n "${GUARDRAILS_BIN:-}" ] && [ -f "${GUARDRAILS_BIN}" ]; then
  cp "${GUARDRAILS_BIN}" "${HIVE_GUI_DIR}/manager/binaries/guardrails-engine-${TRIPLE}${EXT}"
  chmod +x "${HIVE_GUI_DIR}/manager/binaries/guardrails-engine-${TRIPLE}${EXT}"
  echo "Bundled guardrails-engine binary -> manager/binaries/guardrails-engine-${TRIPLE}${EXT}"
fi

if [ -n "${LAYA_BIN:-}" ] && [ -f "${LAYA_BIN}" ]; then
  cp "${LAYA_BIN}" "${HIVE_GUI_DIR}/manager/binaries/laya-engine-${TRIPLE}${EXT}"
  chmod +x "${HIVE_GUI_DIR}/manager/binaries/laya-engine-${TRIPLE}${EXT}"
  echo "Bundled laya-engine binary -> manager/binaries/laya-engine-${TRIPLE}${EXT}"
fi

# Build or copy native Rust research-api sidecar
RESEARCH_SRC="${RESEARCH_API_BIN:-}"
if [ -z "${RESEARCH_SRC}" ] && [ -f "${REPO_ROOT}/research-api/Cargo.toml" ]; then
  echo "Building research-api sidecar (release)..."
  cargo build --release --manifest-path "${REPO_ROOT}/research-api/Cargo.toml"
  RESEARCH_SRC="${REPO_ROOT}/research-api/target/release/hive-research-service${EXT}"
fi
if [ -n "${RESEARCH_SRC}" ] && [ -f "${RESEARCH_SRC}" ]; then
  cp "${RESEARCH_SRC}" "${HIVE_GUI_DIR}/manager/binaries/research-api-${TRIPLE}${EXT}"
  chmod +x "${HIVE_GUI_DIR}/manager/binaries/research-api-${TRIPLE}${EXT}"
  echo "Bundled research-api binary -> manager/binaries/research-api-${TRIPLE}${EXT}"
fi
