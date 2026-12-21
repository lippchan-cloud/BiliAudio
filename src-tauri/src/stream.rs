// Native path for ordinary, authorized DASH audio. Only metadata requests carry a session.
// CDN URLs are short-lived and must never go to the queue, logs, or UI.
use crate::{catalog::Catalog, model::*, queue::Progress};
use reqwest::{header, Client, StatusCode};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::{fs, io::AsyncWriteExt};
use url::Url;

const FALLBACK: &str = "需要兼容下载器";
const DISK: &str = "写入临时文件失败，请检查目录及磁盘空间";
const MEDIA_DOMAINS: &[&str] = &[".bilivideo.com", ".bilivideo.cn"];
const REFERRER: &str = "https://www.bilibili.com/";

fn resource(raw: &str, domains: &[&str]) -> Option<Url> {
    let mut url = Url::parse(raw).ok()?;
    let host = url.host_str()?;
    if !domains.iter().any(|d| host.ends_with(d))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || !matches!(url.scheme(), "http" | "https")
    {
        return None;
    }
    url.set_scheme("https").ok()?;
    Some(url)
}
pub fn image_url(raw: &str) -> Option<Url> {
    resource(raw, &[".hdslb.com", ".bilibili.com"])
}
fn choose(data: &Value, duration: u64) -> Res<(Vec<Url>, u64)> {
    let short = data["timelength"].as_u64().is_some_and(|ms| {
        duration > 10 && ms > 0 && ms.saturating_add(5000) < duration.saturating_mul(970)
    });
    if short
        || ["is_preview", "isPreview", "is_pay_preview", "is_drm"]
            .iter()
            .any(|&k| data[k] == true || data[k] == 1)
    {
        return Err(PREVIEW.into());
    }
    let audio = data["dash"]["audio"].as_array().ok_or(FALLBACK)?;
    let best = audio
        .iter()
        .filter(|a| {
            a["id"].as_u64().is_some()
                && a["drm"].is_null()
                && a["contentProtection"].is_null()
                && (a["mimeType"] == "audio/mp4" || a["mime_type"] == "audio/mp4")
        })
        .max_by_key(|a| a["bandwidth"].as_u64())
        .ok_or(FALLBACK)?;
    let raw = best["baseUrl"]
        .as_str()
        .or_else(|| best["base_url"].as_str())
        .ok_or(FALLBACK)?;
    let mut urls = vec![resource(raw, MEDIA_DOMAINS).ok_or(FALLBACK)?];
    if let Some(backups) = best["backupUrl"]
        .as_array()
        .or_else(|| best["backup_url"].as_array())
    {
        for url in backups
            .iter()
            .take(4)
            .filter_map(|v| resource(v.as_str()?, MEDIA_DOMAINS))
        {
            if !urls.contains(&url) {
                urls.push(url);
            }
        }
    }
    Ok((urls, best["id"].as_u64().ok_or(FALLBACK)?))
}
fn range_total(header: &str, start: u64) -> Option<u64> {
    let (range, size) = header.strip_prefix("bytes ")?.split_once('/')?;
    let (from, to) = range.split_once('-')?;
    let total = size.parse::<u64>().ok()?;
    (from.parse::<u64>().ok()? == start
        && to.parse::<u64>().ok()?.checked_add(1)? == total
        && total > start)
        .then_some(total)
}

// Handle media redirects separately. The Bilibili API client itself must never
// automatically follow redirects carrying authentication headers.
async fn media_response(
    client: &Client,
    urls: &[Url],
    method: reqwest::Method,
    range: Option<(u64, &str)>,
) -> Res<reqwest::Response> {
    for url in urls {
        if let Ok(response) = request_media(client, url.clone(), method.clone(), range).await {
            if response.status().is_server_error() || response.status() == StatusCode::NOT_FOUND {
                continue;
            }
            return Ok(response);
        }
    }
    Err(FALLBACK.into())
}

async fn request_media(
    client: &Client,
    mut url: Url,
    method: reqwest::Method,
    range: Option<(u64, &str)>,
) -> Res<reqwest::Response> {
    for _ in 0..4 {
        let mut req = client
            .request(method.clone(), url.clone())
            .header(header::REFERER, REFERRER)
            .header(header::ACCEPT_ENCODING, "identity");
        if let Some((offset, tag)) = range {
            req = req
                .header(header::RANGE, format!("bytes={offset}-"))
                .header(header::IF_RANGE, tag);
        }
        let response = req.send().await.map_err(|_| FALLBACK)?;
        if !response.status().is_redirection() {
            return Ok(response);
        }
        let next = response
            .headers()
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| url.join(s).ok())
            .ok_or(FALLBACK)?;
        url = resource(next.as_str(), MEDIA_DOMAINS).ok_or(FALLBACK)?;
    }
    Err(FALLBACK.into())
}

pub(super) async fn transfer(
    client: &Client,
    urls: &[Url],
    path: &Path,
    report: &impl Fn(Progress),
) -> Res<()> {
    // Require a matching strong validator before appending to an interrupted transfer.
    let validator = path.with_extension("etag");
    if path.is_symlink() || validator.is_symlink() {
        return Err(DISK.into());
    }
    let mut bytes = fs::metadata(path)
        .await
        .map(|m| m.len())
        .unwrap_or_default();
    let tag = fs::read_to_string(&validator).await.unwrap_or_default();
    let resume = bytes > 0 && tag.starts_with('"') && tag.ends_with('"') && tag.len() <= 256;
    let mut response = media_response(
        client,
        urls,
        reqwest::Method::GET,
        resume.then_some((bytes, &tag)),
    )
    .await?;
    if resume && response.status() == StatusCode::RANGE_NOT_SATISFIABLE {
        response = media_response(client, urls, reqwest::Method::GET, None).await?;
    }
    let headers = response.headers();
    let etag = headers
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let total = match response.status() {
        StatusCode::OK => {
            bytes = 0;
            response.content_length().filter(|n| *n > 0)
        }
        StatusCode::PARTIAL_CONTENT if resume && etag == tag => {
            let total = headers
                .get(header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| range_total(v, bytes))
                .ok_or(FALLBACK)?;
            Some(total)
        }
        StatusCode::PRECONDITION_FAILED | StatusCode::TOO_MANY_REQUESTS => return Err(LIMIT.into()),
        StatusCode::UNAUTHORIZED => return Err(AUTH.into()),
        _ => return Err(FALLBACK.into()),
    };
    if headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ty| ty.starts_with("text/") || ty.contains("json"))
    {
        return Err(FALLBACK.into());
    }
    let mut file = if bytes > 0 {
        fs::OpenOptions::new().append(true).open(path).await
    } else {
        if path.exists() {
            fs::remove_file(path).await.map_err(|_| DISK)?;
        }
        if validator.exists() {
            fs::remove_file(&validator).await.map_err(|_| DISK)?;
        }
        if etag.starts_with('"') && etag.ends_with('"') && etag.len() <= 256 {
            fs::write(&validator, etag).await.map_err(|_| DISK)?;
        }
        fs::File::create_new(path).await
    }
    .map_err(|_| DISK)?;
    let mut tick = None;
    while let Some(chunk) = response.chunk().await.map_err(|_| FALLBACK)? {
        if chunk.is_empty() {
            continue;
        }
        file.write_all(&chunk).await.map_err(|_| DISK)?;
        bytes += chunk.len() as u64;
        if tick.is_none_or(|t: Instant| t.elapsed() >= Duration::from_millis(100)) {
            report(Progress::Downloading { bytes, total });
            tick = Some(Instant::now());
        }
    }
    file.flush().await.map_err(|_| DISK)?;
    if bytes == 0 || total.is_some_and(|n| n != bytes) {
        return Err(FALLBACK.into());
    }
    report(Progress::Downloaded);
    Ok(())
}

async fn image(client: &Client, raw: &str, dir: &Path) -> Option<PathBuf> {
    let url = image_url(raw)?;
    let mut response = client
        .get(url)
        .header(header::REFERER, REFERRER)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let ext = match response
        .headers()
        .get(header::CONTENT_TYPE)?
        .to_str()
        .ok()?
        .split(';')
        .next()?
    {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        _ => return None,
    };
    let mut data = vec![];
    while let Some(chunk) = response.chunk().await.ok()? {
        if data.len() + chunk.len() > 8 * 1024 * 1024 {
            return None;
        }
        data.extend_from_slice(&chunk);
    }
    let path = dir.join(format!("cover.{ext}"));
    if path.is_symlink() || data.is_empty() {
        return None;
    }
    if path.exists() {
        fs::remove_file(&path).await.ok()?;
    }
    let mut f = fs::File::create_new(&path).await.ok()?;
    f.write_all(&data).await.ok()?;
    f.flush().await.ok()?;
    Some(path)
}

pub async fn download(
    catalog: &Catalog<'_>,
    job: &mut Job,
    dir: &Path,
    report: &impl Fn(Progress),
) -> Res<(PathBuf, Option<PathBuf>)> {
    report(Progress::Resolving);
    let t = &mut job.track;
    catalog.resolve_part(t).await?;
    let data = catalog
        .api(&format!(
            "x/player/playurl?bvid={}&cid={}&fnval=16&fnver=0&fourk=1",
            t.bv, t.cid
        ))
        .await?;
    let (urls, id) = choose(&data, t.duration)?;
    let path = dir.join(format!("audio-{}-{id}.m4a", t.cid));
    report(Progress::Connecting);
    transfer(&catalog.client, &urls, &path, report).await?;
    let cover = if job.options.cover && !t.cover.is_empty() {
        report(Progress::Cover);
        image(&catalog.client, &t.cover, dir).await
    } else {
        None
    };
    Ok((path, cover))
}

pub fn can_fallback(error: &str) -> bool {
    !matches!(error, AUTH | LIMIT | PREVIEW | DISK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;
    use tokio::{io::AsyncReadExt, net::TcpListener};

    #[test]
    fn approved_media_only() {
        let mut data = json!({"timelength":180000,"dash":{"audio":[
            {"id":1,"mimeType":"audio/mp4","bandwidth":10,"baseUrl":"https://cdn.bilivideo.com/first"},
            {"id":2,"mime_type":"audio/mp4","bandwidth":20,"base_url":"https://cdn.bilivideo.cn/second"}]}});
        assert_eq!(choose(&data, 180).unwrap().1, 2);
        assert_eq!(choose(&data, 300).unwrap_err(), PREVIEW);
        data["is_preview"] = json!(1);
        assert_eq!(choose(&data, 180).unwrap_err(), PREVIEW);
        data["is_preview"] = json!(0);
        data["dash"]["audio"][1]["base_url"] = json!("https://cdn.bilivideo.com.other.net/file");
        assert!(choose(&data, 180).is_err());
        assert!(image_url("https://i0.hdslb.com@other.net/pic").is_none());
        for error in [AUTH, LIMIT, PREVIEW, DISK] {
            assert!(!can_fallback(error));
        }
        assert!(can_fallback(FALLBACK));
        assert_eq!(range_total("bytes 100-299/300", 100), Some(300));
        assert_eq!(range_total("bytes 99-299/300", 100), None);
        assert_eq!(range_total("bytes 100-299/301", 100), None);
    }

    #[tokio::test]
    async fn restart_or_resume_validated_bytes() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("audio.m4a");
        let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}/fixture", tcp.local_addr().unwrap())).unwrap();
        let server = tokio::spawn(async move {
            for (idx,response) in [
                "200 OK\r\nETag: \"a\"\r\nContent-Length: 10\r\n\r\nabc",
                "206 Partial Content\r\nETag: \"a\"\r\nContent-Range: bytes 3-9/10\r\nContent-Length: 7\r\n\r\ndefghij",
                "200 OK\r\nETag: \"b\"\r\n\r\nnew",
                "429 Too Many Requests\r\n\r\n"
            ].iter().enumerate(){
                let (mut conn,_)=tcp.accept().await.unwrap();
                let mut buf=vec![0u8;4096];
                let n=conn.read(&mut buf).await.unwrap();
                let headers=String::from_utf8_lossy(&buf[..n]).to_lowercase();
                assert!(!headers.contains("cookie:"));
                if idx==1 {assert!(headers.contains("range: bytes=3-"));assert!(headers.contains("if-range: \"a\""));}
                conn.write_all(format!("HTTP/1.1 {}",response.replacen("\r\n","\r\nConnection: close\r\n",1)).as_bytes()).await.unwrap();
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        });
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        let log = Mutex::new(vec![]);
        let record = |p| log.lock().unwrap().push(p);
        assert!(
            transfer(&client, std::slice::from_ref(&url), &path, &record)
                .await
                .is_err()
        );
        assert_eq!(fs::read(&path).await.unwrap(), b"abc");
        transfer(&client, std::slice::from_ref(&url), &path, &record)
            .await
            .unwrap();
        assert_eq!(fs::read(&path).await.unwrap(), b"abcdefghij");
        assert!(log.lock().unwrap().contains(&Progress::Downloading {
            bytes: 10,
            total: Some(10)
        }));
        transfer(&client, std::slice::from_ref(&url), &path, &record)
            .await
            .unwrap();
        assert_eq!(fs::read(&path).await.unwrap(), b"new");
        assert!(log.lock().unwrap().contains(&Progress::Downloading {
            bytes: 3,
            total: None
        }));
        assert_eq!(
            transfer(&client, &[url], &path, &record).await.unwrap_err(),
            LIMIT
        );
        server.await.unwrap();
    }

    #[tokio::test]
    #[ignore = "public metadata plus CDN response headers only, no account"]
    async fn public_audio_headers() {
        let c = Catalog::new("", Path::new(".")).unwrap();
        let mut t = Track {
            bv: "BV1iy411i7ab".into(),
            part: 1,
            ..Default::default()
        };
        let now = Instant::now();
        c.resolve_part(&mut t).await.unwrap();
        let data = c
            .api(&format!(
                "x/player/playurl?bvid={}&cid={}&fnval=16&fnver=0&fourk=1",
                t.bv, t.cid
            ))
            .await
            .unwrap();
        let (urls, _) = choose(&data, t.duration).unwrap();
        let response = media_response(&c.client, &urls, reqwest::Method::HEAD, None)
            .await
            .unwrap();
        println!("Audio headers {} in {:?}", response.status(), now.elapsed());
        assert!(response.status().is_success());
    }
}
