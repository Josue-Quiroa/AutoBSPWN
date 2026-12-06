#!/usr/bin/env bash
# AutoBSPWN v3.4.5 — Target HUD for polybar shim → autobspwn bar-target (Rust multicall binary)
set -euo pipefail
_ab_bin() {
  local here b
  here=$(dirname "$(readlink -f "$0")")
  for b in "${AUTOBSPWN_BIN:-}" "$HOME/.local/bin/autobspwn" \
           "$here/../../../target/release/autobspwn" "$here/../../../target/debug/autobspwn"; do
    [ -n "$b" ] && [ -x "$b" ] && { printf '%s\n' "$b"; return 0; }
  done
  command -v autobspwn 2>/dev/null
}
BIN=$(_ab_bin) || { echo "focus_ip.sh: falta el binario autobspwn" >&2; exit 127; }
exec "$BIN" bar-target "$@"
