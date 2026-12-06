use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::Local;

use crate::paths;
use crate::util;

const NOTE_HELP: &str = "\
AutoBSPWN v3.4.5 — quick notes (Super+Alt+n · or `note` in a terminal)
  quick-note.sh                 popup (rofi, yad as fallback): one line · Alt+d (rofi) or the
                                \"Ver / borrar\" button (yad) = list the notes and delete some
  quick-note.sh <texto…>        add a note without popup (use -- before text starting with -)
  quick-note.sh --list          numbered notes            --path   file in use
  quick-note.sh --rm N [M…]     delete notes N, M… (also 2,5 or 3-6); asks in a terminal
  quick-note.sh --rm-all        delete every note (asks to type BORRAR; --yes skips it)
  quick-note.sh --manage        popup to view / delete (multi-select, confirmation)";

/// Matches `- [YYYY-mm-dd HH:MM] ` (same rule as `NOTE_RE` in quick-note.sh).
pub fn is_note_line(line: &str) -> bool {
    let b = line.as_bytes();
    if b.len() < 22 {
        return false;
    }
    b[0] == b'-'
        && b[1] == b' '
        && b[2] == b'['
        && b[3..7].iter().all(u8::is_ascii_digit)
        && b[7] == b'-'
        && b[8..10].iter().all(u8::is_ascii_digit)
        && b[10] == b'-'
        && b[11..13].iter().all(u8::is_ascii_digit)
        && b[13] == b' '
        && b[14..16].iter().all(u8::is_ascii_digit)
        && b[16] == b':'
        && b[17..19].iter().all(u8::is_ascii_digit)
        && b[19] == b']'
        && b[20] == b' '
}

pub fn parse_nums(max: usize, specs: &[String]) -> Result<Vec<usize>, String> {
    let mut set = BTreeSet::new();
    for spec in specs {
        for tok in spec.replace(',', " ").split_whitespace() {
            if let Some((a_s, b_s)) = tok.split_once('-') {
                let a = a_s
                    .parse::<usize>()
                    .map_err(|_| format!("[!] número no válido: {tok}"))?;
                let b = b_s
                    .parse::<usize>()
                    .map_err(|_| format!("[!] número no válido: {tok}"))?;
                if a < 1 || b > max || a > b {
                    return Err(format!("[!] fuera de rango (1-{max}): {tok}"));
                }
                for n in a..=b {
                    set.insert(n);
                }
            } else {
                let a = tok
                    .parse::<usize>()
                    .map_err(|_| format!("[!] número no válido: {tok}"))?;
                if a < 1 || a > max {
                    return Err(format!("[!] fuera de rango (1-{max}): {tok}"));
                }
                set.insert(a);
            }
        }
    }
    if set.is_empty() {
        return Err("[!] ¿qué nota? (note --list)".to_string());
    }
    Ok(set.into_iter().collect())
}

fn note_file_and_ip() -> (PathBuf, Option<String>) {
    if let Some(ip) = util::focus_ip().filter(|ip| util::is_ipv4(ip)) {
        (paths::targets_root().join(&ip).join("notes.md"), Some(ip))
    } else {
        (paths::notes_inbox_file(), None)
    }
}

fn read_notes(path: &Path) -> Vec<String> {
    let Ok(content) = fs::read_to_string(path) else {
        return Vec::new();
    };
    content
        .lines()
        .filter(|l| is_note_line(l))
        .map(String::from)
        .collect()
}

fn delete_notes(path: &Path, ip: Option<&str>, nums: &[usize], quiet: bool) -> io::Result<()> {
    if nums.is_empty() {
        return Ok(());
    }
    let del_set: BTreeSet<usize> = nums.iter().copied().collect();
    let content = fs::read_to_string(path)?;
    let mut out = String::with_capacity(content.len());
    let mut note_idx = 0usize;
    for chunk in content.split_inclusive('\n') {
        let line = chunk.trim_end_matches('\n').trim_end_matches('\r');
        if is_note_line(line) {
            note_idx += 1;
            if del_set.contains(&note_idx) {
                continue;
            }
        }
        out.push_str(chunk);
    }
    util::atomic_write(path, out.as_bytes(), Some(0o600))?;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    let n = nums.len();
    if let Some(ip_s) = ip {
        util::timeline(ip_s, "nota", &format!("{n} nota(s) borrada(s) de notes.md"));
    }
    if !quiet {
        println!("[+] {n} nota(s) borrada(s) de {}", paths::nice_path(path));
    }
    Ok(())
}

fn confirm_tty(question: &str, word: Option<&str>) -> bool {
    if !util::isatty_stdin() {
        return false;
    }
    if let Some(w) = word {
        print!("{question} Escribe {w} para confirmar: ");
    } else {
        print!("{question} [s/N] ");
    }
    let _ = io::stdout().flush();
    let mut ans = String::new();
    if io::stdin().lock().read_line(&mut ans).is_err() {
        return false;
    }
    let trimmed = ans.trim();
    if let Some(w) = word {
        trimmed == w
    } else {
        matches!(trimmed.chars().next(), Some('s' | 'S' | 'y' | 'Y'))
    }
}

fn add_note(path: &Path, ip: Option<&str>, raw_text: &str) -> i32 {
    let flat: String = raw_text
        .chars()
        .map(|c| if matches!(c, '\r' | '\n') { ' ' } else { c })
        .collect();
    let text = flat.trim();
    if text.is_empty() {
        return 0;
    }
    let dest = paths::nice_path(path);
    if let Some(ip_s) = ip {
        if let Err(e) = util::target_dir(ip_s) {
            eprintln!("note: no pude preparar ~/targets/{ip_s}: {e}");
            return 1;
        }
    } else {
        if let Some(parent) = path.parent() {
            if let Err(e) = util::ensure_dir(parent, Some(0o700)) {
                eprintln!("note: no pude crear {}: {e}", parent.display());
                return 1;
            }
        }
        if fs::metadata(path).map(|m| m.len() == 0).unwrap_or(true) {
            let _ = fs::write(
                path,
                "# Inbox\n\nNotas sin target (quick-note / Super+Alt+n).\n\n",
            );
        }
    }

    let needs_leading_nl = fs::read(path)
        .map(|b| !b.is_empty() && !b.ends_with(b"\n"))
        .unwrap_or(false);

    let stamp = Local::now().format("%Y-%m-%d %H:%M").to_string();
    let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) else {
        util::notify(&format!("No pude escribir en {dest}"), "AutoBSPWN");
        return 1;
    };
    let write_res = if needs_leading_nl {
        writeln!(f, "\n- [{stamp}] {text}")
    } else {
        writeln!(f, "- [{stamp}] {text}")
    };
    if write_res.is_err() {
        util::notify(&format!("No pude escribir en {dest}"), "AutoBSPWN");
        return 1;
    }
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    if let Some(ip_s) = ip {
        util::timeline(
            ip_s,
            "nota",
            &format!("nota añadida a notes.md ({} caracteres)", text.chars().count()),
        );
    }
    println!("[+] nota → {dest}");
    util::notify(&format!("Guardada en {dest}"), "Nota");
    0
}

fn delegate_quick_note_gui(args: &[String]) -> i32 {
    let installed = paths::bspwm_dir().join("scripts/quick-note.sh");
    let script = if util::is_executable_file(&installed) {
        Some(installed)
    } else {
        std::env::current_exe().ok().and_then(|exe| {
            // Dev/repo fallback: <repo>/target/<profile>/autobspwn -> <repo>/config/bspwm/scripts/quick-note.sh
            let mut cur = exe.parent();
            for _ in 0..4 {
                if let Some(dir) = cur {
                    let cand = dir.join("config/bspwm/scripts/quick-note.sh");
                    if util::is_executable_file(&cand) {
                        return Some(cand);
                    }
                    cur = dir.parent();
                }
            }
            None
        })
    };
    let Some(script_path) = script else {
        eprintln!("note: quick-note.sh no encontrado (usa: note <texto>, note --list, note --rm N)");
        return 1;
    };
    Command::new(script_path)
        .args(args)
        .status()
        .map(|s| s.code().unwrap_or(1))
        .unwrap_or(1)
}

pub fn run(args: &[String]) -> i32 {
    let (file, ip) = note_file_and_ip();
    let dest = paths::nice_path(&file);
    let first = args.first().map(String::as_str).unwrap_or("");

    match first {
        "" | "--manage" | "-m" => delegate_quick_note_gui(args),
        "-h" | "--help" => {
            println!("{NOTE_HELP}");
            0
        }
        "--path" => {
            println!("{}", file.display());
            0
        }
        "--list" | "-l" => {
            let notes = read_notes(&file);
            if notes.is_empty() {
                println!("(sin notas en {dest})");
                return 0;
            }
            println!("# {dest}");
            for (idx, line) in notes.iter().enumerate() {
                let body = line.strip_prefix("- ").unwrap_or(line);
                println!("{:3}  {body}", idx + 1);
            }
            0
        }
        "--raw" => {
            // Helper for quick-note.sh GUI to fetch note lines cleanly
            for line in read_notes(&file) {
                println!("{}", line.strip_prefix("- ").unwrap_or(&line));
            }
            0
        }
        "--rm" | "-r" => {
            let mut yes = false;
            let mut quiet = false;
            let mut specs = Vec::new();
            for a in args.iter().skip(1) {
                match a.as_str() {
                    "--yes" => yes = true,
                    "--quiet" => quiet = true,
                    _ => specs.push(a.clone()),
                }
            }
            let notes = read_notes(&file);
            if notes.is_empty() {
                if !quiet {
                    println!("(sin notas en {dest})");
                }
                return 0;
            }
            let nums = match parse_nums(notes.len(), &specs) {
                Ok(n) => n,
                Err(msg) => {
                    eprintln!("{msg}");
                    return 1;
                }
            };
            if !yes && util::isatty_stdin() {
                for &n in &nums {
                    let body = notes[n - 1].strip_prefix("- ").unwrap_or(&notes[n - 1]);
                    println!("{n:3}  {body}");
                }
                if !confirm_tty(&format!("¿Borrar {} nota(s)?", nums.len()), None) {
                    println!("cancelado");
                    return 0;
                }
            }
            match delete_notes(&file, ip.as_deref(), &nums, quiet) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("note: error borrando notas: {e}");
                    1
                }
            }
        }
        "--rm-all" => {
            let mut yes = false;
            let mut quiet = false;
            for a in args.iter().skip(1) {
                match a.as_str() {
                    "--yes" => yes = true,
                    "--quiet" => quiet = true,
                    _ => {}
                }
            }
            let notes = read_notes(&file);
            let max = notes.len();
            if max == 0 {
                if !quiet {
                    println!("(sin notas en {dest})");
                }
                return 0;
            }
            if !yes {
                if util::isatty_stdin() {
                    if !confirm_tty(
                        &format!("¿Borrar TODAS las notas ({max}) de {dest}?"),
                        Some("BORRAR"),
                    ) {
                        println!("cancelado");
                        return 0;
                    }
                } else {
                    eprintln!("[!] sin terminal: usa --rm-all --yes");
                    return 1;
                }
            }
            let all: Vec<usize> = (1..=max).collect();
            if let Err(e) = delete_notes(&file, ip.as_deref(), &all, quiet) {
                eprintln!("note: error borrando notas: {e}");
                return 1;
            }
            if let Some(ref ip_s) = ip {
                util::timeline(ip_s, "nota", &format!("todas las notas borradas ({max})"));
            }
            0
        }
        "--" => {
            let joined = args[1..].join(" ");
            add_note(&file, ip.as_deref(), &joined)
        }
        opt if opt.starts_with('-') => {
            eprintln!("[!] opción desconocida: {opt} (note --help; para texto que empieza por '-': note -- texto)");
            2
        }
        _ => {
            let joined = args.join(" ");
            add_note(&file, ip.as_deref(), &joined)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_line_detection_and_range_parsing() {
        assert!(is_note_line("- [2026-12-05 13:30] hola mundo"));
        assert!(!is_note_line("## Notas"));
        assert!(!is_note_line("- texto manual"));
        assert_eq!(
            parse_nums(10, &["2,5".into(), "3-6".into(), "1".into()]).unwrap(),
            vec![1, 2, 3, 4, 5, 6]
        );
        assert!(parse_nums(5, &["7".into()]).is_err());
        assert!(parse_nums(5, &["x".into()]).is_err());
    }
}
