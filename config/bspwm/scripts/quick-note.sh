#!/usr/bin/env bash
# AutoBSPWN v3.4.5 — quick notes popup wrapper (Super+Alt+n · CLI handled by `autobspwn note`)
#   quick-note.sh                 popup (rofi, yad as fallback) · Alt+d = ver / borrar notas
#   quick-note.sh --manage        popup to view / delete (multi-select, confirmation)
#   quick-note.sh <texto…> | --list | --path | --rm | --rm-all   → delegated to `autobspwn note`
# shellcheck source=/dev/null
. "$(dirname "$(readlink -f "$0")")/lib.sh"

_ab_bin() {
  local here b
  here=$(dirname "$(readlink -f "$0")")
  for b in "${AUTOBSPWN_BIN:-}" "$HOME/.local/bin/autobspwn" \
           "$here/../../../target/release/autobspwn" "$here/../../../target/debug/autobspwn"; do
    [ -n "$b" ] && [ -x "$b" ] && { printf '%s\n' "$b"; return 0; }
  done
  command -v autobspwn 2>/dev/null
}
AB_BIN=$(_ab_bin) || { ab_notify "Falta el binario autobspwn"; exit 127; }

# Non-interactive CLI operations go straight to Rust (zero bash parsing overhead)
case "${1:-}" in
  ""|--manage|-m) ;;
  *) exec "$AB_BIN" note "$@" ;;
esac

ip=$(ab_focus_ip 2>/dev/null || true)
ab_is_ipv4 "$ip" || ip=''
name=$(ab_focus_name 2>/dev/null || true)
F=$("$AB_BIN" note --path)
dest=${F/#"$HOME"/\~}

where() { if [ -n "$ip" ]; then echo "${name:+$name · }$ip → notes.md"; else echo "sin target → ~/notes/inbox.md"; fi; }

gui_confirm() {   # gui_confirm <question> [word]
  local a
  if ab_has rofi; then
    if [ -n "${2:-}" ]; then
      a=$(printf '' | rofi -dmenu -p "Escribe $2" -mesg "$(ab_markup_escape "$1")" \
            -theme-str 'listview {lines: 0;}' 2>/dev/null) || return 1
      [ "$a" = "$2" ]
    else
      a=$(printf 'No\nSí, borrar\n' | rofi -dmenu -i -no-custom -format i -p "Confirmar" \
            -mesg "$(ab_markup_escape "$1")" 2>/dev/null) || return 1
      [ "$a" = 1 ]
    fi
  elif ab_has yad; then
    if [ -n "${2:-}" ]; then
      a=$(yad --entry --title "Confirmar" --text "$1\nEscribe $2 para confirmar" 2>/dev/null) || return 1
      [ "$a" = "$2" ]
    else
      yad --question --title "Confirmar" --text "$1" --button "No:1" --button "Sí, borrar:0" 2>/dev/null
    fi
  else
    return 1
  fi
}

manage() {
  local max sel n rc
  local -a raw_notes=() nums=() valid=()
  mapfile -t raw_notes < <("$AB_BIN" note --raw)
  max=${#raw_notes[@]}
  if [ "$max" -eq 0 ]; then ab_notify "No hay notas en $dest" "Notas"; return 0; fi
  if ab_has rofi; then
    sel=$({ printf '󰆴 Borrar TODAS las notas (%s)\n' "$max"; printf '%s\n' "${raw_notes[@]}"; } |
          rofi -dmenu -i -no-custom -multi-select -format i -p "󰆴 Borrar" \
            -mesg "$(ab_markup_escape "$(where) · Shift+Enter marca varias · Enter borra")" 2>/dev/null) || return 0
    mapfile -t nums <<<"$sel"
  elif ab_has yad; then
    sel=$(printf '%s\n' "${raw_notes[@]}" | awk '{ print "FALSE"; print NR; print }' |
          yad --list --checklist --title "Notas — $(where)" --column "" --column "#" --column "Nota" \
              --print-column 2 --separator '' --width 760 --height 420 \
              --button "Borrar TODAS:2" --button "Borrar marcadas:0" --button "Cerrar:1" 2>/dev/null)
    rc=$?
    case "$rc" in
      2) nums=(0) ;;
      0) mapfile -t nums < <(awk 'NF' <<<"$sel") ;;
      *) return 0 ;;
    esac
  else
    ab_notify "Instala rofi o yad (o usa: note --list / note --rm N)" "Notas"; return 1
  fi
  for n in "${nums[@]}"; do
    if [ "$n" = 0 ]; then
      gui_confirm "Vas a borrar TODAS las notas ($max) de $dest. No se puede deshacer." BORRAR || return 0
      "$AB_BIN" note --rm-all --yes --quiet
      ab_notify "Borradas todas las notas ($max) de $dest" "Notas"
      return 0
    fi
  done
  for n in "${nums[@]}"; do [[ $n =~ ^[0-9]+$ ]] && (( n >= 1 && n <= max )) && valid+=("$n"); done
  [ ${#valid[@]} -gt 0 ] || return 0
  gui_confirm "¿Borrar ${#valid[@]} nota(s) de $dest?" || return 0
  "$AB_BIN" note --rm --yes --quiet "${valid[@]}"
  ab_notify "${#valid[@]} nota(s) borrada(s) de $dest" "Notas"
}

ask() {
  local w out rc count
  w=$(where)
  count=$("$AB_BIN" note --raw | wc -l)
  if ab_has rofi; then
    out=$(printf '' | rofi -dmenu -p "󰠮 Nota" -kb-custom-1 'Alt+d' \
          -mesg "$(ab_markup_escape "$w · Enter guarda · Alt+d ver / borrar notas ($count)")" \
          -theme-str 'listview {lines: 0;} window {width: 640px;}' 2>/dev/null); rc=$?
    [ "$rc" = 10 ] && return 3
    [ "$rc" = 0 ] || return 1
  elif ab_has yad; then
    out=$(yad --entry --title "Nota rápida" --text "$w" --width 520 \
          --button "Ver / borrar notas:3" --button "Cancelar:1" --button "Guardar:0" 2>/dev/null); rc=$?
    [ "$rc" = 3 ] && return 3
    [ "$rc" = 0 ] || return 1
  else
    ab_notify "Instala rofi o yad para las notas rápidas (o usa: note <texto>)"
    return 1
  fi
  printf '%s\n' "$out"
}

if [ "${1:-}" = --manage ] || [ "${1:-}" = -m ]; then
  manage
else
  text=$(ask); rc=$?
  if [ "$rc" = 3 ]; then manage
  elif [ "$rc" = 0 ]; then "$AB_BIN" note -- "$text" || exit 1
  fi
fi
exit 0
