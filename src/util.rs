use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::Local;
use sha2::{Digest, Sha256};

use crate::paths;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Strict dotted-quad IPv4: no leading zeros (prevents octal ambiguity in glibc/curl/ssh).
pub fn is_ipv4(s: &str) -> bool {
    parse_ipv4(s).is_some()
}

pub fn parse_ipv4(s: &str) -> Option<u32> {
    let mut parts = s.split('.');
    let mut acc: u32 = 0;
    for _ in 0..4 {
        let p = parts.next()?;
        if p.is_empty() || p.len() > 3 {
            return None;
        }
        if p.len() > 1 && p.starts_with('0') {
            return None;
        }
        if !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let val: u32 = p.parse().ok()?;
        if val > 255 {
            return None;
        }
        acc = (acc << 8) | val;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(acc)
}

/// Hostname check: allows wildcard `*`, letters, digits, `_`, `.`, `-`; must contain a letter or `_`;
/// rejects numeric/hex IP spellings that resolvers accept (0x0a0a0b05, 0xa.0xa.11.5, 168430341).
pub fn is_hostname(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let bytes = s.as_bytes();
    let first = bytes[0];
    let last = bytes[bytes.len() - 1];
    if !(first.is_ascii_alphanumeric() || first == b'_' || first == b'*') {
        return false;
    }
    if bytes.len() > 1 && !(last.is_ascii_alphanumeric() || last == b'_') {
        return false;
    }
    let mut has_alpha_or_underscore = false;
    for &b in bytes {
        if !(b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'*' | b'-')) {
            return false;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            has_alpha_or_underscore = true;
        }
    }
    if !has_alpha_or_underscore {
        return false;
    }
    // Reject hex / decimal IP spellings like 0x0a0a0b05 or 0xa.0xa.11.5
    let lower = s.to_ascii_lowercase();
    let all_numeric_or_hex = lower.split('.').all(|seg| {
        if seg.is_empty() {
            return true;
        }
        if let Some(hex) = seg.strip_prefix("0x") {
            hex.bytes().all(|b| b.is_ascii_hexdigit())
        } else {
            seg.bytes().all(|b| b.is_ascii_digit())
        }
    });
    !all_numeric_or_hex
}

pub fn valid_target_name(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Sanitize text for Polybar: remove every `%` (Polybar has no escape for `%{`; `%%{` still opens tags).
pub fn polybar_escape(s: &str) -> String {
    s.chars().filter(|&c| c != '%').collect()
}

/// Escape text for Pango / rofi `-mesg`.
pub fn markup_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

pub fn sanitize_tsv(s: &str, max_chars: usize) -> String {
    s.chars()
        .map(|c| {
            if matches!(c, '\t' | '\r' | '\n') {
                ' '
            } else {
                c
            }
        })
        .take(max_chars)
        .collect()
}

pub fn truncate_ellipsis(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    if max_chars == 0 {
        return String::new();
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

pub fn ensure_dir(path: &Path, mode: Option<u32>) -> io::Result<()> {
    fs::create_dir_all(path)?;
    if let Some(m) = mode {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(m));
    }
    Ok(())
}

pub fn atomic_write(path: &Path, data: &[u8], mode: Option<u32>) -> io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let pid = std::process::id();
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("tmp");
    let tmp = parent.join(format!(".{fname}.abtmp.{pid}.{seq}"));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    if let Some(m) = mode {
        let _ = f.set_permissions(fs::Permissions::from_mode(m));
    }
    if let Err(e) = f.write_all(data) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    drop(f);
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

pub fn focus_ip() -> Option<String> {
    let content = fs::read_to_string(paths::focus_ip_file()).ok()?;
    let ip: String = content.chars().filter(|c| !c.is_whitespace()).collect();
    if ip.is_empty() {
        None
    } else {
        Some(ip)
    }
}

pub fn focus_name() -> Option<String> {
    let content = fs::read_to_string(paths::focus_name_file()).ok()?;
    let line = content.lines().next()?.trim_end_matches('\r');
    if line.is_empty() {
        None
    } else {
        Some(line.to_string())
    }
}

/// Create per-target workspace `~/targets/<ip>/{nmap,loot,exploits,notes.md,scope.conf}` with 0700 dirs.
pub fn target_dir(ip: &str) -> io::Result<PathBuf> {
    let root = paths::targets_root();
    let d = root.join(ip);
    ensure_dir(&root, Some(0o700))?;
    ensure_dir(&d, Some(0o700))?;
    ensure_dir(&d.join("nmap"), None)?;
    ensure_dir(&d.join("loot"), Some(0o700))?;
    ensure_dir(&d.join("exploits"), None)?;
    let _ = fs::set_permissions(&root, fs::Permissions::from_mode(0o700));
    let _ = fs::set_permissions(&d, fs::Permissions::from_mode(0o700));
    let _ = fs::set_permissions(d.join("loot"), fs::Permissions::from_mode(0o700));

    let notes = d.join("notes.md");
    if !notes.exists() {
        let _ = fs::write(&notes, format!("# {ip}\n\n## Puertos\n\n## Notas\n"));
    }
    let scope = d.join("scope.conf");
    let tpl = paths::bspwm_dir().join("templates/scope.conf");
    if !scope.exists() && tpl.is_file() {
        let _ = fs::copy(&tpl, &scope);
    }
    Ok(d)
}

pub fn iso_timestamp() -> String {
    Local::now().format("%Y-%m-%dT%H:%M:%S%z").to_string()
}

pub fn compact_timestamp() -> String {
    Local::now().format("%Y%m%d-%H%M%S").to_string()
}

pub fn timeline(ip: &str, action: &str, detail: &str) {
    if !is_ipv4(ip) {
        return;
    }
    let Ok(dir) = target_dir(ip) else {
        return;
    };
    let f = dir.join("timeline.tsv");
    let needs_header = fs::metadata(&f).map(|m| m.len() == 0).unwrap_or(true);
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&f) else {
        return;
    };
    if needs_header {
        let _ = writeln!(file, "# hora\tacción\tdetalle");
    }
    let act = sanitize_tsv(action, 200);
    let det = sanitize_tsv(detail, 200);
    let _ = writeln!(file, "{}\t{}\t{}", iso_timestamp(), act, det);
}

pub fn find_in_path(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return if is_executable_file(&p) { Some(p) } else { None };
    }
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let cand = dir.join(name);
        if is_executable_file(&cand) {
            return Some(cand);
        }
    }
    None
}

pub fn has_cmd(name: &str) -> bool {
    find_in_path(name).is_some()
}

pub fn is_executable_file(p: &Path) -> bool {
    let Ok(meta) = fs::metadata(p) else {
        return false;
    };
    meta.is_file() && (meta.permissions().mode() & 0o111 != 0)
}

/// First real binary `<name>` in PATH, skipping AutoBSPWN scope wrappers (both shims with the
/// `AUTOBSPWN-SCOPE-WRAPPER` marker and symlinks/copies pointing to the `autobspwn` binary).
pub fn real_bin(name: &str) -> Option<PathBuf> {
    let self_meta = env::current_exe()
        .ok()
        .and_then(|p| fs::metadata(p).ok());
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let cand = dir.join(name);
        let Ok(meta) = fs::metadata(&cand) else {
            continue;
        };
        if !meta.is_file() || (meta.permissions().mode() & 0o111 == 0) {
            continue;
        }
        // Skip if same inode/dev as the running autobspwn binary (multicall symlink)
        if let Some(ref sm) = self_meta {
            if meta.dev() == sm.dev() && meta.ino() == sm.ino() {
                continue;
            }
        }
        // Skip if it's a symlink whose target basename is `autobspwn`
        if let Ok(target) = fs::read_link(&cand) {
            if target.file_name().and_then(|n| n.to_str()) == Some("autobspwn") {
                continue;
            }
        }
        // Skip if file contains the AutoBSPWN scope wrapper marker (bash shim or legacy script)
        if let Ok(bytes) = fs::read(&cand) {
            if bytes.len() <= 32_768
                && bytes
                    .windows(b"AUTOBSPWN-SCOPE-WRAPPER".len())
                    .any(|w| w == b"AUTOBSPWN-SCOPE-WRAPPER")
            {
                continue;
            }
        }
        return Some(cand);
    }
    None
}

pub fn notify(body: &str, title: &str) {
    if !has_cmd("notify-send") {
        return;
    }
    let _ = Command::new("notify-send")
        .args(["-a", "AutoBSPWN", title, body])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn notify_simple(title: &str, body: &str) {
    if !has_cmd("notify-send") {
        return;
    }
    let _ = Command::new("notify-send")
        .args([title, body])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn notify_crit(body: &str, title: &str) {
    if !has_cmd("notify-send") {
        return;
    }
    let _ = Command::new("notify-send")
        .args(["-u", "critical", "-a", "AutoBSPWN", title, body])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn copy_clipboard(text: &str) -> bool {
    if has_cmd("xclip") {
        if let Ok(mut child) = Command::new("xclip")
            .args(["-selection", "clipboard"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            if child.wait().map(|s| s.success()).unwrap_or(false) {
                return true;
            }
        }
    }
    if has_cmd("xsel") {
        if let Ok(mut child) = Command::new("xsel")
            .arg("-ib")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            if child.wait().map(|s| s.success()).unwrap_or(false) {
                return true;
            }
        }
    }
    false
}

pub fn sha256_bytes(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

/// SHA-256 of a file while ignoring any `# >>> autobspwn-theme` .. `# <<< autobspwn-theme` block.
/// Matches `Install.sh` and `autobspwn-doctor` `file_sum()`.
pub fn file_sum(path: &Path) -> io::Result<String> {
    let bytes = fs::read(path)?;
    // If binary or no theme block marker, hash raw bytes directly for speed and exactness.
    if !bytes
        .windows(b"# >>> autobspwn-theme".len())
        .any(|w| w == b"# >>> autobspwn-theme")
    {
        return Ok(sha256_bytes(&bytes));
    }
    let mut hasher = Sha256::new();
    let mut skip = false;
    for chunk in bytes.split_inclusive(|&b| b == b'\n') {
        if chunk.starts_with(b"# >>> autobspwn-theme") {
            skip = true;
            continue;
        }
        if chunk.starts_with(b"# <<< autobspwn-theme") {
            skip = false;
            continue;
        }
        if !skip {
            hasher.update(chunk);
        }
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}

/// Natural version comparison (`a >= b`), matching GNU `sort -V` for typical distro tool versions.
pub fn ver_ge(a: &str, b: &str) -> bool {
    cmp_ver(a, b) != std::cmp::Ordering::Less
}

pub fn cmp_ver(a: &str, b: &str) -> std::cmp::Ordering {
    let ta = ver_tokens(a);
    let tb = ver_tokens(b);
    for i in 0..ta.len().max(tb.len()) {
        let ord = match (ta.get(i), tb.get(i)) {
            (Some(VerTok::Num(x)), Some(VerTok::Num(y))) => x.cmp(y),
            (Some(VerTok::Str(x)), Some(VerTok::Str(y))) => x.cmp(y),
            (Some(VerTok::Num(_)), Some(VerTok::Str(_))) => std::cmp::Ordering::Greater,
            (Some(VerTok::Str(_)), Some(VerTok::Num(_))) => std::cmp::Ordering::Less,
            (Some(VerTok::Num(0)), None) => std::cmp::Ordering::Equal,
            (None, Some(VerTok::Num(0))) => std::cmp::Ordering::Equal,
            (Some(_), None) => std::cmp::Ordering::Greater,
            (None, Some(_)) => std::cmp::Ordering::Less,
            (None, None) => std::cmp::Ordering::Equal,
        };
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    std::cmp::Ordering::Equal
}

#[derive(Debug, PartialEq, Eq)]
enum VerTok {
    Num(u64),
    Str(String),
}

fn ver_tokens(s: &str) -> Vec<VerTok> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'.' || bytes[i] == b'-' || bytes[i] == b'_' {
            i += 1;
            continue;
        }
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let n = s[start..i].parse::<u64>().unwrap_or(0);
            out.push(VerTok::Num(n));
        } else {
            let start = i;
            while i < bytes.len()
                && !bytes[i].is_ascii_digit()
                && !matches!(bytes[i], b'.' | b'-' | b'_')
            {
                i += 1;
            }
            out.push(VerTok::Str(s[start..i].to_string()));
        }
    }
    out
}

pub fn first_version(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let mut dots = 0;
            while i < bytes.len() && bytes[i] == b'.' {
                let dot_pos = i;
                i += 1;
                if i < bytes.len() && bytes[i].is_ascii_digit() {
                    dots += 1;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                } else {
                    i = dot_pos;
                    break;
                }
            }
            if dots >= 1 {
                if i < bytes.len() && bytes[i].is_ascii_lowercase() {
                    i += 1;
                }
                return Some(text[start..i].to_string());
            }
        } else {
            i += 1;
        }
    }
    None
}

pub fn polycolor(key: &str, default: &str) -> String {
    let file = paths::polybar_dir().join("colors.ini");
    let raw = |k: &str, def: &str| -> String {
        if let Ok(content) = fs::read_to_string(&file) {
            for line in content.lines() {
                if let Some((lhs, rhs)) = line.split_once('=') {
                    if lhs.trim() == k {
                        let v = rhs.trim();
                        if !v.is_empty() {
                            return v.to_string();
                        }
                    }
                }
            }
        }
        def.to_string()
    };
    if env::var("AB_PILL").as_deref() == Ok("1") {
        match key {
            "muted" => {
                let fallback = raw("muted", default);
                return raw("on-shade-dim", &fallback);
            }
            "alert" | "warning" => {}
            _ => return raw("on-shade", default),
        }
    }
    raw(key, default)
}

pub fn hosts_lookup_name_for_ip(ip: &str) -> Vec<String> {
    let Ok(content) = fs::read_to_string(paths::hosts_file()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in content.lines() {
        let stripped = line.split('#').next().unwrap_or("");
        let mut fields = stripped.split_whitespace();
        let Some(first) = fields.next() else {
            continue;
        };
        if first == ip {
            for name in fields {
                out.push(name.to_string());
            }
        }
    }
    out
}

pub fn hosts_lookup_ip_for_name(name: &str) -> Option<String> {
    let Ok(content) = fs::read_to_string(paths::hosts_file()) else {
        return None;
    };
    let want = name.to_ascii_lowercase();
    for line in content.lines() {
        let stripped = line.split('#').next().unwrap_or("");
        let mut fields = stripped.split_whitespace();
        let Some(ip) = fields.next() else {
            continue;
        };
        for h in fields {
            if h.eq_ignore_ascii_case(&want) {
                return Some(ip.to_string());
            }
        }
    }
    None
}

pub fn euid() -> u32 {
    unsafe { libc::geteuid() }
}

pub fn egid() -> u32 {
    unsafe { libc::getegid() }
}

pub fn isatty_stdin() -> bool {
    unsafe { libc::isatty(libc::STDIN_FILENO) != 0 }
}

pub fn isatty_stdout() -> bool {
    unsafe { libc::isatty(libc::STDOUT_FILENO) != 0 }
}

pub fn pgrep_user_exact(name: &str) -> bool {
    Command::new("pgrep")
        .args(["-u", &euid().to_string(), "-x", name])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn pkill_user_exact(sig: Option<&str>, name: &str) -> bool {
    let mut cmd = Command::new("pkill");
    if let Some(s) = sig {
        cmd.arg(s);
    }
    cmd.args(["-u", &euid().to_string(), "-x", name])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipv4_strict_validation() {
        assert!(is_ipv4("10.10.11.42"));
        assert!(is_ipv4("0.0.0.0"));
        assert!(is_ipv4("255.255.255.255"));
        assert!(!is_ipv4("010.010.011.005"));
        assert!(!is_ipv4("10.10.011.5"));
        assert!(!is_ipv4("256.1.1.1"));
        assert!(!is_ipv4("10.10.11"));
        assert!(!is_ipv4("0x0a0a0b05"));
        assert!(!is_ipv4("1.2.3.4; id"));
    }

    #[test]
    fn hostname_rejects_hex_and_numeric() {
        assert!(is_hostname("dc01.corp.local"));
        assert!(is_hostname("*.corp.local"));
        assert!(!is_hostname("0x0a0a0b05"));
        assert!(!is_hostname("0xa.0xa.0xb.0x5"));
        assert!(!is_hostname("168430341"));
        assert!(!is_hostname("$(id)"));
    }

    #[test]
    fn polybar_escape_drops_all_percent() {
        assert_eq!(polybar_escape("%{A1:reboot:}x%{A}"), "{A1:reboot:}x{A}");
        assert_eq!(polybar_escape("%%{F#fff}ok"), "{F#fff}ok");
    }

    #[test]
    fn version_comparison() {
        assert!(ver_ge("3.7.1", "3.7"));
        assert!(ver_ge("3.6.3", "3.6"));
        assert!(!ver_ge("3.5.9", "3.6"));
        assert!(!ver_ge("3.0a", "3.2"));
        assert!(ver_ge("3.4.5", "3.4.5"));
        assert_eq!(first_version("tmux 3.0a\n").as_deref(), Some("3.0a"));
        assert_eq!(first_version("polybar 3.7.2\n").as_deref(), Some("3.7.2"));
    }
}
