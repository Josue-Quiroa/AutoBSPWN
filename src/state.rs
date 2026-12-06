use std::fs;
use std::path::Path;

use crate::paths;

pub fn get_from(path: &Path, key: &str, default: &str) -> String {
    let Ok(content) = fs::read_to_string(path) else {
        return default.to_string();
    };
    let prefix = format!("{key}=");
    let mut val: Option<&str> = None;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix(&prefix) {
            val = Some(rest);
        }
    }
    match val {
        Some(v) if !v.is_empty() => v.to_string(),
        _ => default.to_string(),
    }
}

pub fn get(key: &str, default: &str) -> String {
    get_from(&paths::state_file(), key, default)
}

pub fn is_present() -> bool {
    get("present", "0") == "1"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn state_get_reads_last_value() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!("ab_state_rd_{nanos}"));
        assert_eq!(get_from(&p, "present", "0"), "0");
        fs::write(&p, "present=1\ndpi=144\npresent=0\n").unwrap();
        assert_eq!(get_from(&p, "present", ""), "0");
        assert_eq!(get_from(&p, "dpi", ""), "144");
        let _ = fs::remove_file(&p);
    }
}
