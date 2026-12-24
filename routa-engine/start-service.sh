#!/usr/bin/env bash
set -e

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [ -f "$SCRIPT_DIR/../.env" ]; then
    set -o allexport
    source "$SCRIPT_DIR/../.env"
    set +o allexport
fi
if [ -f "$SCRIPT_DIR/.env" ]; then
    set -o allexport
    source "$SCRIPT_DIR/.env"
    set +o allexport
fi

export PATH="$HOME/.local/bin:$PATH"
export ROUTA_DB_PATH="${SCRIPT_DIR}/routa.db"
export ROUTA_T3_DB_PATH="${SCRIPT_DIR}/t3_gateway.db"
export ROUTA_HOST="${ROUTA_HOST:-127.0.0.1}"
export ROUTA_PORT="${ROUTA_PORT:-3210}"
export ROUTA_API_URL="${ROUTA_API_URL:-http://${ROUTA_HOST}:${ROUTA_PORT}}"
export ROUTA_T3_PORT="${ROUTA_T3_PORT:-3211}"
export ROUTA_SPECIALISTS_RESOURCE_DIR="${ROUTA_SPECIALISTS_RESOURCE_DIR:-${SCRIPT_DIR}/resources/specialists}"

echo "Starting Routa Engine Unified Service..."
echo "  - Routa Web/Kanban UI: http://${ROUTA_HOST}:${ROUTA_PORT}"
echo "  - Routa T3 REST Gateway: http://${ROUTA_HOST}:${ROUTA_T3_PORT}"

# Start Routa HTTP Server
STATIC_DIR_ARG=""
if [ -d "${SCRIPT_DIR}/frontend" ]; then
    STATIC_DIR_ARG="--static-dir ${SCRIPT_DIR}/frontend"
fi

routa --db "${ROUTA_DB_PATH}" server --host "${ROUTA_HOST}" --port "${ROUTA_PORT}" ${STATIC_DIR_ARG} &
ROUTA_PID=$!

# Start Routa T3 Gateway
if [ -f "${SCRIPT_DIR}/.venv/bin/python" ]; then
    "${SCRIPT_DIR}/.venv/bin/python" "${SCRIPT_DIR}/t3_gateway.py" &
    T3_PID=$!
else
    python3 "${SCRIPT_DIR}/t3_gateway.py" &
    T3_PID=$!
fi

cleanup() {
    echo "Stopping Routa Engine services (PID $ROUTA_PID, $T3_PID)..."
    kill $ROUTA_PID $T3_PID 2>/dev/null || true
}
trap cleanup SIGINT SIGTERM

wait $ROUTA_PID $T3_PID
