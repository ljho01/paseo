//! The names under which a page of a remote host reaches the loopback addresses
//! of that host.
//!
//! The system never uses a proxy for `localhost`, `127.0.0.1` and `[::1]`: it
//! connects to this Mac. WebKit loads nothing from `0.0.0.0`. Any other name that
//! ends in `.localhost` does go through the proxy, and WebKit trusts it as much as
//! `localhost`. So these pages live at an alias. What the app shows and what the
//! servers get has the real name.

use std::net::{Ipv4Addr, Ipv6Addr};

const LOCALHOST: &str = "paseo-loopback.localhost";
const V6: &str = "paseo-loopback-v6.localhost";
const V4_START: &str = "paseo-loopback-";
const V4_END: &str = ".localhost";

/// What the content blocker does with the addresses that a page itself asks for.
/// It has no rule that can change the address of a web socket. It leaves alone
/// where a page goes, which `navigation_policy` decides: WebKit ends the process
/// of a page whose navigation a rule redirects.
pub fn content_rules() -> String {
    let start = r"^https?://([^/@]*@)?";
    let redirect = |filter: String, to: String| {
        format!(
            r#"{{"trigger":{{"url-filter":"{}"}},"action":{{"type":"redirect","redirect":{to}}}}}"#,
            filter.replace('\\', r"\\"),
        )
    };
    let host = |host: &str| format!(r#"{{"transform":{{"host":"{host}"}}}}"#);
    let block = |filter: &str| {
        let filter = filter.replace('\\', r"\\");
        format!(r#"{{"trigger":{{"url-filter":"{filter}"}},"action":{{"type":"block"}}}}"#)
    };
    let rules = [
        redirect(format!(r"{start}localhost\.?[:/]"), host(LOCALHOST)),
        redirect(format!(r"{start}\[::1\][:/]"), host(V6)),
        redirect(format!(r"{start}0\.0\.0\.0[:/]"), host(&v4_alias(Ipv4Addr::UNSPECIFIED))),
        redirect(
            r"^(https?://[^/@]*@?)127\.([0-9]+)\.([0-9]+)\.([0-9]+)([:/].*)".into(),
            format!(r#"{{"regex-substitution":"\\1{V4_START}127-\\2-\\3-\\4{V4_END}\\5"}}"#),
        ),
        block(r"^wss?://([^/@]*@)?localhost\.?[:/]"),
        block(r"^wss?://([^/@]*@)?127\.[0-9.]+[:/]"),
        block(r"^wss?://([^/@]*@)?\[::1\][:/]"),
        // 127.x.x.x in the form of an IPv6 address, which is too rare for an alias.
        block(r"^[a-z]+://([^/@]*@)?\[::ffff:7f[0-9a-f][0-9a-f]:[0-9a-f]+\][:/]"),
        r#"{"trigger":{"url-filter":"^https?:","resource-type":["document","popup"],"load-context":["top-frame"]},"action":{"type":"ignore-previous-rules"}}"#.into(),
    ];
    format!("[{}]", rules.join(","))
}

/// The alias of `host`, which is as in a URL, if it is a loopback address.
fn alias(host: &str) -> Option<String> {
    let host = host.to_ascii_lowercase();
    if host == "localhost" || host == "localhost." {
        return Some(LOCALHOST.into());
    }
    if host == "[::1]" {
        return Some(V6.into());
    }
    let v6 = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'));
    let address: Ipv4Addr = match v6 {
        Some(v6) => v6.parse::<Ipv6Addr>().ok()?.to_ipv4_mapped()?,
        None => host.parse().ok()?,
    };
    (address.is_loopback() || address.is_unspecified()).then(|| v4_alias(address))
}

fn v4_alias(address: Ipv4Addr) -> String {
    let address = address.to_string().replace('.', "-");
    format!("{V4_START}{address}{V4_END}")
}

/// The address that `alias` stands for, as in a URL.
pub fn real_host(alias: &str) -> Option<String> {
    match alias {
        LOCALHOST => Some("localhost".into()),
        V6 => Some("[::1]".into()),
        _ => {
            let digits = alias.strip_prefix(V4_START)?.strip_suffix(V4_END)?;
            let address: Ipv4Addr = digits.replace('-', ".").parse().ok()?;
            Some(address.to_string())
        }
    }
}

/// Splits what stands between `://` and the path into the part before the host,
/// the host and the port with its colon.
fn authority(text: &str) -> (&str, &str, &str) {
    let host = text.rfind('@').map_or(0, |at| at + 1);
    let port = if text[host..].starts_with('[') {
        text[host..].find(']').map(|end| host + end + 1)
    } else {
        text[host..].find(':').map(|colon| host + colon)
    };
    let port = port.unwrap_or(text.len());
    (&text[..host], &text[host..port], &text[port..])
}

fn with_host(url: &str, change: impl Fn(&str) -> Option<String>) -> Option<String> {
    let start = url.find("://")? + 3;
    let end = url[start..]
        .find(['/', '?', '#', '\\'])
        .map_or(url.len(), |end| start + end);
    let (user, host, port) = authority(&url[start..end]);
    let host = change(host)?;
    Some(format!(
        "{}{user}{host}{port}{}",
        &url[..start],
        &url[end..]
    ))
}

/// `url` as a page of a remote host has to load it.
pub fn aliased(url: &str) -> String {
    with_host(url, alias).unwrap_or_else(|| url.into())
}

/// `url` as a page of this Mac has to load it. WebKit refuses `0.0.0.0`, which
/// many servers print as their address.
pub fn without_wildcard(url: &str) -> String {
    let change = |host: &str| (host == "0.0.0.0").then(|| "127.0.0.1".into());
    with_host(url, change).unwrap_or_else(|| url.into())
}

/// `url` with the name that the user knows.
pub fn real(url: &str) -> String {
    with_host(url, real_host).unwrap_or_else(|| url.into())
}

/// Whether a load of `url` would connect to this Mac.
pub fn is_loopback(url: &str) -> bool {
    with_host(url, alias).is_some()
}

/// The value of a `Host` header with the real name.
pub fn real_host_and_port(value: &str) -> Option<String> {
    let (_, host, port) = authority(value);
    Some(format!("{}{port}", real_host(host)?))
}

/// A content security policy that allows an alias wherever it allows the address
/// that the alias stands for.
pub fn policy_with_aliases(policy: &str) -> String {
    let mut result = String::with_capacity(policy.len());
    for part in policy.split_inclusive([' ', '\t', ';', ',']) {
        let source = part.trim_end_matches([' ', '\t', ';', ',']);
        result.push_str(source);
        let aliased = if source.contains("://") {
            with_host(source, alias)
        } else {
            let end = source.find('/').unwrap_or(source.len());
            let (_, host, port) = authority(&source[..end]);
            alias(host).map(|host| format!("{host}{port}{}", &source[end..]))
        };
        if let Some(aliased) = aliased {
            result.push(' ');
            result.push_str(&aliased);
        }
        result.push_str(&part[source.len()..]);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_urls_have_an_alias_and_come_back_from_it() {
        for (url, aliased_url) in [
            (
                "http://localhost:3000/a?b#c",
                "http://paseo-loopback.localhost:3000/a?b#c",
            ),
            (
                "https://127.0.0.1/",
                "https://paseo-loopback-127-0-0-1.localhost/",
            ),
            (
                "http://user:p%40@127.3.4.5:80",
                "http://user:p%40@paseo-loopback-127-3-4-5.localhost:80",
            ),
            (
                "http://0.0.0.0:8000/",
                "http://paseo-loopback-0-0-0-0.localhost:8000/",
            ),
            (
                "ws://[::1]:8080/ws",
                "ws://paseo-loopback-v6.localhost:8080/ws",
            ),
            (
                "blob:http://localhost:3000/1-2",
                "blob:http://paseo-loopback.localhost:3000/1-2",
            ),
        ] {
            assert_eq!(aliased(url), aliased_url);
            assert_eq!(real(aliased_url), url);
            assert!(is_loopback(url));
        }
        assert_eq!(
            aliased("http://LocalHost.:1/"),
            "http://paseo-loopback.localhost:1/"
        );
        assert_eq!(
            real(&aliased("http://[::ffff:7f00:1]:1/")),
            "http://127.0.0.1:1/"
        );
        for url in [
            "http://app.localhost:3000/",
            "http://[::ffff:c0a8:1]/",
            "https://example.com/?next=http://localhost/",
            "http://localhost.example.com/",
            "http://192.168.0.1/",
            "about:blank",
            "",
        ] {
            assert_eq!(aliased(url), url);
            assert_eq!(real(url), url);
            assert!(!is_loopback(url));
        }
        assert_eq!(real_host("paseo-loopback-127-0-0.localhost"), None);
        assert_eq!(real_host("paseo-loopback-127-0-0-999.localhost"), None);
    }

    #[test]
    fn a_page_of_this_mac_loads_from_an_address_that_webkit_takes() {
        let url = "http://127.0.0.1:8000/0.0.0.0";
        assert_eq!(without_wildcard("http://0.0.0.0:8000/0.0.0.0"), url);
        assert_eq!(without_wildcard(url), url);
    }

    #[test]
    fn a_host_header_has_the_real_name() {
        let real = |value| real_host_and_port(value);
        assert_eq!(
            real("paseo-loopback.localhost:3000").as_deref(),
            Some("localhost:3000")
        );
        assert_eq!(
            real("paseo-loopback-v6.localhost").as_deref(),
            Some("[::1]")
        );
        assert_eq!(real("example.com"), None);
    }

    #[test]
    fn a_policy_allows_the_aliases_of_what_it_allows() {
        assert_eq!(
            policy_with_aliases("connect-src 'self' ws://localhost:* localhost:80/a; img-src *"),
            "connect-src 'self' ws://localhost:* ws://paseo-loopback.localhost:* \
             localhost:80/a paseo-loopback.localhost:80/a; img-src *"
        );
        assert_eq!(
            policy_with_aliases("frame-ancestors http://127.0.0.1:1;"),
            "frame-ancestors http://127.0.0.1:1 http://paseo-loopback-127-0-0-1.localhost:1;"
        );
        assert_eq!(
            policy_with_aliases("default-src 'none'"),
            "default-src 'none'"
        );
    }
}
