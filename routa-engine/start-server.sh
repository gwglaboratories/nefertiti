#!/usr/bin/env bash
set -e

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [ -f "$SCRIPT_DIR/.env" ]; then
    set -o allexport
    source "$SCRIPT_DIR/.env"
    set +o allexport
fi

export PATH="$HOME/.local/bin:$PATH"
export ROUTA_SPECIALISTS_RESOURCE_DIR="${ROUTA_SPECIALISTS_RESOURCE_DIR:-${SCRIPT_DIR}/resources/specialists}"

STATIC_DIR_ARG=""
if [ -d "${SCRIPT_DIR}/frontend" ]; then
    STATIC_DIR_ARG="--static-dir ${SCRIPT_DIR}/frontend"
fi

echo "Starting Routa HTTP Server on ${ROUTA_HOST:-127.0.0.1}:${ROUTA_PORT:-3210}..."
exec routa server --host "${ROUTA_HOST:-127.0.0.1}" --port "${ROUTA_PORT:-3210}" --db "${ROUTA_DB_PATH:-${SCRIPT_DIR}/routa.db}" ${STATIC_DIR_ARG}
