use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{self, Read};

use crate::paths;
use crate::scope::{self, ScopeStatus};
use crate::state;
use crate::util;

// ---------------------------------------------------------------- setFocus
pub fn run_set_focus(args: &[String]) -> i32 {
    let Some(ip) = args.first().filter(|s| !s.is_empty()) else {
        println!("Uso: setFocus <ip> [nombre]");
        return 1;
    };
    let name_raw = args.get(1).map(String::as_str).unwrap_or("");
    let name = util::sanitize_tsv(name_raw, usize::MAX);

    if !util::is_ipv4(ip) {
        println!("IP inválida: {ip}");
        return 1;
    }

    let focus_ip_path = paths::focus_ip_file();
    let focus_name_path = paths::focus_name_file();
    if let Err(e) = util::atomic_write(&focus_ip_path, format!("{ip}\n").as_bytes(), None) {
        eprintln!("setFocus: no pude escribir {}: {e}", focus_ip_path.display());
        return 1;
    }

    if !name.is_empty() {
        let _ = util::atomic_write(&focus_name_path, format!("{name}\n").as_bytes(), None);
        if util::valid_target_name(&name) && util::hosts_lookup_name_for_ip(ip).is_empty() {
            println!("Tip: sudo sh -c 'echo \"{ip} {name}\" >> /etc/hosts'");
        }
    } else {
        let _ = fs::remove_file(&focus_name_path);
    }

    // Recent targets for the rofi Target HUD (newest first, unique by IP, max 20)
    let hist_path = paths::focus_history_file();
    let mut lines = Vec::with_capacity(20);
    lines.push(format!("{ip}\t{name}"));
    if let Ok(existing) = fs::read_to_string(&hist_path) {
        for line in existing.lines() {
            if lines.len() >= 20 {
                break;
            }
            let first = line.split('\t').next().unwrap_or("");
            if first != ip && !line.is_empty() {
                lines.push(line.to_string());
            }
        }
    }
    let mut body = lines.join("\n");
    body.push('\n');
    let _ = util::atomic_write(&hist_path, body.as_bytes(), None);

    let msg = if name.is_empty() {
        format!("Focus → {ip}")
    } else {
        format!("Focus → {name} {ip}")
    };
    util::notify_simple("AutoBSPWN", &msg);
    println!("{msg}");
    0
}

// ---------------------------------------------------------------- clearFocus
pub fn run_clear_focus(_args: &[String]) -> i32 {
    let _ = fs::remove_file(paths::focus_ip_file());
    let _ = fs::remove_file(paths::focus_name_file());
    util::notify("Focus limpiado", "AutoBSPWN");
    println!("Focus limpiado");
    0
}

// ---------------------------------------------------------------- targetFav
const TARGET_FAV_HELP: &str = "\
AutoBSPWN v3.4.5 — targetFav: saved targets (favorites) for the Target HUD.
  targetFav list                     ip<TAB>nombre<TAB>etiqueta (favoritos)
  targetFav add <ip> [nombre] [etiqueta...]   añade o actualiza (dedup por IP)
  targetFav rm <ip|nombre>           quita un favorito
  targetFav has <ip>                 exit 0 si la IP está en favoritos
  targetFav resolve <ip|nombre>      \"ip<TAB>nombre\" buscando en favoritos y en el historial
  targetFav use <ip|nombre>          resolve + setFocus (lo hace el target activo)
  targetFav init                     crea ~/.config/bspwm/targets.tsv con un ejemplo comentado
File: ~/.config/bspwm/targets.tsv (tab-separated, # = comment). History stays in
~/.config/bspwm/focus_history (written by setFocus). One ACTIVE target at a time (setFocus).";

#[derive(Debug, Clone)]
struct FavEntry {
    ip: String,
    name: String,
    tag: String,
}

fn read_favs() -> Vec<FavEntry> {
    let Ok(content) = fs::read_to_string(paths::targets_fav_file()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = line.split('\t');
        let ip = parts.next().unwrap_or("").to_string();
        if ip.is_empty() {
            continue;
        }
        let name = parts.next().unwrap_or("").to_string();
        let tag = parts.next().unwrap_or("").to_string();
        out.push(FavEntry { ip, name, tag });
    }
    out
}

fn fav_init() -> io::Result<()> {
    let fav = paths::targets_fav_file();
    if fav.is_file() {
        return Ok(());
    }
    if let Some(parent) = fav.parent() {
        fs::create_dir_all(parent)?;
    }
    let tpl = paths::bspwm_dir().join("templates/targets.tsv");
    if tpl.is_file() {
        fs::copy(&tpl, &fav)?;
    } else {
        fs::write(
            &fav,
            "# AutoBSPWN — targets guardados: ip<TAB>nombre<TAB>etiqueta opcional\n# 10.10.11.42\tcertified.htb\tHTB · AD\n",
        )?;
    }
    Ok(())
}

fn fav_resolve(key: &str) -> Option<(String, String)> {
    if key.is_empty() {
        return None;
    }
    for e in read_favs() {
        if e.ip == key || (!e.name.is_empty() && e.name.eq_ignore_ascii_case(key)) {
            return Some((e.ip, e.name));
        }
    }
    if let Ok(hist) = fs::read_to_string(paths::focus_history_file()) {
        for line in hist.lines() {
            let mut parts = line.split('\t');
            let ip = parts.next().unwrap_or("");
            if ip.is_empty() {
                continue;
            }
            let name = parts.next().unwrap_or("");
            if ip == key || (!name.is_empty() && name.eq_ignore_ascii_case(key)) {
                return Some((ip.to_string(), name.to_string()));
            }
        }
    }
    None
}

pub fn run_target_fav(args: &[String]) -> i32 {
    let cmd = args.first().map(String::as_str).unwrap_or("");
    match cmd {
        "" | "-h" | "--help" => {
            println!("{TARGET_FAV_HELP}");
            0
        }
        "init" => match fav_init() {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("targetFav: no puedo crear targets.tsv: {e}");
                1
            }
        },
        "list" => {
            for e in read_favs() {
                println!("{}\t{}\t{}", e.ip, e.name, e.tag);
            }
            0
        }
        "add" => {
            let Some(ip) = args.get(1).filter(|s| !s.is_empty()) else {
                eprintln!("targetFav: uso: targetFav add <ip> [nombre] [etiqueta]");
                return 1;
            };
            if !util::is_ipv4(ip) {
                eprintln!("targetFav: IP inválida: {ip}");
                return 1;
            }
            let name = args.get(2).map(String::as_str).unwrap_or("");
            if !name.is_empty() && !util::valid_target_name(name) {
                eprintln!("targetFav: Nombre inválido (letras, números, . _ -): {name}");
                return 1;
            }
            let raw_tag = if args.len() > 3 {
                args[3..].join(" ")
            } else {
                String::new()
            };
            let tag = util::sanitize_tsv(&raw_tag, 40);
            if let Err(e) = fav_init() {
                eprintln!("targetFav: no puedo crear {}: {e}", paths::targets_fav_file().display());
                return 1;
            }
            let fav_path = paths::targets_fav_file();
            let existing = fs::read_to_string(&fav_path).unwrap_or_default();
            let new_line = format!("{ip}\t{name}\t{tag}");
            let mut out = String::new();
            let mut replaced = false;
            for line in existing.lines() {
                let is_comment = line.trim_start().starts_with('#');
                let first = line.split('\t').next().unwrap_or("");
                if !is_comment && first == ip {
                    if !replaced {
                        out.push_str(&new_line);
                        out.push('\n');
                        replaced = true;
                    }
                    continue;
                }
                out.push_str(line);
                out.push('\n');
            }
            if !replaced {
                out.push_str(&new_line);
                out.push('\n');
            }
            if let Err(e) = util::atomic_write(&fav_path, out.as_bytes(), None) {
                eprintln!("targetFav: error guardando favoritos: {e}");
                return 1;
            }
            let mut msg = format!("Favorito: {ip}");
            if !name.is_empty() {
                msg.push(' ');
                msg.push_str(name);
            }
            if !tag.is_empty() {
                msg.push_str(" [");
                msg.push_str(&tag);
                msg.push(']');
            }
            println!("{msg}");
            0
        }
        "rm" | "del" | "remove" => {
            let Some(key) = args.get(1).filter(|s| !s.is_empty()) else {
                eprintln!("targetFav: uso: targetFav rm <ip|nombre>");
                return 1;
            };
            let fav_path = paths::targets_fav_file();
            let Ok(existing) = fs::read_to_string(&fav_path) else {
                eprintln!("targetFav: no hay favoritos");
                return 1;
            };
            let mut count = 0usize;
            let mut out = String::new();
            for line in existing.lines() {
                let is_comment = line.trim_start().starts_with('#');
                if !is_comment {
                    let mut parts = line.split('\t');
                    let f1 = parts.next().unwrap_or("");
                    let f2 = parts.next().unwrap_or("");
                    if f1 == key || f2 == key {
                        count += 1;
                        continue;
                    }
                }
                out.push_str(line);
                out.push('\n');
            }
            if count == 0 {
                eprintln!("targetFav: no está en favoritos: {key}");
                return 1;
            }
            if let Err(e) = util::atomic_write(&fav_path, out.as_bytes(), None) {
                eprintln!("targetFav: error guardando favoritos: {e}");
                return 1;
            }
            println!("Quitado de favoritos: {key}");
            0
        }
        "has" => {
            let ip = args.get(1).map(String::as_str).unwrap_or("");
            if read_favs().iter().any(|e| e.ip == ip) {
                0
            } else {
                1
            }
        }
        "resolve" => {
            let key = args.get(1).map(String::as_str).unwrap_or("");
            match fav_resolve(key) {
                Some((ip, name)) => {
                    println!("{ip}\t{name}");
                    0
                }
                None => 1,
            }
        }
        "use" => {
            let Some(key) = args.get(1).filter(|s| !s.is_empty()) else {
                eprintln!("targetFav: uso: targetFav use <ip|nombre>");
                return 1;
            };
            let (ip, name) = if let Some(pair) = fav_resolve(key) {
                pair
            } else if util::is_ipv4(key) {
                (
                    key.to_string(),
                    args.get(2).cloned().unwrap_or_default(),
                )
            } else {
                eprintln!("targetFav: no encuentro «{key}» en favoritos ni en el historial");
                return 1;
            };
            let mut sf_args = vec![ip];
            if !name.is_empty() {
                sf_args.push(name);
            }
            run_set_focus(&sf_args)
        }
        other => {
            eprintln!("targetFav: orden desconocida: {other} (targetFav --help)");
            1
        }
    }
}

// ---------------------------------------------------------------- extractHosts
pub fn run_extract_hosts(args: &[String]) -> i32 {
    let text = if let Some(path) = args.first().filter(|s| !s.is_empty()) {
        match fs::read_to_string(path) {
            Ok(s) => s,
            Err(_) => {
                eprintln!("No se puede leer: {path}");
                return 1;
            }
        }
    } else {
        let mut buf = String::new();
        if io::stdin().read_to_string(&mut buf).is_err() {
            return 1;
        }
        buf
    };

    let mut found = BTreeSet::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            let cand = &text[start..i];
            if is_valid_ipv4_loose(cand) {
                found.insert(cand.to_string());
            }
        } else {
            i += 1;
        }
    }
    for ip in found {
        println!("{ip}");
    }
    0
}

fn is_valid_ipv4_loose(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() != 4 {
        return false;
    }
    parts.iter().all(|p| {
        !p.is_empty()
            && p.len() <= 3
            && p.bytes().all(|b| b.is_ascii_digit())
            && p.parse::<u16>().map(|v| v <= 255).unwrap_or(false)
    })
}

// ---------------------------------------------------------------- bar-target (polybar focus_ip.sh)
pub fn run_bar_target(args: &[String]) -> i32 {
    let ip = util::focus_ip().unwrap_or_default();
    let mut name = util::focus_name().unwrap_or_default();

    match args.first().map(String::as_str).unwrap_or("") {
        "--clear" => {
            let _ = fs::remove_file(paths::focus_ip_file());
            let _ = fs::remove_file(paths::focus_name_file());
            util::notify("Focus limpiado", "AutoBSPWN");
            return 0;
        }
        "--copy" => {
            if ip.is_empty() || state::is_present() {
                return 0;
            }
            if util::copy_clipboard(&ip) {
                util::notify(&format!("Copiado: {ip}"), "AutoBSPWN");
            }
            return 0;
        }
        _ => {}
    }

    let compact = env::var("AB_BAR_COMPACT").as_deref() == Ok("1");
    let muted = util::polycolor("muted", "#6c7086");
    let alert = util::polycolor("alert", "#f38ba8");
    let fg = util::polycolor("foreground", "#cdd6f4");

    if ip.is_empty() {
        if compact {
            println!("%{{F{muted}}}󰓾%{{F-}}");
        } else {
            println!("%{{F{muted}}}󰓾 sin target%{{F-}}");
        }
        return 0;
    }

    if state::is_present() {
        println!("%{{F{muted}}}󰓾 target oculto%{{F-}}");
        return 0;
    }

    if name.is_empty() {
        if let Some(first) = util::hosts_lookup_name_for_ip(&ip).into_iter().next() {
            name = first;
        }
    }
    name = util::truncate_ellipsis(&name, 18);
    name = util::polybar_escape(&name);

    let safe_ip = if util::is_ipv4(&ip) || is_valid_ipv4_loose(&ip) {
        ip.clone()
    } else {
        "(IP inválida)".to_string()
    };

    if compact {
        name.clear();
    }

    let mut ports = String::new();
    if env::var("AUTOBSPWN_BAR_PORTS").as_deref() == Ok("1") && util::is_ipv4(&safe_ip) {
        let pf = paths::targets_root().join(&safe_ip).join("ports.txt");
        if let Ok(raw) = fs::read_to_string(&pf) {
            let clean: String = raw
                .chars()
                .take(200)
                .filter(|c| !c.is_whitespace() && *c != '%')
                .collect();
            ports = util::truncate_ellipsis(&clean, 22);
        }
    }

    let scope_out = if util::is_ipv4(&safe_ip) {
        scope::check_target(&safe_ip, None).status == ScopeStatus::OutOfScope
    } else {
        false
    };

    if scope_out {
        let mut out = format!("%{{F{alert}}}󰀦");
        if !name.is_empty() {
            out.push(' ');
            out.push_str(&name);
        }
        out.push(' ');
        out.push_str(&safe_ip);
        if !compact {
            out.push_str(" · fuera de scope");
        }
        out.push_str("%{F-}");
        println!("{out}");
        return 0;
    }

    let mut out = format!("%{{F{alert}}}󰓾%{{F-}}");
    if !name.is_empty() {
        out.push_str(&format!(" %{{F{fg}}}{name}%{{F-}}"));
    }
    out.push_str(&format!(" %{{F{muted}}}{safe_ip}%{{F-}}"));
    if !ports.is_empty() {
        out.push_str(&format!(" %{{F{muted}}}[{ports}]%{{F-}}"));
    }
    println!("{out}");
    0
}
