# shellcheck shell=bash
# AutoBSPWN v3.4.5 — shared theme colors for polybar scripts (source me; do not execute).
# Pure-Bash INI/state parser: zero awk forks per polybar poll tick.
_polycolor_raw() {
  local key="$1" def="$2" file="${HOME}/.config/polybar/colors.ini" line k v
  if [ -r "$file" ]; then
    while IFS='=' read -r k v; do
      k="${k#"${k%%[![:space:]]*}"}"; k="${k%"${k##*[![:space:]]}"}"
      if [ "$k" = "$key" ]; then
        v="${v#"${v%%[![:space:]]*}"}"; v="${v%"${v##*[![:space:]]}"}"
        [ -n "$v" ] && { printf '%s\n' "$v"; return 0; }
        break
      fi
    done <"$file"
  fi
  printf '%s\n' "$def"
}

polycolor() {
  local key="${1:-}" def="${2:-#cdd6f4}"
  [ -n "$key" ] || { printf '%s\n' "$def"; return 0; }
  if [ "${AB_PILL:-0}" = 1 ]; then
    case "$key" in
      muted) _polycolor_raw on-shade-dim "$(_polycolor_raw muted "$def")"; return 0 ;;
      alert|warning) ;;
      *) _polycolor_raw on-shade "$def"; return 0 ;;
    esac
  fi
  _polycolor_raw "$key" "$def"
}

# v3.4 presentation / recording mode (Super+F12): true when ~/.config/autobspwn/state has present=1
present_mode() {
  local f="${AUTOBSPWN_STATE:-$HOME/.config/autobspwn/state}" line val=''
  [ -r "$f" ] || return 1
  while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in
      present=*) val=${line#present=} ;;
    esac
  done <"$f"
  [ "$val" = 1 ]
}
