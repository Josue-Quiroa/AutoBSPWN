#!/usr/bin/env bash
# AutoBSPWN v3.4.5 — clock for polybar (click → calendar.sh). Zero forks via printf %()T.
# Default "%a %d %b · %H:%M"; e.g. AUTOBSPWN_CLOCK_FMT="%H:%M" in ~/.xprofile
# AB_BAR_COMPACT=1 (narrow monitor, set by launch.sh): time only
if [ "${AB_BAR_COMPACT:-0}" = 1 ]; then def="%H:%M"; else def="%a %d %b · %H:%M"; fi
printf "󰥔 %(${AUTOBSPWN_CLOCK_FMT:-$def})T\n" -1
