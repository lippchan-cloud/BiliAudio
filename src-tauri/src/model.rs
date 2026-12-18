use serde::{Deserialize, Serialize};
use std::path::PathBuf;
pub type Res<T> = Result<T, String>;

#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub bv: String,
    pub part: usize,
    pub cid: u64,
    pub title: String,
    pub artist: String,
    pub duration: u64,
    pub cover: String,
    pub album: String,
    pub index: usize,
    pub related: String,
    pub suggested: bool,
}
impl Track {
    pub fn link(&self) -> String {
        format!(
            "https://www.bilibili.com/video/{}?p={}",
            self.bv,
            self.part.max(1)
        )
    }
    pub fn key(&self) -> String {
        format!("{}:{}", self.bv, self.part.max(1))
    }
    pub fn same(&self, other: &Track) -> bool {
        self.bv == other.bv
            && if self.cid != 0 && other.cid != 0 {
                self.cid == other.cid
            } else {
                self.part == other.part
            }
    }
}
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Options {
    pub dir: PathBuf,
    pub format: String,
    pub rate: u32,
    pub cover: bool,
    pub number: bool,
    pub skip: bool,
    pub concurrency: usize,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            dir: PathBuf::new(),
            format: "mp3".into(),
            rate: 192,
            cover: true,
            number: true,
            skip: true,
            concurrency: 2,
        }
    }
}
impl Options {
    pub fn validate(&self) -> Res<()> {
        if !["mp3", "m4a"].contains(&self.format.as_str())
            || ![128, 192, 320].contains(&self.rate)
            || !(1..=2).contains(&self.concurrency)
            || !self.dir.is_absolute()
        {
            return Err("请检查输出设置".into());
        }
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    pub track: Track,
    pub options: Options,
    pub status: String,
    pub message: String,
    pub progress: f32,
    pub file: PathBuf,
    pub created: u64,
}
impl Job {
    pub fn matches(&self, track: &Track, o: &Options) -> bool {
        self.track.same(track)
            && self.options.dir == o.dir
            && self.options.format == o.format
            && self.options.rate == o.rate
    }
    pub fn existing(&self) -> bool {
        self.status == "done" && self.file.is_file()
    }
}
pub fn clean(s: &str) -> String {
    let mut buf = String::new();
    for c in s.chars() {
        let c = if c.is_control() || "/\\:*?\"<>|".contains(c) {
            ' '
        } else {
            c
        };
        if buf.len() + c.len_utf8() > 165 {
            break;
        }
        buf.push(c);
    }
    let name = buf.trim_matches(|c: char| c.is_whitespace() || c == '.');
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "AUX" | "CON" | "NUL" | "PRN" | "CONIN$" | "CONOUT$"
    ) || (stem.len() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem.as_bytes()[3].is_ascii_digit())
    {
        return format!("_{name}");
    }
    if name.is_empty() {
        "未命名".into()
    } else {
        name.to_owned()
    }
}
pub const LIMIT: &str = "B 站暂时限制请求，队列已暂停。请稍后手动继续";
pub const AUTH: &str = "需要登录或登录已失效，请通过右上角重新登录";
pub const PREVIEW: &str = "仅提供试看或当前账号没有完整访问权限，已跳过";
pub fn explain(raw: &str) -> String {
    let t = raw.to_lowercase();
    let status = |code: &str| {
        t.trim() == code
            || t.starts_with(&format!("-{code} "))
            || t.contains(&format!("http error {code}"))
            || t.contains(&format!("http {code}"))
    };
    if status("412")
        || status("429")
        || ["-352", "-799", "rate limit", "风控", "频繁", "验证码"]
            .iter()
            .any(|s| t.contains(s))
    {
        LIMIT.into()
    } else if [
        "supporter-only",
        "preview",
        "试看",
        "充电",
        "premium",
        "vip",
        "大会员",
        "付费",
    ]
    .iter()
    .any(|s| t.contains(s))
    {
        PREVIEW.into()
    } else if ["login", "log in", "sign in", "未登录", "请登录", "-101"]
        .iter()
        .any(|s| t.contains(s))
    {
        AUTH.into()
    } else if status("404") || t.contains("deleted") || t.contains("不存在") {
        "视频已下架、不可见或当前地区不可用".into()
    } else if status("403") {
        "访问被拒绝，请检查登录状态、权限或稍后重试".into()
    } else if t.contains("space left") {
        "磁盘空间不足，请释放空间后重试".into()
    } else if t.contains("format is not available") {
        "没有可用的音轨，请检查播放权限".into()
    } else {
        "未能获取内容，请检查网络、链接或访问权限后重试".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn error_classes() {
        assert_eq!(explain("HTTP Error 412: Precondition Failed"), LIMIT);
        assert_eq!(explain("429"), LIMIT);
        assert_eq!(explain("BV1ab412xxxx: login required"), AUTH);
        assert_eq!(explain("supporter-only video, preview"), PREVIEW);
        assert!(!clean("../../:foo/bar").contains('/'));
        assert!(!clean("..").starts_with('.'));
        assert_eq!(clean("CON.mp3"), "_CON.mp3");
        assert_eq!(clean("lpt1"), "_lpt1");
    }
}
