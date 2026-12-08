//! Finding the proxy a windowed app has to use.
//!
//! A process started from Finder, the Dock or Explorer inherits no shell profile, so the
//! `https_proxy` the user exports in `.zshrc` never reaches it. Git then dials the remote
//! directly and, behind a firewall, sits there for a minute before it gives up — the failure
//! that looks like "the network is broken" while the terminal works fine.
//!
//! So the proxy is looked for where a GUI app can actually find one:
//!
//! 1. git's own configuration, which is machine-wide and already works — leave it alone;
//! 2. the environment, for a launch from a terminal;
//! 3. the system proxy settings, which is where the app that provides the proxy usually
//!    registers itself.
//!
//! The result is handed to git as `-c http.proxy=…`, so the user's git config is never
//! rewritten and nothing leaks out of this process.

use std::process::{Command, Stdio};

/// Where the proxy setting came from, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// git's own configuration already sets one; the app stays out of the way.
    GitConfig,
    /// An environment variable, so the app was started from a shell.
    Env,
    /// The system proxy settings.
    System,
    /// Nothing found; git connects directly.
    None,
}

/// The proxy git should use for this run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proxy {
    url: Option<String>,
    source: Source,
}

impl Proxy {
    /// The proxy to pass to git, or `None` to leave git's own settings untouched.
    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }

    /// One line for the log: what git will use and where it came from.
    pub fn describe(&self) -> String {
        match (self.source, self.url.as_deref()) {
            (Source::GitConfig, _) => "代理：沿用 git 配置里的 http.proxy".to_string(),
            (Source::Env, Some(url)) => format!("代理：{url}（来自环境变量）"),
            (Source::System, Some(url)) => format!("代理：{url}（来自系统代理设置）"),
            _ => "代理：没有可用的代理，git 直连".to_string(),
        }
    }
}

/// Looks for a proxy the way a windowed app has to.
pub fn detect() -> Proxy {
    if let Some(url) = from_git_config() {
        return Proxy {
            url: Some(url),
            source: Source::GitConfig,
        };
    }
    if let Some(url) = from_env(|name| std::env::var(name).ok()) {
        return Proxy {
            url: Some(url),
            source: Source::Env,
        };
    }
    match system_proxy() {
        Some(url) => Proxy {
            url: Some(url),
            source: Source::System,
        },
        None => Proxy {
            url: None,
            source: Source::None,
        },
    }
}

/// git's own proxy setting, if any. A key of the form `http.<url>.proxy` counts too: it works
/// in git no matter who started it, and overriding it with `-c http.proxy` would break a
/// configuration that already works.
fn from_git_config() -> Option<String> {
    let output = Command::new("git")
        .args(["config", "--get-regexp", "^http\\..*proxy$"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let first = text.lines().next()?;
    // `<key> <value>`: any non-empty value means git is already configured.
    let (_, value) = first.split_once(' ')?;
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

/// The first proxy named by the environment.
fn from_env(lookup: impl Fn(&str) -> Option<String>) -> Option<String> {
    const NAMES: [&str; 6] = [
        "https_proxy",
        "HTTPS_PROXY",
        "all_proxy",
        "ALL_PROXY",
        "http_proxy",
        "HTTP_PROXY",
    ];
    for name in NAMES {
        let Some(value) = lookup(name) else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        return Some(with_scheme(value));
    }
    None
}

/// Proxies are usually written `host:port`, which git needs a scheme in front of.
fn with_scheme(value: &str) -> String {
    if value.contains("://") {
        value.to_string()
    } else {
        format!("http://{value}")
    }
}

#[cfg(target_os = "macos")]
fn system_proxy() -> Option<String> {
    let output = Command::new("scutil")
        .arg("--proxy")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    from_scutil(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(target_os = "windows")]
fn system_proxy() -> Option<String> {
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    let output = Command::new("reg")
        .args(["query", key])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let value = |name: &str| {
        text.lines()
            .find(|line| line.contains(name))
            .and_then(|line| line.split_whitespace().last())
            .map(str::to_string)
    };
    from_registry(
        value("ProxyEnable").as_deref()?,
        value("ProxyServer").as_deref()?,
    )
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn system_proxy() -> Option<String> {
    // Desktop Linux keeps this per-desktop-environment; plain gsettings is the one worth
    // trying, and the environment remains the documented route.
    let output = Command::new("gsettings")
        .args(["get", "org.gnome.system.proxy", "mode"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let mode = String::from_utf8_lossy(&output.stdout);
    if !mode.contains("manual") {
        return None;
    }
    let host = Command::new("gsettings")
        .args(["get", "org.gnome.system.proxy.https", "host"])
        .output()
        .ok()?;
    let port = Command::new("gsettings")
        .args(["get", "org.gnome.system.proxy.https", "port"])
        .output()
        .ok()?;
    let host = String::from_utf8_lossy(&host.stdout)
        .trim()
        .trim_matches('\'')
        .to_string();
    let port = String::from_utf8_lossy(&port.stdout).trim().to_string();
    if host.is_empty() || host == "''" {
        return None;
    }
    Some(format!("http://{host}:{port}"))
}

/// Reads `scutil --proxy`, which prints an indented `key : value` list.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn from_scutil(text: &str) -> Option<String> {
    let enabled = |name: &str| {
        text.lines()
            .find(|line| line.trim_start().starts_with(name))
            .and_then(|line| line.split_once(':'))
            .map(|(_, value)| value.trim() == "1")
            .unwrap_or(false)
    };
    let value = |name: &str| {
        text.lines()
            .find(|line| line.trim_start().starts_with(name))
            .and_then(|line| line.split_once(':'))
            .map(|(_, value)| value.trim().to_string())
    };
    for (flag, host, port, scheme) in [
        ("HTTPSEnable", "HTTPSProxy", "HTTPSPort", "http"),
        ("HTTPEnable", "HTTPProxy", "HTTPPort", "http"),
        ("SOCKSEnable", "SOCKSProxy", "SOCKSPort", "socks5"),
    ] {
        if !enabled(flag) {
            continue;
        }
        let (Some(host), Some(port)) = (value(host), value(port)) else {
            continue;
        };
        if host.is_empty() || port.is_empty() {
            continue;
        }
        return Some(format!("{scheme}://{host}:{port}"));
    }
    None
}

/// Reads the two registry values Windows keeps the proxy in. `ProxyServer` is either
/// `host:port` or a `scheme=host:port;scheme=host:port` list.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn from_registry(enable: &str, server: &str) -> Option<String> {
    if enable.trim() != "1" {
        return None;
    }
    let server = server.trim();
    if server.is_empty() {
        return None;
    }
    let server = server
        .split(';')
        .find(|part| part.starts_with("https="))
        .or_else(|| server.split(';').find(|part| part.starts_with("http=")))
        .and_then(|part| part.split_once('=').map(|(_, value)| value))
        .unwrap_or(server);
    Some(with_scheme(server.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mac_with_only_https_enabled_uses_that_one() {
        let text = "<dictionary> {
  HTTPEnable : 0
  HTTPPort : 7897
  HTTPProxy : 127.0.0.1
  HTTPSEnable : 1
  HTTPSPort : 7897
  HTTPSProxy : 127.0.0.1
  SOCKSEnable : 1
  SOCKSPort : 7897
  SOCKSProxy : 127.0.0.1
}";
        assert_eq!(
            from_scutil(text).as_deref(),
            Some("http://127.0.0.1:7897"),
            "https wins over socks, so a TLS remote is tunnelled the way the system says"
        );
    }

    #[test]
    fn a_mac_with_no_proxy_reports_none() {
        let text = "<dictionary> {\n  HTTPEnable : 0\n  HTTPSEnable : 0\n  SOCKSEnable : 0\n}";
        assert_eq!(from_scutil(text), None);
    }

    #[test]
    fn the_environment_names_a_proxy_whatever_the_case() {
        let env = |name: &str| match name {
            "HTTPS_PROXY" => Some("http://127.0.0.1:7897".to_string()),
            _ => None,
        };
        assert_eq!(from_env(env).as_deref(), Some("http://127.0.0.1:7897"));
    }

    #[test]
    fn a_bare_host_and_port_gets_a_scheme() {
        let env = |name: &str| (name == "https_proxy").then(|| "127.0.0.1:7897".to_string());
        assert_eq!(from_env(env).as_deref(), Some("http://127.0.0.1:7897"));
    }

    #[test]
    fn an_empty_variable_is_skipped_for_the_next_one() {
        let env = |name: &str| match name {
            "https_proxy" => Some("  ".to_string()),
            "ALL_PROXY" => Some("socks5://127.0.0.1:7897".to_string()),
            _ => None,
        };
        assert_eq!(from_env(env).as_deref(), Some("socks5://127.0.0.1:7897"));
    }

    #[test]
    fn a_disabled_windows_proxy_is_ignored() {
        assert_eq!(from_registry("0", "127.0.0.1:7897"), None);
        assert_eq!(
            from_registry("1", "127.0.0.1:7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert_eq!(
            from_registry("1", "http=127.0.0.1:7897;https=127.0.0.1:7898").as_deref(),
            Some("http://127.0.0.1:7898"),
            "the https entry is the one a github clone needs"
        );
    }

    #[test]
    fn the_description_says_where_the_setting_came_from() {
        let from_system = Proxy {
            url: Some("http://127.0.0.1:7897".into()),
            source: Source::System,
        };
        assert!(from_system.describe().contains("系统代理设置"));
        let none = Proxy {
            url: None,
            source: Source::None,
        };
        assert!(none.describe().contains("直连"));
        assert_eq!(none.url(), None);
    }
}
