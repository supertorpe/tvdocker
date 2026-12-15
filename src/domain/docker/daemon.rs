use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DaemonTarget {
    LocalDefaults,
    Unix(PathBuf),
    Http(String),
    Ssl {
        addr: String,
        key: PathBuf,
        cert: PathBuf,
        ca: PathBuf,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DaemonEntry {
    pub name: String,
    pub host: String,
    pub target: DaemonTarget,
}

pub fn docker_config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("DOCKER_CONFIG") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".docker");
    }
    PathBuf::from(".docker")
}

pub fn contexts() -> Vec<DaemonEntry> {
    contexts_in(&docker_config_dir())
}

pub fn contexts_in(docker_config: &Path) -> Vec<DaemonEntry> {
    let mut entries = Vec::new();
    let default_host = std::env::var("DOCKER_HOST")
        .unwrap_or_else(|_| "unix:///var/run/docker.sock".to_string());
    entries.push(DaemonEntry {
        name: "default".to_string(),
        host: default_host,
        target: DaemonTarget::LocalDefaults,
    });

    let meta_root = docker_config.join("contexts").join("meta");
    let mut discovered: Vec<DaemonEntry> = Vec::new();
    let read_dir = match std::fs::read_dir(&meta_root) {
        Ok(rd) => rd,
        Err(_) => return entries,
    };
    for entry in read_dir.flatten() {
        let meta_path = entry.path().join("meta.json");
        let Ok(text) = std::fs::read_to_string(&meta_path) else {
            continue;
        };
        let Some(ctx) = parse_meta_entry(&text, docker_config) else {
            continue;
        };
        if ctx.name == "default" {
            continue;
        }
        discovered.push(ctx);
    }
    discovered.sort_by(|a, b| a.name.cmp(&b.name));
    entries.extend(discovered);
    entries
}

pub fn current_context_name(docker_config: &Path) -> Option<String> {
    let path = docker_config.join("config.json");
    let text = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let name = value.get("currentContext")?.as_str()?;
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

pub fn resolve_entry(raw: &str, docker_config: &Path) -> Result<DaemonEntry, String> {
    let entries = contexts_in(docker_config);
    if let Some(entry) = entries.iter().find(|e| e.name == raw) {
        return Ok(entry.clone());
    }
    if looks_like_endpoint(raw) {
        return Ok(entry_from_raw_endpoint(raw));
    }
    let known: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
    Err(format!(
        "unknown Docker context '{}'. Known contexts: {}",
        raw,
        known.join(", ")
    ))
}

pub fn resolve_selection(
    cli: Option<&str>,
    config: Option<&str>,
    env_context: Option<&str>,
    current_context: Option<&str>,
    docker_config: &Path,
) -> Result<(DaemonEntry, Option<String>), String> {
    let mut warning: Option<String> = None;

    let candidates: [(&str, Option<&str>, bool); 4] = [
        ("--daemon", cli, true),
        ("config daemon", config, false),
        ("DOCKER_CONTEXT", env_context, false),
        ("currentContext", current_context, false),
    ];

    for (source, value, hard) in candidates {
        let Some(raw) = value else { continue };
        if raw.is_empty() {
            continue;
        }
        match resolve_entry(raw, docker_config) {
            Ok(entry) => return Ok((entry, warning)),
            Err(err) => {
                if hard {
                    return Err(err);
                }
                if warning.is_none() {
                    warning = Some(format!("{} '{}' could not be resolved: {}", source, raw, err));
                }
                // continue to next candidate
            }
        }
    }

    // final fallback: default
    match resolve_entry("default", docker_config) {
        Ok(entry) => Ok((entry, warning)),
        Err(err) => Err(err),
    }
}

fn parse_meta_entry(text: &str, docker_config: &Path) -> Option<DaemonEntry> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let name = value.get("Name")?.as_str()?.to_string();
    if name.is_empty() {
        return None;
    }
    let host = value
        .get("Endpoints")?
        .get("docker")?
        .get("Host")?
        .as_str()?
        .to_string();
    if host.is_empty() {
        return None;
    }
    let target = target_for_context(&name, &host, docker_config)?;
    Some(DaemonEntry { name, host, target })
}

fn target_for_context(name: &str, host: &str, docker_config: &Path) -> Option<DaemonTarget> {
    if name == "default" {
        return Some(DaemonTarget::LocalDefaults);
    }
    Some(target_for_endpoint(host, Some((name, docker_config))))
}

fn target_for_endpoint(host: &str, context: Option<(&str, &Path)>) -> DaemonTarget {
    if let Some(path) = host.strip_prefix("unix://") {
        return DaemonTarget::Unix(PathBuf::from(path));
    }

    let is_tcpish = host.starts_with("tcp://")
        || host.starts_with("http://")
        || host.starts_with("https://");
    if is_tcpish {
        if let Some((name, docker_config)) = context {
            if let Some((ca, cert, key)) = tls_paths(name, docker_config) {
                let addr = to_tcp_addr(host);
                return DaemonTarget::Ssl { addr, key, cert, ca };
            }
        }
        let http_addr = to_http_addr(host);
        return DaemonTarget::Http(http_addr);
    }

    // Fallback: treat as unix path-like endpoint.
    DaemonTarget::Unix(PathBuf::from(host))
}

fn to_http_addr(host: &str) -> String {
    if let Some(rest) = host.strip_prefix("tcp://") {
        return format!("http://{}", rest);
    }
    if let Some(rest) = host.strip_prefix("https://") {
        return format!("http://{}", rest);
    }
    host.to_string()
}

fn to_tcp_addr(host: &str) -> String {
    if let Some(rest) = host.strip_prefix("http://") {
        return format!("tcp://{}", rest);
    }
    if let Some(rest) = host.strip_prefix("https://") {
        return format!("tcp://{}", rest);
    }
    host.to_string()
}

fn tls_paths(name: &str, docker_config: &Path) -> Option<(PathBuf, PathBuf, PathBuf)> {
    let hash = sha256_hex(name.as_bytes());
    let dir = docker_config
        .join("contexts")
        .join("tls")
        .join(hash)
        .join("docker");
    let ca = dir.join("ca.pem");
    let cert = dir.join("cert.pem");
    let key = dir.join("key.pem");
    if ca.exists() && cert.exists() && key.exists() {
        Some((ca, cert, key))
    } else {
        None
    }
}

fn looks_like_endpoint(raw: &str) -> bool {
    raw.starts_with("unix://")
        || raw.starts_with("tcp://")
        || raw.starts_with("http://")
        || raw.starts_with("https://")
}

fn entry_from_raw_endpoint(raw: &str) -> DaemonEntry {
    let host = raw.to_string();
    let target = if let Some(path) = raw.strip_prefix("unix://") {
        DaemonTarget::Unix(PathBuf::from(path))
    } else if raw.starts_with("tcp://") || raw.starts_with("http://") || raw.starts_with("https://") {
        // Raw endpoint with no context metadata: no TLS material to discover.
        DaemonTarget::Http(to_http_addr(raw))
    } else {
        // Path-like value.
        DaemonTarget::Unix(PathBuf::from(raw))
    };
    DaemonEntry {
        name: raw.to_string(),
        host,
        target,
    }
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667,
        0xbb67ae85,
        0x3c6ef372,
        0xa54ff53a,
        0x510e527f,
        0x9b05688c,
        0x1f83d9ab,
        0x5be0cd19,
    ];
    let k: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut msg = data.to_vec();
    let bit_len = (msg.len() as u64) * 8;
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut i = 0;
    while i < msg.len() {
        let mut w = [0u32; 64];
        for j in 0..16 {
            let idx = i + j * 4;
            w[j] = u32::from_be_bytes([msg[idx], msg[idx + 1], msg[idx + 2], msg[idx + 3]]);
        }
        for j in 16..64 {
            let s0 = rotr(w[j - 15], 7) ^ rotr(w[j - 15], 18) ^ (w[j - 15] >> 3);
            let s1 = rotr(w[j - 2], 17) ^ rotr(w[j - 2], 19) ^ (w[j - 2] >> 10);
            w[j] = w[j - 16]
                .wrapping_add(s0)
                .wrapping_add(w[j - 7])
                .wrapping_add(s1);
        }

        let mut a = h[0];
        let mut b = h[1];
        let mut c = h[2];
        let mut d = h[3];
        let mut e = h[4];
        let mut f = h[5];
        let mut g = h[6];
        let mut hh = h[7];

        for j in 0..64 {
            let s1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k[j])
                .wrapping_add(w[j]);
            let s0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);

        i += 64;
    }

    let mut out = String::with_capacity(64);
    for v in h {
        out.push_str(&format!("{:08x}", v));
    }
    out
}

fn rotr(x: u32, n: u32) -> u32 {
    (x >> n) | (x << (32 - n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tvdocker-daemon-{name}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_file(path: &Path, contents: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, contents).unwrap();
    }

    fn default_host() -> String {
        std::env::var("DOCKER_HOST").unwrap_or_else(|_| "unix:///var/run/docker.sock".to_string())
    }

    #[test]
    fn contexts_in_always_includes_default_first() {
        let dir = temp_dir("default-only");
        let entries = contexts_in(&dir);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "default");
        assert_eq!(entries[0].host, default_host());
        assert_eq!(entries[0].target, DaemonTarget::LocalDefaults);
    }

    #[test]
    fn contexts_in_reads_meta_and_sorts_non_default() {
        let dir = temp_dir("meta-sorted");
        write_file(
            &dir.join("contexts/meta/aaa/meta.json"),
            r#"{"Name":"other","Endpoints":{"docker":{"Host":"unix:///run/other.sock"}}}"#,
        );
        write_file(
            &dir.join("contexts/meta/bbb/meta.json"),
            r#"{"Name":"kata","Endpoints":{"docker":{"Host":"unix:///run/docker-kata.sock"}}}"#,
        );
        let entries = contexts_in(&dir);
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["default", "kata", "other"]);
        assert_eq!(entries[1].host, "unix:///run/docker-kata.sock");
        assert_eq!(
            entries[1].target,
            DaemonTarget::Unix(PathBuf::from("/run/docker-kata.sock"))
        );
    }

    #[test]
    fn contexts_in_skips_malformed_meta() {
        let dir = temp_dir("malformed");
        write_file(
            &dir.join("contexts/meta/good/meta.json"),
            r#"{"Name":"good","Endpoints":{"docker":{"Host":"unix:///run/good.sock"}}}"#,
        );
        write_file(&dir.join("contexts/meta/bad/meta.json"), "{not json");
        write_file(
            &dir.join("contexts/meta/missing-host/meta.json"),
            r#"{"Name":"missing","Endpoints":{"docker":{}}}"#,
        );
        let entries = contexts_in(&dir);
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["default", "good"]);
    }

    #[test]
    fn current_context_name_reads_config_json() {
        let dir = temp_dir("config-json");
        assert_eq!(current_context_name(&dir), None);

        write_file(&dir.join("config.json"), r#"{"currentContext":"kata"}"#);
        assert_eq!(current_context_name(&dir), Some("kata".to_string()));

        write_file(&dir.join("config.json"), r#"{"currentContext":""}"#);
        assert_eq!(current_context_name(&dir), None);

        write_file(&dir.join("config.json"), r#"{"other":"x"}"#);
        assert_eq!(current_context_name(&dir), None);
    }

    #[test]
    fn resolve_entry_accepts_name_and_raw_endpoints() {
        let dir = temp_dir("resolve-entry");
        write_file(
            &dir.join("contexts/meta/aaa/meta.json"),
            r#"{"Name":"kata","Endpoints":{"docker":{"Host":"unix:///run/docker-kata.sock"}}}"#,
        );

        let by_name = resolve_entry("kata", &dir).unwrap();
        assert_eq!(by_name.name, "kata");
        assert_eq!(by_name.host, "unix:///run/docker-kata.sock");
        assert_eq!(
            by_name.target,
            DaemonTarget::Unix(PathBuf::from("/run/docker-kata.sock"))
        );

        let by_unix = resolve_entry("unix:///x", &dir).unwrap();
        assert_eq!(by_unix.name, "unix:///x");
        assert_eq!(by_unix.host, "unix:///x");
        assert_eq!(by_unix.target, DaemonTarget::Unix(PathBuf::from("/x")));

        let by_tcp = resolve_entry("tcp://h:2375", &dir).unwrap();
        assert_eq!(by_tcp.name, "tcp://h:2375");
        assert_eq!(by_tcp.host, "tcp://h:2375");
        assert_eq!(by_tcp.target, DaemonTarget::Http("http://h:2375".to_string()));
    }

    #[test]
    fn resolve_entry_rejects_unknown_name() {
        let dir = temp_dir("unknown");
        write_file(
            &dir.join("contexts/meta/aaa/meta.json"),
            r#"{"Name":"kata","Endpoints":{"docker":{"Host":"unix:///run/docker-kata.sock"}}}"#,
        );
        let err = resolve_entry("nope", &dir).unwrap_err();
        assert!(err.contains("nope"));
        assert!(err.contains("default"));
        assert!(err.contains("kata"));
    }

    #[test]
    fn resolve_entry_rejects_path_like_typo_as_endpoint() {
        let dir = temp_dir("pathlike-typo");
        let err = resolve_entry("foo/bar", &dir).unwrap_err();
        assert!(err.contains("unknown Docker context 'foo/bar'"));
        assert!(err.contains("default"));
    }

    #[test]
    fn resolve_selection_rejects_path_like_cli_and_soft_falls_back() {
        let dir = temp_dir("pathlike-selection");

        // Explicit CLI typo is a hard error.
        let err = resolve_selection(Some("foo/bar"), None, None, None, &dir).unwrap_err();
        assert!(err.contains("foo/bar"));

        // Stale config falls back with warning.
        let (entry, warning) =
            resolve_selection(None, Some("foo/bar"), None, None, &dir).unwrap();
        assert_eq!(entry.name, "default");
        let warning = warning.expect("stale config should warn");
        assert!(warning.contains("foo/bar"));

        // Stale env falls back with warning.
        let (entry, warning) =
            resolve_selection(None, None, Some("foo/bar"), None, &dir).unwrap();
        assert_eq!(entry.name, "default");
        let warning = warning.expect("stale env should warn");
        assert!(warning.contains("foo/bar"));

        // Stale currentContext falls back with warning.
        let (entry, warning) =
            resolve_selection(None, None, None, Some("foo/bar"), &dir).unwrap();
        assert_eq!(entry.name, "default");
        let warning = warning.expect("stale currentContext should warn");
        assert!(warning.contains("foo/bar"));
    }

    #[test]
    fn resolve_selection_prefers_cli_and_soft_falls_back_on_stale_config() {
        let dir = temp_dir("selection");
        write_file(
            &dir.join("contexts/meta/aaa/meta.json"),
            r#"{"Name":"kata","Endpoints":{"docker":{"Host":"unix:///run/docker-kata.sock"}}}"#,
        );

        let (entry, warning) =
            resolve_selection(Some("kata"), Some("missing"), None, None, &dir).unwrap();
        assert_eq!(entry.name, "kata");
        assert!(warning.is_none());

        let err = resolve_selection(Some("missing"), Some("kata"), None, None, &dir).unwrap_err();
        assert!(err.contains("missing"));

        let (entry, warning) =
            resolve_selection(None, Some("missing"), None, Some("kata"), &dir).unwrap();
        assert_eq!(entry.name, "kata");
        let warning = warning.expect("stale config should warn");
        assert!(warning.contains("missing"));

        let (entry, warning) = resolve_selection(None, None, None, None, &dir).unwrap();
        assert_eq!(entry.name, "default");
        assert!(warning.is_none());
    }

    #[test]
    fn contexts_in_maps_tls_material_to_ssl() {
        let dir = temp_dir("tls");
        write_file(
            &dir.join("contexts/meta/aaa/meta.json"),
            r#"{"Name":"remote","Endpoints":{"docker":{"Host":"tcp://example.com:2376"}}}"#,
        );
        let hash = sha256_hex(b"remote");
        let tls_dir = dir.join("contexts/tls").join(hash).join("docker");
        write_file(&tls_dir.join("ca.pem"), "ca");
        write_file(&tls_dir.join("cert.pem"), "cert");
        write_file(&tls_dir.join("key.pem"), "key");

        let entries = contexts_in(&dir);
        let remote = entries.iter().find(|e| e.name == "remote").unwrap();
        assert_eq!(
            remote.target,
            DaemonTarget::Ssl {
                addr: "tcp://example.com:2376".to_string(),
                key: tls_dir.join("key.pem"),
                cert: tls_dir.join("cert.pem"),
                ca: tls_dir.join("ca.pem"),
            }
        );
    }

    #[test]
    fn resolve_selection_falls_back_over_env_and_current_context() {
        let dir = temp_dir("fallback-chain");
        write_file(
            &dir.join("contexts/meta/aaa/meta.json"),
            r#"{"Name":"kata","Endpoints":{"docker":{"Host":"unix:///run/docker-kata.sock"}}}"#,
        );

        // stale env_context falls back to current_context
        let (entry, warning) =
            resolve_selection(None, None, Some("missing-env"), Some("kata"), &dir).unwrap();
        assert_eq!(entry.name, "kata");
        assert!(warning.unwrap().contains("missing-env"));

        // stale current_context falls back to default
        let (entry, warning) =
            resolve_selection(None, None, None, Some("missing-cur"), &dir).unwrap();
        assert_eq!(entry.name, "default");
        assert!(warning.unwrap().contains("missing-cur"));
    }

    #[test]
    fn sha256_hex_matches_known_value() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
