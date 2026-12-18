// OS integration is kept outside the queue so cancellation and file handling
// have the same semantics on both supported platforms.
use crate::model::Res;
use std::path::{Path, PathBuf};
use tokio::process::{Child, Command};

pub fn binary(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}
pub fn tool(dir: &Path, name: &str) -> Command {
    let mut c = Command::new(binary(dir, name));
    #[cfg(windows)]
    c.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    if name == "yt-dlp" {
        c.args(["--encoding", "utf-8"]);
    }
    c
}

#[cfg(target_os = "macos")]
pub fn open(path: &Path, reveal: bool) -> Res<()> {
    let mut c = std::process::Command::new("/usr/bin/open");
    if reveal {
        c.arg("-R");
    }
    c.arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|_| "无法打开，请在访达中查看".into())
}
#[cfg(target_os = "macos")]
pub fn clipboard() -> Res<String> {
    let output = std::process::Command::new("/usr/bin/pbpaste")
        .env("LANG", "zh_CN.UTF-8")
        .output()
        .map_err(|_| "无法读取剪贴板，请按 ⌘V")?;
    String::from_utf8(output.stdout).map_err(|_| "请复制文本链接".into())
}
#[cfg(target_os = "macos")]
pub struct Group(i32);
#[cfg(target_os = "macos")]
impl Group {
    pub fn prepare(c: &mut Command) {
        c.process_group(0);
    }
    pub fn attach(child: &Child) -> Res<Self> {
        Ok(Self(child.id().unwrap_or(0) as i32))
    }
    pub fn finished(&mut self) {
        self.0 = 0;
    }
}
#[cfg(target_os = "macos")]
impl Drop for Group {
    fn drop(&mut self) {
        if self.0 > 0 {
            unsafe {
                libc::kill(-self.0, libc::SIGKILL);
            }
        }
    }
}

#[cfg(windows)]
pub use win::*;
#[cfg(windows)]
mod win {
    use super::*;
    use std::{
        mem::size_of,
        os::windows::ffi::OsStrExt,
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        Storage::FileSystem::MoveFileW,
        System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        },
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    };
    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }
    pub fn open(path: &Path, reveal: bool) -> Res<()> {
        // Pass the file as the ShellExecuteW target, never as a shell command.
        let target = if reveal {
            path.parent().ok_or("文件目录不存在")?
        } else {
            path
        };
        let result = unsafe {
            ShellExecuteW(
                null_mut(),
                null(),
                wide(target).as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        };
        if result as isize <= 32 {
            Err("无法打开，请检查文件关联和目录权限".into())
        } else {
            Ok(())
        }
    }
    pub fn clipboard() -> Res<String> {
        arboard::Clipboard::new()
            .and_then(|mut b| b.get_text())
            .map_err(|_| "无法读取剪贴板，请按 Ctrl+V".into())
    }
    pub fn move_new(src: &Path, dest: &Path) -> std::io::Result<()> {
        // MoveFileW without replacement also works on volumes without hard links.
        if unsafe { MoveFileW(wide(src).as_ptr(), wide(dest).as_ptr()) } == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
    // Own the Windows job handle as an integer so the Tokio future remains Send.
    pub struct Group(isize);
    impl Group {
        pub fn prepare(c: &mut Command) {
            c.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        }
        pub fn attach(child: &Child) -> Res<Self> {
            let process = child.raw_handle().ok_or("下载组件已结束")?;
            unsafe {
                let h = CreateJobObjectW(null(), null());
                if h.is_null() {
                    return Err("无法建立任务组".into());
                }
                let group = Group(h as isize);
                let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) == 0
                    || AssignProcessToJobObject(h, process.cast()) == 0
                {
                    return Err("无法管理下载子进程，请检查系统权限".into());
                }
                Ok(group)
            }
        }
        pub fn finished(&mut self) {}
    }
    impl Drop for Group {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0 as _);
            }
        }
    }
}
