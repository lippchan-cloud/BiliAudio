#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod catalog;
mod media;
mod model;
mod platform;
mod queue;
mod session;
mod stream;
use fs2::FileExt;
use model::*;
use queue::{Core, State};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    path::Path,
    sync::{Arc, Mutex},
};
use tauri::{AppHandle, Manager};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    request_id: String,
    timestamp: u64,
    request: Request,
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Request {
    State,
    Catalog,
    Parse {
        text: String,
    },
    Prefs {
        options: Options,
    },
    Choose,
    Add {
        id: String,
        indices: Vec<usize>,
    },
    Action {
        id: String,
        action: String,
        #[serde(default, rename = "historyIds")]
        history_ids: Option<Vec<String>>,
    },
    Folder,
    Show {
        id: String,
        play: bool,
    },
    Login,
    Profile,
    Check {
        remember: bool,
    },
    Logout,
    Clipboard,
    Help,
}
#[derive(Serialize)]
struct Response {
    code: u32,
    msg: String,
    data: Value,
}
fn open(path: &Path, reveal: bool) -> Res<Value> {
    if !path.exists() {
        return Err("文件已移动或不存在".into());
    }
    platform::open(path, reveal)?;
    Ok(Value::Null)
}
async fn dispatch(app: AppHandle, core: Arc<Core>, request: Request) -> Res<Value> {
    let lock = || core.state.lock().unwrap();
    match request {
        Request::State => Ok(lock().snapshot()),
        Request::Catalog => Ok(lock().selection()),
        Request::Parse { text } => {
            if text.len() > 40000 || text.trim().is_empty() {
                return Err("请输入视频链接，单次最多 40,000 字节".into());
            }
            let lines: Vec<_> = text
                .lines()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .collect();
            if lines.len() > 50 {
                return Err("每次最多解析 50 个链接，合集内的曲目不占此限额".into());
            }
            {
                let mut q = lock();
                if q.busy {
                    return Err("正在解析，请稍候".into());
                }
                q.busy = true;
                q.catalog_id.clear();
                q.tracks.clear();
            }
            let cookie = core.cookie();
            let mut result = vec![];
            let mut seen = HashSet::new();
            let mut errors = vec![];
            let catalog = catalog::Catalog::new(&cookie, &core.bin);
            for (i, line) in lines.into_iter().enumerate() {
                let r = match &catalog {
                    Ok(c) => c.lookup(line).await,
                    Err(e) => Err(e.clone()),
                };
                match r {
                    Ok(list) => {
                        for t in list {
                            if seen.insert(t.key()) {
                                result.push(t)
                            }
                        }
                    }
                    Err(e) => {
                        errors.push(format!("第 {} 行 · {e}", i + 1));
                        if e == LIMIT {
                            let mut q = lock();
                            let _ = q.action("", "pause");
                            q.notice = LIMIT.into();
                            break;
                        }
                    }
                }
            }
            let mut q = lock();
            q.busy = false;
            if result.is_empty() {
                return Err(errors.join("　"));
            }
            q.catalog_id = uuid::Uuid::new_v4().to_string();
            q.tracks = result;
            let mut v = q.selection();
            v["warnings"] = json!(errors);
            Ok(v)
        }
        Request::Prefs { options } => {
            let mut q = lock();
            q.preferences(options)?;
            Ok(q.selection())
        }
        Request::Choose => {
            let old = lock().opts.clone();
            let d = rfd::AsyncFileDialog::new()
                .set_directory(&old.dir)
                .pick_folder()
                .await;
            let mut q = lock();
            if let Some(d) = d {
                q.opts.dir = d.path().into();
                let opts = q.opts.clone();
                q.preferences(opts)?
            }
            Ok(q.selection())
        }
        Request::Add { id, indices } => Ok(json!(lock().add(&id, &indices)?)),
        Request::Action {
            id,
            action,
            history_ids,
        } => {
            let mut q = lock();
            if action == "clear" {
                q.clear_history(history_ids.as_deref().unwrap_or_default())?;
            } else {
                q.action(&id, &action)?;
            }
            Ok(Value::Null)
        }
        Request::Folder => {
            let dir = lock().opts.dir.clone();
            std::fs::create_dir_all(&dir).map_err(|_| "无法创建目录，请在设置里更换位置")?;
            open(&dir, false)
        }
        Request::Show { id, play } => {
            let q = lock();
            let j = q
                .jobs
                .iter()
                .find(|j| j.id == id && j.status == "done")
                .ok_or("记录不存在")?;
            if !["mp3", "m4a"]
                .iter()
                .any(|ext| j.file.extension().is_some_and(|e| e == *ext))
                || j.file.is_symlink()
            {
                return Err("请检查输出文件及扩展名".into());
            }
            open(&j.file, !play)
        }
        Request::Clipboard => {
            let text = platform::clipboard()?;
            if text.len() > 40000
                || !(text.contains("BV")
                    || text.contains("bilibili.com")
                    || text.contains("b23.tv")
                    || text.contains("bili2233.cn"))
            {
                return Err("剪贴板里没有 B 站链接".into());
            }
            Ok(json!(text))
        }
        Request::Help => open(&core.bin.join("guide.html"), false),
        Request::Profile => {
            let cookie = core.cookie();
            if cookie.is_empty() {
                return Ok(json!({"status":"expired"}));
            }
            let profile = catalog::Catalog::new(&cookie, &core.bin)?.profile().await?;
            if lock().cookie != cookie {
                return Err("账号已切换，请刷新".into());
            }
            Ok(profile)
        }
        Request::Login => {
            session::open(&app)?;
            Ok(Value::Null)
        }
        Request::Check { remember } => match session::read(&app, remember)? {
            None => Ok(json!("closed")),
            Some(s) if s.is_empty() => Ok(json!("waiting")),
            Some(s) => {
                lock().login(s, remember)?;
                if let Some(win) = app.get_webview_window("passport") {
                    let _ = win.close();
                }
                if let Some(main) = app.get_webview_window("main") {
                    let _ = main.set_focus();
                }
                Ok(json!("ok"))
            }
        },
        Request::Logout => {
            if let Some(w) = app.get_webview_window("passport") {
                let _ = w.close();
            }
            let mut q = lock();
            q.action("", "pause")?;
            let saved = q.remember;
            q.login(String::new(), false)?;
            if saved {
                session::forget()?
            }
            Ok(Value::Null)
        }
    }
}
#[tauri::command]
async fn call(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: tauri::State<'_, Arc<Core>>,
    envelope: Envelope,
) -> Result<Response, String> {
    if window.label() != "main"
        || uuid::Uuid::parse_str(&envelope.request_id).is_err()
        || queue::now().abs_diff(envelope.timestamp / 1000) > 300
    {
        return Err("请求来源或系统时间异常".into());
    }
    Ok(
        match dispatch(app, state.inner().clone(), envelope.request).await {
            Ok(data) => Response {
                code: 200,
                msg: "成功".into(),
                data,
            },
            Err(msg) => Response {
                code: 10001,
                msg,
                data: Value::Null,
            },
        },
    )
}
fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![call])
        .setup(|app| {
            let data = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data)?;
            let guard = std::fs::File::create(data.join("instance.lock"))?;
            if guard.try_lock_exclusive().is_err() {
                return Err("BiliAudio 已启动".into());
            }
            app.manage(guard);
            let dir = app
                .path()
                .audio_dir()
                .or_else(|_| app.path().download_dir())?
                .join("BiliAudio");
            let db = Connection::open(data.join("library.sqlite3"))?;
            let state = State::init(db, dir)?;
            let mut bin = app.path().resource_dir()?.join("bin");
            if cfg!(debug_assertions) && !platform::binary(&bin, "yt-dlp").exists() {
                bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("bin");
            }
            let core = Arc::new(Core {
                state: Mutex::new(state),
                bin,
            });
            app.manage(core.clone());
            tauri::async_runtime::spawn(core.schedule());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("无法初始化本地应用")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::ExitRequested { .. }) {
                let core = app.state::<Arc<Core>>();
                let _ = core.state.lock().unwrap().action("", "pause");
                // Give the task futures time to kill their workers and unlink session files.
                for _ in 0..40 {
                    if !core
                        .state
                        .lock()
                        .unwrap()
                        .jobs
                        .iter()
                        .any(|j| j.status == "stopping")
                    {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
        });
}
