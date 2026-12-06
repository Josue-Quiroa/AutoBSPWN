use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::paths;
use crate::util;

pub const THEME_OWNED: &[&str] = &[
    ".config/rofi/dpi.rasi",
    ".config/polybar/colors.ini",
    ".config/kitty/theme.conf",
    ".config/rofi/colors.rasi",
    ".config/eww/colors.scss",
];

const CFG_DIRS: &[&str] = &[
    "bspwm",
    "sxhkd",
    "polybar",
    "picom",
    "kitty",
    "rofi",
    "dunst",
    "jgmenu",
    "eww",
    "betterlockscreen",
];

const REPO_URL: &str = "https://github.com/Josue-Quiroa/AutoBSPWN";

const UPDATE_HELP: &str = "\
AutoBSPWN v3.4.5 — autobspwn-update: bring your AutoBSPWN clone up to date and re-sync the
dotfiles, scripts, themes, wallpapers and ATAJOS (Install.sh --update: no apt, no upgrade,
no fonts, no tools; backup first; your edited files are kept). Reloads bspwm/polybar/sxhkd.
  autobspwn-update                 git pull --ff-only + Install.sh --update
  autobspwn-update --force         sobrescribe TODAS las configs (pisa ediciones; hace backup antes)
  autobspwn-update --no-pull       only Install.sh --update from the clone
  autobspwn-update --repo DIR      use this clone (remembered for next time)
  autobspwn-update --where         print the clone it would use
  autobspwn-update --list-backups  backups made by Install.sh (newest first, numbered)
  autobspwn-update --rollback [N|nombre]   restore the newest backup (or number N / that name):
      the dotfiles as they were BEFORE that update. Your targets, favourites, focus and quick
      commands are never touched; the current files are saved first in a \"-rollback\" backup.";

pub fn load_manifest(path: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Ok(content) = fs::read_to_string(path) else {
        return map;
    };
    for line in content.lines() {
        if let Some((rel, sum)) = line.split_once('\t') {
            if !rel.is_empty() && !sum.is_empty() {
                map.insert(rel.to_string(), sum.to_string());
            }
        }
    }
    map
}

pub fn save_manifest(path: &Path, map: &BTreeMap<String, String>) -> std::io::Result<()> {
    let mut out = String::new();
    for (rel, sum) in map {
        out.push_str(rel);
        out.push('\t');
        out.push_str(sum);
        out.push('\n');
    }
    util::atomic_write(path, out.as_bytes(), None)
}

fn is_keep_user_data(rel_home: &str) -> bool {
    matches!(
        rel_home,
        ".config/bspwm/focus_ip"
            | ".config/bspwm/focus_name"
            | ".config/bspwm/focus_history"
            | ".config/bspwm/targets.tsv"
            | ".config/bspwm/target-commands.conf"
            | ".config/autobspwn/state"
            | ".config/autobspwn/repo"
            | ".config/autobspwn/version"
    )
}

pub fn list_backup_names() -> Vec<String> {
    let root = paths::config_dir();
    let mut names = Vec::new();
    if let Ok(entries) = fs::read_dir(&root) {
        for e in entries.flatten() {
            let p = e.path();
            if !p.is_dir() {
                continue;
            }
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if name.starts_with("autobspwn-backup-") {
                    names.push(name.to_string());
                }
            }
        }
    }
    names.sort_by(|a, b| b.cmp(a));
    names
}

fn bk_dest(rel: &str) -> PathBuf {
    let home = paths::home_dir();
    let top = rel.split('/').next().unwrap_or(rel);
    if top == "local-bin" {
        if let Some(rest) = rel.strip_prefix("local-bin/") {
            return home.join(".local/bin").join(rest);
        }
    }
    if CFG_DIRS.contains(&top) && top != rel {
        return home.join(".config").join(rel);
    }
    home.join(rel)
}

fn walk_files_and_symlinks(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() || meta.is_file() {
                out.push(p);
            } else if meta.is_dir() {
                stack.push(p);
            }
        }
    }
    out.sort();
    out
}

fn dir_size_human(dir: &Path) -> String {
    if util::has_cmd("du") {
        if let Ok(out) = Command::new("du")
            .args(["-sh"])
            .arg(dir)
            .stderr(Stdio::null())
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout);
                if let Some(first) = s.split('\t').next() {
                    return first.trim().to_string();
                }
            }
        }
    }
    let mut total = 0u64;
    for f in walk_files_and_symlinks(dir) {
        if let Ok(m) = fs::symlink_metadata(&f) {
            total += m.len();
        }
    }
    if total >= 1024 * 1024 {
        format!("{}M", total / (1024 * 1024))
    } else if total >= 1024 {
        format!("{}K", total / 1024)
    } else {
        format!("{total}B")
    }
}

fn list_backups() -> i32 {
    let bks = list_backup_names();
    let root = paths::config_dir();
    if bks.is_empty() {
        println!("No hay backups de AutoBSPWN en {}", root.display());
        return 1;
    }
    println!(
        "  {:<3} {:<44} {:>7} {:>6}  tipo",
        "N", "backup", "tamaño", "archs"
    );
    for (idx, b) in bks.iter().enumerate() {
        let dir = root.join(b);
        let kind = if b.ends_with("-rollback") {
            "antes de un rollback"
        } else {
            "update/instalación"
        };
        let count = walk_files_and_symlinks(&dir).len();
        let sz = dir_size_human(&dir);
        println!("  {:<3} {:<44} {:>7} {:>6}  {}", idx + 1, b, sz, count, kind);
    }
    println!("Restaurar: autobspwn-update --rollback [N|nombre]   (sin nada = el más reciente de update/instalación)");
    0
}

fn reload_session() {
    if env::var("AUTOBSPWN_NO_RELOAD").as_deref() == Ok("1")
        || env::var("DISPLAY").unwrap_or_default().is_empty()
    {
        return;
    }
    if util::pgrep_user_exact("bspwm") && util::has_cmd("bspc") {
        if Command::new("bspc")
            .args(["wm", "-r"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            println!("[+] bspwm recargado (relanza polybar)");
        }
    } else if util::pgrep_user_exact("polybar") {
        let launch = paths::polybar_dir().join("launch.sh");
        if util::is_executable_file(&launch) {
            let _ = Command::new("setsid")
                .arg("-f")
                .arg(&launch)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    if util::pgrep_user_exact("sxhkd") {
        let _ = util::pkill_user_exact(Some("-USR1"), "sxhkd");
    }
}

fn copy_preserve_mode(src: &Path, dst: &Path) -> std::io::Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let meta = fs::metadata(src)?;
    fs::copy(src, dst)?;
    let _ = fs::set_permissions(dst, meta.permissions());
    Ok(())
}

fn do_rollback(pick: &str) -> i32 {
    let root = paths::config_dir();
    let bks = list_backup_names();
    if bks.is_empty() {
        eprintln!("[-] No hay backups de AutoBSPWN en {}", root.display());
        return 1;
    }

    let chosen = if pick.is_empty() {
        bks.iter()
            .find(|b| !b.ends_with("-rollback"))
            .unwrap_or(&bks[0])
            .clone()
    } else if pick.bytes().all(|b| b.is_ascii_digit()) {
        let Ok(n) = pick.parse::<usize>() else {
            eprintln!("[-] No existe el backup número {pick} (--list-backups)");
            return 1;
        };
        if n < 1 || n > bks.len() {
            eprintln!("[-] No existe el backup número {pick} (--list-backups)");
            return 1;
        }
        bks[n - 1].clone()
    } else {
        let trimmed = pick.trim_end_matches('/');
        let base = trimmed.rsplit('/').next().unwrap_or(trimmed);
        if trimmed.contains("..") || !base.starts_with("autobspwn-backup-") || !root.join(base).is_dir() {
            eprintln!("[-] No existe {}/{base} (--list-backups)", root.display());
            return 1;
        }
        base.to_string()
    };

    let src_dir = root.join(&chosen);
    let ts = util::compact_timestamp();
    let mut snap = root.join(format!("autobspwn-backup-{ts}-rollback"));
    let mut k = 2usize;
    while fs::create_dir(&snap).is_err() {
        snap = root.join(format!("autobspwn-backup-{ts}-{k}-rollback"));
        k += 1;
    }

    println!("[*] Restaurando {chosen}");
    let home = paths::home_dir();
    let mut restored = 0usize;
    let mut same = 0usize;
    let mut kept = 0usize;

    for f in walk_files_and_symlinks(&src_dir) {
        let Ok(rel_path) = f.strip_prefix(&src_dir) else {
            continue;
        };
        let rel = rel_path.display().to_string();
        let dst = bk_dest(&rel);
        if let Ok(rel_home) = dst.strip_prefix(&home) {
            if is_keep_user_data(&rel_home.display().to_string()) {
                kept += 1;
                continue;
            }
        }

        let f_is_link = fs::symlink_metadata(&f)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        let dst_meta = fs::symlink_metadata(&dst).ok();
        let dst_is_link = dst_meta
            .as_ref()
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);

        // Idempotent check
        if f_is_link {
            if dst_is_link && fs::read_link(&f).ok() == fs::read_link(&dst).ok() {
                same += 1;
                continue;
            }
        } else if dst.is_file() {
            if let (Ok(a), Ok(b)) = (fs::read(&f), fs::read(&dst)) {
                if a == b {
                    same += 1;
                    continue;
                }
            }
        }

        // Snapshot current file (by content even for symlinks)
        if dst.exists() || dst_is_link {
            let snap_target = snap.join(&rel);
            if let Some(parent) = snap_target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if dst.is_file() {
                let _ = copy_preserve_mode(&dst, &snap_target);
            } else if let Ok(target) = fs::read_link(&dst) {
                let _ = symlink(target, &snap_target);
            }
        }

        if let Some(parent) = dst.parent() {
            let _ = fs::create_dir_all(parent);
        }

        // Preserve stow symlink when restoring a regular file
        if dst_is_link && dst.exists() && !f_is_link {
            match fs::copy(&f, &dst) {
                Ok(_) => restored += 1,
                Err(_) => eprintln!("[!] No pude restaurar {}", paths::nice_path(&dst)),
            }
            continue;
        }

        if f_is_link {
            let _ = fs::remove_file(&dst);
            match fs::read_link(&f).and_then(|t| symlink(t, &dst)) {
                Ok(()) => restored += 1,
                Err(_) => eprintln!("[!] No pude restaurar {}", paths::nice_path(&dst)),
            }
        } else {
            if dst_is_link {
                let _ = fs::remove_file(&dst);
            }
            match copy_preserve_mode(&f, &dst) {
                Ok(()) => restored += 1,
                Err(_) => eprintln!("[!] No pude restaurar {}", paths::nice_path(&dst)),
            }
        }
    }

    let _ = fs::remove_dir(&snap); // succeeds only if empty
    if restored == 0 {
        println!("[+] Nada que restaurar: ya coincide con {chosen} ({same} archivos)");
    } else {
        println!(
            "[+] {restored} archivos restaurados desde {chosen} ({same} ya iguales; {kept} de tus datos sin tocar)"
        );
        println!("    Lo que había antes quedó en {}", paths::nice_path(&snap));
        reload_session();
    }
    0
}

fn is_repo(dir: &Path) -> bool {
    let inst = dir.join("Install.sh");
    fs::read_to_string(&inst)
        .map(|s| s.contains("AutoBSPWN"))
        .unwrap_or(false)
}

fn find_repo(explicit: &str) -> Option<PathBuf> {
    let home = paths::home_dir();
    let state_file = paths::autobspwn_cfg_dir().join("repo");
    let remembered = fs::read_to_string(&state_file)
        .ok()
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let env_repo = env::var("AUTOBSPWN_REPO").unwrap_or_default();

    let candidates: Vec<PathBuf> = [
        explicit.to_string(),
        env_repo,
        remembered,
        home.join("AutoBSPWN").display().to_string(),
        home.join("autobspwn").display().to_string(),
        home.join("git/AutoBSPWN").display().to_string(),
        home.join("tools/AutoBSPWN").display().to_string(),
        home.join("Downloads/AutoBSPWN").display().to_string(),
        home.join("Descargas/AutoBSPWN").display().to_string(),
        "/opt/AutoBSPWN".to_string(),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .map(PathBuf::from)
    .collect();

    for c in candidates {
        if is_repo(&c) {
            return Some(fs::canonicalize(&c).unwrap_or(c));
        }
    }
    None
}

pub fn run_update(args: &[String]) -> i32 {
    let mut pull = true;
    let mut force = false;
    let mut where_only = false;
    let mut repo = String::new();
    let mut rollback = false;
    let mut rb_pick = String::new();
    let mut list_bk = false;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--rollback" => {
                rollback = true;
                if let Some(next) = args.get(i + 1) {
                    if !next.starts_with('-') {
                        rb_pick = next.clone();
                        i += 1;
                    }
                }
            }
            s if s.starts_with("--rollback=") => {
                rollback = true;
                rb_pick = s["--rollback=".len()..].to_string();
            }
            "--list-backups" => list_bk = true,
            "--no-pull" => pull = false,
            "-f" | "--force" => force = true,
            "--where" => where_only = true,
            "--repo" => {
                i += 1;
                repo = args.get(i).cloned().unwrap_or_default();
            }
            s if s.starts_with("--repo=") => {
                repo = s["--repo=".len()..].to_string();
            }
            "-h" | "--help" => {
                println!("{UPDATE_HELP}");
                return 0;
            }
            other => {
                eprintln!("autobspwn-update: opción desconocida: {other} (--help)");
                return 2;
            }
        }
        i += 1;
    }

    if list_bk {
        return list_backups();
    }
    if rollback {
        return do_rollback(&rb_pick);
    }

    let Some(dir) = find_repo(&repo) else {
        if !repo.is_empty() {
            eprintln!("autobspwn-update: {repo} no parece un clon de AutoBSPWN (falta Install.sh)");
        }
        eprintln!("[-] No encuentro tu copia de AutoBSPWN.");
        eprintln!("    Clónala y actualiza desde ahí (luego autobspwn-update la recordará):");
        eprintln!("      git clone {REPO_URL} ~/AutoBSPWN");
        eprintln!("      autobspwn-update --repo ~/AutoBSPWN");
        return 1;
    };

    if where_only {
        println!("{}", dir.display());
        return 0;
    }

    if pull {
        let is_git = Command::new("git")
            .args(["-C", &dir.display().to_string(), "rev-parse", "--is-inside-work-tree"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if is_git {
            println!("[*] git pull --ff-only en {}", dir.display());
            let rev = || {
                Command::new("git")
                    .args(["-C", &dir.display().to_string(), "rev-parse", "--short", "HEAD"])
                    .stderr(Stdio::null())
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                    .unwrap_or_else(|| "?".to_string())
            };
            let before = rev();
            let ok = Command::new("git")
                .args(["-C", &dir.display().to_string(), "pull", "--ff-only"])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ok {
                eprintln!("[-] git pull --ff-only falló (¿cambios locales o ramas divergentes?). No se toca nada.");
                eprintln!(
                    "    Revisa con: git -C '{}' status   ·   o actualiza sin pull: autobspwn-update --no-pull",
                    dir.display()
                );
                return 1;
            }
            let after = rev();
            if before == after {
                println!("[+] Ya estaba al día ({after})");
            } else {
                println!("[+] {before} → {after}");
            }
        } else {
            eprintln!(
                "[!] {} no es un clon git (¿descargado como zip/tar?): se sincroniza sin pull.",
                dir.display()
            );
            eprintln!("    Para recibir actualizaciones: git clone {REPO_URL} ~/AutoBSPWN");
        }
    }

    let state_file = paths::autobspwn_cfg_dir().join("repo");
    let _ = util::atomic_write(&state_file, format!("{}\n", dir.display()).as_bytes(), None);
    let mut cmd = Command::new("bash");
    cmd.arg(dir.join("Install.sh")).arg("--update");
    if force {
        cmd.arg("--force");
    }
    let err = cmd.exec();
    eprintln!("autobspwn-update: error ejecutando Install.sh: {err}");
    1
}

// ---------------------------------------------------------------- deploy / manifest engine
/// Fast manifest-aware file deployment used by `Install.sh` (eliminates ~200+ awk|sha256sum forks).
/// Usage:
///   autobspwn deploy [--force] --tree <src_dir> <dst_dir> ... --file <src> <dst> [mode] ...
///   autobspwn deploy --prune-backups <keep> [exclude_dir]
pub fn run_deploy(args: &[String]) -> i32 {
    if args.first().map(String::as_str) == Some("--prune-backups") {
        let keep = args
            .get(1)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(10);
        let exclude = args.get(2).map(PathBuf::from);
        return prune_backups(keep, exclude.as_deref());
    }

    let force = args.iter().any(|a| a == "--force" || a == "-f");
    let home = paths::home_dir();
    let man_path = paths::manifest_file();
    let old_man = if force {
        BTreeMap::new()
    } else {
        load_manifest(&man_path)
    };
    let mut new_man = BTreeMap::new();
    let mut kept_files: Vec<String> = Vec::new();
    let mut symlink_warnings: Vec<String> = Vec::new();

    let mut items: Vec<(PathBuf, PathBuf, Option<u32>)> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--force" | "-f" => {
                i += 1;
            }
            "--tree" => {
                let (Some(src), Some(dst)) = (args.get(i + 1), args.get(i + 2)) else {
                    eprintln!("autobspwn deploy: --tree requiere <src> <dst>");
                    return 2;
                };
                let src_p = Path::new(src);
                let dst_p = Path::new(dst);
                if src_p.is_dir() {
                    for f in walk_files_only(src_p) {
                        if let Ok(rel) = f.strip_prefix(src_p) {
                            items.push((f.clone(), dst_p.join(rel), None));
                        }
                    }
                }
                i += 3;
            }
            "--file" => {
                let (Some(src), Some(dst)) = (args.get(i + 1), args.get(i + 2)) else {
                    eprintln!("autobspwn deploy: --file requiere <src> <dst> [mode]");
                    return 2;
                };
                let mut mode = None;
                let mut step = 3;
                if let Some(m_str) = args.get(i + 3) {
                    if !m_str.starts_with("--") {
                        mode = u32::from_str_radix(m_str.trim_start_matches('0'), 8).ok();
                        step = 4;
                    }
                }
                items.push((PathBuf::from(src), PathBuf::from(dst), mode));
                i += step;
            }
            _ => {
                i += 1;
            }
        }
    }

    for (src, dst, mode) in items {
        if !src.is_file() {
            continue;
        }
        let Ok(new_sum) = util::file_sum(&src) else {
            continue;
        };
        let rel = dst
            .strip_prefix(&home)
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| dst.display().to_string());
        let new_sidecar = PathBuf::from(format!("{}.autobspwn-new", dst.display()));

        let dst_is_link = fs::symlink_metadata(&dst)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        if dst_is_link {
            let cur_sum = util::file_sum(&dst).unwrap_or_default();
            if cur_sum != new_sum {
                let _ = fs::copy(&src, &new_sidecar);
                symlink_warnings.push(format!(
                    "{} es un enlace simbólico (¿stow?): no se toca; la versión nueva está en {}",
                    dst.display(),
                    new_sidecar.display()
                ));
            } else {
                let _ = fs::remove_file(&new_sidecar);
            }
            let keep_sum = old_man.get(&rel).cloned().unwrap_or(new_sum);
            new_man.insert(rel, keep_sum);
            continue;
        }

        if dst.is_file() {
            let cur_sum = util::file_sum(&dst).unwrap_or_default();
            if cur_sum == new_sum {
                if let Some(m) = mode {
                    let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(m));
                }
                let _ = fs::remove_file(&new_sidecar);
                new_man.insert(rel, new_sum);
                continue;
            }
            if let Some(old_sum) = old_man.get(&rel) {
                if &cur_sum != old_sum && !THEME_OWNED.contains(&rel.as_str()) {
                    let _ = fs::copy(&src, &new_sidecar);
                    kept_files.push(rel.clone());
                    new_man.insert(rel, old_sum.clone());
                    continue;
                }
            }
        }

        if let Some(parent) = dst.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if copy_preserve_mode(&src, &dst).is_ok() {
            if let Some(m) = mode {
                let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(m));
            }
            let _ = fs::remove_file(&new_sidecar);
            new_man.insert(rel, new_sum);
        }
    }

    if let Err(e) = save_manifest(&man_path, &new_man) {
        eprintln!("autobspwn deploy: error guardando manifest: {e}");
        return 1;
    }

    for w in symlink_warnings {
        println!("WARN\t{w}");
    }
    for k in kept_files {
        println!("KEPT\t{k}");
    }
    0
}

fn walk_files_only(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file() {
                out.push(p);
            } else if p.is_dir() {
                stack.push(p);
            }
        }
    }
    out.sort();
    out
}

fn prune_backups(keep: usize, exclude: Option<&Path>) -> i32 {
    if keep == 0 {
        return 0;
    }
    let root = paths::config_dir();
    let bks = list_backup_names();
    let mut removed = 0usize;
    for b in bks.into_iter().skip(keep) {
        let full = root.join(&b);
        if exclude.map(|e| e == full).unwrap_or(false) {
            continue;
        }
        if fs::remove_dir_all(&full).is_ok() {
            removed += 1;
        }
    }
    if removed > 0 {
        println!("{removed}");
    }
    0
}
