#!/bin/sh
set -e

BIN="/usr/bin/nefertiti-security-manager"
if [ -x "$BIN" ] && command -v setcap >/dev/null 2>&1; then
    setcap cap_net_raw,cap_net_admin=eip "$BIN" || true
fi

exit 0
