use crate::model::*;
#[cfg(target_os = "macos")]
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};
use std::io::Write;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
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
        let _ = win.set_focus();
        return Ok(());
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
pub fn read(app: &AppHandle, remember: bool) -> Res<Option<String>> {
    let Some(win) = app.get_webview_window("passport") else {
        return Ok(None);
    };
    let data = win
        .cookies_for_url("https://www.bilibili.com/".parse().unwrap())
        .map_err(|_| "无法读取本站登录状态".to_string())?;
    let mut pairs = Vec::new();
    for c in data {
        if [
            "SESSDATA",
            "bili_jct",
            "DedeUserID",
            "DedeUserID__ckMd5",
            "buvid3",
            "buvid4",
            "sid",
        ]
        .contains(&c.name())
            && !c.value().is_empty()
            && !c.value().contains(['\t', '\n', '\r', ';'])
        {
            pairs.push(format!("{}={}", c.name(), c.value()));
        }
    }
    if !pairs.iter().any(|v| v.starts_with("SESSDATA=")) {
        return Ok(Some(String::new()));
    }
    let s = pairs.join("; ");
    if remember {
        save(&s)?
    }
    let _ = win.close();
    Ok(Some(s))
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
