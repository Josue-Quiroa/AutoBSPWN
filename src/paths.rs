use std::env;
use std::path::{Path, PathBuf};

pub fn home_dir() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/root"))
}

pub fn config_dir() -> PathBuf {
    home_dir().join(".config")
}

pub fn local_bin_dir() -> PathBuf {
    home_dir().join(".local/bin")
}

pub fn targets_root() -> PathBuf {
    env::var_os("AUTOBSPWN_TARGETS")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join("targets"))
}

pub fn state_file() -> PathBuf {
    env::var_os("AUTOBSPWN_STATE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| config_dir().join("autobspwn/state"))
}

pub fn hosts_file() -> PathBuf {
    env::var_os("AB_HOSTS_FILE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/etc/hosts"))
}

pub fn focus_ip_file() -> PathBuf {
    config_dir().join("bspwm/focus_ip")
}

pub fn focus_name_file() -> PathBuf {
    config_dir().join("bspwm/focus_name")
}

pub fn focus_history_file() -> PathBuf {
    config_dir().join("bspwm/focus_history")
}

pub fn targets_fav_file() -> PathBuf {
    env::var_os("AUTOBSPWN_TARGETS_FILE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| config_dir().join("bspwm/targets.tsv"))
}

pub fn notes_inbox_file() -> PathBuf {
    env::var_os("AUTOBSPWN_NOTES")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join("notes"))
        .join("inbox.md")
}

pub fn bspwm_dir() -> PathBuf {
    config_dir().join("bspwm")
}

pub fn polybar_dir() -> PathBuf {
    config_dir().join("polybar")
}

pub fn autobspwn_cfg_dir() -> PathBuf {
    config_dir().join("autobspwn")
}

pub fn manifest_file() -> PathBuf {
    autobspwn_cfg_dir().join("manifest.tsv")
}

pub fn rofi_dpi_file() -> PathBuf {
    config_dir().join("rofi/dpi.rasi")
}

pub fn nice_path(p: &Path) -> String {
    let home = home_dir();
    if let Ok(rel) = p.strip_prefix(&home) {
        if rel.as_os_str().is_empty() {
            "~".to_string()
        } else {
            format!("~/{}", rel.display())
        }
    } else {
        p.display().to_string()
    }
}
