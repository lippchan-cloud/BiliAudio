use crate::queue::{Core, Progress};
use crate::{catalog::Catalog, model::*, session, stream};
use lofty::file::AudioFile;
use serde_json::Value;
use std::sync::Arc;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    process::Command,
};

use crate::platform::{tool, Group};
async fn run(mut cmd: Command, mut line: impl FnMut(&str)) -> Res<()> {
    Group::prepare(&mut cmd);
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| "无法启动内置组件，请重新安装应用")?;
    let mut group = Group::attach(&child)?;
    let mut stdout = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut err = child.stderr.take().unwrap();
    let stderr = tokio::spawn(async move {
        let mut b = [0; 4096];
        let mut log = Vec::new();
        while let Ok(len) = err.read(&mut b).await {
            if len == 0 {
                break;
            }
            log.extend_from_slice(&b[..len]);
            if log.len() > 65536 {
                log.drain(..4096);
            }
        }
        String::from_utf8_lossy(&log).into_owned()
    });
    while let Some(v) = stdout.next_line().await.map_err(|_| "组件输出异常")? {
        line(&v)
    }
    let result = child.wait().await.map_err(|_| "组件异常退出")?;
    group.finished();
    let msg = stderr.await.unwrap_or_default();
    if msg.contains("only the preview") || msg.contains("试看") {
        return Err(PREVIEW.into());
    }
    if !result.success() {
        return Err(explain(&msg));
    }
    Ok(())
}
pub fn final_dir(job: &Job) -> PathBuf {
    job.options.dir.join(if job.track.album.is_empty() {
        "单曲".into()
    } else {
        clean(&job.track.album)
    })
}
fn prepare(job: &Job) -> Res<PathBuf> {
    let dir = final_dir(job);
    fs::create_dir_all(&dir).map_err(|_| "请检查保存目录是否可写")?;
    if dir
        .symlink_metadata()
        .map_err(|_| "无法读取输出目录")?
        .is_symlink()
    {
        return Err("请选择普通文件夹".into());
    }
    let need = job
        .track
        .duration
        .saturating_mul((job.options.rate as u64 + 256) * 125)
        .saturating_add(32 << 20);
    if fs2::available_space(&dir).is_ok_and(|space| space < need) {
        return Err("磁盘剩余空间不足".into());
    }
    let staging = dir.join(format!(".biliaudio-{}", job.id));
    fs::create_dir_all(&staging).map_err(|_| "无法创建临时目录")?;
    if staging.is_symlink() {
        return Err("临时目录异常".into());
    }
    Ok(staging)
}
pub fn discard(j: &Job) {
    let root = final_dir(j);
    if !root.is_symlink() && uuid::Uuid::parse_str(&j.id).is_ok() {
        let _ = fs::remove_dir_all(root.join(format!(".biliaudio-{}", j.id)));
    }
}
fn publish(job: &Job, source: &Path) -> Res<PathBuf> {
    let t = &job.track;
    let num = if job.options.number && !t.album.is_empty() {
        format!("{:03} - ", t.index)
    } else {
        String::new()
    };
    for i in 0..10000 {
        let suffix = if i == 0 {
            String::new()
        } else {
            format!(" ({})", i + 1)
        };
        let dst = final_dir(job).join(format!(
            "{num}{}{suffix}.{}",
            clean(&t.title),
            job.options.format
        ));
        #[cfg(target_os = "macos")]
        {
            use std::{ffi::CString, os::unix::ffi::OsStrExt};
            let a = CString::new(source.as_os_str().as_bytes()).map_err(|_| "路径无效")?;
            let b = CString::new(dst.as_os_str().as_bytes()).map_err(|_| "文件名无效")?;
            if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL) } == 0 {
                return Ok(dst);
            }
            if std::io::Error::last_os_error().kind() != std::io::ErrorKind::AlreadyExists {
                return Err("保存失败，请检查目录及磁盘空间".into());
            }
        }
        #[cfg(windows)]
        match crate::platform::move_new(source, &dst) {
            Ok(()) => return Ok(dst),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err("保存失败，请检查目录及磁盘空间".into()),
        }
    }
    Err("同名文件太多".into())
}
fn download_cmd(bin: &Path, dir: &Path, url: &str, cover: bool) -> Command {
    let mut c = tool(bin, "yt-dlp");
    c.current_dir(dir)
        .args([
            "--ignore-config",
            "--no-plugin-dirs",
            "--no-cache-dir",
            "--no-playlist",
            "--no-simulate",
            "--no-colors",
            "--socket-timeout",
            "18",
            "--retries",
            "2",
            "--fragment-retries",
            "2",
            "--extractor-retries",
            "1",
            "--abort-on-unavailable-fragments",
            "--continue",
            "--newline",
            "--progress",
            "--progress-delta",
            "0.2",
            "--progress-template",
            "download:B%(progress.status)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s",
            "--print",
            "before_dl:M%(.{title,uploader,duration,availability})j",
            "--print",
            "after_move:F%(filepath)s",
            "--ffmpeg-location",
        ])
        .arg(bin)
        .args(["-f", "bestaudio/best", "-o", "source.%(ext)s"]);
    if cover {
        c.arg("--write-thumbnail");
    }
    c.arg("--").arg(url);
    c
}
fn download_progress(line: &str) -> Option<Progress> {
    let mut fields = line.strip_prefix('B')?.split('|');
    match fields.next()? {
        "finished" => Some(Progress::Downloaded),
        "downloading" => {
            let bytes = fields.next()?.trim().parse::<u64>().ok()?;
            if bytes == 0 {
                return Some(Progress::Connecting);
            }
            let total = fields
                .next()?
                .trim()
                .parse::<u64>()
                .ok()
                .filter(|&n| n >= bytes);
            Some(Progress::Downloading { bytes, total })
        }
        _ => None,
    }
}
async fn transcode(
    bin: &Path,
    dir: &Path,
    source: &Path,
    job: &Job,
    picture: Option<&Path>,
    report: &impl Fn(Progress),
) -> Res<PathBuf> {
    let t = &job.track;
    report(Progress::Transcoding {
        micros: 0,
        seconds: t.duration,
    });
    let mp3 = job.options.format == "mp3";
    let out = dir.join(format!("export.{}", job.options.format));
    let mut c = tool(bin, "ffmpeg");
    c.args([
        "-nostdin",
        "-v",
        "error",
        "-y",
        "-progress",
        "pipe:1",
        "-protocol_whitelist",
        "file,pipe",
        "-i",
    ])
    .arg(source);
    if let Some(img) = picture {
        // Limit the picture stream in the filter, not with -frames:v 1:
        // FFmpeg can otherwise finish the entire output after the first image.
        c.args(["-protocol_whitelist", "file,pipe", "-i"])
            .arg(img)
            .args([
                "-map",
                "0:a:0",
                "-map",
                "1:v:0",
                "-c:v",
                "mjpeg",
                "-filter:v",
                "trim=end_frame=1",
                "-disposition:v:0",
                "attached_pic",
            ]);
    } else {
        c.args(["-map", "0:a:0", "-vn"]);
    }
    c.args([
        "-map_metadata",
        "-1",
        "-c:a",
        if mp3 { "libmp3lame" } else { "aac" },
        "-b:a",
        &format!("{}k", job.options.rate),
        "-ac",
        "2",
    ]);
    if mp3 {
        c.args(["-id3v2_version", "3"]);
    }
    for tag in [
        format!("title={}", t.title),
        format!("artist={}", t.artist),
        format!("album={}", t.album),
        format!("track={}", t.index),
    ] {
        c.arg("-metadata").arg(tag);
    }
    c.arg(&out);
    run(c, |l| {
        if let Some(us) = l
            .strip_prefix("out_time_us=")
            .and_then(|x| x.parse::<u64>().ok())
        {
            report(Progress::Transcoding {
                micros: us,
                seconds: t.duration,
            })
        }
    })
    .await
    .map_err(|e| {
        if e.contains("空间") {
            e
        } else {
            "音频转码失败，请检查磁盘和源音轨".to_owned()
        }
    })?;
    let props = lofty::read_from_path(&out).map_err(|_| "导出音频验证失败")?;
    let seconds = props.properties().duration().as_secs_f64();
    let expected = t.duration as f64;
    let incomplete = if t.duration <= 10 {
        // Video durations can be rounded up to the next whole second.
        seconds + 1.0 < expected
    } else {
        seconds + 5.0 < expected * 0.97
    };
    if seconds == 0. || incomplete {
        return Err("音频不完整，可能仅可试看，未导出".into());
    }
    Ok(out)
}
async fn compatible(
    core: &Core,
    job: &mut Job,
    dir: &Path,
    url: &str,
) -> Res<(PathBuf, Option<PathBuf>)> {
    core.progress(&job.id, Progress::Starting);
    let file = session::temp_cookies(&core.cookie())?;
    let mut cmd = download_cmd(&core.bin, dir, url, job.options.cover);
    // Append cookies via a private temporary file, never through process arguments as plain text.
    if let Some(f) = file.as_ref() {
        let mut wrapped = Command::new(crate::platform::binary(&core.bin, "yt-dlp"));
        wrapped
            .current_dir(dir)
            .arg("--cookies")
            .arg(f.path())
            .args(cmd.as_std().get_args());
        cmd = wrapped;
    }
    let mut file_name = None;
    let mut meta = Value::Null;
    let progress = |p| core.progress(&job.id, p);
    run(cmd, |line| {
        if let Some(p) = download_progress(line) {
            progress(p)
        }
        if let Some(v) = line.strip_prefix('M') {
            progress(Progress::Connecting);
            meta = serde_json::from_str(v).unwrap_or_default()
        }
        if let Some(v) = line.strip_prefix('F') {
            file_name = Some(PathBuf::from(v))
        }
    })
    .await?;
    drop(file);
    let path = file_name.ok_or("没有找到音轨，请检查权限")?;
    let source = dir.join(path);
    if source.is_symlink()
        || !source.is_file()
        || dunce::canonicalize(&source)
            .ok()
            .as_deref()
            .and_then(Path::parent)
            != Some(dir)
    {
        return Err("音频临时文件异常".into());
    }
    if job.track.title == job.track.bv {
        if let Some(v) = meta["title"].as_str() {
            job.track.title = v.into()
        }
    }
    if let Some(v) = meta["uploader"].as_str() {
        job.track.artist = v.into()
    }
    if job.track.duration == 0
        || (job.track.cid == 0
            && meta["duration"].as_f64().unwrap_or(0.) > 0.
            && meta["title"].as_str().is_some_and(|s| s.contains(" p01 ")))
    {
        job.track.duration = meta["duration"].as_f64().unwrap_or(0.) as u64;
    }
    let image = ["jpg", "jpeg", "webp", "png", "avif"]
        .iter()
        .map(|e| dir.join(format!("source.{e}")))
        .find(|p| p.is_file() && !p.is_symlink() && job.options.cover);
    Ok((source, image))
}
pub async fn execute(core: Arc<Core>, mut job: Job) -> Res<(Track, PathBuf, String)> {
    let dir = dunce::canonicalize(prepare(&job)?).map_err(|_| "无法定位临时目录")?;
    let cookie = core.cookie();
    let catalog = Catalog::new(&cookie, &core.bin)?;
    let mut candidate = job.clone();
    let files = match stream::download(&catalog, &mut candidate, &dir, &|p| {
        core.progress(&job.id, p)
    })
    .await
    {
        Ok(files) => {
            job = candidate;
            files
        }
        Err(e) if stream::can_fallback(&e) => {
            let url = job.track.link();
            compatible(&core, &mut job, &dir, &url).await?
        }
        Err(e) => return Err(e),
    };
    finish_export(&core, job, dir, files).await
}
async fn finish_export(
    core: &Core,
    job: Job,
    dir: PathBuf,
    (source, image): (PathBuf, Option<PathBuf>),
) -> Res<(Track, PathBuf, String)> {
    let progress = |p| core.progress(&job.id, p);
    let mut with_cover = image.is_some();
    let result = match transcode(&core.bin, &dir, &source, &job, image.as_deref(), &progress).await
    {
        Err(_) if with_cover => {
            with_cover = false;
            transcode(&core.bin, &dir, &source, &job, None, &progress).await?
        }
        v => v?,
    };
    progress(Progress::Saving);
    let dst = publish(&job, &result)?;
    if with_cover && !job.track.album.is_empty() {
        if let Some(img) = image.filter(|p| p.extension().is_some_and(|x| x == "jpg")) {
            let _ = fs::hard_link(img, final_dir(&job).join("cover.jpg"));
        }
    }
    discard(&job);
    Ok((
        job.track,
        dst,
        if job.options.cover && !with_cover {
            "封面不可用，音频已保存".into()
        } else {
            String::new()
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transfer_counts_received_bytes_including_resume() {
        for (line, bytes, total) in [
            ("Bdownloading|1024|1132668", 1024, Some(1132668)),
            ("Bdownloading|378580|1132668", 378580, Some(1132668)),
            ("Bdownloading|1024|NA", 1024, None),
            ("Bdownloading|1024|0", 1024, None),
            ("Bdownloading|1024|900", 1024, None),
        ] {
            assert_eq!(
                download_progress(line),
                Some(Progress::Downloading { bytes, total })
            );
        }
        assert_eq!(
            download_progress("Bdownloading|0|123"),
            Some(Progress::Connecting)
        );
        assert_eq!(
            download_progress("Bfinished|123|123"),
            Some(Progress::Downloaded)
        );
        assert_eq!(download_progress("Bdownloading|NA|NA"), None);
        assert_eq!(download_progress("M{}"), None);
    }

    #[tokio::test]
    async fn local_conversion() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("bin");
        let src = dir.join("tone.m4a");
        let img = dir.join("source.jpg");
        for (spec, path) in [
            ("sine=frequency=440:duration=38.34", &src),
            ("color=c=red:s=160x160:d=0.04", &img),
        ] {
            assert!(tool(&bin, "ffmpeg")
                .args(["-v", "error", "-f", "lavfi", "-i", spec])
                .arg(path)
                .status()
                .await
                .unwrap()
                .success());
        }
        let mut job = Job {
            id: uuid::Uuid::new_v4().to_string(),
            track: Track {
                title: "测试 / 曲目".into(),
                artist: "测试作者".into(),
                index: 1,
                duration: 39,
                album: "测试合集".into(),
                ..Default::default()
            },
            options: Options {
                dir: dir.into(),
                ..Default::default()
            },
            status: "".into(),
            message: "".into(),
            progress: 0.,
            file: PathBuf::new(),
            created: 1,
        };
        for fmt in ["mp3", "m4a"] {
            job.options.format = fmt.into();
            prepare(&job).unwrap();
            let png = Path::new(env!("CARGO_MANIFEST_DIR")).join("icons/icon.png");
            for (i, cover) in [&img, &png].into_iter().enumerate() {
                let f = transcode(&bin, dir, &src, &job, Some(cover), &|_| {})
                    .await
                    .unwrap();
                let dst = publish(&job, &f).unwrap();
                assert_eq!(dst.to_string_lossy().contains(" (2)"), i == 1);
                let probe = tool(&bin, "ffprobe")
                    .args([
                        "-v",
                        "error",
                        "-show_format",
                        "-show_streams",
                        "-of",
                        "json",
                    ])
                    .arg(dst)
                    .output()
                    .await
                    .unwrap();
                let info: Value = serde_json::from_slice(&probe.stdout).unwrap();
                assert_eq!(
                    info["streams"][0]["codec_name"],
                    if fmt == "mp3" { "mp3" } else { "aac" }
                );
                assert_eq!(info["format"]["tags"]["title"], "测试 / 曲目");
                assert_eq!(info["streams"][1]["disposition"]["attached_pic"], 1);
                let seconds: f64 = info["streams"][0]["duration"]
                    .as_str()
                    .unwrap()
                    .parse()
                    .unwrap();
                assert!((seconds - 38.34).abs() < 0.15, "{fmt} duration: {seconds}");
            }
        }
    }
}
#[cfg(test)]
mod pipeline {
    use super::*;
    use crate::queue::State;
    use std::sync::Mutex;
    use tokio::{io::AsyncWriteExt, net::TcpListener};
    #[tokio::test]
    async fn local_pipeline() {
        pipeline(false).await;
    }
    #[tokio::test]
    async fn rust_audio_pipeline() {
        pipeline(true).await;
    }
    async fn pipeline(native: bool) {
        let temp = tempfile::tempdir().unwrap();
        let bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("bin");
        let tone = temp.path().join("tone.m4a");
        assert!(tool(&bin, "ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=330:duration=32"
            ])
            .arg(&tone)
            .status()
            .await
            .unwrap()
            .success());
        let bytes = fs::read(tone).unwrap();
        let size = bytes.len() as u64;
        let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/sample.m4a", tcp.local_addr().unwrap());
        let server = tokio::spawn(async move {
            while let Ok((mut stream, _)) = tcp.accept().await {
                let mut req = [0; 4096];
                let _ = stream.read(&mut req).await;
                let head=format!("HTTP/1.1 200 OK\r\nContent-Type: audio/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",bytes.len());
                let _ = stream.write_all(head.as_bytes()).await;
                // Leave time to observe at least one progress sample before EOF.
                for chunk in bytes.chunks(8192) {
                    if stream.write_all(chunk).await.is_err() {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(45)).await;
                }
            }
        });
        let mut q = State::init(
            rusqlite::Connection::open_in_memory().unwrap(),
            temp.path().join("音频 目录"),
        )
        .unwrap();
        q.catalog_id = "s".into();
        q.tracks = vec![Track {
            bv: "BV1iy411i7ab".into(),
            title: "BV1iy411i7ab".into(),
            index: 1,
            part: 1,
            ..Default::default()
        }];
        q.add("s", &[0]).unwrap();
        let (job, _stop) = q.take().unwrap();
        let core = Arc::new(Core {
            state: Mutex::new(q),
            bin,
        });
        let snapshot = || core.state.lock().unwrap().snapshot()["jobs"][0].clone();
        assert_eq!(snapshot()["stage"], "preparing");
        assert_eq!(snapshot()["progressKnown"], false);
        let started = std::time::Instant::now();
        let work = async {
            let mut job = job;
            let dir = dunce::canonicalize(prepare(&job)?).unwrap();
            let files = if native {
                job.track.title = "sample".into();
                let source = dir.join("audio.m4a");
                let client = reqwest::Client::builder().no_proxy().build().unwrap();
                stream::transfer(&client, &[url.parse().unwrap()], &source, &|p| {
                    core.progress(&job.id, p)
                })
                .await?;
                (source, None)
            } else {
                compatible(&core, &mut job, &dir, &url).await?
            };
            finish_export(&core, job, dir, files).await
        };
        tokio::pin!(work);
        let mut first_bytes = None;
        let (track, dest, _) = loop {
            tokio::select! {
                result = &mut work => break result.unwrap(),
                _ = tokio::time::sleep(std::time::Duration::from_millis(25)) => {
                    let sample = snapshot();
                    if sample["stage"] == "downloading" {
                        let bytes = sample["downloadedBytes"].as_u64().unwrap();
                        assert_eq!(sample["totalBytes"], size);
                        assert_eq!(sample["progressKnown"], true);
                        let actual = sample["progress"].as_f64().unwrap();
                        assert!((actual - 100. * bytes as f64 / size as f64).abs() < 0.001);
                        if first_bytes.is_none() {
                            eprintln!("Native={native}, first sample in {:?}, {bytes}/{size} bytes ({actual:.3}%)", started.elapsed());
                            first_bytes = Some(bytes);
                        }
                    }
                }
            }
        };
        eprintln!("Native={native}, exported in {:?}", started.elapsed());
        assert!(first_bytes.is_some_and(|bytes| bytes > 0 && bytes < size));
        assert_eq!(snapshot()["stage"], "saving");
        assert_eq!(track.title, "sample");
        assert!(dest.ends_with("sample.mp3"));
        assert!(dest.metadata().unwrap().len() > 1000);
        server.abort();
    }
}
