use crate::{media, model::*, session};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::oneshot;
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
// Only live workers have a measurable phase. Saved jobs may contain a
// percentage from an older attempt or an older version of the app.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Progress {
    Preparing,
    Resolving,
    Starting,
    Cover,
    Connecting,
    Downloading { bytes: u64, total: Option<u64> },
    Downloaded,
    Transcoding { micros: u64, seconds: u64 },
    Saving,
}

struct Running {
    stop: oneshot::Sender<()>,
    started: Instant,
    progress: Progress,
    sample: Option<(Instant, u64)>,
    speed: Option<u64>,
}

impl Running {
    fn update(&mut self, progress: Progress, now: Instant) {
        // The first byte counter may already include a partial file from an earlier run.
        if let Progress::Downloading { bytes, .. } = progress {
            match self.sample {
                Some((at, previous)) if previous <= bytes => {
                    let dt = now.duration_since(at);
                    if dt >= Duration::from_millis(200) {
                        self.speed = Some(((bytes - previous) as f64 / dt.as_secs_f64()) as u64);
                        self.sample = Some((now, bytes));
                    }
                }
                _ => {
                    self.sample = Some((now, bytes));
                    self.speed = None;
                }
            }
        } else {
            self.sample = None;
            self.speed = None;
        }
        self.progress = progress;
    }
    fn annotate(&self, v: &mut Value) {
        let (stage, label, percent) = match self.progress {
            Progress::Preparing => ("preparing", "检查目录", None),
            Progress::Resolving => ("resolving", "获取音轨", None),
            Progress::Starting => ("starting", "启动下载器", None),
            Progress::Cover => ("cover", "获取封面", None),
            Progress::Connecting => ("connecting", "连接中", None),
            Progress::Downloading { bytes, total } => {
                let total = total.filter(|&n| n > 0 && n >= bytes);
                v["downloadedBytes"] = json!(bytes);
                if let Some((at, _)) = self.sample {
                    v["bytesPerSecond"] = json!(if at.elapsed() >= Duration::from_secs(2) {
                        Some(0)
                    } else {
                        self.speed
                    });
                }
                v["totalBytes"] = json!(total);
                (
                    "downloading",
                    "下载中",
                    total.map(|n| 100.0 * bytes as f64 / n as f64),
                )
            }
            Progress::Downloaded => ("downloaded", "下载完成", Some(100.0)),
            Progress::Transcoding { micros, seconds } => {
                let percent = (seconds > 0 && micros > 0)
                    .then(|| (micros as f64 / (seconds as f64 * 10_000.)).min(99.9));
                ("transcoding", "转码中", percent)
            }
            Progress::Saving => ("saving", "保存中", None),
        };
        v["stage"] = json!(stage);
        v["label"] = json!(label);
        v["elapsedSeconds"] = json!(self.started.elapsed().as_secs());
        v["progressKnown"] = json!(percent.is_some());
        v["progress"] = json!(percent.unwrap_or_default());
    }
}

pub struct State {
    db: Connection,
    pub jobs: Vec<Job>,
    pub opts: Options,
    pub cookie: String,
    pub remember: bool,
    pub tracks: Vec<Track>,
    pub catalog_id: String,
    pub notice: String,
    running: HashMap<String, Running>,
    pub busy: bool,
    completed: usize,
}
pub struct Core {
    pub state: Mutex<State>,
    pub bin: PathBuf,
}
const DB_ERROR: &str = "任务记录写入失败，请检查磁盘空间";
fn save(db: &Connection, j: &Job) -> Res<()> {
    db.execute(
        "INSERT INTO job(id,body) VALUES (?1,?2) ON CONFLICT(id) DO UPDATE SET body=excluded.body",
        params![j.id, serde_json::to_string(j).map_err(|_| DB_ERROR)?],
    )
    .map_err(|_| DB_ERROR)?;
    Ok(())
}
fn setting(db: &Connection, k: &str, v: &str) -> Res<()> {
    db.execute(
        "INSERT OR REPLACE INTO settings(k,v) VALUES (?1,?2)",
        params![k, v],
    )
    .map_err(|_| DB_ERROR)?;
    Ok(())
}
fn in_queue(job: &Job) -> bool {
    !matches!(job.status.as_str(), "done" | "missing")
}
impl State {
    pub fn init(db: Connection, dir: PathBuf) -> rusqlite::Result<Self> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS job(id TEXT PRIMARY KEY,body TEXT NOT NULL); CREATE TABLE IF NOT EXISTS settings(k TEXT PRIMARY KEY,v TEXT NOT NULL);")?;
        let read = |k: &str| {
            db.query_row("SELECT v FROM settings WHERE k=?1", [k], |r| {
                r.get::<_, String>(0)
            })
            .unwrap_or_default()
        };
        let remember = read("remember") == "1";
        let cookie = if remember {
            session::restore()
        } else {
            String::new()
        };
        let opts = serde_json::from_str::<Options>(&read("opts"))
            .ok()
            .filter(|o| o.validate().is_ok())
            .unwrap_or(Options {
                dir,
                ..Default::default()
            });
        let mut jobs = vec![];
        {
            let mut stmt = db.prepare("SELECT body FROM job ORDER BY rowid")?;
            for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
                if let Ok(mut j) = serde_json::from_str::<Job>(&row?) {
                    if ["running", "queued", "stopping"].contains(&j.status.as_str()) {
                        j.status = "paused".into();
                        j.message = "上次退出时未完成，点击继续".into();
                    }
                    if j.status == "done" && !j.file.is_file() {
                        j.status = "missing".into();
                        j.message = "文件已移动或删除".into()
                    }
                    jobs.push(j)
                }
            }
        }
        jobs.sort_by_key(|j| j.created);
        let completed = if jobs.iter().any(in_queue) {
            read("queue_completed").parse::<usize>().unwrap_or_default()
        } else {
            0
        };
        Ok(Self {
            completed,
            db,
            jobs,
            opts,
            cookie,
            remember,
            tracks: vec![],
            catalog_id: String::new(),
            notice: String::new(),
            running: HashMap::new(),
            busy: false,
        })
    }
    pub fn login(&mut self, cookie: String, remember: bool) -> Res<()> {
        setting(&self.db, "remember", if remember { "1" } else { "0" })?;
        self.cookie = cookie;
        self.remember = remember;
        if !self.cookie.is_empty() {
            for j in &mut self.jobs {
                if j.status == "auth" {
                    j.status = "queued".into();
                    j.message.clear();
                    save(&self.db, j)?;
                }
            }
        }
        Ok(())
    }
    pub fn preferences(&mut self, mut o: Options) -> Res<()> {
        o.dir = self.opts.dir.clone();
        o.validate()?;
        setting(
            &self.db,
            "opts",
            &serde_json::to_string(&o).map_err(|_| DB_ERROR)?,
        )?;
        self.opts = o;
        Ok(())
    }
    pub fn selection(&self) -> Value {
        let mut done = HashSet::new();
        let mut active = HashSet::new();
        for j in &self.jobs {
            if j.options.format != self.opts.format
                || j.options.rate != self.opts.rate
                || j.options.dir != self.opts.dir
            {
                continue;
            }
            if j.existing() {
                done.insert(j.track.key());
            }
            if matches!(
                j.status.as_str(),
                "running" | "paused" | "queued" | "auth" | "stopping"
            ) {
                active.insert(j.track.key());
            }
        }
        let tracks:Vec<_>=self.tracks.iter().map(|t|{
            let exists=done.contains(&t.key());let busy=active.contains(&t.key());
            json!({"item":t,"done":exists,"busy":busy,"checked":t.suggested&&!busy&&(!self.opts.skip||!exists)})
        }).collect();
        json!({"id":self.catalog_id,"rows":tracks,"options":self.opts,"notice":self.notice})
    }
    pub fn snapshot(&self) -> Value {
        // Active workers first, then the same FIFO order as take(). History stays newest first.
        let mut pending: Vec<_> = self.jobs.iter().filter(|j| in_queue(j)).collect();
        pending.sort_by_key(|j| !matches!(j.status.as_str(), "running" | "stopping"));
        let total = self.completed.saturating_add(pending.len());
        let jobs: Vec<_> = pending
            .into_iter()
            .chain(self.jobs.iter().rev().filter(|j| !in_queue(j)))
            .map(|j| {
                let mut v = serde_json::to_value(j).unwrap();
                if let Some(active) = self.running.get(&j.id) {
                    active.annotate(&mut v);
                    return v;
                }
                v["label"] = json!(match j.status.as_str() {
                    "done" => "已完成",
                    "running" => "准备中",
                    "queued" => "等待中",
                    "auth" => "等待登录",
                    "paused" => "已暂停",
                    "stopping" => "暂停中",
                    "missing" => "找不到文件",
                    _ => "失败",
                });
                v
            })
            .collect();
        json!({"jobs":jobs,"options":self.opts,
            "queue":{"completed":self.completed,"total":total,"running":self.running.len()},"logged":!self.cookie.is_empty(),"remember":self.remember,
            "canPause": self.jobs.iter().any(|j| matches!(j.status.as_str(),"queued"|"running")),
            "canResume": self.jobs.iter().any(|j| matches!(j.status.as_str(),"paused"|"auth")),
            "active":self.jobs.iter().filter(|j|matches!(j.status.as_str(),"queued"|"running"|"stopping")).count(),
            "failed":self.jobs.iter().filter(|j|j.status=="failed").count(),"notice":self.notice})
    }
    pub fn add(&mut self, id: &str, indices: &[usize]) -> Res<usize> {
        if id != self.catalog_id || id.is_empty() {
            return Err("解析结果已变化，请刷新".into());
        }
        if indices.is_empty() || indices.len() > self.tracks.len() {
            return Err("请勾选要下载的音频".into());
        }
        let mut added = Vec::new();
        let mut keys = HashSet::new();
        let transaction = self.db.transaction().map_err(|_| DB_ERROR)?;
        for &i in indices {
            let t = self.tracks.get(i).ok_or("曲目序号无效")?;
            if !keys.insert(t.key())
                || self.jobs.iter().any(|j| {
                    j.matches(t, &self.opts)
                        && (matches!(
                            j.status.as_str(),
                            "queued" | "running" | "paused" | "auth" | "stopping"
                        ) || self.opts.skip && j.existing())
                })
            {
                continue;
            }
            let j = Job {
                id: uuid::Uuid::new_v4().to_string(),
                track: t.clone(),
                options: self.opts.clone(),
                status: "queued".into(),
                progress: 0.,
                message: String::new(),
                created: now(),
                file: PathBuf::new(),
            };
            save(&transaction, &j)?;
            added.push(j)
        }
        let reset = !added.is_empty() && !self.jobs.iter().any(in_queue);
        if reset {
            setting(&transaction, "queue_completed", "0")?;
        }
        transaction.commit().map_err(|_| DB_ERROR)?;
        if reset {
            self.completed = 0;
        }
        let count = added.len();
        self.jobs.extend(added);
        Ok(count)
    }
    // Compare the confirmed set while holding the same lock as the delete.
    // A download may have completed while the confirmation dialog was open.
    pub fn clear_history(&mut self, ids: &[String]) -> Res<()> {
        let current: HashSet<_> = self
            .jobs
            .iter()
            .filter(|j| matches!(j.status.as_str(), "done" | "missing"))
            .map(|j| &j.id)
            .collect();
        if ids.is_empty() || current.len() != ids.len() || current != ids.iter().collect() {
            return Err("下载历史已变化，请核对后重新确认".into());
        }
        self.action("", "clear")
    }
    pub fn action(&mut self, id: &str, action: &str) -> Res<()> {
        if action == "remove" || action == "clear" {
            let tx = self.db.transaction().map_err(|_| DB_ERROR)?;
            let mut remove = HashSet::new();
            for j in &self.jobs {
                if (action == "clear" && matches!(j.status.as_str(), "done" | "missing")
                    || action == "remove" && j.id == id)
                    && j.status != "stopping"
                    && !self.running.contains_key(&j.id)
                {
                    tx.execute("DELETE FROM job WHERE id=?1", [&j.id])
                        .map_err(|_| DB_ERROR)?;
                    remove.insert(j.id.clone());
                }
            }
            tx.commit().map_err(|_| DB_ERROR)?;
            self.jobs.retain(|j| {
                if remove.contains(&j.id) {
                    if j.status != "done" {
                        media::discard(j)
                    }
                    false
                } else {
                    true
                }
            });
            return Ok(());
        }
        if action == "retry"
            && !self.jobs.iter().any(in_queue)
            && self
                .jobs
                .iter()
                .any(|j| j.id == id && j.status == "missing")
        {
            setting(&self.db, "queue_completed", "0")?;
            self.completed = 0;
        }
        if action == "resume" {
            self.notice.clear()
        }
        for j in &mut self.jobs {
            if !id.is_empty() && id != j.id {
                continue;
            }
            match (action, j.status.as_str()) {
                ("pause", "queued" | "running") => {
                    if let Some(active) = self.running.remove(&j.id) {
                        let _ = active.stop.send(());
                        j.status = "stopping".into()
                    } else {
                        j.status = "paused".into()
                    }
                }
                ("retry", "missing") if id.is_empty() => continue,
                ("resume", "paused" | "auth") | ("retry", "failed" | "missing") => {
                    j.status = "queued".into();
                    j.message.clear();
                }
                _ => continue,
            }
            save(&self.db, j)?;
        }
        Ok(())
    }
    pub(super) fn take(&mut self) -> Option<(Job, oneshot::Receiver<()>)> {
        if self.notice == LIMIT
            || self.running.len() >= self.opts.concurrency
            || self.jobs.iter().any(|j| j.status == "stopping")
        {
            return None;
        }
        let j = self.jobs.iter_mut().find(|j| j.status == "queued")?;
        j.status = "running".into();
        j.progress = 0.;
        if save(&self.db, j).is_err() {
            j.status = "paused".into();
            self.notice = DB_ERROR.into();
            return None;
        }
        let (tx, rx) = oneshot::channel();
        self.running.insert(
            j.id.clone(),
            Running {
                stop: tx,
                started: Instant::now(),
                progress: Progress::Preparing,
                sample: None,
                speed: None,
            },
        );
        Some((j.clone(), rx))
    }
    fn finish(&mut self, id: &str, result: Option<Res<(Track, PathBuf, String)>>) {
        self.running.remove(id);
        let Some(j) = self.jobs.iter_mut().find(|j| j.id == id) else {
            return;
        };
        let mut limited = false;
        match result {
            Some(Ok((track, path, note))) => {
                j.status = "done".into();
                j.progress = 100.;
                j.file = path;
                j.message = note;
                j.track = track;
            }
            Some(Err(e)) => {
                limited = e == LIMIT;
                j.status = if limited {
                    "paused"
                } else if e == AUTH {
                    "auth"
                } else {
                    "failed"
                }
                .into();
                j.message = e;
            }
            None => {
                j.status = "paused".into();
                j.message.clear();
            }
        }
        let persisted = if j.status == "done" {
            self.completed = self.completed.saturating_add(1);
            self.db
                .transaction()
                .map_err(|_| DB_ERROR.to_owned())
                .and_then(|tx| {
                    save(&tx, j)?;
                    setting(&tx, "queue_completed", &self.completed.to_string())?;
                    tx.commit().map_err(|_| DB_ERROR.into())
                })
        } else {
            save(&self.db, j)
        };
        if persisted.is_err() {
            self.notice = DB_ERROR.into()
        }
        if limited {
            self.notice = LIMIT.into();
            let _ = self.action("", "pause");
        }
    }
}
impl Core {
    pub fn cookie(&self) -> String {
        self.state.lock().unwrap().cookie.clone()
    }
    pub fn progress(&self, id: &str, progress: Progress) {
        if let Some(active) = self.state.lock().unwrap().running.get_mut(id) {
            active.update(progress, Instant::now());
        }
    }
    pub async fn schedule(self: Arc<Self>) {
        loop {
            let next = self.state.lock().unwrap().take();
            if let Some((job, stop)) = next {
                let core = self.clone();
                tokio::spawn(async move {
                    let id = job.id.clone();
                    let result = tokio::select! {
                        biased;
                        _=stop=>None,
                        r=media::execute(core.clone(),job)=>Some(r)
                    };
                    core.state.lock().unwrap().finish(&id, result);
                });
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn batch_counts_and_speed_do_not_include_history_or_old_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let mut q = State::init(Connection::open_in_memory().unwrap(), dir.path().into()).unwrap();
        q.catalog_id = "s".into();
        q.tracks = (1..=4)
            .map(|part| Track {
                part,
                ..Default::default()
            })
            .collect();
        q.add("s", &[0, 1, 2]).unwrap();
        q.action(&q.jobs[0].id.clone(), "pause").unwrap();
        let (job, _rx) = q.take().unwrap();
        let running = q.running.get_mut(&job.id).unwrap();
        let now = Instant::now();
        running.update(
            Progress::Downloading {
                bytes: 5000,
                total: None,
            },
            now - Duration::from_millis(500),
        );
        assert_eq!(running.speed, None);
        running.update(
            Progress::Downloading {
                bytes: 6000,
                total: None,
            },
            now,
        );
        assert_eq!(q.snapshot()["jobs"][0]["bytesPerSecond"], 2000);
        assert_eq!(q.snapshot()["jobs"][0]["id"], job.id);
        assert_eq!(
            q.snapshot()["queue"],
            json!({"completed":0,"total":3,"running":1})
        );
        q.finish(
            &job.id,
            Some(Ok((job.track, PathBuf::new(), String::new()))),
        );
        q.action(&q.jobs[0].id.clone(), "remove").unwrap();
        assert_eq!(
            q.snapshot()["queue"],
            json!({"completed":1,"total":2,"running":0})
        );
        let (job, _rx) = q.take().unwrap();
        q.finish(
            &job.id,
            Some(Ok((job.track, PathBuf::new(), String::new()))),
        );
        assert_eq!(q.snapshot()["queue"]["completed"], 2);
        q.add("s", &[3]).unwrap();
        assert_eq!(
            q.snapshot()["queue"],
            json!({"completed":0,"total":1,"running":0})
        );
    }
    #[test]
    fn first_snapshot_and_resume_wait_for_real_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let mut q = State::init(Connection::open_in_memory().unwrap(), dir.path().into()).unwrap();
        q.catalog_id = "v".into();
        q.tracks = vec![Track::default()];
        q.add("v", &[0]).unwrap();
        q.jobs[0].progress = 98.; // legacy value on a restored job
        let (job, _rx) = q.take().unwrap();
        let core = Core {
            state: Mutex::new(q),
            bin: dir.path().into(),
        };
        let current = || core.state.lock().unwrap().snapshot()["jobs"][0].clone();
        assert_eq!(current()["stage"], "preparing");
        assert_eq!(current()["progressKnown"], false);
        assert_eq!(current()["progress"], 0.);
        core.progress(&job.id, Progress::Connecting);
        assert_eq!(current()["label"], "连接中");
        core.progress(
            &job.id,
            Progress::Downloading {
                bytes: 1024,
                total: None,
            },
        );
        assert_eq!(current()["downloadedBytes"], 1024);
        assert_eq!(current()["progressKnown"], false);
        core.progress(
            &job.id,
            Progress::Downloading {
                bytes: 80,
                total: Some(100),
            },
        );
        assert_eq!(current()["progress"], 80.);
        assert_eq!(current()["label"], "下载中");
        {
            let mut q = core.state.lock().unwrap();
            q.action(&job.id, "pause").unwrap();
            q.finish(&job.id, None);
            q.action(&job.id, "resume").unwrap();
            q.take().unwrap();
        }
        assert_eq!(current()["progressKnown"], false);
        assert_eq!(current()["stage"], "preparing");
        core.progress(
            &job.id,
            Progress::Downloading {
                bytes: 81,
                total: Some(100),
            },
        );
        assert_eq!(current()["progress"], 81.);
        core.progress(&job.id, Progress::Downloaded);
        assert_eq!(current()["progress"], 100.);
        core.progress(
            &job.id,
            Progress::Transcoding {
                micros: 5_000_000,
                seconds: 0,
            },
        );
        assert_eq!(current()["progressKnown"], false);
        core.progress(
            &job.id,
            Progress::Transcoding {
                micros: 5_000_000,
                seconds: 20,
            },
        );
        assert_eq!(current()["label"], "转码中");
        assert_eq!(current()["progress"], 25.);
        core.progress(&job.id, Progress::Saving);
        assert_eq!(current()["stage"], "saving");
        assert_eq!(current()["progressKnown"], false);
    }

    #[test]
    fn login_resumes_only_tasks_waiting_for_auth() {
        let dir = tempfile::tempdir().unwrap();
        let mut q = State::init(Connection::open_in_memory().unwrap(), dir.path().into()).unwrap();
        q.catalog_id = "v".into();
        q.tracks = (1..=2)
            .map(|part| Track {
                part,
                ..Default::default()
            })
            .collect();
        assert_eq!(q.add("v", &[0, 1]).unwrap(), 2);
        let (job, _rx) = q.take().unwrap();
        q.finish(&job.id, Some(Err(AUTH.into())));
        q.action("", "pause").unwrap();
        assert_eq!(q.jobs[0].status, "auth");
        assert_eq!(q.snapshot()["logged"], false);
        let value = uuid::Uuid::new_v4().to_string();
        q.login(value.clone(), false).unwrap();
        let snapshot = q.snapshot();
        assert_eq!(snapshot["logged"], true);
        assert!(!snapshot.to_string().contains(&value));
        assert_eq!(q.jobs[0].status, "queued");
        assert!(q.jobs[0].message.is_empty());
        assert_eq!(q.jobs[1].status, "paused");
        q.login(String::new(), false).unwrap();
        assert_eq!(q.snapshot()["logged"], false);
    }
    #[test]
    fn recover() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let mut q = State::init(Connection::open(&db).unwrap(), dir.path().into()).unwrap();
        assert_eq!(q.snapshot()["canPause"], false);
        assert_eq!(q.snapshot()["canResume"], false);
        q.catalog_id = "v".into();
        q.tracks = vec![
            Track {
                bv: "BV1iy411i7ab".into(),
                part: 1,
                ..Default::default()
            },
            Track {
                bv: "BV1iy411i7ab".into(),
                part: 2,
                ..Default::default()
            },
        ];
        assert_eq!(q.add("v", &[0, 1]).unwrap(), 2);
        assert_eq!(q.add("v", &[0, 1]).unwrap(), 0);
        assert_eq!(q.snapshot()["canPause"], true);
        let (a, _r) = q.take().unwrap();
        let f = dir.path().join("a.mp3");
        std::fs::write(&f, [1]).unwrap();
        q.finish(&a.id, Some(Ok((a.track, f.clone(), String::new()))));
        q.take();
        drop(q);
        let mut q = State::init(Connection::open(db).unwrap(), dir.path().into()).unwrap();
        assert_eq!(
            q.snapshot()["queue"],
            json!({"completed":1,"total":2,"running":0})
        );
        assert_eq!(q.jobs[0].status, "done");
        assert_eq!(q.jobs[1].status, "paused");
        q.action("", "resume").unwrap();
        let (j, _) = q.take().unwrap();
        q.finish(&j.id, Some(Err(LIMIT.into())));
        assert_eq!(q.jobs[1].status, "paused");
        assert!(q.clear_history(&[]).is_err());
        assert!(q.clear_history(std::slice::from_ref(&j.id)).is_err());
        assert_eq!(q.jobs.len(), 2);
        assert_eq!(q.snapshot()["canPause"], false);
        assert_eq!(q.snapshot()["canResume"], true);
        q.clear_history(&[a.id]).unwrap();
        assert_eq!(q.jobs.len(), 1);
        assert!(f.exists());
    }
}
