mod doctor;
mod focus;
mod loot;
mod manifest;
mod note;
mod paths;
mod scope;
mod state;
mod theme;
mod tscan;
mod util;

use std::env;
use std::path::Path;
use std::process;

const VERSION: &str = env!("CARGO_PKG_VERSION");

const MAIN_HELP: &str = "\
AutoBSPWN multicall binary (v3.5.0)
Uso:
  autobspwn <subcomando> [args...]
  (o vía symlink en ~/.local/bin/<comando>)

Subcomandos:
  scope-check        Validación offline de scope.conf (0/1/2/3)
  scope-wrapper      Guardia de scope para nmap / ffuf
  set-focus          Fijar target activo (setFocus)
  clear-focus        Limpiar target activo (clearFocus)
  target-fav         Favoritos en targets.tsv (targetFav)
  extract-hosts      Extraer IPv4 únicas de archivo o stdin (extractHosts)
  bar-target         Módulo Target HUD de Polybar (focus_ip.sh)
  loot               Ledger SHA-256 de loot y portapapeles (loot)
  note               Notas rápidas CLI (note)
  tscan              Pipeline de recon nmap + diff de puertos (tscan)
  theme-sync         Sincronización declarativa de temas (theme-sync / polybar-theme)
  doctor             Diagnóstico del entorno (autobspwn-doctor)
  update             Actualización y rollback de backups (autobspwn-update)
  deploy             Motor de manifest.tsv y poda de backups (Install.sh)";

fn main() {
    let raw: Vec<String> = env::args().collect();
    let argv0 = raw.first().map(String::as_str).unwrap_or("autobspwn");
    let prog = Path::new(argv0)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("autobspwn");
    let rest: &[String] = if raw.len() > 1 { &raw[1..] } else { &[] };

    let code = match prog {
        "scope-check" => scope::run_check(rest),
        "autobspwn-scope-wrapper" => scope::run_wrapper_explicit(rest),
        "nmap" => scope::run_wrapper("nmap", rest),
        "ffuf" => scope::run_wrapper("ffuf", rest),
        "setFocus" => focus::run_set_focus(rest),
        "clearFocus" => focus::run_clear_focus(rest),
        "targetFav" => focus::run_target_fav(rest),
        "extractHosts" => focus::run_extract_hosts(rest),
        "loot" => loot::run(rest),
        "note" => note::run(rest),
        "tscan" => tscan::run(rest),
        "theme-sync" | "polybar-theme" => theme::run(rest),
        "autobspwn-doctor" => doctor::run(rest),
        "autobspwn-update" => manifest::run_update(rest),
        _ => dispatch_subcommand(rest),
    };

    process::exit(code);
}

fn dispatch_subcommand(args: &[String]) -> i32 {
    let Some((cmd, rest)) = args.split_first() else {
        println!("{MAIN_HELP}");
        return 0;
    };
    match cmd.as_str() {
        "scope-check" => scope::run_check(rest),
        "scope-wrapper" | "autobspwn-scope-wrapper" => scope::run_wrapper_explicit(rest),
        "set-focus" | "setFocus" => focus::run_set_focus(rest),
        "clear-focus" | "clearFocus" => focus::run_clear_focus(rest),
        "target-fav" | "targetFav" => focus::run_target_fav(rest),
        "extract-hosts" | "extractHosts" => focus::run_extract_hosts(rest),
        "bar-target" => focus::run_bar_target(rest),
        "loot" => loot::run(rest),
        "note" => note::run(rest),
        "tscan" => tscan::run(rest),
        "theme-sync" | "theme" | "polybar-theme" => theme::run(rest),
        "doctor" | "autobspwn-doctor" => doctor::run(rest),
        "update" | "autobspwn-update" => manifest::run_update(rest),
        "deploy" => manifest::run_deploy(rest),
        "version" | "--version" | "-V" => {
            println!("autobspwn {VERSION}");
            0
        }
        "help" | "--help" | "-h" => {
            println!("{MAIN_HELP}");
            0
        }
        other => {
            eprintln!("autobspwn: subcomando desconocido: {other} (--help)");
            2
        }
    }
}
