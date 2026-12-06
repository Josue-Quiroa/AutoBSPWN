use std::env;
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::paths;
use crate::util;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeStatus {
    InScope,
    OutOfScope,
    NoScope,
    Invalid,
}

impl ScopeStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ScopeStatus::InScope => "in-scope",
            ScopeStatus::OutOfScope => "out-of-scope",
            ScopeStatus::NoScope => "no-scope",
            ScopeStatus::Invalid => "invalid",
        }
    }

    pub fn exit_code(self) -> i32 {
        match self {
            ScopeStatus::InScope => 0,
            ScopeStatus::OutOfScope => 1,
            ScopeStatus::NoScope => 2,
            ScopeStatus::Invalid => 3,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScopeResult {
    pub status: ScopeStatus,
    pub reason: String,
    pub src: Option<PathBuf>,
}

#[derive(Debug, Default, Clone)]
pub struct ScopeRules {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub bad: Vec<String>,
}

impl ScopeRules {
    pub fn is_empty(&self) -> bool {
        self.include.is_empty() && self.exclude.is_empty()
    }
}

/// Parse an IP, CIDR, or nmap-style octet spec (`10.0.0.5-20`, `10.10.1-12.7`, `10.0.0.1,3,5`,
/// `10.0.0.*`) into a conservative bounding `(lo, hi)` `u32` range.
pub fn net_range(s: &str) -> Option<(u32, u32)> {
    if s.is_empty() {
        return None;
    }
    if !s.contains('/') && s.bytes().any(|b| matches!(b, b'-' | b',' | b'*')) {
        if !s
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'*' | b',' | b'-'))
        {
            return None;
        }
        let octets: Vec<&str> = s.split('.').collect();
        if octets.len() != 4 {
            return None;
        }
        let mut lo: u32 = 0;
        let mut hi: u32 = 0;
        for o in octets {
            let (mn, mx) = if o == "*" {
                (0u32, 255u32)
            } else {
                let mut mn = 256u32;
                let mut mx: i32 = -1;
                if o.is_empty() {
                    return None;
                }
                for tok in o.split(',') {
                    if tok.is_empty() {
                        return None;
                    }
                    let (a, b) = if let Some((lhs, rhs)) = tok.split_once('-') {
                        (parse_strict_octet(lhs)?, parse_strict_octet(rhs)?)
                    } else {
                        let v = parse_strict_octet(tok)?;
                        (v, v)
                    };
                    if a > b || b > 255 {
                        return None;
                    }
                    mn = mn.min(a);
                    mx = mx.max(b as i32);
                }
                if mn > 255 || mx < 0 {
                    return None;
                }
                (mn, mx as u32)
            };
            lo = (lo << 8) | mn;
            hi = (hi << 8) | mx;
        }
        return Some((lo, hi));
    }

    let (ip_str, bits) = if let Some((lhs, rhs)) = s.split_once('/') {
        if rhs.is_empty() || rhs.len() > 2 || !rhs.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let b: u32 = rhs.parse().ok()?;
        if b > 32 {
            return None;
        }
        (lhs, b)
    } else {
        (s, 32)
    };

    let ip = util::parse_ipv4(ip_str)?;
    let mask: u32 = if bits == 0 {
        0
    } else {
        !0u32 << (32 - bits)
    };
    let lo = ip & mask;
    let hi = lo | !mask;
    Some((lo, hi))
}

fn parse_strict_octet(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 3 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if s.len() > 1 && s.starts_with('0') {
        return None;
    }
    let v: u32 = s.parse().ok()?;
    if v <= 255 {
        Some(v)
    } else {
        None
    }
}

/// Hostname matches pattern: exact case-insensitive match, or `*.domain` = subdomains only.
pub fn host_match(host: &str, pattern: &str) -> bool {
    let h = host.to_ascii_lowercase();
    let p = pattern.to_ascii_lowercase();
    let h = h.trim_end_matches('.');
    let p = p.trim_end_matches('.');
    if h.is_empty() || p.is_empty() {
        return false;
    }
    if let Some(suffix) = p.strip_prefix("*.") {
        if suffix.is_empty() {
            return false;
        }
        h.len() > suffix.len() + 1 && h.ends_with(suffix) && h.as_bytes()[h.len() - suffix.len() - 1] == b'.'
    } else {
        h == p
    }
}

pub fn find_scope_file(query: &str, explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return if p.is_file() {
            Some(p.to_path_buf())
        } else {
            None
        };
    }
    if let Ok(env_file) = env::var("AB_SCOPE_FILE") {
        if !env_file.is_empty() {
            let p = PathBuf::from(env_file);
            return if p.is_file() { Some(p) } else { None };
        }
    }
    let targets = paths::targets_root();
    if let Some(ip) = util::focus_ip() {
        if util::is_ipv4(&ip) {
            let p = targets.join(&ip).join("scope.conf");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if util::is_ipv4(query) {
        let p = targets.join(query).join("scope.conf");
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn load_scope_rules(path: &Path) -> Option<ScopeRules> {
    let content = fs::read_to_string(path).ok()?;
    let mut rules = ScopeRules::default();
    for raw_line in content.lines() {
        let line = raw_line.split('#').next().unwrap_or("");
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((lhs, rhs)) = trimmed.split_once(':') else {
            rules.bad.push(line.to_string());
            continue;
        };
        let key = lhs.trim();
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphabetic()) {
            rules.bad.push(line.to_string());
            continue;
        }
        let key_lc = key.to_ascii_lowercase();
        let normalized_rhs = rhs.replace(',', " ");
        for tok in normalized_rhs.split_whitespace() {
            if net_range(tok).is_none() && !util::is_hostname(tok) {
                rules.bad.push(tok.to_string());
                continue;
            }
            match key_lc.as_str() {
                "in" | "include" => rules.include.push(tok.to_string()),
                "out" | "exclude" => rules.exclude.push(tok.to_string()),
                _ => rules.bad.push(format!("{key_lc}: {tok}")),
            }
        }
    }
    Some(rules)
}

enum MatchMode {
    Contain,
    Overlap,
}

fn rule_hits(rule: &str, mode: MatchMode, qrange: Option<(u32, u32)>, names: &[String]) -> bool {
    if let Some((lo, hi)) = net_range(rule) {
        if let Some((qlo, qhi)) = qrange {
            return match mode {
                MatchMode::Contain => qlo >= lo && qhi <= hi,
                MatchMode::Overlap => qlo <= hi && qhi >= lo,
            };
        }
        return false;
    }
    names.iter().any(|n| host_match(n, rule))
}

fn looks_like_cidr(s: &str) -> bool {
    let Some((lhs, rhs)) = s.split_once('/') else {
        return false;
    };
    if rhs.is_empty() || rhs.len() > 2 || !rhs.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let parts: Vec<&str> = lhs.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 3 && p.bytes().all(|b| b.is_ascii_digit()))
}

pub fn check_target(raw: &str, explicit_file: Option<&Path>) -> ScopeResult {
    let mut q = raw;
    if let Some((_, rest)) = q.split_once("://") {
        q = rest;
    }
    if let Some((_, rest)) = q.split_once('@') {
        q = rest;
    }
    if let Some(rest) = q.strip_prefix('[') {
        q = rest.split(']').next().unwrap_or(rest);
    }
    // IPv6 check: two or more colons
    if q.bytes().filter(|&b| b == b':').count() >= 2 {
        return ScopeResult {
            status: ScopeStatus::Invalid,
            reason: format!("IPv6 no soportado por scope.conf: {raw}"),
            src: None,
        };
    }
    if !looks_like_cidr(q) {
        q = q.split(['/', '?', '#']).next().unwrap_or(q);
    }
    if let Some((host_only, _)) = q.split_once(':') {
        q = host_only;
    }
    q = q.trim_end_matches('.');

    let mut qrange: Option<(u32, u32)> = None;
    let mut names: Vec<String> = Vec::new();

    if let Some(r) = net_range(q) {
        qrange = Some(r);
        if util::is_ipv4(q) {
            names = util::hosts_lookup_name_for_ip(q);
        }
    } else if util::is_hostname(q) {
        names.push(q.to_string());
        if let Some(ip) = util::hosts_lookup_ip_for_name(q) {
            if util::is_ipv4(&ip) {
                qrange = net_range(&ip);
            }
        }
    } else {
        return ScopeResult {
            status: ScopeStatus::Invalid,
            reason: format!("no es una IP, red ni host: {raw}"),
            src: None,
        };
    }

    let Some(sf) = find_scope_file(q, explicit_file) else {
        return ScopeResult {
            status: ScopeStatus::NoScope,
            reason: "sin scope.conf".to_string(),
            src: None,
        };
    };

    let Some(rules) = load_scope_rules(&sf) else {
        return ScopeResult {
            status: ScopeStatus::NoScope,
            reason: "sin scope.conf".to_string(),
            src: Some(sf),
        };
    };

    if rules.is_empty() {
        return ScopeResult {
            status: ScopeStatus::NoScope,
            reason: "scope.conf sin reglas".to_string(),
            src: Some(sf),
        };
    }

    for rule in &rules.exclude {
        if rule_hits(rule, MatchMode::Overlap, qrange, &names) {
            return ScopeResult {
                status: ScopeStatus::OutOfScope,
                reason: format!("excluido por out: {rule}"),
                src: Some(sf),
            };
        }
    }

    if rules.include.is_empty() {
        return ScopeResult {
            status: ScopeStatus::InScope,
            reason: "sin reglas in:, no excluido".to_string(),
            src: Some(sf),
        };
    }

    for rule in &rules.include {
        if rule_hits(rule, MatchMode::Contain, qrange, &names) {
            return ScopeResult {
                status: ScopeStatus::InScope,
                reason: format!("in: {rule}"),
                src: Some(sf),
            };
        }
    }

    ScopeResult {
        status: ScopeStatus::OutOfScope,
        reason: "no aparece en ninguna regla in:".to_string(),
        src: Some(sf),
    }
}

/// Guard check matching `ab_scope_guard`: returns `true` if allowed to proceed, `false` if blocked.
pub fn scope_guard(force: bool, what: &str, targets: &[String]) -> bool {
    let mut blocked = false;
    let force_logged = env::var("AB_SCOPE_FORCE_LOGGED").as_deref() == Ok("1");

    for t in targets {
        let mut res = check_target(t, None);
        if res.status == ScopeStatus::Invalid {
            if let Some(sf) = find_scope_file(t, None) {
                if let Some(rules) = load_scope_rules(&sf) {
                    if !rules.is_empty() {
                        res.src = Some(sf);
                        res.reason = format!("no verificable: {}", res.reason);
                        res.status = ScopeStatus::OutOfScope;
                    }
                }
            }
        }
        if res.status != ScopeStatus::OutOfScope {
            continue;
        }
        if force {
            eprintln!("[!] {t} FUERA DE SCOPE ({}) — forzado con --force", res.reason);
            if !force_logged && util::is_ipv4(t) {
                util::timeline(t, "scope-force", what);
            }
        } else {
            let src_s = res
                .src
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            eprintln!(
                "[-] {what} bloqueado: {t} está FUERA DE SCOPE ({}). Revisa {src_s} o usa --force",
                res.reason
            );
            util::notify_crit(
                &format!("{what} bloqueado: {t} está fuera de scope ({})", res.reason),
                "Fuera de scope",
            );
            blocked = true;
        }
    }
    !blocked
}

const SCOPE_CHECK_HELP: &str = "\
AutoBSPWN v3.4.5 — scope-check <ip|host|CIDR|URL> [...]   (scope guard)
  Prints in-scope / out-of-scope / no-scope for each argument, using the ACTIVE target's
  ~/targets/<ip>/scope.conf (or $AB_SCOPE_FILE, or ~/targets/<arg>/scope.conf).
  -v  also print the reason    -f FILE  use this scope file
  exit: 0 all in scope · 1 any out of scope · 2 no scope defined · 3 unparseable argument";

pub fn run_check(args: &[String]) -> i32 {
    let mut verbose = false;
    let mut explicit: Option<PathBuf> = None;
    let mut targets: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-v" | "--verbose" => verbose = true,
            "-f" | "--file" => {
                i += 1;
                explicit = Some(PathBuf::from(args.get(i).map(String::as_str).unwrap_or("")));
            }
            "-h" | "--help" => {
                println!("{SCOPE_CHECK_HELP}");
                return 0;
            }
            a => targets.push(a.to_string()),
        }
        i += 1;
    }

    if targets.is_empty() {
        eprintln!("Uso: scope-check [-v] [-f scope.conf] <ip|host|CIDR|URL>...");
        return 3;
    }

    let mut worst = 0;
    let multi = targets.len() > 1;
    for t in &targets {
        let res = check_target(t, explicit.as_deref());
        let rc = res.status.exit_code();
        if verbose || multi {
            if verbose {
                println!("{t}\t{}\t{}", res.status.as_str(), res.reason);
            } else {
                println!("{t}\t{}", res.status.as_str());
            }
        } else {
            println!("{}", res.status.as_str());
        }
        // severity: out (1) > invalid (3) > no-scope (2) > in (0)
        match rc {
            1 => worst = 1,
            3 if worst != 1 => worst = 3,
            2 if worst == 0 => worst = 2,
            _ => {}
        }
    }
    worst
}

const NMAP_TAKES_VALUE: &[&str] = &[
    "-p",
    "-e",
    "-S",
    "-D",
    "-g",
    "-oN",
    "-oX",
    "-oG",
    "-oA",
    "-oS",
    "-oM",
    "-iR",
    "-sI",
    "-b",
    "--script",
    "--script-args",
    "--script-args-file",
    "--exclude",
    "--excludefile",
    "--top-ports",
    "--port-ratio",
    "--min-rate",
    "--max-rate",
    "--max-retries",
    "--host-timeout",
    "--datadir",
    "--data-length",
    "--data",
    "--data-string",
    "--ttl",
    "--spoof-mac",
    "--dns-servers",
    "--version-intensity",
    "--stylesheet",
    "--resume",
    "--scan-delay",
    "--max-scan-delay",
    "--min-hostgroup",
    "--max-hostgroup",
    "--min-parallelism",
    "--max-parallelism",
    "--min-rtt-timeout",
    "--max-rtt-timeout",
    "--initial-rtt-timeout",
    "--mtu",
    "--proxies",
    "--source-port",
    "--exclude-ports",
    "--servicedb",
    "--versiondb",
    "--ip-options",
    "--script-timeout",
    "--stats-every",
    "--max-os-tries",
    "--nsock-engine",
    "--script-help",
    "--min-tries",
];

fn extract_nmap_targets(args: &[String]) -> Vec<String> {
    let mut targets = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "-iL" {
            i += 1;
            let path_arg = args.get(i).map(String::as_str).unwrap_or("");
            if !path_arg.is_empty() && path_arg != "-" {
                if let Ok(content) = fs::read_to_string(path_arg) {
                    for line in content.lines() {
                        let stripped = line.split('#').next().unwrap_or("");
                        for w in stripped.split_whitespace() {
                            targets.push(w.to_string());
                        }
                    }
                } else {
                    targets.push(format!("<lista -iL no legible: {path_arg}>"));
                }
            } else {
                let shown = if path_arg.is_empty() { "?" } else { path_arg };
                targets.push(format!("<lista -iL no legible: {shown}>"));
            }
        } else if NMAP_TAKES_VALUE.contains(&a) {
            i += 1;
        } else if !a.starts_with('-') {
            targets.push(a.to_string());
        }
        i += 1;
    }
    targets
}

fn extract_ffuf_targets(args: &[String]) -> Vec<String> {
    let mut url: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "-u" {
            i += 1;
            if let Some(u) = args.get(i) {
                url = Some(u.clone());
            }
        } else if let Some(u) = a.strip_prefix("-u=") {
            url = Some(u.to_string());
        }
        i += 1;
    }
    match url {
        Some(u) if !u.is_empty() => vec![u.replace("FUZZ", "fuzz")],
        _ => Vec::new(),
    }
}

pub fn run_wrapper(tool: &str, raw_args: &[String]) -> i32 {
    if !matches!(tool, "nmap" | "ffuf") {
        eprintln!("autobspwn-scope-wrapper: uso: nmap|ffuf ...");
        return 2;
    }
    let Some(real) = util::real_bin(tool) else {
        eprintln!("{tool}: no está instalado (sudo apt install {tool})");
        return 127;
    };

    let mut force = false;
    let mut pass_args: Vec<String> = Vec::with_capacity(raw_args.len());
    for a in raw_args {
        if a == "--force" {
            force = true;
        } else {
            pass_args.push(a.clone());
        }
    }

    let already_checked = env::var("AB_SCOPE_CHECKED").as_deref() == Ok("1");
    let guard_disabled = env::var("AUTOBSPWN_SCOPE_GUARD").as_deref() == Ok("0");

    if !already_checked && !guard_disabled && !pass_args.is_empty() {
        let targets = match tool {
            "nmap" => extract_nmap_targets(&pass_args),
            "ffuf" => extract_ffuf_targets(&pass_args),
            _ => Vec::new(),
        };
        if !targets.is_empty() && !scope_guard(force, tool, &targets) {
            eprintln!("    ({tool} --force ... para lanzarlo igualmente)");
            return 1;
        }
    }

    let err = Command::new(&real)
        .args(&pass_args)
        .env("AB_SCOPE_CHECKED", "1")
        .exec();
    eprintln!("{tool}: error ejecutando {}: {err}", real.display());
    126
}

pub fn run_wrapper_explicit(args: &[String]) -> i32 {
    let Some((tool, rest)) = args.split_first() else {
        eprintln!("autobspwn-scope-wrapper: uso: nmap|ffuf ...");
        return 2;
    };
    run_wrapper(tool, rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn net_range_handles_ip_cidr_and_nmap_specs() {
        assert_eq!(net_range("10.0.0.5"), Some((167_772_165, 167_772_165)));
        assert_eq!(net_range("10.0.0.77/24"), Some((167_772_160, 167_772_415)));
        assert_eq!(net_range("0.0.0.0/0"), Some((0, u32::MAX)));
        assert_eq!(net_range("10.0.0.5-20"), Some((167_772_165, 167_772_180)));
        assert_eq!(net_range("10.0.0.*"), Some((167_772_160, 167_772_415)));
        assert_eq!(net_range("10.10.11.2,3,50"), Some((168_430_338, 168_430_386)));
        assert!(net_range("10.0.0.0/33").is_none());
        assert!(net_range("10.0.0.20-5").is_none());
        assert!(net_range("010.010.011.005").is_none());
        assert!(net_range("corp.local").is_none());
    }

    #[test]
    fn host_match_exact_and_wildcard() {
        assert!(host_match("DC01.corp.local", "dc01.CORP.local"));
        assert!(host_match("a.b.corp.local", "*.corp.local"));
        assert!(!host_match("corp.local", "*.corp.local"));
        assert!(!host_match("notcorp.local", "*.corp.local"));
        assert!(!host_match("corp.local.evil.com", "*.corp.local"));
    }

    #[test]
    fn nmap_target_extraction_skips_option_values() {
        let args: Vec<String> = ["-p", "10.10.11.1", "--stats-every", "5s", "10.10.11.42"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(extract_nmap_targets(&args), vec!["10.10.11.42"]);

        let stdin_args: Vec<String> = ["-iL", "-"].into_iter().map(String::from).collect();
        let t = extract_nmap_targets(&stdin_args);
        assert_eq!(t.len(), 1);
        assert!(t[0].contains("-iL no legible"));
    }
}
