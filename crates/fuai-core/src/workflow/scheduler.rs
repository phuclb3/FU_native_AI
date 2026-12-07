//! Chạy nền: theo dõi thư mục (quét định kỳ, chờ tệp ghi xong) và hẹn giờ.

use super::exec::{self, RunOptions, RunRecord};
use super::*;
use crate::ai::{AiClient, AiConfig};
use chrono::{Datelike, Local, NaiveTime, TimeZone};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WatchState {
    /// tệp đã xử lý › (kích thước, mtime)
    #[serde(default)]
    pub seen: BTreeMap<String, (u64, i64)>,
    /// tệp mới thấy, chờ ổn định › (kích thước, mtime)
    #[serde(default)]
    pub pending: BTreeMap<String, (u64, i64)>,
    #[serde(default)]
    pub initialized: bool,
    /// lần chạy hẹn giờ gần nhất (unix giây)
    #[serde(default)]
    pub last_run: i64,
}

pub fn state_path(id: &str) -> PathBuf {
    let d = Workflow::dir().join("state");
    let _ = std::fs::create_dir_all(&d);
    d.join(format!("{id}.json"))
}

impl WatchState {
    pub fn load(id: &str) -> Self {
        std::fs::read_to_string(state_path(id))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, id: &str) {
        if let Ok(s) = serde_json::to_string(self) {
            let _ = std::fs::write(state_path(id), s);
        }
    }
}

fn stat(p: &Path) -> Option<(u64, i64)> {
    let m = std::fs::metadata(p).ok()?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    Some((m.len(), t))
}

/// Một lượt quét thư mục: trả về các tệp mới đã ổn định (kích thước không đổi giữa hai lượt).
pub fn poll_watch(folder: &Path, patterns: &str, recursive: bool, process_existing: bool, st: &mut WatchState) -> Vec<PathBuf> {
    let files = exec::list_files(folder, patterns, recursive);
    if !st.initialized {
        st.initialized = true;
        if !process_existing {
            for f in &files {
                if let Some(s) = stat(f) {
                    st.seen.insert(f.display().to_string(), s);
                }
            }
            return vec![];
        }
    }
    let mut ready = vec![];
    let present: std::collections::HashSet<String> = files.iter().map(|f| f.display().to_string()).collect();
    for f in files {
        let key = f.display().to_string();
        let Some(s) = stat(&f) else { continue };
        if s.0 == 0 {
            continue;
        }
        if st.seen.get(&key) == Some(&s) {
            continue;
        }
        match st.pending.get(&key) {
            Some(prev) if *prev == s => {
                st.pending.remove(&key);
                st.seen.insert(key, s);
                ready.push(f);
            }
            _ => {
                st.pending.insert(key, s);
            }
        }
    }
    // quên tệp đã bị xóa/chuyển đi
    st.seen.retain(|k, _| present.contains(k));
    st.pending.retain(|k, _| present.contains(k));
    ready
}

fn parse_hhmm(s: &str) -> NaiveTime {
    NaiveTime::parse_from_str(s.trim(), "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(s.trim(), "%H:%M:%S"))
        .unwrap_or(NaiveTime::from_hms_opt(17, 0, 0).unwrap())
}

/// Đã đến giờ chạy chưa?
pub fn schedule_due(
    kind: ScheduleKind,
    every_minutes: u32,
    at: &str,
    weekdays_only: bool,
    last_run: i64,
    now: chrono::DateTime<Local>,
) -> bool {
    if weekdays_only && now.weekday().number_from_monday() >= 6 {
        return false;
    }
    match kind {
        ScheduleKind::Interval => now.timestamp() - last_run >= every_minutes.max(1) as i64 * 60,
        ScheduleKind::Daily => {
            let Some(target) = Local.from_local_datetime(&now.date_naive().and_time(parse_hhmm(at))).single() else {
                return false;
            };
            now >= target && last_run < target.timestamp() && now.timestamp() - target.timestamp() < 6 * 3600
        }
    }
}

/// Lần chạy kế tiếp (để hiển thị).
pub fn next_run_text(wf: &Workflow) -> String {
    match wf.trigger().map(|t| &t.kind) {
        Some(NodeKind::Schedule {
            kind: ScheduleKind::Daily,
            at,
            weekdays_only,
            ..
        }) => {
            format!(
                "{} {}",
                parse_hhmm(at).format("%H:%M"),
                if *weekdays_only { "thứ 2–6" } else { "hằng ngày" }
            )
        }
        Some(NodeKind::Schedule {
            kind: ScheduleKind::Interval,
            every_minutes,
            ..
        }) => format!("mỗi {every_minutes} phút"),
        Some(NodeKind::WatchFolder { folder, .. }) => format!(
            "khi có tệp mới trong {}",
            Path::new(folder)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default()
        ),
        Some(NodeKind::Manual) => "chạy bằng tay".into(),
        _ => String::new(),
    }
}

// ------------------------------------------------------------------ luồng nền

#[derive(Debug, Clone)]
pub enum SchedEvent {
    Started { id: String, name: String, files: usize },
    Log { id: String, line: String },
    Finished(RunRecord),
}

enum Cmd {
    Reload(Vec<Workflow>),
    RunNow(Workflow, Vec<PathBuf>),
    SetAi(Option<AiConfig>),
    Pause(bool),
}

pub struct SchedulerHandle {
    tx: Sender<Cmd>,
    pub cancel: Arc<AtomicBool>,
    pub busy: Arc<AtomicBool>,
}

impl SchedulerHandle {
    pub fn reload(&self, wfs: Vec<Workflow>) {
        let _ = self.tx.send(Cmd::Reload(wfs));
    }
    pub fn run_now(&self, wf: Workflow, files: Vec<PathBuf>) {
        self.cancel.store(false, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::RunNow(wf, files));
    }
    pub fn set_ai(&self, cfg: Option<AiConfig>) {
        let _ = self.tx.send(Cmd::SetAi(cfg));
    }
    pub fn pause(&self, p: bool) {
        let _ = self.tx.send(Cmd::Pause(p));
    }
    pub fn stop_current(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Khởi động luồng nền. `notify` được gọi mỗi khi có sự kiện (VD để vẽ lại giao diện).
pub fn start(wfs: Vec<Workflow>, ai: Option<AiConfig>, events: Sender<SchedEvent>, notify: impl Fn() + Send + 'static) -> SchedulerHandle {
    let (tx, rx) = channel::<Cmd>();
    let cancel = Arc::new(AtomicBool::new(false));
    let busy = Arc::new(AtomicBool::new(false));
    let (c2, b2) = (cancel.clone(), busy.clone());
    std::thread::Builder::new()
        .name("fuai-scheduler".into())
        .spawn(move || run_loop(rx, wfs, ai, events, notify, c2, b2))
        .expect("scheduler thread");
    SchedulerHandle { tx, cancel, busy }
}

fn run_loop(
    rx: Receiver<Cmd>,
    mut wfs: Vec<Workflow>,
    mut ai: Option<AiConfig>,
    events: Sender<SchedEvent>,
    notify: impl Fn(),
    cancel: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
) {
    let mut states: BTreeMap<String, WatchState> = BTreeMap::new();
    let mut paused = false;
    let poll = Duration::from_secs(3);
    let exec_one = |wf: &Workflow, files: Vec<PathBuf>, ai: &Option<AiConfig>| {
        busy.store(true, Ordering::Relaxed);
        let _ = events.send(SchedEvent::Started {
            id: wf.id.clone(),
            name: wf.name.clone(),
            files: files.len(),
        });
        notify();
        let opts = RunOptions {
            ai: ai.clone().map(AiClient::new),
            cancel: cancel.clone(),
        };
        let id = wf.id.clone();
        let rec = exec::run(wf, files, &opts, |l| {
            let _ = events.send(SchedEvent::Log {
                id: id.clone(),
                line: l.to_string(),
            });
            notify();
        });
        exec::append_history(&rec);
        let _ = events.send(SchedEvent::Finished(rec));
        busy.store(false, Ordering::Relaxed);
        cancel.store(false, Ordering::Relaxed);
        notify();
    };
    loop {
        match rx.recv_timeout(poll) {
            Ok(Cmd::Reload(v)) => {
                wfs = v;
                states.retain(|id, _| wfs.iter().any(|w| &w.id == id));
                continue;
            }
            Ok(Cmd::RunNow(wf, files)) => {
                exec_one(&wf, files, &ai);
                continue;
            }
            Ok(Cmd::SetAi(c)) => {
                ai = c;
                continue;
            }
            Ok(Cmd::Pause(p)) => {
                paused = p;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if paused {
            continue;
        }
        let now = Local::now();
        for wf in wfs.iter().filter(|w| w.enabled) {
            let st = states.entry(wf.id.clone()).or_insert_with(|| WatchState::load(&wf.id));
            let before = serde_json::to_string(&*st).unwrap_or_default();
            let files: Option<Vec<PathBuf>> = match wf.trigger().map(|t| &t.kind) {
                Some(NodeKind::WatchFolder {
                    folder,
                    patterns,
                    recursive,
                    process_existing,
                }) => {
                    let f = poll_watch(&exec::expand_home(folder), patterns, *recursive, *process_existing, st);
                    (!f.is_empty()).then_some(f)
                }
                Some(NodeKind::Schedule {
                    kind,
                    every_minutes,
                    at,
                    weekdays_only,
                }) => {
                    if st.last_run == 0 && *kind == ScheduleKind::Interval {
                        st.last_run = now.timestamp(); // lần đầu bật: đếm từ bây giờ
                    }
                    schedule_due(*kind, *every_minutes, at, *weekdays_only, st.last_run, now).then(|| {
                        st.last_run = now.timestamp();
                        vec![]
                    })
                }
                _ => None,
            };
            if serde_json::to_string(&*st).unwrap_or_default() != before {
                st.save(&wf.id);
            }
            if let Some(files) = files {
                exec_one(wf, files, &ai);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watch_waits_for_stable_files() {
        let d = std::env::temp_dir().join(format!("vb-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("cu.pdf"), b"old").unwrap();
        let mut st = WatchState::default();
        assert!(poll_watch(&d, "*.pdf", false, false, &mut st).is_empty());
        std::fs::write(d.join("moi.pdf"), b"new").unwrap();
        std::fs::write(d.join("bo_qua.txt"), b"x").unwrap();
        assert!(poll_watch(&d, "*.pdf", false, false, &mut st).is_empty(), "lượt đầu chỉ ghi nhận");
        let r = poll_watch(&d, "*.pdf", false, false, &mut st);
        assert_eq!(r.len(), 1);
        assert!(r[0].ends_with("moi.pdf"));
        assert!(poll_watch(&d, "*.pdf", false, false, &mut st).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn daily_schedule() {
        let day = Local.with_ymd_and_hms(2026, 12, 7, 17, 5, 0).unwrap(); // thứ 2
        assert!(schedule_due(ScheduleKind::Daily, 0, "17:00", true, 0, day));
        assert!(!schedule_due(ScheduleKind::Daily, 0, "17:00", true, day.timestamp(), day));
        let early = Local.with_ymd_and_hms(2026, 12, 7, 16, 0, 0).unwrap();
        assert!(!schedule_due(ScheduleKind::Daily, 0, "17:00", true, 0, early));
        let sat = Local.with_ymd_and_hms(2026, 12, 12, 17, 5, 0).unwrap();
        assert!(!schedule_due(ScheduleKind::Daily, 0, "17:00", true, 0, sat));
        assert!(schedule_due(ScheduleKind::Interval, 30, "", false, day.timestamp() - 31 * 60, day));
    }
}
