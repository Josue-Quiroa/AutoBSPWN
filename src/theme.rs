use std::collections::{BTreeSet, HashMap};
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use crate::paths;
use crate::util;

const THEME_HELP: &str = "\
AutoBSPWN v3.4.5 — theme-sync: one theme for polybar, bspwm, kitty, rofi, dunst, eww, lock & wallpaper
  theme-sync <tema>        aplicar (amethyst | mocha | macchiato | frappe | tokyonight | nord |
                           gruvbox | dracula | rosepine | hacker | los tuyos)
  theme-sync --next|--prev ciclar (Super+Shift+t)
  theme-sync --menu        selector rofi (Super+Alt+t)
  theme-sync --apply       reaplicar el tema actual (tras reinstalar)
  theme-sync --list | --current
  --no-reload              sólo escribe archivos (lo usa Install.sh fuera de X)";

const STOCK_THEMES: &[&str] = &[
    "amethyst",
    "mocha",
    "macchiato",
    "frappe",
    "tokyonight",
    "nord",
    "gruvbox",
    "dracula",
    "rosepine",
    "hacker",
];

#[derive(Debug, Clone)]
pub struct ThemeVars {
    pub bg: String,
    pub bg_alt: String,
    pub fg: String,
    pub muted: String,
    pub accent: String,
    pub accent2: String,
    pub urgent: String,
    pub success: String,
    pub crust: String,
    pub rofi_bg_alpha: String,
    pub border_focused: String,
    pub border_normal: String,
    pub border_active: String,
    pub presel: String,
    pub k_cursor: String,
    pub k_sel_bg: String,
    pub k_url: String,
    pub k_colors: Vec<String>,
    pub shade1: String,
    pub shade2: String,
    pub shade3: String,
    pub on_shade: String,
    pub on_shade_dim: String,
    pub wall: String,
}

impl Default for ThemeVars {
    fn default() -> Self {
        Self {
            bg: "#1e1e2e".into(),
            bg_alt: "#313244".into(),
            fg: "#cdd6f4".into(),
            muted: "#6c7086".into(),
            accent: "#cba6f7".into(),
            accent2: "#89b4fa".into(),
            urgent: "#f38ba8".into(),
            success: "#a6e3a1".into(),
            crust: "#11111b".into(),
            rofi_bg_alpha: "ee".into(),
            border_focused: "#cba6f7".into(),
            border_normal: "#313244".into(),
            border_active: "#89b4fa".into(),
            presel: "#a6e3a1".into(),
            k_cursor: "#f5e0dc".into(),
            k_sel_bg: "#f5e0dc".into(),
            k_url: "#89b4fa".into(),
            k_colors: vec![
                "#45475a".into(),
                "#f38ba8".into(),
                "#a6e3a1".into(),
                "#f9e2af".into(),
                "#89b4fa".into(),
                "#f5c2e7".into(),
                "#94e2d5".into(),
                "#bac2de".into(),
                "#585b70".into(),
                "#f38ba8".into(),
                "#a6e3a1".into(),
                "#f9e2af".into(),
                "#89b4fa".into(),
                "#f5c2e7".into(),
                "#94e2d5".into(),
                "#a6adc8".into(),
            ],
            shade1: "#cba6f7".into(),
            shade2: "#89b4fa".into(),
            shade3: "#313244".into(),
            on_shade: "#11111b".into(),
            on_shade_dim: "#6c7086".into(),
            wall: String::new(),
        }
    }
}

/// Safe declarative parser for `.theme` files — NEVER executes shell code!
/// Supports `KEY="val"; KEY2="val2"` and multi-line `K_COLORS=( ... )`.
pub fn parse_theme_file(path: &Path) -> Option<ThemeVars> {
    let content = fs::read_to_string(path).ok()?;
    let mut vars: HashMap<String, String> = HashMap::new();
    let mut k_colors: Option<Vec<String>> = None;

    // Strip full-line comments
    let mut cleaned = String::new();
    for line in content.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') || trimmed.is_empty() {
            continue;
        }
        cleaned.push_str(line);
        cleaned.push('\n');
    }

    let bytes = cleaned.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Skip whitespace / semicolons
        while i < bytes.len()
            && (bytes[i].is_ascii_whitespace() || bytes[i] == b';')
        {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b'#' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Parse identifier
        let key_start = i;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            i += 1;
        }
        let key = &cleaned[key_start..i];
        if key.is_empty() || i >= bytes.len() || bytes[i] != b'=' {
            while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b';' {
                i += 1;
            }
            continue;
        }
        i += 1; // skip '='
        if i < bytes.len() && bytes[i] == b'(' {
            // Array: K_COLORS=("..." "...")
            i += 1;
            let mut items = Vec::new();
            while i < bytes.len() && bytes[i] != b')' {
                while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i >= bytes.len() || bytes[i] == b')' {
                    break;
                }
                let val = parse_token(&cleaned, &mut i);
                if !val.is_empty() {
                    items.push(val);
                }
            }
            if i < bytes.len() && bytes[i] == b')' {
                i += 1;
            }
            if key == "K_COLORS" && !items.is_empty() {
                k_colors = Some(items);
            }
        } else {
            let val = parse_token(&cleaned, &mut i);
            vars.insert(key.to_string(), val);
        }
    }

    let mut t = ThemeVars::default();
    let get = |k: &str, fallback: &str| -> String {
        vars.get(k)
            .cloned()
            .unwrap_or_else(|| fallback.to_string())
    };
    t.bg = get("BG", &t.bg);
    t.bg_alt = get("BG_ALT", &t.bg_alt);
    t.fg = get("FG", &t.fg);
    t.muted = get("MUTED", &t.muted);
    t.accent = get("ACCENT", &t.accent);
    t.accent2 = get("ACCENT2", &t.accent2);
    t.urgent = get("URGENT", &t.urgent);
    t.success = get("SUCCESS", &t.success);
    t.crust = get("CRUST", &t.crust);
    t.rofi_bg_alpha = get("ROFI_BG_ALPHA", &t.rofi_bg_alpha);
    t.border_focused = get("BORDER_FOCUSED", &t.accent);
    t.border_normal = get("BORDER_NORMAL", &t.bg_alt);
    t.border_active = get("BORDER_ACTIVE", &t.accent2);
    t.presel = get("PRESEL", &t.success);
    t.k_cursor = get("K_CURSOR", &t.k_cursor);
    t.k_sel_bg = get("K_SEL_BG", &t.k_sel_bg);
    t.k_url = get("K_URL", &t.accent2);
    if let Some(kc) = k_colors {
        t.k_colors = kc;
    }
    t.shade1 = get("SHADE1", &t.accent);
    t.shade2 = get("SHADE2", &t.accent2);
    t.shade3 = get("SHADE3", &t.bg_alt);
    t.on_shade = get("ON_SHADE", &t.crust);
    t.on_shade_dim = get("ON_SHADE_DIM", &t.muted);
    t.wall = get("WALL", "");
    Some(t)
}

fn parse_token(s: &str, i: &mut usize) -> String {
    let bytes = s.as_bytes();
    if *i >= bytes.len() {
        return String::new();
    }
    if bytes[*i] == b'"' || bytes[*i] == b'\'' {
        let quote = bytes[*i];
        *i += 1;
        let start = *i;
        while *i < bytes.len() && bytes[*i] != quote {
            *i += 1;
        }
        let val = s[start..*i].to_string();
        if *i < bytes.len() && bytes[*i] == quote {
            *i += 1;
        }
        val
    } else {
        let start = *i;
        while *i < bytes.len()
            && !bytes[*i].is_ascii_whitespace()
            && bytes[*i] != b';'
            && bytes[*i] != b')'
        {
            *i += 1;
        }
        s[start..*i].to_string()
    }
}

fn list_themes() -> Vec<String> {
    let pb = paths::polybar_dir().join("themes");
    let bw = paths::bspwm_dir().join("themes");
    let mut found = BTreeSet::new();
    if let Ok(entries) = fs::read_dir(&pb) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("ini") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    if bw.join(format!("{stem}.theme")).is_file() {
                        found.insert(stem.to_string());
                    }
                }
            }
        }
    }
    let mut ordered = Vec::new();
    for &stock in STOCK_THEMES {
        if found.remove(stock) {
            ordered.push(stock.to_string());
        }
    }
    for extra in found {
        ordered.push(extra);
    }
    ordered
}

fn theme_desc(name: &str) -> String {
    let p = paths::bspwm_dir().join(format!("themes/{name}.theme"));
    let Ok(content) = fs::read_to_string(p) else {
        return name.to_string();
    };
    let first = content.lines().next().unwrap_or("");
    if let Some(rest) = first.strip_prefix("# AutoBSPWN theme:") {
        let trimmed = rest.trim();
        let before_dash = trimmed.split(" — ").next().unwrap_or(trimmed);
        let before_paren = before_dash.split(" (").next().unwrap_or(before_dash);
        if !before_paren.is_empty() {
            return before_paren.to_string();
        }
    }
    name.to_string()
}

pub fn current_theme() -> String {
    let state = paths::polybar_dir().join(".current-theme");
    fs::read_to_string(state)
        .ok()
        .map(|s| s.chars().filter(|c| !c.is_whitespace()).collect::<String>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "amethyst".to_string())
}

fn step_theme(delta: isize) -> Option<String> {
    let list = list_themes();
    if list.is_empty() {
        return None;
    }
    let cur = current_theme();
    let n = list.len() as isize;
    for (idx, t) in list.iter().enumerate() {
        if t == &cur {
            let next = ((idx as isize + delta) % n + n) % n;
            return Some(list[next as usize].clone());
        }
    }
    Some(list[0].clone())
}

fn write_kitty(theme_name: &str, t: &ThemeVars) {
    let d = paths::config_dir().join("kitty");
    let _ = fs::create_dir_all(&d);
    let mut out = String::new();
    out.push_str(&format!(
        "# Generado por theme-sync ({theme_name}). No editar: se sobrescribe.\n"
    ));
    out.push_str(&format!("foreground {}\n", t.fg));
    out.push_str(&format!("background {}\n", t.bg));
    out.push_str(&format!("selection_foreground {}\n", t.bg));
    out.push_str(&format!("selection_background {}\n", t.k_sel_bg));
    out.push_str(&format!("cursor {}\n", t.k_cursor));
    out.push_str(&format!("cursor_text_color {}\n", t.bg));
    out.push_str(&format!("url_color {}\n", t.k_url));
    out.push_str(&format!("active_border_color {}\n", t.accent));
    out.push_str(&format!("inactive_border_color {}\n", t.bg_alt));
    out.push_str(&format!("active_tab_foreground   {}\n", t.bg));
    out.push_str(&format!("active_tab_background   {}\n", t.accent));
    out.push_str(&format!("inactive_tab_foreground {}\n", t.fg));
    out.push_str(&format!("inactive_tab_background {}\n", t.bg_alt));
    out.push_str(&format!("tab_bar_background      {}\n", t.bg));
    for (i, c) in t.k_colors.iter().enumerate() {
        out.push_str(&format!("color{i:<2} {c}\n"));
    }
    let _ = util::atomic_write(&d.join("theme.conf"), out.as_bytes(), None);

    let kconf = d.join("kitty.conf");
    if let Ok(existing) = fs::read_to_string(&kconf) {
        let has_inc = existing.lines().any(|l| {
            let mut w = l.split_whitespace();
            w.next() == Some("include") && w.next() == Some("theme.conf")
        });
        if !has_inc {
            if let Ok(mut f) = OpenOptions::new().append(true).open(&kconf) {
                let _ = write!(f, "\n# AutoBSPWN theme-sync\ninclude theme.conf\n");
            }
        }
    }
}

fn write_rofi(theme_name: &str, t: &ThemeVars) {
    let d = paths::config_dir().join("rofi");
    let _ = fs::create_dir_all(&d);
    let out = format!(
        "/* Generado por theme-sync ({theme_name}). No editar: se sobrescribe. */\n\
* {{\n\
  bg:     {}{};\n\
  bg-alt: {};\n\
  fg:     {};\n\
  accent: {};\n\
  accent2: {};\n\
  muted:  {};\n\
  urgent: {};\n\
  on-accent: {};\n\
  shade1: {};\n\
  shade2: {};\n\
  shade3: {};\n\
  on-shade: {};\n\
  on-shade-dim: {};\n\
  transparent: #00000000;\n\
}}\n",
        t.bg,
        t.rofi_bg_alpha,
        t.bg_alt,
        t.fg,
        t.accent,
        t.accent2,
        t.muted,
        t.urgent,
        t.crust,
        t.shade1,
        t.shade2,
        t.shade3,
        t.on_shade,
        t.on_shade_dim
    );
    let _ = util::atomic_write(&d.join("colors.rasi"), out.as_bytes(), None);
}

fn write_dunst(theme_name: &str, t: &ThemeVars) {
    let f = paths::config_dir().join("dunst/dunstrc");
    let Ok(existing) = fs::read_to_string(&f) else {
        return;
    };
    let mut out = String::with_capacity(existing.len() + 512);
    let mut skip = false;
    for line in existing.lines() {
        if line.starts_with("# >>> autobspwn-theme") {
            skip = true;
            continue;
        }
        if line.starts_with("# <<< autobspwn-theme") {
            skip = false;
            continue;
        }
        if !skip {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str(&format!(
        "# >>> autobspwn-theme (theme-sync: {theme_name}) — no editar este bloque\n\
[urgency_low]\n\
    background = \"{}\"\n\
    foreground = \"{}\"\n\
    frame_color = \"{}\"\n\
    timeout = 4\n\
\n\
[urgency_normal]\n\
    background = \"{}\"\n\
    foreground = \"{}\"\n\
    frame_color = \"{}\"\n\
    timeout = 7\n\
\n\
[urgency_critical]\n\
    background = \"{}\"\n\
    foreground = \"{}\"\n\
    frame_color = \"{}\"\n\
    timeout = 0\n\
# <<< autobspwn-theme\n",
        t.bg, t.fg, t.muted, t.bg, t.fg, t.accent, t.bg, t.urgent, t.urgent
    ));
    let _ = util::atomic_write(&f, out.as_bytes(), None);
}

fn write_jgmenu(theme_name: &str, t: &ThemeVars) {
    let d = paths::config_dir().join("jgmenu");
    let f = d.join("jgmenurc");
    if f.is_file() {
        if let Ok(cur) = fs::read_to_string(&f) {
            if !cur.contains("autobspwn-managed") {
                return;
            }
        }
    }
    let out = format!(
        "# autobspwn-managed (theme-sync: {theme_name}) — borra esta línea para personalizarlo a mano\n\
position_mode = pointer\n\
menu_width = 230\n\
menu_padding_top = 8\n\
menu_padding_right = 8\n\
menu_padding_bottom = 8\n\
menu_padding_left = 8\n\
menu_radius = 10\n\
menu_border = 1\n\
item_height = 28\n\
item_padding_x = 10\n\
item_radius = 6\n\
sep_height = 7\n\
font = JetBrainsMono Nerd Font 10\n\
icon_size = 16\n\
icon_theme = Papirus-Dark\n\
color_menu_bg = {} 96\n\
color_menu_border = {} 90\n\
color_norm_bg = {} 0\n\
color_norm_fg = {} 100\n\
color_sel_bg = {} 100\n\
color_sel_fg = {} 100\n\
color_sel_border = {} 100\n\
color_sep_fg = {} 60\n",
        t.bg, t.accent, t.bg, t.fg, t.shade3, t.on_shade, t.shade3, t.muted
    );
    let _ = util::atomic_write(&f, out.as_bytes(), None);
}

fn write_eww(theme_name: &str, t: &ThemeVars) {
    let d = paths::config_dir().join("eww");
    if !d.is_dir() {
        return;
    }
    let f = d.join("colors.scss");
    if f.is_file() {
        if let Ok(cur) = fs::read_to_string(&f) {
            if !cur.lines().next().unwrap_or("").contains("AutoBSPWN") {
                return;
            }
        }
    }
    let kc = |idx: usize| -> &str {
        t.k_colors
            .get(idx)
            .map(String::as_str)
            .unwrap_or("#cdd6f4")
    };
    let out = format!(
        "// AutoBSPWN — eww dashboard colors ({theme_name}). theme-sync rewrites this file.\n\
$bg: {};\n\
$bg-alt: {};\n\
$fg: {};\n\
$muted: {};\n\
$accent: {};\n\
$accent2: {};\n\
$urgent: {};\n\
$success: {};\n\
$crust: {};\n\
$red: {};\n\
$green: {};\n\
$yellow: {};\n\
$blue: {};\n\
$magenta: {};\n\
$cyan: {};\n",
        t.bg,
        t.bg_alt,
        t.fg,
        t.muted,
        t.accent,
        t.accent2,
        t.urgent,
        t.success,
        t.crust,
        kc(1),
        kc(2),
        kc(3),
        kc(4),
        kc(5),
        kc(6)
    );
    let _ = util::atomic_write(&f, out.as_bytes(), None);

    if util::has_cmd("eww") {
        let alive = Command::new("eww")
            .args(["-c", &d.display().to_string(), "ping"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if alive {
            let _ = Command::new("eww")
                .args(["-c", &d.display().to_string(), "reload"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

fn drop_betterlockscreen_rc() {
    let dir = paths::config_dir().join("betterlockscreen");
    let f = dir.join("betterlockscreenrc");
    if let Ok(cur) = fs::read_to_string(&f) {
        if cur.contains("autobspwn-managed") {
            let _ = fs::remove_file(&f);
            let _ = fs::remove_dir(&dir);
        }
    }
}

fn backfill_polybar_colors() {
    let f = paths::polybar_dir().join("colors.ini");
    let Ok(mut content) = fs::read_to_string(&f) else {
        return;
    };
    let lookup = |k: &str, text: &str| -> Option<String> {
        for line in text.lines() {
            if let Some((lhs, rhs)) = line.split_once('=') {
                if lhs.trim() == k {
                    let v = rhs.trim();
                    if !v.is_empty() {
                        return Some(v.to_string());
                    }
                }
            }
        }
        None
    };
    let mut extra = String::new();
    for key in ["island", "island-alt", "island-fg"] {
        if lookup(key, &content).is_some() {
            continue;
        }
        let val = match key {
            "island" => lookup("surface0", &content)
                .or_else(|| lookup("background-alt", &content)),
            "island-alt" => lookup("surface1", &content)
                .or_else(|| lookup("background-alt", &content)),
            "island-fg" => lookup("foreground", &content),
            _ => None,
        }
        .unwrap_or_else(|| "#2a2a36".to_string());
        extra.push_str(&format!("{key}={val}\n"));
    }
    if !extra.is_empty() {
        if !content.ends_with('\n') {
            content.push('\n');
        }
        content.push_str(&extra);
        let _ = util::atomic_write(&f, content.as_bytes(), None);
    }
}

fn theme_wall(theme_name: &str, t: &ThemeVars) -> Option<PathBuf> {
    let bw = paths::bspwm_dir();
    if bw.join(".no-theme-wall").is_file() {
        return None;
    }
    let walls = bw.join("walls");
    for ext in ["png", "jpg", "jpeg", "webp"] {
        let p = walls.join(format!("{theme_name}.{ext}"));
        if p.is_file() {
            return Some(p);
        }
    }
    if !t.wall.is_empty() {
        let p = walls.join(&t.wall);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn write_fehbg(wall: &Path) {
    let w = wall.display().to_string().replace('\'', "'\\''");
    let content = format!("#!/bin/sh\nfeh --no-fehbg --bg-fill '{w}'\n");
    let fehbg = paths::home_dir().join(".fehbg");
    if util::atomic_write(&fehbg, content.as_bytes(), Some(0o755)).is_ok() {
        let _ = fs::set_permissions(&fehbg, fs::Permissions::from_mode(0o755));
    }
}

fn reload_all(theme_name: &str, t: &ThemeVars) {
    if env::var("DISPLAY").unwrap_or_default().is_empty() {
        return;
    }
    if util::has_cmd("bspc")
        && Command::new("bspc")
            .args(["query", "-M"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    {
        for (k, v) in [
            ("focused_border_color", &t.border_focused),
            ("normal_border_color", &t.border_normal),
            ("active_border_color", &t.border_active),
            ("presel_feedback_color", &t.presel),
        ] {
            let _ = Command::new("bspc")
                .args(["config", k, v])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    let _ = util::pkill_user_exact(Some("-USR1"), "kitty");

    if util::pgrep_user_exact("dunst") {
        let reloaded = util::has_cmd("dunstctl")
            && Command::new("dunstctl")
                .arg("reload")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
        if !reloaded {
            let _ = util::pkill_user_exact(None, "dunst");
            thread::sleep(Duration::from_millis(200));
            let _ = Command::new("dunst")
                .args([
                    "-config",
                    &paths::config_dir().join("dunst/dunstrc").display().to_string(),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
    }

    if util::has_cmd("feh") {
        if let Some(w) = theme_wall(theme_name, t) {
            let _ = Command::new("feh")
                .args(["--no-fehbg", "--bg-fill"])
                .arg(&w)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            write_fehbg(&w);
        }
    }

    let lock_sh = paths::bspwm_dir().join("scripts/lock.sh");
    if util::is_executable_file(&lock_sh) {
        let _ = Command::new("setsid")
            .arg("-f")
            .arg(&lock_sh)
            .arg("--update")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }

    if util::pgrep_user_exact("polybar")
        || !env::var("AUTOBSPWN_FORCE_BAR").unwrap_or_default().is_empty()
    {
        let launch = paths::polybar_dir().join("launch.sh");
        if util::is_executable_file(&launch) {
            let _ = Command::new("setsid")
                .arg("-f")
                .arg(&launch)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        } else {
            let _ = Command::new("polybar-msg")
                .args(["cmd", "restart"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

fn apply_theme(name: &str, reload: bool) -> i32 {
    let pb = paths::polybar_dir();
    let bw = paths::bspwm_dir();
    let ini = pb.join(format!("themes/{name}.ini"));
    let app = bw.join(format!("themes/{name}.theme"));

    if !ini.is_file() || !app.is_file() {
        let avail = list_themes().join(" ");
        println!("Tema no encontrado: {name} (disponibles: {avail})");
        return 1;
    }

    let Some(t) = parse_theme_file(&app) else {
        println!("Tema no encontrado: {name}");
        return 1;
    };

    if let Ok(ini_bytes) = fs::read(&ini) {
        let _ = util::atomic_write(&pb.join("colors.ini"), &ini_bytes, None);
    }
    backfill_polybar_colors();
    let _ = util::atomic_write(&pb.join(".current-theme"), format!("{name}\n").as_bytes(), None);
    write_kitty(name, &t);
    write_rofi(name, &t);
    write_dunst(name, &t);
    write_jgmenu(name, &t);
    write_eww(name, &t);
    drop_betterlockscreen_rc();

    if reload {
        reload_all(name, &t);
        util::notify(&format!("Tema: {name}"), "AutoBSPWN");
    } else if let Some(w) = theme_wall(name, &t) {
        let fehbg = paths::home_dir().join(".fehbg");
        if !fehbg.exists() {
            write_fehbg(&w);
        }
    }
    println!("Tema: {name}");
    0
}

pub fn run(raw_args: &[String]) -> i32 {
    let mut reload = true;
    let mut args: Vec<String> = Vec::new();
    for a in raw_args {
        if a == "--no-reload" {
            reload = false;
        } else {
            args.push(a.clone());
        }
    }

    let first = args.first().map(String::as_str).unwrap_or("");
    match first {
        "" | "-h" | "--help" => {
            println!("{THEME_HELP}");
            0
        }
        "--list" => {
            for t in list_themes() {
                println!("{t}");
            }
            0
        }
        "--current" => {
            println!("{}", current_theme());
            0
        }
        "--next" => match step_theme(1) {
            Some(t) => apply_theme(&t, reload),
            None => {
                println!("No hay temas en {}/themes", paths::polybar_dir().display());
                1
            }
        },
        "--prev" => match step_theme(-1) {
            Some(t) => apply_theme(&t, reload),
            None => {
                println!("No hay temas en {}/themes", paths::polybar_dir().display());
                1
            }
        },
        "--apply" => apply_theme(&current_theme(), reload),
        "--colors" => {
            // Safe key=value dump for bspwmrc / lock.sh (no shell sourcing of .theme files!)
            let name = args
                .get(1)
                .map(String::as_str)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .unwrap_or_else(current_theme);
            let app = paths::bspwm_dir().join(format!("themes/{name}.theme"));
            let t = parse_theme_file(&app).unwrap_or_default();
            println!("BG={}", t.bg);
            println!("FG={}", t.fg);
            println!("ACCENT={}", t.accent);
            println!("BORDER_NORMAL={}", t.border_normal);
            println!("BORDER_ACTIVE={}", t.border_active);
            println!("BORDER_FOCUSED={}", t.border_focused);
            println!("PRESEL={}", t.presel);
            0
        }
        "--menu" => {
            if !util::has_cmd("rofi") {
                println!("rofi no está instalado");
                return 1;
            }
            let cur = current_theme();
            let mut input = String::new();
            for t in list_themes() {
                let mark = if t == cur { "●" } else { " " };
                input.push_str(&format!("{mark} {t:<12} {}\n", theme_desc(&t)));
            }
            let mesg = util::markup_escape(&format!(
                "Actual: {cur} · polybar, bordes, kitty, rofi, dunst, dashboard, bloqueo y wallpaper"
            ));
            let Ok(mut child) = Command::new("rofi")
                .args(["-dmenu", "-i", "-p", "Tema", "-mesg", &mesg])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
            else {
                return 0;
            };
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(input.as_bytes());
            }
            let Ok(out) = child.wait_with_output() else {
                return 0;
            };
            if !out.status.success() {
                return 0;
            }
            let line = String::from_utf8_lossy(&out.stdout);
            let stripped: String = line.chars().skip(1).collect();
            let pick = stripped.split_whitespace().next().unwrap_or("");
            if !pick.is_empty() {
                apply_theme(pick, reload)
            } else {
                0
            }
        }
        opt if opt.starts_with('-') => {
            println!("Opción desconocida: {opt}");
            1
        }
        name => apply_theme(name, reload),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_declarative_theme_without_shell() {
        let tmp = std::env::temp_dir().join("ab_test_theme.theme");
        fs::write(
            &tmp,
            "# AutoBSPWN theme: Amethyst\n\
BG=\"#1b1b22\"; BG_ALT=\"#2a2a36\"; FG=\"#ececf4\"\n\
ACCENT=\"#9575cd\"\n\
K_COLORS=(\"#111111\" \"#222222\" \"#333333\")\n\
WALL=\"cherry.jpg\"\n",
        )
        .unwrap();
        let t = parse_theme_file(&tmp).unwrap();
        let _ = fs::remove_file(&tmp);
        assert_eq!(t.bg, "#1b1b22");
        assert_eq!(t.bg_alt, "#2a2a36");
        assert_eq!(t.accent, "#9575cd");
        assert_eq!(t.k_colors, vec!["#111111", "#222222", "#333333"]);
        assert_eq!(t.wall, "cherry.jpg");
    }
}
