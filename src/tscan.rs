use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::scope;
use crate::util;

const TSCAN_HELP: &str = "\
AutoBSPWN v3.4.5 — tscan: recon pipeline for the Target HUD.
  tscan [--force] [--no-sudo] {fast|full|udp|ad} [ip]      (ip = active target by default)
    fast  top 1000 TCP, SYN + versions (light)       full  all 65535 TCP, then -sC -sV on the open ones
    udp   top 100 UDP (needs root)                   ad    typical AD ports + AD/SMB/LDAP scripts
Results: ~/targets/<ip>/nmap/<perfil>-<fecha>.{nmap,gnmap,xml}
Keeps ~/targets/<ip>/ports.txt (TCP, comma list → {ports} in quick commands), ports-udp.txt and
nmap/ports.tsv (port, proto, service, first seen, profile); notifies the NEW open ports.
Checks scope.conf first (scope-check): out of scope → blocked unless --force.";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct PortKey {
    port: u16,
    proto: String,
}

impl PortKey {
    fn display(&self) -> String {
        format!("{}/{}", self.port, self.proto)
    }

    fn parse(s: &str) -> Option<Self> {
        let (p, proto) = s.split_once('/')?;
        let port = p.parse::<u16>().ok()?;
        if proto.is_empty() {
            return None;
        }
        Some(Self {
            port,
            proto: proto.to_string(),
        })
    }
}

fn parse_gnmap_open_ports(path: &Path) -> BTreeMap<PortKey, String> {
    let mut found: BTreeMap<PortKey, String> = BTreeMap::new();
    let Ok(content) = fs::read_to_string(path) else {
        return found;
    };
    for line in content.lines() {
        let Some((_, rest)) = line.split_once("Ports: ") else {
            continue;
        };
        let ports_part = rest.split('\t').next().unwrap_or(rest);
        for entry in ports_part.split(", ") {
            let fields: Vec<&str> = entry.split('/').collect();
            if fields.len() >= 5 && fields[1] == "open" {
                let Ok(port) = fields[0].trim().parse::<u16>() else {
                    continue;
                };
                let proto = fields[2].trim();
                if proto.is_empty() {
                    continue;
                }
                let svc = fields[4].trim();
                let svc_s = if svc.is_empty() { "?" } else { svc };
                let key = PortKey {
                    port,
                    proto: proto.to_string(),
                };
                match found.get(&key) {
                    None => {
                        found.insert(key, svc_s.to_string());
                    }
                    Some(cur) if cur == "?" && svc_s != "?" => {
                        found.insert(key, svc_s.to_string());
                    }
                    _ => {}
                }
            }
        }
    }
    found
}

fn run_nmap(nmap: &Path, use_sudo: bool, base: &Path, ip: &str, extra: &[&str]) -> i32 {
    let base_s = base.display().to_string();
    println!("[*] nmap {} → {base_s}.*", extra.join(" "));
    let mut cmd = if use_sudo {
        let mut c = Command::new("sudo");
        c.arg(nmap);
        c
    } else {
        Command::new(nmap)
    };
    cmd.args(extra)
        .args(["-oA", &base_s, ip])
        .env("AB_SCOPE_CHECKED", "1");
    let rc = cmd.status().map(|s| s.code().unwrap_or(1)).unwrap_or(1);

    if use_sudo {
        let owner = format!("{}:{}", util::euid(), util::egid());
        let files: Vec<PathBuf> = ["nmap", "gnmap", "xml"]
            .into_iter()
            .map(|ext| PathBuf::from(format!("{base_s}.{ext}")))
            .filter(|p| p.exists())
            .collect();
        if !files.is_empty() {
            let ok = Command::new("sudo")
                .args(["-n", "chown", &owner])
                .args(&files)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ok {
                let _ = Command::new("sudo")
                    .args(["chown", &owner])
                    .args(&files)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }
    rc
}

fn read_port_list_file(path: &Path, proto: &str) -> Vec<PortKey> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.split([',', '\n', '\r', ' ', '\t'])
        .filter_map(|tok| tok.parse::<u16>().ok())
        .map(|port| PortKey {
            port,
            proto: proto.to_string(),
        })
        .collect()
}

pub fn run(args: &[String]) -> i32 {
    let mut force = false;
    let mut nosudo = false;
    let mut profile: Option<&str> = None;
    let mut ip_arg: Option<String> = None;

    for a in args {
        match a.as_str() {
            "--force" => force = true,
            "--no-sudo" => nosudo = true,
            "-h" | "--help" => {
                println!("{TSCAN_HELP}");
                return 0;
            }
            "fast" => profile = Some("fast"),
            "full" => profile = Some("full"),
            "udp" => profile = Some("udp"),
            "ad" => profile = Some("ad"),
            s if s.starts_with('-') => {
                eprintln!("tscan: opción desconocida {s}");
                eprintln!("{TSCAN_HELP}");
                return 2;
            }
            other => ip_arg = Some(other.to_string()),
        }
    }

    let Some(profile) = profile else {
        eprintln!("{TSCAN_HELP}");
        return 2;
    };
    let ip = ip_arg
        .filter(|s| !s.is_empty())
        .or_else(util::focus_ip)
        .unwrap_or_default();
    if ip.is_empty() {
        eprintln!("tscan: no hay target activo (setFocus <ip> o tscan {profile} <ip>)");
        return 2;
    }
    if !util::is_ipv4(&ip) {
        eprintln!("tscan: IP inválida: {ip}");
        return 2;
    }

    let Some(nmap) = util::real_bin("nmap") else {
        eprintln!("tscan: nmap no está instalado (sudo apt install nmap)");
        return 1;
    };

    if !scope::scope_guard(force, &format!("tscan {profile}"), std::slice::from_ref(&ip)) {
        eprintln!("    (tscan --force {profile} {ip} para lanzarlo igualmente)");
        return 1;
    }

    let dir = match util::target_dir(&ip) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("tscan: error creando directorio de target: {e}");
            return 1;
        }
    };
    let out_dir = dir.join("nmap");
    let ts = util::compact_timestamp();
    let mut base = out_dir.join(format!("{profile}-{ts}"));
    let mut n = 2usize;
    while PathBuf::from(format!("{}.gnmap", base.display())).exists()
        || PathBuf::from(format!("{}.nmap", base.display())).exists()
    {
        base = out_dir.join(format!("{profile}-{ts}-{n}"));
        n += 1;
    }

    let mut use_sudo = false;
    let mut is_root = util::euid() == 0;
    if !is_root && !nosudo && util::has_cmd("sudo") {
        let cached = Command::new("sudo")
            .args(["-n", "true"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        let prompted = if cached {
            true
        } else if util::isatty_stdin() {
            Command::new("sudo")
                .arg("-v")
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        } else {
            false
        };
        if prompted {
            use_sudo = true;
            is_root = true;
        } else {
            eprintln!("[!] sin sudo: escaneo TCP connect (-sT) en lugar de SYN");
        }
    }

    let tcp = if is_root { "-sS" } else { "-sT" };
    if profile == "udp" && !is_root {
        eprintln!("tscan: el escaneo UDP necesita root (sudo)");
        return 1;
    }

    let start_detail = if use_sudo {
        format!("inicio ({tcp}, sudo)")
    } else {
        format!("inicio ({tcp})")
    };
    util::timeline(&ip, &format!("tscan {profile}"), &start_detail);

    let mut svc_base: Option<PathBuf> = None;
    match profile {
        "fast" => {
            let rc = run_nmap(
                &nmap,
                use_sudo,
                &base,
                &ip,
                &[
                    tcp,
                    "-sV",
                    "--version-light",
                    "--top-ports",
                    "1000",
                    "-T4",
                    "--min-rate",
                    "1000",
                    "-Pn",
                    "-n",
                    "--open",
                ],
            );
            if rc != 0 {
                return rc;
            }
        }
        "full" => {
            let rc = run_nmap(
                &nmap,
                use_sudo,
                &base,
                &ip,
                &[tcp, "-p-", "-T4", "--min-rate", "3000", "-Pn", "-n", "--open"],
            );
            if rc != 0 {
                return rc;
            }
            let first_gnmap = PathBuf::from(format!("{}.gnmap", base.display()));
            let open = parse_gnmap_open_ports(&first_gnmap);
            let ports_csv: String = open
                .keys()
                .map(|k| k.port.to_string())
                .collect::<Vec<_>>()
                .join(",");
            if !ports_csv.is_empty() {
                println!();
                let sb = PathBuf::from(format!("{}-svc", base.display()));
                let rc2 = run_nmap(
                    &nmap,
                    use_sudo,
                    &sb,
                    &ip,
                    &[tcp, "-sC", "-sV", "-p", &ports_csv, "-Pn", "-n"],
                );
                if rc2 != 0 {
                    return rc2;
                }
                svc_base = Some(sb);
            }
        }
        "udp" => {
            let rc = run_nmap(
                &nmap,
                use_sudo,
                &base,
                &ip,
                &[
                    "-sU",
                    "--top-ports",
                    "100",
                    "-T4",
                    "--max-retries",
                    "2",
                    "-Pn",
                    "-n",
                    "--open",
                ],
            );
            if rc != 0 {
                return rc;
            }
        }
        "ad" => {
            let rc = run_nmap(
                &nmap,
                use_sudo,
                &base,
                &ip,
                &[
                    tcp,
                    "-sV",
                    "-Pn",
                    "-n",
                    "-p",
                    "53,88,135,139,389,445,464,593,636,3268,3269,3389,5985,5986,9389,47001",
                    "--script",
                    "default,ldap-rootdse,smb-os-discovery,smb2-security-mode,smb2-time,rdp-ntlm-info",
                ],
            );
            if rc != 0 {
                return rc;
            }
        }
        _ => return 2,
    }

    // Merge known ports (ports.tsv + ports.txt + ports-udp.txt) vs newly discovered ports
    let tsv = out_dir.join("ports.tsv");
    if !fs::metadata(&tsv).map(|m| m.len() > 0).unwrap_or(false) {
        let _ = fs::write(&tsv, "# puerto/proto\tservicio\tvisto_por_1a_vez\tperfil\n");
    }

    let mut known: BTreeSet<PortKey> = BTreeSet::new();
    if let Ok(content) = fs::read_to_string(&tsv) {
        for line in content.lines() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            if let Some(first) = line.split('\t').next() {
                if let Some(pk) = PortKey::parse(first.trim()) {
                    known.insert(pk);
                }
            }
        }
    }
    let tcp_file = dir.join("ports.txt");
    let udp_file = dir.join("ports-udp.txt");
    for pk in read_port_list_file(&tcp_file, "tcp") {
        known.insert(pk);
    }
    for pk in read_port_list_file(&udp_file, "udp") {
        known.insert(pk);
    }

    let mut found = parse_gnmap_open_ports(&PathBuf::from(format!("{}.gnmap", base.display())));
    if let Some(ref sb) = svc_base {
        for (k, v) in parse_gnmap_open_ports(&PathBuf::from(format!("{}.gnmap", sb.display()))) {
            match found.get(&k) {
                None => {
                    found.insert(k, v);
                }
                Some(cur) if cur == "?" && v != "?" => {
                    found.insert(k, v);
                }
                _ => {}
            }
        }
    }

    let total = found.len();
    let now = util::iso_timestamp();
    let mut new_labels: Vec<String> = Vec::new();
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&tsv) {
        for (pk, svc) in &found {
            if !known.contains(pk) {
                let disp = pk.display();
                if svc.is_empty() {
                    new_labels.push(disp.clone());
                } else {
                    new_labels.push(format!("{disp} ({svc})"));
                }
                let _ = writeln!(f, "{disp}\t{svc}\t{now}\t{profile}");
                known.insert(pk.clone());
            }
        }
    }

    let tcp_all: Vec<u16> = known
        .iter()
        .filter(|k| k.proto == "tcp")
        .map(|k| k.port)
        .collect();
    let udp_all: Vec<u16> = known
        .iter()
        .filter(|k| k.proto == "udp")
        .map(|k| k.port)
        .collect();

    let tcp_csv = tcp_all
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let udp_csv = udp_all
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(",");

    if !tcp_csv.is_empty() {
        let _ = util::atomic_write(&tcp_file, format!("{tcp_csv}\n").as_bytes(), None);
    }
    if !udp_csv.is_empty() {
        let _ = util::atomic_write(&udp_file, format!("{udp_csv}\n").as_bytes(), None);
    }

    println!();
    let msg = if total == 0 {
        format!("{profile}: sin puertos abiertos (¿host caído o filtrado?)")
    } else if new_labels.is_empty() {
        format!("{profile}: {total} abiertos, ninguno nuevo")
    } else {
        format!("{profile}: {total} abiertos · NUEVOS: {}", new_labels.join(", "))
    };
    println!("[+] {ip} — {msg}");
    if !tcp_csv.is_empty() {
        println!("    ports.txt: {tcp_csv}");
    }
    util::notify(&msg, &format!("tscan {ip}"));
    util::timeline(
        &ip,
        &format!("tscan {profile}"),
        &format!("fin: {total} abiertos, {} nuevos", new_labels.len()),
    );
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gnmap_parser_extracts_open_ports() {
        let tmp = std::env::temp_dir().join("ab_test_gnmap.gnmap");
        fs::write(
            &tmp,
            "# Nmap\nHost: 10.10.11.42 ()\tPorts: 22/open/tcp//ssh///, 80/open/tcp//http///, 443/closed/tcp//https///\n",
        )
        .unwrap();
        let map = parse_gnmap_open_ports(&tmp);
        let _ = fs::remove_file(&tmp);
        assert_eq!(map.len(), 2);
        assert_eq!(
            map.get(&PortKey {
                port: 22,
                proto: "tcp".into()
            })
            .map(String::as_str),
            Some("ssh")
        );
        assert_eq!(
            map.get(&PortKey {
                port: 80,
                proto: "tcp".into()
            })
            .map(String::as_str),
            Some("http")
        );
    }
}
