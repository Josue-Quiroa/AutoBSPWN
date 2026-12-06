use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::manifest::{self, THEME_OWNED};
use crate::paths;
use crate::state;
use crate::util;

const DOCTOR_HELP: &str = "\
AutoBSPWN v3.4.5 — autobspwn-doctor: health check of the desktop (never uses sudo, changes nothing)
  autobspwn-doctor              full report: OK / WARN / FAIL / INFO
  autobspwn-doctor --quiet      only WARN and FAIL (+ summary)      --no-color   plain text
Checks: programs and versions (bspwm, sxhkd, polybar, tmux, eww, xdotool, yad, greenclip,
notify-send, dunstctl…), fonts, deployed configs vs ~/.config/autobspwn/manifest.tsv, pending
*.autobspwn-new files, executable scripts, presentation mode, backups and the repo version.
Exit code: 0 all OK · 1 only warnings · 2 at least one FAIL.";

struct Reporter {
    quiet: bool,
    g: &'static str,
    y: &'static str,
    r: &'static str,
    b: &'static str,
    d: &'static str,
    n: &'static str,
    n_ok: usize,
    n_warn: usize,
    n_fail: usize,
}

impl Reporter {
    fn new(quiet: bool, color: bool) -> Self {
        if color {
            Self {
                quiet,
                g: "\x1b[32m",
                y: "\x1b[33m",
                r: "\x1b[31m",
                b: "\x1b[36m",
                d: "\x1b[2m",
                n: "\x1b[0m",
                n_ok: 0,
                n_warn: 0,
                n_fail: 0,
            }
        } else {
            Self {
                quiet,
                g: "",
                y: "",
                r: "",
                b: "",
                d: "",
                n: "",
                n_ok: 0,
                n_warn: 0,
                n_fail: 0,
            }
        }
    }

    fn ok(&mut self, msg: &str) {
        self.n_ok += 1;
        if !self.quiet {
            println!("  {}[ OK ]{} {msg}", self.g, self.n);
        }
    }

    fn warn(&mut self, msg: &str) {
        self.n_warn += 1;
        println!("  {}[WARN]{} {msg}", self.y, self.n);
    }

    fn fail(&mut self, msg: &str) {
        self.n_fail += 1;
        println!("  {}[FAIL]{} {msg}", self.r, self.n);
    }

    fn info(&self, msg: &str) {
        if !self.quiet {
            println!("  {}[INFO]{} {msg}", self.b, self.n);
        }
    }

    fn hint(&self, msg: &str) {
        if !self.quiet {
            println!("         {}{msg}{}", self.d, self.n);
        }
    }

    fn section(&self, title: &str) {
        if !self.quiet {
            println!("\n{title}");
        }
    }

    fn need(&mut self, fail_level: bool, cmd: &str, why: &str, pkg: Option<&str>) -> bool {
        if util::has_cmd(cmd) {
            self.ok(&format!("{cmd} — {why}"));
            return true;
        }
        if fail_level {
            self.fail(&format!("{cmd} no está — {why}"));
        } else {
            self.warn(&format!("{cmd} no está — {why}"));
        }
        self.hint(&format!("sudo apt install {}", pkg.unwrap_or(cmd)));
        false
    }
}

fn cmd_first_line(prog: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(prog)
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    s.lines().next().map(|l| l.trim().to_string())
}

fn os_pretty_name() -> Option<String> {
    let content = fs::read_to_string("/etc/os-release").ok()?;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("PRETTY_NAME=") {
            return Some(rest.trim().trim_matches('"').trim_matches('\'').to_string());
        }
    }
    Some("Linux".to_string())
}

fn find_pending_new(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in roots {
        if !root.is_dir() {
            continue;
        }
        let mut stack = vec![root.clone()];
        while let Some(d) = stack.pop() {
            let Ok(entries) = fs::read_dir(&d) else {
                continue;
            };
            for e in entries.flatten() {
                let p = e.path();
                let Ok(m) = fs::symlink_metadata(&p) else {
                    continue;
                };
                if m.is_dir() {
                    stack.push(p);
                } else if m.is_file() {
                    if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                        if name.ends_with(".autobspwn-new") {
                            out.push(p);
                        }
                    }
                }
            }
        }
    }
    let home = paths::home_dir();
    for f in [".zshrc.autobspwn-new", ".p10k.zsh.autobspwn-new"] {
        let p = home.join(f);
        if p.is_file() {
            out.push(p);
        }
    }
    out.sort();
    out
}

pub fn run(args: &[String]) -> i32 {
    let mut quiet = false;
    let mut color = util::isatty_stdout();

    for a in args {
        match a.as_str() {
            "-q" | "--quiet" => quiet = true,
            "--no-color" => color = false,
            "-h" | "--help" => {
                println!("{DOCTOR_HELP}");
                return 0;
            }
            other => {
                eprintln!("autobspwn-doctor: opción desconocida: {other}");
                return 64;
            }
        }
    }

    // Prepend ~/.local/bin to PATH for this process
    let local_bin = paths::local_bin_dir();
    if let Some(cur_path) = env::var_os("PATH") {
        let mut paths_list = vec![local_bin.clone()];
        paths_list.extend(env::split_paths(&cur_path));
        if let Ok(joined) = env::join_paths(paths_list) {
            env::set_var("PATH", joined);
        }
    }

    let mut rep = Reporter::new(quiet, color);
    let installed_ver = fs::read_to_string(paths::autobspwn_cfg_dir().join("version"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "?".to_string());

    if !rep.quiet {
        println!(
            "{}AutoBSPWN doctor{} — instalado: {installed_ver}",
            rep.b, rep.n
        );
    }

    // ---------------------------------------------------------------- Sistema
    rep.section("Sistema");
    if let Some(os) = os_pretty_name() {
        rep.info(&os);
    }
    let display = env::var("DISPLAY").unwrap_or_default();
    if !display.is_empty() && util::pgrep_user_exact("bspwm") {
        rep.ok(&format!("sesión bspwm activa ({display})"));
    } else {
        rep.info("sin sesión bspwm activa en este terminal (normal desde una TTY/SSH)");
    }
    let shell = env::var("SHELL").unwrap_or_else(|_| "?".to_string());
    if shell.contains("zsh") {
        rep.ok("shell zsh");
    } else {
        rep.info(&format!(
            "tu shell es {shell} (los comandos de terminal están en ~/.zshrc; en bash usa ~/.local/bin)"
        ));
    }
    if util::euid() == 0 {
        rep.warn("estás como root: AutoBSPWN se usa con tu usuario normal");
    }

    // ---------------------------------------------------------------- Núcleo
    rep.section("Núcleo");
    rep.need(true, "bspwm", "gestor de ventanas", None);
    rep.need(true, "sxhkd", "atajos de teclado", None);
    if rep.need(true, "polybar", "barra", None) {
        if let Some(pv) = cmd_first_line("polybar", &["-v"]).and_then(|l| util::first_version(&l)) {
            if !util::ver_ge(&pv, "3.6") {
                rep.fail(&format!("polybar {pv}: hace falta 3.6 o más nueva"));
            } else if util::ver_ge(&pv, "3.7") {
                rep.info(&format!("polybar {pv} (bandeja: internal/tray)"));
            } else {
                rep.info(&format!("polybar {pv} (bandeja: tray-position)"));
            }
        }
    }
    rep.need(true, "rofi", "menús y lanzador", None);
    rep.need(true, "kitty", "terminal", None);
    rep.need(false, "picom", "transparencias, sombras y animaciones", None);
    rep.need(true, "dunst", "notificaciones", None);
    rep.need(
        true,
        "notify-send",
        "avisos de los scripts",
        Some("libnotify-bin"),
    );
    rep.need(
        false,
        "dunstctl",
        "pausar notificaciones (modo presentación)",
        Some("dunst"),
    );
    rep.need(
        false,
        "xdotool",
        "scratchpad (Super+u) y utilidades de ventanas",
        None,
    );
    rep.need(false, "feh", "wallpaper", None);
    if util::has_cmd("xclip") || util::has_cmd("xsel") {
        rep.ok("xclip/xsel — portapapeles");
    } else {
        rep.fail("ni xclip ni xsel — copiar IPs, loot, etc.");
        rep.hint("sudo apt install xclip");
    }
    if rep.need(false, "tmux", "scratchpad con hasta 4 terminales", None) {
        if let Some(tv) = cmd_first_line("tmux", &["-V"]).and_then(|l| util::first_version(&l)) {
            if !util::ver_ge(&tv, "3.2") {
                rep.warn(&format!(
                    "tmux {tv}: el límite de 4 terminales del scratchpad necesita tmux 3.2+"
                ));
            } else {
                rep.info(&format!("tmux {tv}"));
            }
        }
    }

    // ---------------------------------------------------------------- Extras
    rep.section("Extras");
    let local_eww = local_bin.join("eww");
    if util::is_executable_file(&local_eww) {
        if let Some(ver) = cmd_first_line(&local_eww.display().to_string(), &["--version"]) {
            rep.ok(&format!("eww — dashboard ({ver})"));
        } else {
            rep.warn("eww no está o no arranca — dashboard (Super+d…)");
            rep.hint("./Install.sh --update (lo instala desde bin/)");
        }
    } else if util::has_cmd("eww") {
        rep.ok("eww — dashboard");
    } else {
        rep.warn("eww no está o no arranca — dashboard (Super+d…)");
        rep.hint("./Install.sh --update (lo instala desde bin/)");
    }
    rep.need(false, "yad", "calendario y diálogos", None);
    if util::has_cmd("greenclip")
        || util::is_executable_file(&local_bin.join("greenclip"))
        || util::has_cmd("copyq")
    {
        rep.ok("historial del portapapeles (greenclip/CopyQ)");
    } else {
        rep.warn("sin greenclip ni CopyQ — historial del portapapeles (Super+c)");
        rep.hint("./Install.sh (descarga greenclip)");
    }
    rep.need(false, "jq", "parsear JSON en scripts", None);
    rep.need(false, "i3lock", "bloqueo de pantalla", None);
    if util::has_cmd("magick") || util::has_cmd("convert") {
        rep.ok("ImageMagick — fondo del bloqueo y miniaturas");
    } else {
        rep.warn("ImageMagick no está");
        rep.hint("sudo apt install imagemagick");
    }
    rep.need(false, "jgmenu", "menú del escritorio", None);
    if util::has_cmd("maim") || util::has_cmd("flameshot") || util::has_cmd("scrot") {
        rep.ok("capturas de pantalla");
    } else {
        rep.warn("sin maim/flameshot/scrot — capturas");
    }
    rep.need(
        false,
        "xrandr",
        "multi-monitor y HiDPI",
        Some("x11-xserver-utils"),
    );
    rep.need(
        false,
        "xrdb",
        "Xft.dpi (HiDPI)",
        Some("x11-xserver-utils"),
    );
    rep.need(false, "zsh", "shell con los comandos de AutoBSPWN", None);
    if util::has_cmd("nmap") {
        rep.ok("nmap — tscan y comandos rápidos");
    } else {
        rep.info("nmap no está: tscan no funcionará (sudo apt install nmap)");
    }
    if util::has_cmd("ffmpeg") {
        rep.ok("ffmpeg — grabación de pantalla (Super+Shift+F12)");
    } else {
        rep.info("ffmpeg no está: la grabación (Super+Shift+F12) no funcionará (sudo apt install ffmpeg)");
    }
    if util::has_cmd("fc-list") {
        let has_font = Command::new("fc-list")
            .stderr(Stdio::null())
            .output()
            .ok()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .to_ascii_lowercase()
                    .contains("jetbrainsmono nerd")
            })
            .unwrap_or(false);
        if has_font {
            rep.ok("fuente JetBrainsMono Nerd Font");
        } else {
            rep.warn("falta JetBrainsMono Nerd Font (iconos rotos en la barra)");
            rep.hint("./Install.sh (instala las Nerd Fonts)");
        }
    }

    // ---------------------------------------------------------------- Configuración desplegada
    rep.section("Configuración desplegada");
    let home = paths::home_dir();
    let cfg = paths::config_dir();
    let man_path = paths::manifest_file();
    if fs::metadata(&man_path).map(|m| m.len() > 0).unwrap_or(false) {
        let man = manifest::load_manifest(&man_path);
        let mut total = 0usize;
        let mut missing = 0usize;
        let mut edited = 0usize;
        for (rel, sum) in &man {
            total += 1;
            let f = home.join(rel);
            if !f.exists() {
                missing += 1;
                rep.warn(&format!("falta ~/{rel} (borrado; ./Install.sh --update lo repone)"));
                continue;
            }
            if THEME_OWNED.contains(&rel.as_str()) {
                continue;
            }
            let cur = util::file_sum(&f).unwrap_or_default();
            if &cur != sum {
                edited += 1;
                rep.info(&format!("editado por ti (se conserva al actualizar): ~/{rel}"));
            }
        }
        if missing == 0 {
            rep.ok(&format!(
                "{total} archivos desplegados en su sitio ({edited} editados por ti)"
            ));
        }
    } else {
        rep.warn("no hay manifest (~/.config/autobspwn/manifest.tsv): AutoBSPWN 3.3+ no se ha instalado aún");
        rep.hint("./Install.sh   o   autobspwn-update");
    }

    let search_dirs: Vec<PathBuf> = [
        "bspwm", "sxhkd", "polybar", "picom", "kitty", "rofi", "dunst", "eww", "autobspwn",
    ]
    .into_iter()
    .map(|d| cfg.join(d))
    .chain(std::iter::once(local_bin.clone()))
    .collect();
    let pending = find_pending_new(&search_dirs);
    if pending.is_empty() {
        rep.ok("sin versiones nuevas pendientes (*.autobspwn-new)");
    } else {
        for f in pending {
            rep.warn(&format!("versión nueva sin revisar: {}", paths::nice_path(&f)));
            let base = f
                .to_string_lossy()
                .trim_end_matches(".autobspwn-new")
                .to_string();
            rep.hint(&format!(
                "diff -u '{base}' '{}'   (cópiala encima si la quieres, o bórrala)",
                f.display()
            ));
        }
    }

    let mut noexec = Vec::new();
    let mut exec_checks = vec![
        cfg.join("bspwm/bspwmrc"),
        cfg.join("polybar/launch.sh"),
    ];
    for dir in [cfg.join("bspwm/scripts"), cfg.join("polybar/scripts")] {
        if let Ok(entries) = fs::read_dir(&dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) == Some("sh") {
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if !matches!(name, "lib.sh" | "libcolors.sh") {
                        exec_checks.push(p);
                    }
                }
            }
        }
    }
    exec_checks.sort();
    for f in exec_checks {
        if f.is_file() && !util::is_executable_file(&f) {
            noexec.push(f);
        }
    }
    if noexec.is_empty() {
        rep.ok("scripts ejecutables");
    } else {
        for f in noexec {
            rep.fail(&format!("sin permiso de ejecución: {}", paths::nice_path(&f)));
            rep.hint(&format!("chmod +x '{}'", f.display()));
        }
    }

    let rofi_cfg = cfg.join("rofi/config.rasi");
    if let Ok(c) = fs::read_to_string(&rofi_cfg) {
        if c.contains("@import \"dpi.rasi\"") && !paths::rofi_dpi_file().is_file() {
            rep.fail("falta ~/.config/rofi/dpi.rasi (rofi mostrará un error)");
            rep.hint("./Install.sh --update");
        }
    }
    if !paths::autobspwn_cfg_dir().join("scratch.tmux.conf").is_file() {
        rep.warn("falta ~/.config/autobspwn/scratch.tmux.conf (scratchpad sin pestañas)");
    }
    let ab_bin = local_bin.join("autobspwn");
    if util::is_executable_file(&ab_bin) {
        if let Some(ver) = cmd_first_line(&ab_bin.display().to_string(), &["--version"]) {
            rep.ok(&format!("autobspwn — binario multicall ({ver})"));
        } else {
            rep.warn("~/.local/bin/autobspwn no arranca correctamente");
            rep.hint("./Install.sh --update --force");
        }
    } else {
        rep.warn("falta ~/.local/bin/autobspwn (binario multicall Rust)");
        rep.hint("./Install.sh --update");
    }
    for c in [
        "setFocus",
        "tscan",
        "loot",
        "scope-check",
        "autobspwn-update",
        "autobspwn-monitor",
    ] {
        if !util::is_executable_file(&local_bin.join(c)) {
            rep.warn(&format!("falta ~/.local/bin/{c}"));
            rep.hint("./Install.sh --update");
        }
    }

    // ---------------------------------------------------------------- Estado
    rep.section("Estado");
    let present = state::is_present();
    if present {
        rep.warn("modo presentación ACTIVO: IPs ocultas y notificaciones en pausa (Super+F12)");
    } else {
        rep.ok("modo presentación apagado");
    }
    if util::has_cmd("dunstctl")
        && !present
        && cmd_first_line("dunstctl", &["is-paused"]).as_deref() == Some("true")
    {
        rep.warn("dunst está en pausa sin modo presentación");
        rep.hint("dunstctl set-paused false");
    }
    if let Some(ip) = util::focus_ip() {
        rep.info(&format!("target activo: {ip}"));
    }
    let targets_dir = paths::targets_root();
    if targets_dir.is_dir() {
        let perm = fs::metadata(&targets_dir)
            .map(|m| format!("{:o}", m.permissions().mode() & 0o777))
            .unwrap_or_else(|_| "?".to_string());
        if perm == "700" {
            rep.ok(&format!("{} es privado (700)", paths::nice_path(&targets_dir)));
        } else {
            rep.warn(&format!(
                "{} tiene permisos {perm} (debería ser 700: loot y hashes)",
                paths::nice_path(&targets_dir)
            ));
            rep.hint(&format!("chmod 700 '{}'", targets_dir.display()));
        }
    }

    let bks = manifest::list_backup_names();
    if !bks.is_empty() {
        let mut bk_paths: Vec<PathBuf> = bks.iter().map(|b| cfg.join(b)).collect();
        bk_paths.sort();
        let sz = Command::new("du")
            .arg("-sch")
            .args(&bk_paths)
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .last()
                    .and_then(|l| l.split('\t').next())
                    .map(|s| s.trim().to_string())
            })
            .unwrap_or_else(|| "?".to_string());
        let newest = bk_paths
            .last()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("?");
        if bks.len() > 15 {
            rep.warn(&format!(
                "{} backups ({sz}) en ~/.config/autobspwn-backup-*",
                bks.len()
            ));
            rep.hint("autobspwn-update --list-backups · borra los viejos que no necesites");
        } else {
            rep.info(&format!(
                "{} backups ({sz}) · el último: {newest} (autobspwn-update --rollback)",
                bks.len()
            ));
        }
    }

    let repo_dir = fs::read_to_string(paths::autobspwn_cfg_dir().join("repo"))
        .ok()
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if !repo_dir.is_empty() {
        let ver_file = Path::new(&repo_dir).join("VERSION");
        if ver_file.is_file() {
            let rv = fs::read_to_string(&ver_file)
                .map(|s| s.chars().filter(|c| !c.is_whitespace()).collect::<String>())
                .unwrap_or_default();
            if installed_ver != "?" && rv != installed_ver && util::ver_ge(&rv, &installed_ver) {
                rep.warn(&format!(
                    "el clon ({repo_dir}) tiene {rv} y está instalada {installed_ver}"
                ));
                rep.hint("autobspwn-update --no-pull");
            } else {
                rep.ok(&format!("clon del repo: {repo_dir} ({rv})"));
            }
        } else {
            rep.warn(&format!("no encuentro el clon recordado: {repo_dir}"));
            rep.hint("autobspwn-update --repo <ruta del clon>");
        }
    }

    println!();
    println!(
        "Resumen: {}{} OK{} · {}{} WARN{} · {}{} FAIL{}",
        rep.g, rep.n_ok, rep.n, rep.y, rep.n_warn, rep.n, rep.r, rep.n_fail, rep.n
    );

    if rep.n_fail > 0 {
        2
    } else if rep.n_warn > 0 {
        1
    } else {
        0
    }
}
