use crate::model::*;
#[cfg(target_os = "macos")]
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};
use std::io::Write;
use tauri::{webview::Cookie, AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use tempfile::NamedTempFile;
const SERVICE: &str = "app.biliaudio.local";
const ACCOUNT: &str = "bilibili-session";
#[cfg(target_os = "macos")]
pub fn restore() -> String {
    get_generic_password(SERVICE, ACCOUNT)
        .ok()
        .and_then(|s| String::from_utf8(s).ok())
        .unwrap_or_default()
}
#[cfg(target_os = "macos")]
pub fn forget() -> Res<()> {
    match delete_generic_password(SERVICE, ACCOUNT) {
        Err(e) if e.code() != -25300 => {
            Err("无法移除钥匙串中的登录信息，请在钥匙串访问中检查".into())
        }
        _ => Ok(()),
    }
}
#[cfg(target_os = "macos")]
fn save(s: &str) -> Res<()> {
    set_generic_password(SERVICE, ACCOUNT, s.as_bytes())
        .map_err(|_| "未能保存钥匙串，请取消记住登录后重新登录".into())
}
#[cfg(windows)]
fn entry() -> Res<keyring::Entry> {
    keyring::Entry::new(SERVICE, ACCOUNT).map_err(|_| "无法访问 Windows 凭据管理器".into())
}
#[cfg(windows)]
pub fn restore() -> String {
    entry()
        .ok()
        .and_then(|e| e.get_password().ok())
        .unwrap_or_default()
}
#[cfg(windows)]
fn save(s: &str) -> Res<()> {
    entry()?
        .set_password(s)
        .map_err(|_| "未能保存到 Windows 凭据管理器，请取消记住登录后重试".into())
}
#[cfg(windows)]
pub fn forget() -> Res<()> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err("无法删除登录信息，请检查 Windows 凭据管理器".into()),
    }
}
pub fn open(app: &AppHandle) -> Res<()> {
    if let Some(win) = app.get_webview_window("passport") {
        let _ = win.unminimize();
        return win
            .set_focus()
            .map_err(|_| "无法切换到登录窗口，请重新打开".into());
    }
    WebviewWindowBuilder::new(
        app,
        "passport",
        WebviewUrl::External("https://passport.bilibili.com/login".parse().unwrap()),
    )
    .title("B 站登录 · 请在官方页面扫码")
    .inner_size(960., 650.)
    .incognito(true)
    .on_navigation(|u| {
        u.scheme() == "https"
            && u.host_str()
                .is_some_and(|h| h == "bilibili.com" || h.ends_with(".bilibili.com"))
    })
    .build()
    .map_err(|_| "无法打开登录窗口".to_string())?;
    Ok(())
}
// WKWebView in the pinned Wry version matches the URL host exactly.
// Query the parent explicitly, keeping the www fallback for host-only sessions.
const SESSION_URLS: [&str; 2] = ["https://bilibili.com/", "https://www.bilibili.com/"];
const SESSION_FIELDS: [&str; 7] = [
    "SESSDATA",
    "bili_jct",
    "DedeUserID",
    "DedeUserID__ckMd5",
    "buvid3",
    "buvid4",
    "sid",
];

fn collect_session(mut lookup: impl FnMut(url::Url) -> Res<Vec<Cookie<'static>>>) -> Res<String> {
    let mut fields = std::collections::BTreeMap::new();
    for url in SESSION_URLS {
        for cookie in lookup(url.parse().unwrap())? {
            let Some(domain) = cookie.domain() else {
                continue;
            };
            if !["bilibili.com", "www.bilibili.com"]
                .iter()
                .any(|h| domain.eq_ignore_ascii_case(h))
                || cookie.path().is_some_and(|p| p != "/")
                || !SESSION_FIELDS.contains(&cookie.name())
                || cookie.value().is_empty()
                || cookie
                    .value()
                    .bytes()
                    .any(|b| b.is_ascii_control() || b == b';')
            {
                continue;
            }
            // WebView2 can return parent-domain cookies for both queries.
            fields
                .entry(cookie.name().to_owned())
                .or_insert_with(|| cookie.value().to_owned());
        }
    }
    if !fields.contains_key("SESSDATA") {
        return Ok(String::new());
    }
    Ok(SESSION_FIELDS
        .iter()
        .filter_map(|name| fields.get(*name).map(|value| format!("{name}={value}")))
        .collect::<Vec<_>>()
        .join("; "))
}

pub fn read(app: &AppHandle, remember: bool) -> Res<Option<String>> {
    let Some(win) = app.get_webview_window("passport") else {
        return Ok(None);
    };
    let session = collect_session(|url| {
        win.cookies_for_url(url)
            .map_err(|_| "无法读取 B 站登录状态，请重试".to_string())
    })?;
    if !session.is_empty() && remember {
        save(&session)?
    }
    Ok(Some(session))
}
pub fn temp_cookies(cookie: &str) -> Res<Option<NamedTempFile>> {
    if cookie.is_empty() {
        return Ok(None);
    }
    let mut f = NamedTempFile::new().map_err(|_| "无法创建临时会话".to_string())?;
    let mut data = String::from("# Netscape HTTP Cookie File\n");
    for p in cookie.split("; ") {
        if let Some((name, value)) = p.split_once('=') {
            data.push_str(&format!(
                ".bilibili.com\tTRUE\t/\tTRUE\t0\t{name}\t{value}\n"
            ))
        }
    }
    f.write_all(data.as_bytes())
        .map_err(|_| "无法传递临时会话".to_string())?;
    Ok(Some(f))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cookie(domain: &'static str, name: &'static str, value: String) -> Cookie<'static> {
        Cookie::build((name, value))
            .domain(domain)
            .path("/")
            .secure(true)
            .http_only(true)
            .build()
    }

    #[test]
    fn exact_host_webview_reads_parent_and_www() {
        for domain in [".bilibili.com", "www.bilibili.com"] {
            let value = uuid::Uuid::new_v4().to_string();
            let cookie = test_cookie(domain, "SESSDATA", value.clone());
            let result = collect_session(|url| {
                Ok(vec![cookie.clone()]
                    .into_iter()
                    .filter(|c| c.domain() == url.domain())
                    .collect())
            })
            .unwrap();
            assert!(result == format!("SESSDATA={value}"));
        }
    }

    #[test]
    fn duplicate_session_prefers_parent_and_ignores_unrelated_fields() {
        let value = uuid::Uuid::new_v4().to_string();
        let result = collect_session(|url| {
            let mut data = vec![
                test_cookie(".bilibili.com", "SESSDATA", value.clone()),
                test_cookie("bilibili.com", "other", value.clone()),
                test_cookie("bilibili.com", "sid", "bad;value".into()),
            ];
            if url.domain() == Some("www.bilibili.com") {
                data.push(test_cookie(
                    "www.bilibili.com",
                    "SESSDATA",
                    uuid::Uuid::new_v4().to_string(),
                ));
            }
            Ok(data)
        })
        .unwrap();
        assert!(result == format!("SESSDATA={value}"));
    }

    #[test]
    fn wait_for_valid_session() {
        let mut scoped = test_cookie("bilibili.com", "SESSDATA", uuid::Uuid::new_v4().to_string());
        scoped.set_path("/login");
        let result = collect_session(|_| {
            Ok(vec![
                scoped.clone(),
                test_cookie("bilibili.com", "SESSDATA", String::new()),
                test_cookie(
                    "bilibili.com.invalid",
                    "SESSDATA",
                    uuid::Uuid::new_v4().to_string(),
                ),
                test_cookie("bilibili.com", "SESSDATA", "bad\nvalue".into()),
                test_cookie("bilibili.com", "buvid3", uuid::Uuid::new_v4().to_string()),
            ])
        })
        .unwrap();
        assert!(result.is_empty());
        assert!(collect_session(|_| Err("读取失败".into())).is_err());
    }
}
