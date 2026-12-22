use std::io::{Read, Write};
use std::net::{Ipv6Addr, TcpStream};
use std::sync::Arc;

use serde_json::{json, Value};

use super::*;
use crate::env::Env;
use crate::model::{Tokens, UsageEvent};

#[test]
fn only_local_network_peers_are_answered() {
    for ip in [
        "192.168.1.20",
        "10.0.0.5",
        "172.20.1.1",
        "169.254.3.4",
        "127.0.0.1",
    ] {
        assert!(is_lan(ip.parse().unwrap()), "{ip}");
    }
    for ip in ["8.8.8.8", "172.32.0.1", "100.64.0.1", "1.1.1.1"] {
        assert!(!is_lan(ip.parse().unwrap()), "{ip}");
    }
    assert!(is_lan(IpAddr::V6(Ipv6Addr::LOCALHOST)));
    assert!(is_lan("fe80::1".parse().unwrap()));
    assert!(is_lan("fd12:3456::1".parse().unwrap()));
    assert!(is_lan("::ffff:192.168.0.9".parse().unwrap()));
    assert!(!is_lan("2001:db8::1".parse().unwrap()));
    assert!(!is_lan("::ffff:8.8.8.8".parse().unwrap()));
}

const NOW: i64 = 1_767_268_800_000;

#[test]
fn a_link_pairs_once_and_expires() {
    let mut p = Pairing::default();
    let (token, expires) = p.new_link(NOW, 10).unwrap();
    assert_eq!(expires, NOW + 10 * 60_000);
    assert!(token.len() >= 40);
    assert!(p.pair("wrong", NOW, "iPhone").is_none());
    let key = p.pair(&token, NOW + 1000, "iPhone").unwrap();
    // One time only.
    assert!(p.pair(&token, NOW + 2000, "iPhone").is_none());
    assert!(p.check(&key, NOW + 5000));
    assert!(!p.check("other", NOW + 5000));
    assert_eq!(p.devices(NOW + 5000)[0].last_seen, NOW + 5000);
    assert_eq!(p.devices(NOW)[0].kind, "iPhone");
    // An expired link does not pair.
    let (late, _) = p.new_link(NOW, 1).unwrap();
    assert!(p.pair(&late, NOW + 60_000, "Android").is_none());
    // Device keys expire after 30 days.
    assert!(!p.check(&key, NOW + 1000 + DEVICE_TTL_MS));
    // Disconnect all.
    let (t2, _) = p.new_link(NOW, 10).unwrap();
    let k2 = p.pair(&t2, NOW, "Android").unwrap();
    let (t3, _) = p.new_link(NOW, 10).unwrap();
    p.clear();
    assert!(!p.check(&k2, NOW) && p.pair(&t3, NOW, "Android").is_none());
    assert!(p.devices(NOW).is_empty());
}

#[test]
fn only_a_few_links_and_devices_are_kept() {
    let mut p = Pairing::default();
    let links: Vec<String> = (0..6).map(|_| p.new_link(NOW, 10).unwrap().0).collect();
    assert!(p.pair(&links[0], NOW, "x").is_none());
    assert!(p.pair(&links[5], NOW, "x").is_some());
    for _ in 0..MAX_DEVICES + 3 {
        let (t, _) = p.new_link(NOW, 10).unwrap();
        p.pair(&t, NOW, "x").unwrap();
    }
    assert_eq!(p.devices(NOW).len(), MAX_DEVICES);
}

#[test]
fn device_names_come_from_the_user_agent() {
    assert_eq!(
        device_kind("Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X)"),
        "iPhone"
    );
    assert_eq!(
        device_kind("Mozilla/5.0 (Linux; Android 15; Pixel 9)"),
        "Android"
    );
    assert_eq!(
        device_kind("Mozilla/5.0 (iPad; CPU OS 18_0 like Mac OS X)"),
        "iPad"
    );
    assert_eq!(device_kind(""), "Browser");
}

#[test]
fn qr_codes_are_svg_squares() {
    let svg = qr_svg("http://192.168.1.20:47321/pair?t=abc").unwrap();
    assert!(
        svg.starts_with("<svg") && svg.contains("viewBox=\"0 0 37 37\""),
        "{svg}"
    );
    assert!(svg.matches('M').count() > 100);
}

#[test]
fn the_page_carries_its_texts_and_no_placeholders_but_the_state() {
    let ru = page("ru");
    assert!(ru.contains("Последние сессии") && ru.contains("lang=\"ru\""));
    assert!(!ru.contains("__STRINGS__") && !ru.contains("__LANG__"));
    assert!(ru.contains("__STATE__"));
    assert!(page("es").contains("Sesiones recientes"));
}

fn get(port: u16, path: &str, cookie: Option<&str>) -> (u16, String, String) {
    request(port, "GET", path, cookie)
}

fn request(port: u16, method: &str, path: &str, cookie: Option<&str>) -> (u16, String, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let c = cookie
        .map(|c| format!("Cookie: {c}\r\n"))
        .unwrap_or_default();
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: x\r\nUser-Agent: Mozilla/5.0 (Linux; Android 15)\r\n{c}Connection: close\r\nContent-Length: 0\r\n\r\n"
    )
    .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let (head, body) = out.split_once("\r\n\r\n").unwrap_or((&out, ""));
    let status = head[9..12].parse().unwrap();
    (status, head.to_string(), body.to_string())
}

fn ev(key: &str, project: &str, ts: i64) -> UsageEvent {
    let mut e = UsageEvent::new("claude_code", key, "claude-sonnet-4-5", ts);
    e.session_id = Some(format!("s-{key}"));
    e.project_path = Some(format!("/home/demo/{project}"));
    e.tokens = Tokens {
        input: 1000,
        output: 500,
        ..Default::default()
    };
    e
}

#[test]
fn a_paired_phone_reads_the_summary_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let env = Env::with_home(dir.path(), crate::env::Os::Linux);
    let core = Arc::new(Core::open(&dir.path().join("t.db"), env).unwrap());
    let now = core.now();
    crate::testutil::insert(
        &mut core.write.lock().unwrap(),
        &[
            ev("a", "secret-project", now - 3_600_000),
            ev("b", "other-repo", now - 7_200_000),
        ],
        "UTC",
    );
    let pairing = Arc::new(Mutex::new(Pairing::default()));
    let server = Server::start(0, Arc::downgrade(&core), pairing.clone()).unwrap();
    let port = server.port;

    // Not paired: the page asks to scan, the data is refused.
    let (st, _, body) = get(port, "/", None);
    assert_eq!(st, 401);
    assert!(body.contains("const STATE = \"not_paired\""));
    assert_eq!(get(port, "/api/summary", None).0, 401);

    // Pair with a one-time link.
    let (token, _) = pairing.lock().unwrap().new_link(core.now(), 10).unwrap();
    let (st, head, _) = get(port, &format!("/pair?t={token}"), None);
    assert_eq!(st, 303, "{head}");
    assert!(head.contains("Location: /"));
    let set = head
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("set-cookie:"))
        .unwrap();
    assert!(
        set.contains("HttpOnly") && set.contains("SameSite=Strict"),
        "{set}"
    );
    let cookie = set
        .split_once(':')
        .unwrap()
        .1
        .trim()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let (st, _, body) = get(port, &format!("/pair?t={token}"), None);
    assert_eq!(st, 403);
    assert!(body.contains("const STATE = \"link_used\""));
    assert_eq!(pairing.lock().unwrap().devices(now)[0].kind, "Android");

    let (st, head, body) = get(port, "/", Some(&cookie));
    assert_eq!(st, 200);
    assert!(body.contains("const STATE = \"ok\""));
    assert!(head.contains("Content-Security-Policy") && head.contains("no-store"));
    let (st, _, body) = get(port, "/api/summary", Some(&cookie));
    assert_eq!(st, 200);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["today"]["tokens"], 3000, "{v}");
    assert_eq!(v["tools"][0]["name"], "Claude");
    assert_eq!(v["sessions"].as_array().unwrap().len(), 2);
    assert!(body.contains("secret-project"));

    // Read-only: nothing but GET, no other commands.
    assert_eq!(request(port, "POST", "/api/summary", Some(&cookie)).0, 405);
    assert_eq!(get(port, "/api/settings_get", Some(&cookie)).0, 404);

    // Incognito applies to what the phone sees.
    let mut s = core.settings();
    s.incognito = true;
    core.call("settings_set", json!({ "settings": s })).unwrap();
    let (_, _, body) = get(port, "/api/summary", Some(&cookie));
    assert!(
        !body.contains("secret-project") && !body.contains("other-repo"),
        "{body}"
    );
    assert!(body.contains("Project A"));

    // Disconnect all devices.
    core.call("phone_disconnect_all", Value::Null)
        .unwrap_or_default();
    pairing.lock().unwrap().clear();
    assert_eq!(get(port, "/api/summary", Some(&cookie)).0, 401);
    drop(server);
}

#[test]
fn settings_turn_the_server_on_and_links_need_it() {
    let dir = tempfile::tempdir().unwrap();
    let env = Env::with_home(dir.path(), crate::env::Os::Linux);
    let core = Arc::new(Core::open(&dir.path().join("t.db"), env).unwrap());
    assert!(core.call("phone_link", Value::Null).is_err());
    let st = core.call("phone_status", Value::Null).unwrap();
    assert_eq!(
        (st["enabled"].as_bool(), st["running"].as_bool()),
        (Some(false), Some(false))
    );
    let mut s = core.settings();
    s.phone_view = true;
    let free_port = || {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    s.phone_port = free_port();
    core.call("settings_set", json!({ "settings": s })).unwrap();
    // Not running until the app allows it (tests, tools and the demo never do).
    assert_eq!(
        core.call("phone_status", Value::Null).unwrap()["running"],
        false
    );
    core.enable_phone_view();
    let mut st = core.call("phone_status", Value::Null).unwrap();
    // Another test can take the port first: try a few.
    for _ in 0..20 {
        if st["running"] == true {
            break;
        }
        s.phone_port = free_port();
        core.call("settings_set", json!({ "settings": s })).unwrap();
        st = core.call("phone_status", Value::Null).unwrap();
    }
    assert_eq!(st["running"], true, "{st}");
    assert_eq!(st["port"], s.phone_port);
    if st["address"].is_string() {
        let before = core.now();
        let link = core.call("phone_link", Value::Null).unwrap();
        let after = core.now();
        assert!(link["url"].as_str().unwrap().contains("/pair?t="));
        assert!(link["svg"].as_str().unwrap().starts_with("<svg"));
        let expires = link["expiresAt"].as_i64().unwrap() - 10 * 60_000;
        assert!((before..=after).contains(&expires), "{expires}");
    }
    // Turning it off stops the server.
    s.phone_view = false;
    core.call("settings_set", json!({ "settings": s })).unwrap();
    assert_eq!(
        core.call("phone_status", Value::Null).unwrap()["running"],
        false
    );
    // The listening socket closes as the server's accept thread ends.
    let closed = (0..50).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(20));
        TcpStream::connect(("127.0.0.1", s.phone_port)).is_err()
    });
    assert!(closed);
}
