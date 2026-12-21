// Resolve only recognized Bilibili pages; never hand a pasted URL directly to a process.
use crate::platform::tool;
use crate::{model::*, session};
use regex::Regex;
use reqwest::{redirect::Policy, Client};
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path, time::Duration};
use url::Url;

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().to_owned()
}
fn n(v: &Value) -> u64 {
    v.as_u64().unwrap_or_default()
}
fn num(v: &str) -> Res<u64> {
    v.parse::<u64>()
        .ok()
        .filter(|x| *x > 0)
        .ok_or("链接中的编号无效".into())
}
fn bv(v: &str) -> bool {
    v.len() == 12 && v.starts_with("BV") && v.bytes().all(|x| x.is_ascii_alphanumeric())
}
fn query(u: &Url, k: &str) -> String {
    u.query_pairs()
        .find(|(name, _)| name == k)
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}
fn allowed(u: &Url) -> bool {
    matches!(
        u.host_str(),
        Some(
            "www.bilibili.com"
                | "m.bilibili.com"
                | "space.bilibili.com"
                | "bilibili.com"
                | "b23.tv"
                | "bili2233.cn"
        )
    ) && u.username().is_empty()
        && u.password().is_none()
        && u.port().is_none()
        && matches!(u.scheme(), "https" | "http")
}
fn parse(text: &str) -> Res<Url> {
    let v = text.trim();
    let root = if bv(v) {
        format!("https://www.bilibili.com/video/{v}")
    } else if let Some(m) = Regex::new(r#"https?://[^\s【】<>“”"]+"#).unwrap().find(v) {
        m.as_str()
            .trim_end_matches(['，', '。', '）', ')', '！'])
            .into()
    } else {
        format!("https://{v}")
    };
    let mut u = Url::parse(&root).map_err(|_| "请粘贴完整视频或合集链接".to_string())?;
    if !allowed(&u) {
        return Err("只接受 B 站链接、b23.tv 短链接或 BV 号".into());
    }
    let _ = u.set_scheme("https");
    Ok(u)
}
fn item(v: &Value, album: &str, i: usize) -> Option<Track> {
    let id = s(&v["bvid"]);
    if !bv(&id) {
        return None;
    }
    let mut t = Track {
        bv: id,
        title: s(&v["title"]),
        album: album.into(),
        index: i,
        part: 1,
        artist: s(&v["owner"]["name"]),
        duration: n(&v["duration"]),
        cover: s(&v["pic"]),
        suggested: true,
        ..Default::default()
    };
    if t.artist.is_empty() {
        t.artist = s(&v["upper"]["name"])
    }
    if t.cover.is_empty() {
        t.cover = s(&v["cover"])
    }
    if t.cover.starts_with("http://") {
        t.cover = t.cover.replacen("http://", "https://", 1)
    }
    if t.title.is_empty() {
        t.title = t.bv.clone()
    }
    Some(t)
}
fn split(v: &Value, p: Option<usize>) -> Res<Vec<Track>> {
    let mut t = item(v, "", 1).ok_or("无法获取视频资料")?;
    let mid = n(&v["owner"]["mid"]);
    let season = n(&v["season_id"]).max(n(&v["ugc_season"]["id"]));
    if mid > 0 && season > 0 {
        t.related = format!("https://space.bilibili.com/{mid}/lists/{season}?type=season")
    }
    let pages = v["pages"].as_array().cloned().unwrap_or_default();
    if p.is_some_and(|i| i == 0 || i > pages.len().max(1)) {
        return Err("指定的分 P 不存在".into());
    }
    if pages.len() < 2 {
        t.cid = n(&v["cid"]);
        return Ok(vec![t]);
    }
    Ok(pages
        .iter()
        .enumerate()
        .map(|(i, page)| {
            let mut e = t.clone();
            e.part = i + 1;
            e.index = i + 1;
            e.album = t.title.clone();
            e.title = s(&page["part"]);
            if e.title.is_empty() {
                e.title = format!("第 {} 集", i + 1)
            }
            e.duration = n(&page["duration"]);
            e.cid = n(&page["cid"]);
            e.suggested = p.is_none() || p == Some(i + 1);
            e
        })
        .collect())
}
// Only these fields may cross IPC. Do not persist the web response or session in the UI.
fn profile_fields(info: &Value) -> Res<Value> {
    if info["isLogin"] == false {
        return Ok(json!({"status":"expired"}));
    }
    let uid = n(&info["mid"]);
    let name = s(&info["uname"]);
    if info["isLogin"] != true || uid == 0 || name.is_empty() {
        return Err("账号资料不完整，请稍后刷新".into());
    }
    let avatar = crate::stream::image_url(&s(&info["face"])).map(|u| u.to_string());
    let level = info["level_info"]["current_level"].as_u64();
    let vip = info["vipStatus"]
        .as_u64()
        .or(info["vip"]["status"].as_u64())
        .map(|v| v == 1);
    Ok(
        json!({"status":"verified","uid":uid.to_string(),"name":name,"avatar":avatar,"level":level,"vip":vip}),
    )
}
pub struct Catalog<'a> {
    pub(super) client: Client,
    cookie: &'a str,
    bin: &'a Path,
}
impl<'a> Catalog<'a> {
    pub fn new(cookie: &'a str, bin: &'a Path) -> Res<Self> {
        let client=Client::builder().redirect(Policy::none()).connect_timeout(Duration::from_secs(10)).read_timeout(Duration::from_secs(20))
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15")
        .build().map_err(|_|"网络初始化失败")?;
        Ok(Self {
            client,
            cookie,
            bin,
        })
    }
    pub(super) async fn api(&self, path: &str) -> Res<Value> {
        let mut r = self
            .client
            .get(format!("https://api.bilibili.com/{path}"))
            .timeout(Duration::from_secs(20))
            .header("Referer", "https://www.bilibili.com/");
        if !self.cookie.is_empty() {
            r = r.header("Cookie", self.cookie)
        }
        let resp = r.send().await.map_err(|_| "无法连接 B 站，请检查网络")?;
        if !resp.status().is_success() {
            return Err(explain(resp.status().as_str()));
        }
        let v: Value = resp.json().await.map_err(|_| "站点返回数据异常")?;
        if v["code"] != 0 {
            return Err(explain(&format!("{} {}", v["code"], s(&v["message"]))));
        }
        Ok(v["data"].clone())
    }
    pub async fn profile(&self) -> Res<Value> {
        match self.api("x/web-interface/nav").await {
            Ok(info) => profile_fields(&info),
            Err(e) if e == AUTH => Ok(json!({"status":"expired"})),
            Err(_) => Err("暂时无法获取账号资料，请稍后刷新".into()),
        }
    }
    pub async fn resolve_part(&self, track: &mut Track) -> Res<()> {
        if !bv(&track.bv) {
            return Err("视频编号无效".into());
        }
        if track.cid != 0 && track.duration > 0 && !track.artist.is_empty() {
            return Ok(());
        }
        let v = self
            .api(&format!("x/web-interface/view?bvid={}", track.bv))
            .await?;
        let part = track.part.max(1);
        let t = split(&v, Some(part))?
            .into_iter()
            .nth(part - 1)
            .ok_or("分 P 不存在")?;
        if t.bv != track.bv || t.cid == 0 || (track.cid > 0 && t.cid != track.cid) {
            return Err("视频信息已变更".into());
        }
        track.cid = t.cid;
        track.duration = t.duration;
        if !t.artist.is_empty() {
            track.artist = t.artist;
        }
        if track.cover.is_empty() {
            track.cover = t.cover;
        }
        if track.title == track.bv {
            track.title = t.title;
        }
        Ok(())
    }
    pub async fn lookup(&self, input: &str) -> Res<Vec<Track>> {
        let mut u = parse(input)?;
        for _ in 0..3 {
            if !matches!(u.host_str(), Some("b23.tv" | "bili2233.cn")) {
                break;
            }
            let r = self
                .client
                .get(u.clone())
                .send()
                .await
                .map_err(|_| "短链接请求失败")?;
            let v = r
                .headers()
                .get("location")
                .and_then(|h| h.to_str().ok())
                .ok_or("短链接没有指向视频，请复制原始地址")?;
            u = parse(v)?;
        }
        let a: Vec<_> = u.path().trim_matches('/').split('/').collect();
        match a.as_slice() {
            ["video", id] if bv(id) || id.starts_with("av") => {
                let param = if bv(id) {
                    format!("bvid={id}")
                } else {
                    format!("aid={}", num(&id[2..])?)
                };
                let p = query(&u, "p");
                let part = if p.is_empty() {
                    None
                } else {
                    Some(num(&p)? as usize)
                };
                match self.api(&format!("x/web-interface/view?{param}")).await {
                    Ok(v) => split(&v, part),
                    Err(e) if e == LIMIT || e == AUTH || e == PREVIEW => Err(e),
                    Err(_) => {
                        self.fallback(
                            &format!(
                                "https://www.bilibili.com/video/{id}{}",
                                part.map(|p| format!("?p={p}")).unwrap_or_default()
                            ),
                            part,
                        )
                        .await
                    }
                }
            }
            [mid, "lists", id] => {
                self.list(
                    num(mid)?,
                    num(id)?,
                    if query(&u, "type") == "series" {
                        "series"
                    } else {
                        "season"
                    },
                )
                .await
            }
            [mid, "channel", kind] if matches!(*kind, "collectiondetail" | "seriesdetail") => {
                self.list(
                    num(mid)?,
                    num(&query(&u, "sid"))?,
                    if *kind == "seriesdetail" {
                        "series"
                    } else {
                        "season"
                    },
                )
                .await
            }
            [_, "favlist"] | ["medialist", "play", _] if !query(&u, "fid").is_empty() => {
                self.list(0, num(&query(&u, "fid"))?, "fav").await
            }
            ["list", mid] if !query(&u, "sid").is_empty() => {
                self.list(
                    num(mid)?,
                    num(&query(&u, "sid"))?,
                    if query(&u, "type") == "series" {
                        "series"
                    } else {
                        "season"
                    },
                )
                .await
            }
            ["list", "watchlater", ..] | ["watchlater", ..] => self.list(0, 0, "later").await,
            _ => Err("暂不支持此页面，请复制视频、合集、系列或收藏夹的完整链接".into()),
        }
    }
    async fn list(&self, mid: u64, id: u64, kind: &str) -> Res<Vec<Track>> {
        let mut out = vec![];
        let mut seen = HashSet::new();
        if kind == "later" && self.cookie.is_empty() {
            return Err(AUTH.into());
        }
        let mut album = match kind {
            "series" => format!("系列 {id}"),
            "later" => "稍后再看".into(),
            "fav" => format!("收藏夹 {id}"),
            _ => format!("合集 {id}"),
        };
        if kind == "series" {
            match self.api(&format!("x/series/series?series_id={id}")).await {
                Ok(data) if !s(&data["meta"]["name"]).is_empty() => {
                    album = s(&data["meta"]["name"])
                }
                Err(err) if err == LIMIT => return Err(err),
                _ => {}
            }
        }
        for page in 1..=200usize {
            let path=match kind{
            "series"=>format!("x/series/archives?mid={mid}&series_id={id}&pn={page}&ps=30"),
            "fav"=>format!("x/v3/fav/resource/list?media_id={id}&pn={page}&ps=20&platform=web"),
            "later"=>"x/v2/history/toview".to_string(),
            _=>format!("x/polymer/web-space/seasons_archives_list?mid={mid}&season_id={id}&page_num={page}&page_size=30")
        };
            let d = match self.api(&path).await {
                Ok(d) => d,
                Err(e)
                    if page == 1
                        && matches!(kind, "series" | "season")
                        && e != LIMIT
                        && e != AUTH =>
                {
                    return self
                        .fallback(
                            &format!("https://space.bilibili.com/{mid}/lists/{id}?type={kind}"),
                            None,
                        )
                        .await
                }
                Err(e) => return Err(e),
            };
            if page == 1 {
                for name in [&d["meta"]["name"], &d["info"]["title"]] {
                    if !s(name).is_empty() {
                        album = s(name)
                    }
                }
            }
            let key = match kind {
                "fav" => "medias",
                "later" => "list",
                _ => "archives",
            };
            let rows = d[key].as_array().ok_or("列表为空、已隐藏或需要登录")?;
            let size = if kind == "fav" {
                20
            } else {
                n(&d["page"]["page_size"]).max(n(&d["page"]["size"])).max(1) as usize
            };
            let size = if size == 1 { 30 } else { size };
            let total = n(&d["page"]["total"]).max(n(&d["info"]["media_count"])) as usize;
            let before = out.len();
            for row in rows {
                if let Some(t) = item(row, &album, out.len() + 1) {
                    let count = n(&row["videos"]).max(n(&row["page"])).max(n(&row["pages"]));
                    if count > 1 && !seen.contains(&t.key()) {
                        tokio::time::sleep(Duration::from_millis(380)).await;
                        let video = self
                            .api(&format!("x/web-interface/view?bvid={}", t.bv))
                            .await;
                        match video {
                            Ok(v) => {
                                let parts = split(&v, None)?;
                                for mut e in parts {
                                    e.index = out.len() + 1;
                                    e.album = album.clone();
                                    e.related.clear();
                                    e.title = format!("{} · P{} {}", t.title, e.part, e.title);
                                    if seen.insert(e.key()) {
                                        out.push(e)
                                    }
                                }
                                continue;
                            }
                            Err(e) if e == LIMIT => return Err(e),
                            _ => {}
                        }
                    }
                    if seen.insert(t.key()) {
                        out.push(t)
                    }
                }
            }
            let more = if kind == "later" {
                false
            } else if total > 0 {
                page * size < total
            } else {
                d["has_more"].as_bool().unwrap_or(rows.len() == size)
            };
            if !more {
                break;
            }
            if before == out.len() || page == 200 {
                return Err("列表分页不完整，请稍后再试或分批导入".into());
            }
            tokio::time::sleep(Duration::from_millis(360)).await;
        }
        if out.is_empty() {
            return Err("列表中没有可用视频".into());
        }
        Ok(out)
    }
    async fn fallback(&self, url: &str, part: Option<usize>) -> Res<Vec<Track>> {
        let mut cmd = tool(self.bin, "yt-dlp");
        let file = session::temp_cookies(self.cookie)?;
        if let Some(f) = file.as_ref() {
            cmd.arg("--cookies").arg(f.path());
        }
        let r = tokio::time::timeout(
            Duration::from_secs(90),
            cmd.kill_on_drop(true)
                .args([
                    "--ignore-config",
                    "--no-plugin-dirs",
                    "--no-cache-dir",
                    "--flat-playlist",
                    "--skip-download",
                    "--retries",
                    "1",
                    "-J",
                    "--",
                    url,
                ])
                .output(),
        )
        .await
        .map_err(|_| "解析超时")?
        .map_err(|_| "无法启动解析组件")?;
        if !r.status.success() {
            return Err(explain(&String::from_utf8_lossy(&r.stderr)));
        }
        let v: Value = serde_json::from_slice(&r.stdout).map_err(|_| "解析结果异常")?;
        let a = v["entries"].as_array();
        let list = a.cloned().unwrap_or_else(|| vec![v.clone()]);
        let mut result = vec![];
        for (i, x) in list.iter().enumerate() {
            let id = s(&x["id"]);
            let link = s(&x["url"]);
            let code = if bv(id.split('_').next().unwrap_or("")) {
                id[..12].to_string()
            } else {
                link.split("/video/")
                    .nth(1)
                    .unwrap_or("")
                    .chars()
                    .take(12)
                    .collect()
            };
            if !bv(&code) {
                continue;
            }
            let p = Url::parse(&link)
                .ok()
                .and_then(|u| query(&u, "p").parse().ok())
                .or(part)
                .unwrap_or(1);
            let mut t=item(&json!({"bvid":code,"title":x["title"],"pic":x["thumbnail"],"duration":x["duration"],"owner":{"name":v["uploader"]}}),if a.is_some(){v["title"].as_str().unwrap_or("合集")}else{""},i+1).unwrap();
            t.part = p;
            result.push(t);
        }
        if result.is_empty() {
            return Err("列表没有可用视频".into());
        }
        Ok(result)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn account_whitelist_and_expiry() {
        let info = json!({"isLogin":true,"mid":123,"uname":"测试","vipStatus":1,"level_info":{"current_level":4},
            "face":"http://i0.hdslb.com/bfs/face/avatar.jpg","wallet":{"balance":100},"other":"private"});
        let v = profile_fields(&info).unwrap();
        assert_eq!(
            v,
            json!({"status":"verified","uid":"123","name":"测试","level":4,"vip":true,
            "avatar":"https://i0.hdslb.com/bfs/face/avatar.jpg"})
        );
        assert_eq!(
            profile_fields(&json!({"isLogin":false})).unwrap()["status"],
            "expired"
        );
        assert!(profile_fields(&json!({})).is_err());
    }
    #[test]
    fn input() {
        for bad in [
            "https://www.bilibili.com.evil.com/video/BV1iy411i7ab",
            "https://www.bilibili.com@localhost/",
            "file:///tmp",
            "--exec",
            "https://user@www.bilibili.com/video/foo",
        ] {
            assert!(parse(bad).is_err(), "{bad}")
        }
        assert_eq!(parse("BV1iy411i7ab").unwrap().path(), "/video/BV1iy411i7ab");
        assert_eq!(
            parse("【分享】 https://b23.tv/abc ").unwrap().path(),
            "/abc"
        );
    }
    #[test]
    fn parts() {
        let v = json!({"bvid":"BV1iy411i7ab","owner":{"mid":1},"season_id":2,"title":"合集","pages":[{"part":"a","cid":11},{"part":"b","cid":12}]});
        let t = split(&v, Some(2)).unwrap();
        assert_eq!(t.len(), 2);
        assert!(!t[0].suggested);
        assert!(t[1].suggested);
        assert!(t[1].related.contains("lists/2?type=season"));
        assert!(split(&v, Some(3)).is_err());
    }
}
#[cfg(test)]
mod online {
    use super::*;
    #[tokio::test]
    #[ignore = "requires a network connection, metadata only"]
    async fn public_preview() {
        let bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("bin");
        let c = Catalog::new("", &bin).unwrap();
        let rows = c
            .lookup("https://space.bilibili.com/2142762/lists/3662502?type=season")
            .await
            .unwrap();
        println!(
            "season count {} / title {} / duration {}",
            rows.len(),
            rows[0].title,
            rows[0].duration
        );
        assert!(rows.len() > 30);
        let mut ids = HashSet::new();
        assert!(rows.iter().all(|x| ids.insert(x.key())));
        tokio::time::sleep(Duration::from_secs(2)).await;
        let single = c.lookup(&rows[0].bv).await.unwrap();
        println!(
            "parts {} / related {}",
            single.len(),
            !single[0].related.is_empty()
        );
        assert_eq!(single[0].bv, rows[0].bv);
        let r = tool(&bin, "yt-dlp")
            .args([
                "--no-plugin-dirs",
                "--ignore-config",
                "--no-cache-dir",
                "--no-playlist",
                "--simulate",
                "--socket-timeout",
                "15",
                "--extractor-retries",
                "0",
                "-f",
                "bestaudio/best",
                "--print",
                "%(acodec)s",
                "--",
                &single[0].link(),
            ])
            .output()
            .await
            .unwrap();
        assert!(
            r.status.success(),
            "{}",
            explain(&String::from_utf8_lossy(&r.stderr))
        );
        println!("audio: {}", String::from_utf8_lossy(&r.stdout));
    }
}
