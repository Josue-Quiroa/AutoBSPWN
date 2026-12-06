#!/usr/bin/env bash
# AutoBSPWN v3.4.5 — local IP for polybar (left click copies it)
# shellcheck source=/dev/null
. "$(dirname "$0")/libcolors.sh"
copy(){ printf '%s' "$1" | xclip -selection clipboard 2>/dev/null || printf '%s' "$1" | xsel -ib 2>/dev/null || true; }
IP=
if command -v ip >/dev/null 2>&1; then
  route_out=$(ip -4 route get 1.1.1.1 2>/dev/null || true)
  if [[ "$route_out" =~ src[[:space:]]+([^[:space:]]+) ]]; then
    IP=${BASH_REMATCH[1]}
  fi
fi
if [ -z "$IP" ]; then
  read -r IP _ < <(hostname -I 2>/dev/null || true)
fi
IP=${IP//%/}
[ -z "$IP" ] && IP=offline
if [ "${1:-}" = --copy ]; then
  present_mode && exit 0
  copy "$IP"
  command -v notify-send >/dev/null 2>&1 && notify-send AutoBSPWN "ETH: $IP"
  exit 0
fi
muted=$(polycolor muted '#6c7086')
blue=$(polycolor secondary '#89b4fa')
if present_mode && [ "$IP" != offline ]; then
  echo "%{F$blue}%{F-} %{F$muted}oculto%{F-}"
elif [ "$IP" = offline ]; then
  echo "%{F$muted}󰌙%{F-} offline"
else
  echo "%{F$blue}%{F-} $IP"
fi
