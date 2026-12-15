//! Docker client seam: all Docker access goes through the active daemon target.
//! The target is process-global (like the config path override) plus a watch
//! generation so pollers can reconnect when the daemon switches.
use anyhow::Result;
use bollard::Docker;
use std::path::PathBuf;
use std::sync::{LazyLock, RwLock};
use tokio::sync::watch;

use super::daemon::DaemonTarget;

static ACTIVE: LazyLock<RwLock<DaemonTarget>> =
    LazyLock::new(|| RwLock::new(DaemonTarget::LocalDefaults));
static GENERATION: LazyLock<watch::Sender<u64>> = LazyLock::new(|| watch::channel(0u64).0);

/// Pure description of how a [`DaemonTarget`] maps to a bollard connection.
/// Exposed for tests so mapping can be verified without a live daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectSpec {
    Local,
    Unix(String),
    Http(String),
    Ssl {
        addr: String,
        key: PathBuf,
        cert: PathBuf,
        ca: PathBuf,
    },
}

/// Map a daemon target to the bollard connection shape (pure, no I/O).
pub fn spec(target: &DaemonTarget) -> ConnectSpec {
    match target {
        DaemonTarget::LocalDefaults => ConnectSpec::Local,
        DaemonTarget::Unix(path) => ConnectSpec::Unix(path.to_string_lossy().into_owned()),
        DaemonTarget::Http(addr) => ConnectSpec::Http(addr.clone()),
        DaemonTarget::Ssl {
            addr,
            key,
            cert,
            ca,
        } => ConnectSpec::Ssl {
            addr: addr.clone(),
            key: key.clone(),
            cert: cert.clone(),
            ca: ca.clone(),
        },
    }
}

/// Connect using the currently active daemon target.
pub fn connect() -> Result<Docker> {
    connect_to(&active())
}

/// Connect to a specific daemon target.
pub fn connect_to(target: &DaemonTarget) -> Result<Docker> {
    let docker = match target {
        DaemonTarget::LocalDefaults => Docker::connect_with_local_defaults()?,
        DaemonTarget::Unix(path) => {
            #[cfg(unix)]
            {
                Docker::connect_with_unix(
                    path.to_string_lossy().as_ref(),
                    120,
                    bollard::API_DEFAULT_VERSION,
                )?
            }
            #[cfg(not(unix))]
            {
                Docker::connect_with_named_pipe(
                    path.to_string_lossy().as_ref(),
                    120,
                    bollard::API_DEFAULT_VERSION,
                )?
            }
        }
        DaemonTarget::Http(addr) => {
            Docker::connect_with_http(addr, 120, bollard::API_DEFAULT_VERSION)?
        }
        DaemonTarget::Ssl {
            addr,
            key,
            cert,
            ca,
        } => Docker::connect_with_ssl(addr, key, cert, ca, 120, bollard::API_DEFAULT_VERSION)?,
    };
    Ok(docker)
}

/// The currently active daemon target.
pub fn active() -> DaemonTarget {
    ACTIVE.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Switch the active daemon target and bump the generation so pollers reconnect.
pub fn set_active(target: DaemonTarget) {
    *ACTIVE.write().unwrap_or_else(|e| e.into_inner()) = target;
    GENERATION.send_modify(|g| *g += 1);
}

/// Subscribe to daemon generation changes.
pub fn subscribe() -> watch::Receiver<u64> {
    GENERATION.subscribe()
}

/// The current daemon generation (bumped on each `set_active`).
pub fn generation() -> u64 {
    *GENERATION.borrow()
}

#[cfg(test)]
pub(crate) fn test_lock() -> std::sync::MutexGuard<'static, ()> {
    use std::sync::{Mutex, OnceLock};
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn spec_maps_local_defaults() {
        assert_eq!(spec(&DaemonTarget::LocalDefaults), ConnectSpec::Local);
    }

    #[test]
    fn spec_maps_unix() {
        let target = DaemonTarget::Unix(PathBuf::from("/run/docker-kata.sock"));
        assert_eq!(
            spec(&target),
            ConnectSpec::Unix("/run/docker-kata.sock".to_string())
        );
    }

    #[test]
    fn spec_maps_http() {
        let target = DaemonTarget::Http("http://host:2375".to_string());
        assert_eq!(
            spec(&target),
            ConnectSpec::Http("http://host:2375".to_string())
        );
    }

    #[test]
    fn spec_maps_ssl() {
        let target = DaemonTarget::Ssl {
            addr: "tcp://example.com:2376".to_string(),
            key: PathBuf::from("/k.pem"),
            cert: PathBuf::from("/c.pem"),
            ca: PathBuf::from("/ca.pem"),
        };
        assert_eq!(
            spec(&target),
            ConnectSpec::Ssl {
                addr: "tcp://example.com:2376".to_string(),
                key: PathBuf::from("/k.pem"),
                cert: PathBuf::from("/c.pem"),
                ca: PathBuf::from("/ca.pem"),
            }
        );
    }

    #[test]
    fn set_active_updates_active_and_bumps_generation() {
        let _guard = super::test_lock();
        // Snapshot current generation; do not assume starting value because
        // other tests (in the same process) may have bumped it.
        let before = *subscribe().borrow();
        let target = DaemonTarget::Unix(PathBuf::from("/tmp/tvdocker-test.sock"));
        set_active(target.clone());
        assert_eq!(active(), target);
        let after = *subscribe().borrow();
        assert!(after > before);

        // Restore default so we don't leak state to other tests.
        set_active(DaemonTarget::LocalDefaults);
    }
}
