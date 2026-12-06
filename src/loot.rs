use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::util;

const LOOT_HELP: &str = "\
AutoBSPWN v3.4.5 — loot ledger for the active target.
  loot <etiqueta> <archivo>        move the file to ~/targets/<ip>/loot/, copy its new path
  cmd | loot <etiqueta>            save stdin as loot/<etiqueta>.txt and copy it to the clipboard
  loot -t TOOL ...                 say which tool produced it   ·   loot -i IP ...  other target
  loot --list                      show loot/index.tsv
Ledger: ~/targets/<ip>/loot/index.tsv → hora, etiqueta, herramienta, origen, sha256, archivo.";

fn slugify(label: &str) -> String {
    let mapped: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = mapped.trim_start_matches(['.', '_']);
    let cut: String = trimmed.chars().take(60).collect();
    if cut.is_empty() {
        "loot".to_string()
    } else {
        cut
    }
}

fn basename_only(s: &str) -> String {
    let first = s.split_whitespace().next().unwrap_or("");
    first.rsplit('/').next().unwrap_or(first).to_string()
}

fn prog_name_from_args(args: &[String]) -> String {
    for w in args {
        let b = w.rsplit('/').next().unwrap_or(w);
        if b.starts_with('-') {
            continue;
        }
        let is_interp = matches!(
            b,
            "env" | "sh" | "bash" | "dash" | "zsh" | "python" | "python2" | "python3" | "perl"
                | "ruby" | "node"
        ) || b.starts_with("python3.");
        if !is_interp {
            return b.to_string();
        }
    }
    args.first()
        .map(|w| w.rsplit('/').next().unwrap_or(w).to_string())
        .unwrap_or_default()
}

/// Inspect `/proc` for sibling processes in the same process group and parent shell
/// (e.g. `secretsdump.py ... | loot hashes`) without spawning `ps | awk`.
fn guess_pipeline_tool() -> Option<String> {
    let my_pid = std::process::id() as i32;
    let my_ppid = unsafe { libc::getppid() };
    let my_pgid = unsafe { libc::getpgid(0) };
    let parent_pgid = unsafe { libc::getpgid(my_ppid) };
    if my_pgid <= 0 || my_pgid == parent_pgid {
        return None;
    }

    let entries = fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid_str) = name.to_str() else {
            continue;
        };
        let Ok(pid) = pid_str.parse::<i32>() else {
            continue;
        };
        if pid == my_pid {
            continue;
        }
        let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        // Format: pid (comm) state ppid pgrp ...
        let Some(rparen) = stat.rfind(')') else {
            continue;
        };
        let after = stat[rparen + 1..].trim();
        let fields: Vec<&str> = after.split_whitespace().collect();
        if fields.len() < 3 {
            continue;
        }
        let ppid: i32 = fields[1].parse().unwrap_or(-1);
        let pgrp: i32 = fields[2].parse().unwrap_or(-1);
        if ppid != my_ppid || pgrp != my_pgid {
            continue;
        }
        let Ok(raw_cmd) = fs::read(entry.path().join("cmdline")) else {
            continue;
        };
        let argv: Vec<String> = raw_cmd
            .split(|&b| b == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect();
        let prog = prog_name_from_args(&argv);
        if matches!(
            prog.as_str(),
            "" | "loot"
                | "autobspwn"
                | "bash"
                | "zsh"
                | "sh"
                | "ps"
                | "tr"
                | "sed"
                | "cut"
                | "cat"
                | "tee"
                | "head"
                | "tail"
                | "grep"
                | "awk"
                | "column"
        ) {
            continue;
        }
        return Some(prog);
    }
    None
}

fn guess_tool(explicit: Option<&str>) -> String {
    if let Some(t) = explicit.filter(|s| !s.is_empty()) {
        return basename_only(t);
    }
    if let Some(t) = guess_pipeline_tool() {
        return t;
    }
    if let Ok(t) = env::var("AB_LAST_TOOL") {
        if !t.is_empty() {
            return basename_only(&t);
        }
    }
    if let Ok(t) = env::var("AB_TOOL") {
        if !t.is_empty() {
            return basename_only(&t);
        }
    }
    "manual".to_string()
}

fn unique_dest(loot_dir: &Path, name: &str) -> PathBuf {
    let base = loot_dir.join(name);
    if !base.exists() {
        return base;
    }
    let ts = util::compact_timestamp();
    let candidate = if let Some((stem, ext)) = name.rsplit_once('.') {
        if stem.is_empty() {
            loot_dir.join(format!("{name}-{ts}"))
        } else {
            loot_dir.join(format!("{stem}-{ts}.{ext}"))
        }
    } else {
        loot_dir.join(format!("{name}-{ts}"))
    };
    if !candidate.exists() {
        return candidate;
    }
    for i in 2..1000 {
        let alt = if let Some((stem, ext)) = name.rsplit_once('.') {
            if stem.is_empty() {
                loot_dir.join(format!("{name}-{ts}-{i}"))
            } else {
                loot_dir.join(format!("{stem}-{ts}-{i}.{ext}"))
            }
        } else {
            loot_dir.join(format!("{name}-{ts}-{i}"))
        };
        if !alt.exists() {
            return alt;
        }
    }
    candidate
}

pub fn run(args: &[String]) -> i32 {
    unsafe {
        libc::umask(0o077);
    }

    let mut tool_flag: Option<String> = None;
    let mut ip_flag: Option<String> = None;
    let mut list = false;
    let mut pos: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-t" | "--tool" => {
                i += 1;
                tool_flag = Some(args.get(i).cloned().unwrap_or_default());
            }
            "-i" | "--ip" => {
                i += 1;
                ip_flag = Some(args.get(i).cloned().unwrap_or_default());
            }
            "-l" | "--list" => list = true,
            "-h" | "--help" => {
                println!("{LOOT_HELP}");
                return 0;
            }
            "--" => {
                pos.extend(args[i + 1..].iter().cloned());
                break;
            }
            other => pos.push(other.to_string()),
        }
        i += 1;
    }

    let ip = ip_flag
        .filter(|s| !s.is_empty())
        .or_else(util::focus_ip)
        .unwrap_or_default();
    if ip.is_empty() {
        eprintln!("loot: no hay target activo (setFocus <ip>) — o usa loot -i <ip>");
        return 2;
    }
    if !util::is_ipv4(&ip) {
        eprintln!("loot: IP inválida: {ip}");
        return 2;
    }

    let dir = match util::target_dir(&ip) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("loot: no puedo preparar ~/targets/{ip}: {e}");
            return 1;
        }
    };
    let loot_dir = dir.join("loot");
    let idx = loot_dir.join("index.tsv");

    if list {
        if fs::metadata(&idx).map(|m| m.len() > 0).unwrap_or(false) {
            if util::has_cmd("column")
                && Command::new("column")
                    .args(["-t", "-s", "\t"])
                    .arg(&idx)
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
            {
                return 0;
            }
            if let Ok(content) = fs::read_to_string(&idx) {
                print!("{content}");
                return 0;
            }
        }
        println!("(sin loot en {})", loot_dir.display());
        return 0;
    }

    let Some(label) = pos.first().filter(|s| !s.is_empty()) else {
        eprintln!("{LOOT_HELP}");
        return 2;
    };
    let src_arg = pos.get(1).filter(|s| !s.is_empty());
    let slug = slugify(label);
    let tool = util::sanitize_tsv(&guess_tool(tool_flag.as_deref()), 120);

    if !fs::metadata(&idx).map(|m| m.len() > 0).unwrap_or(false) {
        let _ = fs::write(
            &idx,
            "# hora\tetiqueta\therramienta\torigen\tsha256\tarchivo\n",
        );
        let _ = fs::set_permissions(&idx, fs::Permissions::from_mode(0o600));
    }

    let (origin, dest, what) = if let Some(src_str) = src_arg {
        let src_path = Path::new(src_str);
        if !src_path.is_file() {
            eprintln!("loot: no existe el archivo: {src_str}");
            return 1;
        }
        let origin_path = fs::canonicalize(src_path).unwrap_or_else(|_| src_path.to_path_buf());
        let canon_loot = fs::canonicalize(&loot_dir).unwrap_or_else(|_| loot_dir.clone());
        if origin_path.starts_with(&canon_loot) {
            eprintln!("loot: {src_str} ya está en {}", loot_dir.display());
            return 1;
        }
        let name = src_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("loot");
        let dest = unique_dest(&loot_dir, name);

        let is_symlink = fs::symlink_metadata(src_path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        if is_symlink {
            // Symlink: dereference into a real 0600 copy; leave original and symlink untouched
            if let Err(e) = fs::copy(src_path, &dest) {
                eprintln!("loot: no se pudo guardar {src_str}: {e}");
                return 1;
            }
        } else {
            // Move (fallback to copy + remove across filesystems)
            if fs::rename(src_path, &dest).is_err() {
                if let Err(e) = fs::copy(src_path, &dest) {
                    eprintln!("loot: no se pudo guardar {src_str}: {e}");
                    return 1;
                }
                let _ = fs::remove_file(src_path);
            }
        }
        let dest_meta = fs::symlink_metadata(&dest).ok();
        if dest_meta
            .as_ref()
            .map(|m| !m.is_file() || m.file_type().is_symlink())
            .unwrap_or(true)
        {
            eprintln!("loot: no se pudo guardar {src_str}");
            return 1;
        }
        let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(0o600));
        let dest_s = dest.display().to_string();
        let _ = util::copy_clipboard(&dest_s);
        (
            origin_path.display().to_string(),
            dest,
            "ruta copiada al portapapeles",
        )
    } else {
        if util::isatty_stdin() {
            eprintln!("loot: pasa un archivo o algo por la tubería:  cmd | loot {label}");
            return 2;
        }
        let mut buf = Vec::new();
        if let Err(e) = io::stdin().read_to_end(&mut buf) {
            eprintln!("loot: error leyendo stdin: {e}");
            return 1;
        }
        if buf.is_empty() {
            eprintln!("loot: stdin vacío, no se guarda nada");
            return 1;
        }
        let dest = unique_dest(&loot_dir, &format!("{slug}.txt"));
        if let Err(e) = util::atomic_write(&dest, &buf, Some(0o600)) {
            eprintln!("loot: no se pudo guardar {}: {e}", dest.display());
            return 1;
        }
        let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(0o600));
        let is_small_text = buf.len() <= 65_536 && !buf.contains(&0);
        let what = if is_small_text {
            let text = String::from_utf8_lossy(&buf);
            // Match bash `ab_copy "$(cat "$dest")"` which strips trailing newlines
            let trimmed = text.trim_end_matches('\n');
            let _ = util::copy_clipboard(trimmed);
            "contenido copiado al portapapeles"
        } else {
            let _ = util::copy_clipboard(&dest.display().to_string());
            "es grande o binario: ruta copiada al portapapeles"
        };
        ("stdin".to_string(), dest, what)
    };

    let bytes = fs::read(&dest).unwrap_or_default();
    let sum = util::sha256_bytes(&bytes);
    let rel = dest
        .strip_prefix(&dir)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| dest.display().to_string());

    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&idx) {
        let _ = writeln!(
            f,
            "{}\t{}\t{}\t{}\t{}\t{}",
            util::iso_timestamp(),
            util::sanitize_tsv(label, 120),
            tool,
            util::sanitize_tsv(&origin, 120),
            sum,
            rel
        );
    }

    util::timeline(&ip, "loot", &format!("{label} → {rel} ({tool})"));
    let short_sum: String = sum.chars().take(16).collect();
    println!("[+] {label} → {}  (sha256 {short_sum}…, {what})", dest.display());
    let base = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("loot");
    util::notify(&format!("{label} → loot/{base}"), &format!("Loot · {ip}"));
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugify_and_prog_name() {
        assert_eq!(slugify("sql creds"), "sql_creds");
        assert_eq!(slugify("..."), "loot");
        assert_eq!(
            prog_name_from_args(&["/usr/bin/python3".into(), "/opt/secretsdump.py".into()]),
            "secretsdump.py"
        );
        assert_eq!(
            basename_only("nxc smb 10.10.11.42 -u admin -p Pass"),
            "nxc"
        );
    }
}
